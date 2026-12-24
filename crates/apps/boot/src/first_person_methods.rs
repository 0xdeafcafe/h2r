//! `first_person_weapons` and `first_person_camera`: the weapon view models,
//! their markers, sounds and hand IK, and the first-person camera, as native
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
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:first_person";
pub(crate) const NAME: &str = "First-person method";

/// The first-person weapons of four users, `USER` bytes each.
const WEAPONS: u32 = 0x004e_9bc8;
const USER: u32 = 0x20cc;
/// One of a user's two weapon slots.
const SLOT: u32 = 0x1010;
const INTERPOLATION: u32 = 0x004e_9bc4;
const OBJECTS: u32 = 0x004e_0300;
const PLAYERS: u32 = 0x004e_8c24;
const SCENARIO_GLOBALS: u32 = 0x004e_034c;
const TAGS: u32 = 0x004e_3b44;
const GAME_OPTIONS: u32 = 0x004e_6948;
const FIRST_PERSON_OFF: u32 = 0x004f_55e2;
const RENDER_USER: u32 = 0x004b_9ed8;
const FORWARD: u32 = 0x0046_87a4;
const IDENTITY: u32 = 0x0046_87d0;
const CAMERA_DEPTH: u32 = 0x0054_e854;
const CAMERA_FORWARD: u32 = 0x004b_9db8;
const CAMERA_LEFT: u32 = 0x004b_9dac;
const CAMERA_POSITION: u32 = 0x004b_9da0;
const DEFAULT_SCALE: u32 = 0x0045_dbd8;
const IK_EPSILON: u32 = 0x0045_dbdc;
const HAND_SCALE: u32 = 0x004b_9db4;

const ALLOCATE: u32 = 0x0012_3d40;
const ALLOCATE_ALIGNED: u32 = 0x0012_3d80;
const MULTIPLY: u32 = 0x0014_2a60;
const INVERT: u32 = 0x0014_1590;
const FROM_VECTORS: u32 = 0x0014_20f0;
const FROM_QUATERNION: u32 = 0x0014_21b0;
const UP_VECTOR: u32 = 0x0011_d090;
const UNIT_CAMERA_POSITION: u32 = 0x000c_afc0;
const INITIALIZE_ANIMATION: u32 = 0x001c_afc0;
const INITIALIZE_CHANNEL: u32 = 0x001c_6340;
const NOTIFY_EFFECTS: u32 = 0x0017_76e0;
const VALIDATE_CAMERA: u32 = 0x0017_2520;
const OBJECT_GET: u32 = 0x000b_adc0;
const PERSPECTIVE: u32 = 0x0015_5760;
const RENDER_MARKERS: u32 = 0x001d_90b0;
const OBJECT_MARKERS: u32 = 0x000b_8d30;
const OBJECT_POSITION: u32 = 0x000b_9dd0;
const OBJECT_MOTION: u32 = 0x000b_a1d0;
const DUAL_WIELDING: u32 = 0x000c_d660;
const NODE_MATRICES: u32 = 0x000b_8c00;
const GRAPH_OPEN: u32 = 0x001c_aed0;
const GRAPH_SELECT: u32 = 0x001c_b0d0;
const GRAPH_FIND: u32 = 0x001c_ba80;
const GRAPH_SOUND: u32 = 0x001c_be20;
const GRAPH_CLOSE: u32 = 0x001c_b0a0;
const IK_NEXT: u32 = 0x001c_bce0;
const SOUND_INDEX: u32 = 0x001d_ae80;
const CHARACTER: u32 = 0x0016_898b;
const HAS_HANDS: u32 = 0x000b_6780;
const IK_RATIO: u32 = 0x001d_9370;
const IK_CLEAR: u32 = 0x001d_d7a0;
const FIND_NODE: u32 = 0x001d_8f00;
const APPLY_IK: u32 = 0x001d_90e0;
const DETACH: u32 = 0x0016_82af;
const NEW_UNIT: u32 = 0x0016_82bf;
const BUILD_MODEL: u32 = 0x0016_5e9f;
const REMAP: u32 = 0x0016_8395;
const WEAPON_SLOT: u32 = 0x0016_658d;
const USER_INDEX: u32 = 0x0016_6244;
const MARKERS: u32 = 0x0016_62c1;
const HAND_IK: u32 = 0x0016_8644;
const CAMERA_FOR_UNIT: u32 = 0x0023_bd70;

#[derive(Debug)]
enum Trap {
    Memory(GuestFault),
    Exception(u32, GuestException),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

type Step = Result<TransferAbi, Trap>;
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
    calling(0x165cc3, 34, 0x8d7c_4a11_b49c_d444, initialize, &[0x165ccd, 0x165cdf], allocated),
    calling(0x165ce5, 203, 0xf932_b320_6a68_6aca, new_map, &[0x165d51, 0x165d59, 0x165d61], slot_initialized),
    calling(0x165db0, 17, 0x5314_fd2e_da2a_0af6, reset, &[0x165db9], detached),
    calling(0x165e9f, 119, 0xf21b_7b96_d285_cd56, build_model, &[0x165ecd, 0x165eef], model_built),
    calling(0x165f16, 814, 0x2017_6933_8700_50aa, build_models, &[0x16603b, 0x166055, 0x16606b, 0x16607c,
        0x1660dd, 0x166114, 0x16617f, 0x166224, 0x16623a], models_resume),
    calling(0x166283, 30, 0x5d77_1f9f_74a5_a763, validate_weapon, &[0x166294], weapon_validated),
    calling(0x1662a1, 32, 0x9f8e_fde0_a5aa_5b0d, render_markers, &[0x1662ac], render_user),
    calling(0x1662c1, 334, 0x90c4_9618_5f1c_aec9, markers, &[0x1662d4, 0x1662e7, 0x1662f7, 0x166309,
        0x16633d, 0x1663df, 0x1663fe], markers_resume),
    calling(0x1664a5, 53, 0x220d_0603_226d_eee6, camera_node, &[0x1664b3], camera_node_slot),
    calling(0x1664da, 66, 0x09d8_1046_6612_17ef, world_node, &[0x1664f6, 0x166518], world_node_resume),
    leaf(0x16658d, 53, 0xd923_e9f7_ab52_3b53, weapon_slot),
    leaf(0x166cb0, 33, 0x9fab_c8e0_0618_0d8d, reset_interpolation),
    calling(0x1682af, 16, 0x464c_3350_797e_e305, detach_unit, &[0x1682bc], unit_detached),
    calling(0x16834a, 75, 0xdbce_e2d2_e4e3_729c, set_weapon, &[0x16837d, 0x168391], weapon_notified),
    calling(0x168395, 121, 0x3846_52be_5f61_031c, remap_nodes, &[0x1683c6, 0x1683e9], remap_resume),
    calling(0x168470, 310, 0x4df3_9de0_796a_c859, deterministic_animation, &[0x1684ff, 0x16851f, 0x16852e,
        0x168544, 0x16855e, 0x16856c, 0x16857e, 0x16858c, 0x16859c], animation_resume),
    calling(0x168644, 594, 0xad40_e6b9_226b_2af2, hand_ik, &[0x168694, 0x1686c8, 0x1686e8, 0x16870a, 0x16875a,
        0x1687bc, 0x1687ca, 0x168823, 0x168831, 0x16884b, 0x168874, 0x168887], hand_ik_resume),
    calling(0x23bc90, 224, 0x5d23_0c58_5a4b_988e, camera_deterministic, &[0x23bcba, 0x23bce7, 0x23bd31],
        deterministic_resume),
    calling(0x23bd70, 872, 0x63ca_2bc0_c5e6_13fe, camera_for_unit, &[0x23bddd, 0x23be0d, 0x23be19, 0x23be32,
        0x23be86, 0x23bef7, 0x23bf0a, 0x23bfa8, 0x23c0cb], camera_resume),
    calling(0x23c0e0, 34, 0xeb8b_4937_f4bd_3181, camera_fake, &[0x23c101], camera_faked),
];

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    unreachable!("a leaf has no resume at {pc:#x}")
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees the lift must keep, those of this group included.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        ALLOCATE,
        ALLOCATE_ALIGNED,
        MULTIPLY,
        INVERT,
        FROM_VECTORS,
        FROM_QUATERNION,
        UP_VECTOR,
        UNIT_CAMERA_POSITION,
        INITIALIZE_ANIMATION,
        INITIALIZE_CHANNEL,
        NOTIFY_EFFECTS,
        VALIDATE_CAMERA,
        OBJECT_GET,
        PERSPECTIVE,
        RENDER_MARKERS,
        OBJECT_MARKERS,
        OBJECT_POSITION,
        OBJECT_MOTION,
        DUAL_WIELDING,
        NODE_MATRICES,
        GRAPH_OPEN,
        GRAPH_SELECT,
        GRAPH_FIND,
        GRAPH_SOUND,
        GRAPH_CLOSE,
        IK_NEXT,
        SOUND_INDEX,
        CHARACTER,
        HAS_HANDS,
        IK_RATIO,
        IK_CLEAR,
        FIND_NODE,
        APPLY_IK,
        DETACH,
        NEW_UNIT,
        BUILD_MODEL,
        REMAP,
        WEAPON_SLOT,
        USER_INDEX,
        MARKERS,
        HAND_IK,
        CAMERA_FOR_UNIT,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown first-person body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate first-person body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected first-person body at {entry:#x}"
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

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn ld(mem: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(at(base, offset))
}

fn st(mem: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(at(base, offset), value)
}

fn read16(mem: &Guest, address: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(address)?))
}

fn write16(mem: &mut Guest, address: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(address, value.to_le_bytes())
}

fn sext16(value: u16) -> u32 {
    i32::from(value as i16) as u32
}

fn sext8(value: u8) -> u32 {
    i32::from(value as i8) as u32
}

fn set_low8(register: &mut u32, value: u8) {
    *register = (*register & !0xff) | u32::from(value);
}

fn set_low16(register: &mut u32, value: u16) {
    *register = (*register & !0xffff) | u32::from(value);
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

/// `dec r32`: CF is preserved.
fn dec(cpu: &mut CpuAbi, value: u32) -> u32 {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    sub_flags(cpu, value, 1, 32);
    cpu.eflags = (cpu.eflags & !1) | carry;
    cpu.eflags_defined = (cpu.eflags_defined & !1) | defined;
    value.wrapping_sub(1)
}

/// The flags of `inc r8` and `dec r8`: CF is preserved.
fn step8(cpu: &mut CpuAbi, new: u8, aux: bool, overflow: bool) -> u8 {
    let flags = u32::from(new.count_ones() % 2 == 0) << 2
        | u32::from(aux) << 4
        | u32::from(new == 0) << 6
        | u32::from(new & 0x80 != 0) << 7
        | u32::from(overflow) << 11;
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

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
    product as u32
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

/// The string instructions' step for `size` bytes: down with DF set.
fn stride(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        size
    } else {
        size.wrapping_neg()
    }
}

/// `rep stosd`.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = stride(cpu, 4);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = at(cpu.edi, step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd`.
fn copy(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = stride(cpu, 4);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = at(cpu.esi, step);
        cpu.edi = at(cpu.edi, step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep movsb`.
fn copy_bytes(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = stride(cpu, 1);
    while cpu.ecx != 0 {
        let value = mem.u8(cpu.esi)?;
        mem.set_u8(cpu.edi, value)?;
        cpu.esi = at(cpu.esi, step);
        cpu.edi = at(cpu.edi, step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `leave; ret n`.
fn leave(cpu: &mut CpuAbi, mem: &mut Guest, cleanup: u32) -> Step {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, cleanup).map_err(Trap::Memory)
}

/// Report the trapping instruction after releasing the memory guard.
fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Result<TransferAbi, GuestFault> {
    match step {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            })))
        }
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })))
        }
    }
}

fn low(cpu: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(cpu.xmm[register]) as u32
}

/// `movss xmm, [address]`.
fn load(cpu: &mut CpuAbi, mem: &Guest, register: usize, address: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(address)?).to_le_bytes();
    Ok(())
}

/// `movss [address], xmm`.
fn store(cpu: &CpuAbi, mem: &mut Guest, address: u32, register: usize) -> Result<(), GuestFault> {
    mem.set_u32(address, low(cpu, register))
}

fn scalar(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u128, Trap> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    ir::interp::sse_op(&mut cpu.mxcsr, op, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))
}

fn ss(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), Trap> {
    cpu.xmm[register] = scalar(cpu, pc, op, register, source)?.to_le_bytes();
    Ok(())
}

/// A scalar operation between XMM registers.
fn rr(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: usize) -> Result<(), Trap> {
    let source = low(cpu, source);
    ss(cpu, pc, op, register, source)
}

/// A scalar operation with the dword at `address`.
fn rm(
    cpu: &mut CpuAbi,
    pc: u32,
    mem: &Guest,
    op: SseOp,
    register: usize,
    address: u32,
) -> Result<(), Trap> {
    let source = mem.u32(address)?;
    ss(cpu, pc, op, register, source)
}

/// `comiss` or `ucomiss`, answering the flags it left.
fn flags_ss(
    cpu: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u32, Trap> {
    let flags = scalar(cpu, pc, op, register, source)? as u32;
    cpu.eflags = (cpu.eflags & !0x8d5) | flags;
    cpu.eflags_defined |= 0x8d5;
    Ok(flags)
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
) -> Result<(), Trap> {
    if cpu.x87.status & 0x80 != 0 {
        return Err(Trap::Exception(
            pc,
            GuestException::FpError {
                status: cpu.x87.status,
            },
        ));
    }
    let ins = Decoder::with_ip(32, bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut interp = lifted::cpu::to_interp(cpu);
    let mut io = Operands { mem, fault: None };
    if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
        return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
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

// ---- allocation and reset ----

fn initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = 0x8330;
    mem.call(cpu, ALLOCATE, 0x165ccd).map_err(Trap::Memory)
}

fn allocated(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x165ccd {
        push(cpu, mem, 4)?;
        mem.set_u32(WEAPONS, cpu.eax)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.eax = 0x8000;
        return mem
            .call(cpu, ALLOCATE_ALIGNED, 0x165cdf)
            .map_err(Trap::Memory);
    }
    mem.set_u32(INTERPOLATION, cpu.eax)?;
    mem.ret(cpu, 0).map_err(Trap::Memory)
}

/// Every user's weapons blank, their animations initialized.
fn new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(WEAPONS)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ebx = add(cpu, cpu.ebx, 8);
    st(mem, cpu.ebp, 4u32.wrapping_neg(), 4)?;
    blank_user(cpu, mem)
}

fn blank_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(IDENTITY)?;
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, 0x0d)?;
    cpu.edi = cpu.ebx.wrapping_sub(8);
    cpu.ecx = 0x833;
    fill(cpu, mem)?;
    for offset in [4u32.wrapping_neg(), 0, 0x208c] {
        ld(mem, cpu.ebx, offset)?;
        st(mem, cpu.ebx, offset, u32::MAX)?;
        logic_flags(cpu, u32::MAX);
    }
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = at(cpu.ebx, 0x2058);
    copy(cpu, mem)?;
    push(cpu, mem, 2)?;
    cpu.esi = at(cpu.ebx, 0xe6);
    cpu.edi = pop(cpu, mem)?;
    blank_slot(cpu, mem)
}

fn blank_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for offset in [0xde_u32.wrapping_neg(), 0xf26] {
        ld(mem, cpu.esi, offset)?;
        st(mem, cpu.esi, offset, u32::MAX)?;
        logic_flags(cpu, u32::MAX);
    }
    let word = at(cpu.esi, 0xf2a);
    read16(mem, word)?;
    write16(mem, word, 0xffff)?;
    logic16(cpu, 0xffff);
    cpu.eax = cpu.esi.wrapping_sub(0xda);
    mem.call(cpu, INITIALIZE_ANIMATION, 0x165d51)
        .map_err(Trap::Memory)
}

fn slot_initialized(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x165d51 => {
            cpu.eax = cpu.esi.wrapping_sub(0x4a);
            return mem
                .call(cpu, INITIALIZE_CHANNEL, 0x165d59)
                .map_err(Trap::Memory);
        }
        0x165d59 => {
            cpu.eax = cpu.esi.wrapping_sub(0x2a);
            return mem
                .call(cpu, INITIALIZE_CHANNEL, 0x165d61)
                .map_err(Trap::Memory);
        }
        _ => {}
    }
    cpu.eax = logic(cpu, u32::MAX);
    for offset in [6_u32, 4, 2, 0, 0x0a, 8] {
        write16(mem, cpu.esi.wrapping_sub(offset), cpu.eax as u16)?;
    }
    cpu.esi = add(cpu, cpu.esi, SLOT);
    cpu.edi = dec(cpu, cpu.edi);
    if cpu.edi != 0 {
        return blank_slot(cpu, mem);
    }
    cpu.eax = at(cpu.ebx, 0x2024);
    mem.set_u8(at(cpu.eax, 1), 0)?;
    mem.set_u8(cpu.eax, 0)?;
    mem.set_u8(at(cpu.eax, 3), 0)?;
    mem.set_u8(at(cpu.ebx, 0x2026), 1)?;
    cpu.ebx = add(cpu, cpu.ebx, USER);
    let left = ld(mem, cpu.ebp, 4u32.wrapping_neg())?;
    st(mem, cpu.ebp, 4u32.wrapping_neg(), left.wrapping_sub(1))?;
    let left = dec(cpu, left);
    if left != 0 {
        return blank_user(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0)
}

fn reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, DETACH, 0x165db9).map_err(Trap::Memory)
}

fn detached(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = inc(cpu, cpu.esi);
    if compare(cpu, cpu.esi, 4).is_lt() {
        push(cpu, mem, cpu.esi)?;
        return mem.call(cpu, DETACH, 0x165db9).map_err(Trap::Memory);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0).map_err(Trap::Memory)
}

fn detach_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = logic(cpu, u32::MAX);
    push(cpu, mem, cpu.eax)?;
    let user = ld(mem, cpu.esp, 8)?;
    push(cpu, mem, user)?;
    mem.call(cpu, NEW_UNIT, 0x1682bc).map_err(Trap::Memory)
}

fn unit_detached(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.ret(cpu, 4).map_err(Trap::Memory)
}

// ---- models ----

/// EAX the render model, EDX its matrices, ECX their count.
fn build_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    let skeleton = ld(mem, cpu.ebp, 0x14)?;
    sub_flags(cpu, skeleton, 0, 32);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = ld(mem, cpu.ebp, 8)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = ld(mem, cpu.ebp, 0x18)?;
    st(mem, cpu.edi, 4, cpu.esi)?;
    cpu.esi = ld(mem, cpu.ebp, 0x0c)?;
    mem.set_u32(cpu.edi, cpu.eax)?;
    st(mem, cpu.edi, 8, cpu.esi)?;
    if skeleton != 0 {
        let skeleton = ld(mem, cpu.ebp, 0x14)?;
        push(cpu, mem, skeleton)?;
        cpu.edi = add(cpu, cpu.edi, 0x0c);
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, 0x40)?;
        push(cpu, mem, cpu.edi)?;
        let graph = ld(mem, cpu.ebp, 0x10)?;
        push(cpu, mem, graph)?;
        return mem.call(cpu, REMAP, 0x165ecd).map_err(Trap::Memory);
    }
    sub_flags(cpu, cpu.ecx, 0x40, 32);
    if cpu.ecx > 0x40 {
        push(cpu, mem, 0x40)?;
        cpu.ecx = pop(cpu, mem)?;
    }
    let camera = ld(mem, cpu.ebp, 0x10)?;
    sub_flags(cpu, camera, 0, 32);
    if camera != 0 {
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 <= 0 {
            return model_return(cpu, mem);
        }
        cpu.esi = at(cpu.edi, 0x0c);
        cpu.edi = cpu.ecx;
        return place_node(cpu, mem);
    }
    cpu.ecx = imul(cpu, cpu.ecx, 0x34);
    cpu.eax = cpu.ecx;
    cpu.ecx = shr(cpu, cpu.ecx, 2);
    cpu.edi = add(cpu, cpu.edi, 0x0c);
    cpu.esi = cpu.edx;
    copy(cpu, mem)?;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 3);
    copy_bytes(cpu, mem)?;
    model_return(cpu, mem)
}

fn place_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = ld(mem, cpu.ebp, 0x10)?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, MULTIPLY, 0x165eef).map_err(Trap::Memory)
}

fn model_built(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x165eef {
        cpu.esi = add(cpu, cpu.esi, 0x34);
        cpu.edx = add(cpu, cpu.edx, 0x34);
        cpu.edi = dec(cpu, cpu.edi);
        if cpu.edi != 0 {
            return place_node(cpu, mem);
        }
    }
    model_return(cpu, mem)
}

fn model_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x14).map_err(Trap::Memory)
}

/// `[ebp - offset]`.
fn local(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.ebp.wrapping_sub(offset)
}

/// The arms and weapon models of a user's unit (user, unit, capacity, out);
/// EAX how many.
fn build_models(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = sub(cpu, cpu.esp, 0x84);
    cpu.eax = mem.u32(GAME_OPTIONS)?;
    mem.u32(local(cpu, 4))?;
    mem.set_u32(local(cpu, 4), 0)?;
    logic_flags(cpu, 0);
    let mode = ld(mem, cpu.eax, 8)?;
    sub_flags(cpu, mode, 1, 32);
    let other = u8::from(mode != 1);
    let value = other.wrapping_sub(1);
    step8(cpu, value, other & 0xf == 0, other == 0x80);
    set_low8(&mut cpu.eax, value);
    cpu.eax = logic(cpu, cpu.eax & mem.u32(FIRST_PERSON_OFF)?);
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 != 0 {
        return models_return(cpu, mem);
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = ld(mem, cpu.ebp, 8)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, u32::MAX);
    if is(cpu, cpu.ebx, cpu.edi) {
        return models_pop_two(cpu, mem);
    }
    cpu.ebx = imul(cpu, cpu.ebx, USER);
    cpu.ebx = add(cpu, cpu.ebx, mem.u32(WEAPONS)?);
    push(cpu, mem, cpu.esi)?;
    set_low8(&mut cpu.ecx, 0);
    logic8(cpu, 0);
    cpu.esi = at(cpu.ebx, 0x0c);
    mem.set_u32(local(cpu, 8), 2)?;
    loop {
        let flags = mem.u8(cpu.esi)?;
        set_low8(&mut cpu.edx, flags & 1);
        logic8(cpu, flags & 1);
        let any = cpu.eax as u8 | (flags & 1);
        set_low8(&mut cpu.eax, any);
        logic8(cpu, any);
        let weapon = ld(mem, cpu.esi, 4)?;
        sub_flags(cpu, weapon, cpu.edi, 32);
        let held = u8::from(weapon != cpu.edi);
        set_low8(&mut cpu.edx, held);
        let any = cpu.ecx as u8 | held;
        set_low8(&mut cpu.ecx, any);
        logic8(cpu, any);
        cpu.esi = add(cpu, cpu.esi, SLOT);
        let left = mem.u32(local(cpu, 8))?;
        mem.set_u32(local(cpu, 8), left.wrapping_sub(1))?;
        let left = dec(cpu, left);
        if left == 0 {
            break;
        }
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 == 0 {
        return models_pop_three(cpu, mem);
    }
    logic8(cpu, cpu.ecx as u8);
    if cpu.ecx as u8 == 0 {
        return models_pop_three(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.ebx, 4)?;
    cpu.esi = ld(mem, cpu.ebp, 0x0c)?;
    if !is(cpu, cpu.eax, cpu.esi) {
        return models_pop_three(cpu, mem);
    }
    if is(cpu, cpu.eax, cpu.edi) {
        return models_pop_three(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.ebx, 8)?;
    logic_flags(cpu, cpu.eax);
    cpu.ecx = mem.u32(SCENARIO_GLOBALS)?;
    if (cpu.eax as i32) < 0 {
        return models_pop_three(cpu, mem);
    }
    let count = ld(mem, cpu.ecx, 0x138)?;
    if !compare(cpu, cpu.eax, count).is_lt() {
        return models_pop_three(cpu, mem);
    }
    mem.u32(local(cpu, 0x1c))?;
    mem.set_u32(local(cpu, 0x1c), 0)?;
    cpu.eax = imul(cpu, cpu.eax, 0xbc);
    cpu.eax = add(cpu, cpu.eax, ld(mem, cpu.ecx, 0x13c)?);
    mem.u32(local(cpu, 0x14))?;
    mem.set_u32(local(cpu, 0x14), 0)?;
    let same = is(cpu, cpu.esi, cpu.edi);
    cpu.ecx = ld(mem, cpu.eax, 4)?;
    cpu.eax = ld(mem, cpu.eax, 0x0c)?;
    mem.set_u32(local(cpu, 0x0c), cpu.ecx)?;
    mem.set_u32(local(cpu, 8), cpu.eax)?;
    mem.set_u32(local(cpu, 0x18), cpu.edi)?;
    if same {
        return camera_matrix(cpu, mem);
    }
    // The unit's tag, then its first-person arms' render model.
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = ld(mem, cpu.edx, 0x44)?;
    cpu.ecx = 0xffff;
    cpu.eax = logic(cpu, cpu.esi & cpu.ecx);
    cpu.eax *= 3;
    cpu.eax = ld(mem, cpu.edx.wrapping_add(cpu.eax * 4), 8)?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.edx), 8)?;
    cpu.eax = ld(mem, cpu.eax, 0x38)?;
    if is(cpu, cpu.eax, cpu.edi) {
        return camera_matrix(cpu, mem);
    }
    cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.edx), 8)?;
    cpu.eax = ld(mem, cpu.eax, 4)?;
    if is(cpu, cpu.eax, cpu.edi) {
        return camera_matrix(cpu, mem);
    }
    mem.set_u32(local(cpu, 0x18), cpu.eax)?;
    cpu.eax = local(cpu, 0x1c);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, NODE_MATRICES, 0x16603b).map_err(Trap::Memory)
}

fn camera_matrix(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = CAMERA_FORWARD;
    cpu.ecx = CAMERA_LEFT;
    cpu.esi = CAMERA_POSITION;
    cpu.edx = local(cpu, 0x50);
    mem.call(cpu, FROM_VECTORS, 0x166055).map_err(Trap::Memory)
}

fn models_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x16603b => {
            mem.set_u32(local(cpu, 0x14), cpu.eax)?;
            camera_matrix(cpu, mem)
        }
        0x166055 => {
            let flags = mem.u8(cpu.ebx)?;
            logic8(cpu, flags & 4);
            if flags & 4 == 0 {
                return keep_camera(cpu, mem);
            }
            cpu.ecx = at(cpu.ebx, 0x2098);
            cpu.eax = local(cpu, 0x84);
            mem.call(cpu, INVERT, 0x16606b).map_err(Trap::Memory)
        }
        0x16606b => {
            cpu.eax = local(cpu, 0x50);
            push(cpu, mem, cpu.eax)?;
            cpu.edx = local(cpu, 0x84);
            cpu.ecx = cpu.eax;
            mem.call(cpu, MULTIPLY, 0x16607c).map_err(Trap::Memory)
        }
        0x16607c => keep_camera(cpu, mem),
        0x1660dd => next_arms(cpu, mem),
        0x166114 => {
            cpu.edi = cpu.eax;
            cpu.eax = cpu.edx;
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.edx = ld(mem, cpu.edx, 0x44)?;
            cpu.ecx = 0xffff;
            cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
            cpu.eax *= 3;
            cpu.eax = ld(mem, cpu.edx.wrapping_add(cpu.eax * 4), 8)?;
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
            cpu.ecx = mem.u32(TAGS)?;
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
            cpu.ecx = mem.u32(local(cpu, 4))?;
            cpu.eax = ld(mem, cpu.eax, 0x2ac)?;
            cpu.edi = shl(cpu, cpu.edi, 4);
            let capacity = ld(mem, cpu.ebp, 0x10)?;
            let room = compare(cpu, cpu.ecx, capacity).is_lt();
            cpu.eax = ld(mem, cpu.edi.wrapping_add(cpu.eax), 4)?;
            if !room {
                return next_weapon(cpu, mem);
            }
            let flags = mem.u8(cpu.esi.wrapping_sub(4))?;
            logic8(cpu, flags & 2);
            if flags & 2 == 0 {
                return next_weapon(cpu, mem);
            }
            cpu.ecx = logic(cpu, u32::MAX);
            if is(cpu, cpu.eax, cpu.ecx) {
                return next_weapon(cpu, mem);
            }
            let out = mem.u32(local(cpu, 0x10))?;
            push(cpu, mem, out)?;
            cpu.edx = at(cpu.esi, 0x304);
            cpu.edi = cpu.edx.wrapping_sub(0x20c);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = local(cpu, 0x50);
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 1)?;
            let weapon = mem.u32(cpu.esi)?;
            push(cpu, mem, weapon)?;
            mem.call(cpu, BUILD_MODEL, 0x16617f).map_err(Trap::Memory)
        }
        0x16617f => {
            let count = mem.u32(local(cpu, 4))?;
            mem.set_u32(local(cpu, 4), count.wrapping_add(1))?;
            inc_flags(cpu, count);
            let out = mem.u32(local(cpu, 0x10))?;
            mem.set_u32(local(cpu, 0x10), out.wrapping_add(0x0d0c))?;
            add_flags(cpu, out, 0x0d0c);
            next_weapon(cpu, mem)
        }
        0x166224 => {
            let count = mem.u32(local(cpu, 4))?;
            mem.set_u32(local(cpu, 4), count.wrapping_add(1))?;
            inc_flags(cpu, count);
            apply_hand_ik(cpu, mem)
        }
        _ => models_pop_three(cpu, mem),
    }
}

fn keep_camera(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, 0x0d)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = at(cpu.ebx, 0x2060);
    cpu.esi = local(cpu, 0x50);
    copy(cpu, mem)?;
    push(cpu, mem, 2)?;
    mem.set_u32(local(cpu, 4), 1)?;
    cpu.esi = at(cpu.ebx, 0x208);
    cpu.edi = pop(cpu, mem)?;
    arms(cpu, mem)
}

fn arms(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esi.wrapping_sub(0x1fc))?;
    logic8(cpu, cpu.eax as u8 & 1);
    if cpu.eax & 1 == 0 {
        return next_arms(cpu, mem);
    }
    let weapon = mem.u32(cpu.esi.wrapping_sub(0x1f8))?;
    if is(cpu, weapon, u32::MAX) {
        return next_arms(cpu, mem);
    }
    let capacity = ld(mem, cpu.ebp, 0x10)?;
    if !compare(cpu, capacity, 1).is_gt() {
        return next_arms(cpu, mem);
    }
    logic8(cpu, cpu.eax as u8 & 4);
    if cpu.eax & 4 == 0 {
        return next_arms(cpu, mem);
    }
    cpu.eax = mem.u32(local(cpu, 0x0c))?;
    if is(cpu, cpu.eax, u32::MAX) {
        return next_arms(cpu, mem);
    }
    let out = ld(mem, cpu.ebp, 0x14)?;
    push(cpu, mem, out)?;
    cpu.ecx = local(cpu, 0x50);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = ld(mem, cpu.esi, 0x108)?;
    push(cpu, mem, 1)?;
    let unit = ld(mem, cpu.ebp, 0x0c)?;
    push(cpu, mem, unit)?;
    cpu.edx = at(cpu.esi, 0x10c);
    mem.call(cpu, BUILD_MODEL, 0x1660dd).map_err(Trap::Memory)
}

fn next_arms(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = add(cpu, cpu.esi, SLOT);
    cpu.edi = dec(cpu, cpu.edi);
    if cpu.edi != 0 {
        return arms(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.ebp, 0x14)?;
    cpu.eax = add(cpu, cpu.eax, 0x0d0c);
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    cpu.esi = at(cpu.ebx, 0x10);
    mem.set_u32(local(cpu, 0x0c), 2)?;
    weapons(cpu, mem)
}

fn weapons(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flags = mem.u8(cpu.esi.wrapping_sub(4))?;
    logic8(cpu, flags & 1);
    if flags & 1 == 0 {
        return next_weapon(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.esi)?;
    if is(cpu, cpu.edx, u32::MAX) {
        return next_weapon(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.ebx, 8)?;
    mem.call(cpu, CHARACTER, 0x166114).map_err(Trap::Memory)
}

fn next_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = add(cpu, cpu.esi, SLOT);
    let left = mem.u32(local(cpu, 0x0c))?;
    mem.set_u32(local(cpu, 0x0c), left.wrapping_sub(1))?;
    let left = dec(cpu, left);
    if left != 0 {
        return weapons(cpu, mem);
    }
    body_model(cpu, mem)
}

/// The unit's own body seen in first person, if its models agree.
fn body_model(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    let capacity = ld(mem, cpu.ebp, 0x10)?;
    if !compare(cpu, cpu.eax, capacity).is_lt() {
        return apply_hand_ik(cpu, mem);
    }
    let model = mem.u32(local(cpu, 8))?;
    if is(cpu, model, u32::MAX) {
        return apply_hand_ik(cpu, mem);
    }
    cpu.ecx = mem.u32(local(cpu, 0x18))?;
    if is(cpu, cpu.ecx, u32::MAX) {
        return apply_hand_ik(cpu, mem);
    }
    cpu.esi = logic(cpu, 0);
    let matrices = mem.u32(local(cpu, 0x14))?;
    if is(cpu, matrices, cpu.esi) {
        return apply_hand_ik(cpu, mem);
    }
    cpu.edi = mem.u32(local(cpu, 8))?;
    cpu.eax = mem.u32(TAGS)?;
    cpu.edx = 0xffff;
    cpu.ecx = logic(cpu, cpu.ecx & cpu.edx);
    cpu.edi = logic(cpu, cpu.edi & cpu.edx);
    cpu.edi = shl(cpu, cpu.edi, 4);
    cpu.edx = ld(mem, cpu.edi.wrapping_add(cpu.eax), 8)?;
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.ecx = ld(mem, cpu.ecx.wrapping_add(cpu.eax), 8)?;
    for offset in [0x48, 0x44] {
        cpu.eax = ld(mem, cpu.edx, offset)?;
        let other = ld(mem, cpu.ecx, offset)?;
        if !is(cpu, cpu.eax, other) {
            return apply_hand_ik(cpu, mem);
        }
    }
    load(cpu, mem, 0, at(cpu.edx, 0x70))?;
    let scale = mem.u32(DEFAULT_SCALE)?;
    let flags = flags_ss(cpu, 0x1661ed, SseOp::Ucomiss, 0, scale)?;
    let ah = (flags as u8 & 0xd5) | 2;
    cpu.eax = (cpu.eax & !0xff00) | (u32::from(ah) << 8);
    logic8(cpu, ah & 0x44);
    // `jnp`: exactly one of ZF and PF, which is equality.
    if (ah & 0x44).count_ones() != 1 {
        let limit = mem.u32(HAND_SCALE)?;
        // `jbe`: CF or ZF.
        if flags_ss(cpu, 0x1661fa, SseOp::Comiss, 0, limit)? & 0x41 != 0 {
            return apply_hand_ik(cpu, mem);
        }
    }
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.edx = mem.u32(local(cpu, 0x14))?;
    cpu.eax = imul(cpu, cpu.eax, 0x0d0c);
    cpu.eax = add(cpu, cpu.eax, ld(mem, cpu.ebp, 0x14)?);
    cpu.ecx = mem.u32(local(cpu, 0x1c))?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.esi)?;
    let unit = ld(mem, cpu.ebp, 0x0c)?;
    push(cpu, mem, unit)?;
    mem.call(cpu, BUILD_MODEL, 0x166224).map_err(Trap::Memory)
}

fn apply_hand_ik(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = ld(mem, cpu.ebp, 0x14)?;
    cpu.eax = at(cpu.ecx, 0x0d0c);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = ld(mem, cpu.ebp, 8)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, HAND_IK, 0x16623a).map_err(Trap::Memory)
}

fn models_pop_three(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    models_pop_two(cpu, mem)
}

fn models_pop_two(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    models_return(cpu, mem)
}

fn models_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    leave(cpu, mem, 0x10)
}

// ---- slots and markers ----

/// ECX a user, a weapon on the stack: EAX the slot holding it, or -1.
fn weapon_slot(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = logic(cpu, u32::MAX);
    if is(cpu, cpu.ecx, cpu.eax) {
        return mem.ret(cpu, 4).map_err(Trap::Memory);
    }
    cpu.ecx = imul(cpu, cpu.ecx, USER);
    cpu.ecx = add(cpu, cpu.ecx, mem.u32(WEAPONS)?);
    cpu.edx = logic(cpu, 0);
    cpu.ecx = add(cpu, cpu.ecx, 0x10);
    push(cpu, mem, cpu.esi)?;
    loop {
        cpu.esi = mem.u32(cpu.ecx)?;
        let weapon = ld(mem, cpu.esp, 8)?;
        if is(cpu, cpu.esi, weapon) {
            cpu.eax = cpu.edx;
            break;
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ecx = add(cpu, cpu.ecx, SLOT);
        if !compare(cpu, cpu.edx, 2).is_lt() {
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4).map_err(Trap::Memory)
}

/// ECX a user, a weapon on the stack: AL whether a slot holds it.
fn validate_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebx)?;
    set_low8(&mut cpu.ebx, 0);
    logic8(cpu, 0);
    if is(cpu, cpu.ecx, u32::MAX) {
        return validated(cpu, mem);
    }
    let weapon = ld(mem, cpu.esp, 8)?;
    push(cpu, mem, weapon)?;
    mem.call(cpu, WEAPON_SLOT, 0x166294).map_err(Trap::Memory)
}

fn weapon_validated(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if !is(cpu, cpu.eax, u32::MAX) {
        let old = cpu.ebx as u8;
        let new = old.wrapping_add(1);
        step8(cpu, new, old & 0xf == 0xf, old == 0x7f);
        set_low8(&mut cpu.ebx, new);
    }
    validated(cpu, mem)
}

fn validated(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4).map_err(Trap::Memory)
}

fn render_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    let unit = ld(mem, cpu.ebp, 8)?;
    push(cpu, mem, unit)?;
    mem.call(cpu, USER_INDEX, 0x1662ac).map_err(Trap::Memory)
}

fn render_user(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let shown = mem.u32(RENDER_USER)?;
    if is(cpu, shown, cpu.eax) {
        cpu.ebp = pop(cpu, mem)?;
        return Ok(TransferAbi::jump(MARKERS));
    }
    set_low16(&mut cpu.eax, 0);
    logic16(cpu, 0);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x10).map_err(Trap::Memory)
}

/// The first-person model's markers of a name (unit, name, out, capacity);
/// AX how many.
fn markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = ld(mem, cpu.ebp, 8)?;
    mem.u32(local(cpu, 4))?;
    mem.set_u32(local(cpu, 4), 0)?;
    logic_flags(cpu, 0);
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 4)?;
    mem.call(cpu, OBJECT_GET, 0x1662d4).map_err(Trap::Memory)
}

fn markers_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1662d4 => {
            cpu.edi = cpu.eax;
            logic_flags(cpu, cpu.edi);
            if cpu.edi == 0 {
                return markers_return(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            let unit = ld(mem, cpu.ebp, 8)?;
            push(cpu, mem, unit)?;
            mem.call(cpu, USER_INDEX, 0x1662e7).map_err(Trap::Memory)
        }
        0x1662e7 => {
            cpu.esi = cpu.eax;
            if is(cpu, cpu.esi, u32::MAX) {
                return markers_pop_esi(cpu, mem);
            }
            mem.call(cpu, PERSPECTIVE, 0x1662f7).map_err(Trap::Memory)
        }
        0x1662f7 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                return markers_pop_esi(cpu, mem);
            }
            let unit = ld(mem, cpu.ebp, 8)?;
            push(cpu, mem, unit)?;
            cpu.ecx = cpu.esi;
            mem.call(cpu, WEAPON_SLOT, 0x166309).map_err(Trap::Memory)
        }
        0x166309 => {
            if is(cpu, cpu.eax, u32::MAX) {
                return markers_pop_esi(cpu, mem);
            }
            cpu.esi = imul(cpu, cpu.esi, USER);
            cpu.eax = imul(cpu, cpu.eax, SLOT);
            cpu.esi = add(cpu, cpu.esi, mem.u32(WEAPONS)?);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.esi;
            cpu.edx = at(cpu.eax.wrapping_add(cpu.ebx), 0x0c);
            cpu.eax = 0x0a00_00b6;
            let name = ld(mem, cpu.ebp, 0x0c)?;
            if is(cpu, name, cpu.eax) {
                return weapon_markers(cpu, mem);
            }
            cpu.eax = ld(mem, cpu.ebx, 8)?;
            mem.call(cpu, CHARACTER, 0x16633d).map_err(Trap::Memory)
        }
        0x16633d => arm_markers(cpu, mem),
        0x1663df => {
            mem.set_u32(local(cpu, 4), cpu.eax)?;
            place_markers(cpu, mem)
        }
        _ => {
            cpu.edx = add(cpu, cpu.edx, 0x70);
            cpu.esi = dec(cpu, cpu.esi);
            if cpu.esi != 0 {
                push(cpu, mem, cpu.edx)?;
                return mem.call(cpu, MULTIPLY, 0x1663fe).map_err(Trap::Memory);
            }
            markers_pop_ebx(cpu, mem)
        }
    }
}

/// The `0xa0000b6` marker is looked up on the unit's arms.
fn weapon_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = ld(mem, cpu.ebx, 8)?;
    cpu.esi = mem.u32(SCENARIO_GLOBALS)?;
    cpu.ecx = imul(cpu, cpu.ecx, 0xbc);
    let flags = mem.u8(cpu.edx)?;
    logic8(cpu, flags & 4);
    cpu.esi = ld(mem, cpu.esi, 0x13c)?;
    cpu.esi = ld(mem, cpu.ecx.wrapping_add(cpu.esi), 4)?;
    if flags & 4 == 0 || is(cpu, cpu.esi, u32::MAX) {
        return place_markers(cpu, mem);
    }
    cpu.ecx = sext16(read16(mem, at(cpu.ebp, 0x14))?);
    push(cpu, mem, cpu.ecx)?;
    let out = ld(mem, cpu.ebp, 0x10)?;
    push(cpu, mem, out)?;
    cpu.ecx = at(cpu.edx, 0x308);
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, 0x40)?;
    cpu.ecx = at(cpu.edx, 0x1fc);
    push(cpu, mem, cpu.ecx)?;
    let matrices = ld(mem, cpu.edx, 0xf8)?;
    push(cpu, mem, matrices)?;
    cpu.edi = cpu.eax;
    push(cpu, mem, 0)?;
    mem.call(cpu, RENDER_MARKERS, 0x1663df)
        .map_err(Trap::Memory)
}

fn arm_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.edi)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.ecx = ld(mem, cpu.ecx.wrapping_add(cpu.esi), 8)?;
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = add(cpu, cpu.eax, ld(mem, cpu.ecx, 0x2ac)?);
    let flags = mem.u8(cpu.edx)?;
    logic8(cpu, flags & 2);
    cpu.esi = ld(mem, cpu.eax, 4)?;
    if flags & 2 == 0 || is(cpu, cpu.esi, u32::MAX) {
        return place_markers(cpu, mem);
    }
    let graph = ld(mem, cpu.eax, 0x0c)?;
    if is(cpu, graph, u32::MAX) {
        return place_markers(cpu, mem);
    }
    cpu.eax = sext16(read16(mem, at(cpu.ebp, 0x14))?);
    cpu.edi = ld(mem, cpu.ebp, 0x0c)?;
    push(cpu, mem, cpu.eax)?;
    let out = ld(mem, cpu.ebp, 0x10)?;
    push(cpu, mem, out)?;
    cpu.eax = at(cpu.edx, 0x308);
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, 0x40)?;
    cpu.eax = at(cpu.edx, 0xfc);
    push(cpu, mem, cpu.eax)?;
    let matrices = ld(mem, cpu.edx, 0xf4)?;
    push(cpu, mem, matrices)?;
    push(cpu, mem, 0)?;
    mem.call(cpu, RENDER_MARKERS, 0x1663df)
        .map_err(Trap::Memory)
}

fn place_markers(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = sext16(read16(mem, local(cpu, 4))?);
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        return markers_pop_ebx(cpu, mem);
    }
    cpu.edx = ld(mem, cpu.ebp, 0x10)?;
    cpu.ecx = at(cpu.ebx, 0x2060);
    cpu.edx = add(cpu, cpu.edx, 0x38);
    cpu.esi = cpu.eax;
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, MULTIPLY, 0x1663fe).map_err(Trap::Memory)
}

fn markers_pop_ebx(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    markers_pop_esi(cpu, mem)
}

fn markers_pop_esi(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    markers_return(cpu, mem)
}

fn markers_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = read16(mem, local(cpu, 4))?;
    set_low16(&mut cpu.eax, count);
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem, 0x10)
}

/// EAX a user, (weapon, node): EAX the node's matrix in the slot.
fn camera_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    let weapon = ld(mem, cpu.esp, 8)?;
    push(cpu, mem, weapon)?;
    cpu.esi = cpu.eax;
    cpu.ecx = cpu.esi;
    mem.call(cpu, WEAPON_SLOT, 0x1664b3).map_err(Trap::Memory)
}

fn camera_node_slot(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = imul(cpu, cpu.eax, SLOT);
    cpu.esi = imul(cpu, cpu.esi, USER);
    cpu.ecx = sext16(read16(mem, at(cpu.esp, 0x0c))?);
    cpu.ecx = imul(cpu, cpu.ecx, 0x34);
    cpu.ecx = add(cpu, cpu.ecx, mem.u32(WEAPONS)?);
    cpu.ecx = add(cpu, cpu.ecx, cpu.eax);
    cpu.eax = at(cpu.esi.wrapping_add(cpu.ecx), 0x314);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8).map_err(Trap::Memory)
}

/// ECX a user, (weapon, node, out): the node's matrix placed in the world.
fn world_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.esi)?;
    let out = ld(mem, cpu.esp, 0x10)?;
    push(cpu, mem, out)?;
    cpu.esi = cpu.ecx;
    let weapon = ld(mem, cpu.esp, 0x0c)?;
    push(cpu, mem, weapon)?;
    cpu.esi = imul(cpu, cpu.esi, USER);
    cpu.esi = add(cpu, cpu.esi, mem.u32(WEAPONS)?);
    mem.call(cpu, WEAPON_SLOT, 0x1664f6).map_err(Trap::Memory)
}

fn world_node_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1664f6 {
        cpu.eax = imul(cpu, cpu.eax, SLOT);
        cpu.ecx = sext16(read16(mem, at(cpu.esp, 0x10))?);
        cpu.ecx = imul(cpu, cpu.ecx, 0x34);
        cpu.eax = add(cpu, cpu.eax, cpu.esi);
        cpu.edx = at(cpu.ecx.wrapping_add(cpu.eax), 0x314);
        cpu.ecx = at(cpu.esi, 0x2060);
        return mem.call(cpu, MULTIPLY, 0x166518).map_err(Trap::Memory);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0x0c).map_err(Trap::Memory)
}

/// EAX a user, ECX a slot: no interpolation in progress.
fn reset_interpolation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = imul(cpu, cpu.eax, USER);
    cpu.ecx = imul(cpu, cpu.ecx, SLOT);
    cpu.eax = add(cpu, cpu.eax, mem.u32(WEAPONS)?);
    cpu.eax = at(cpu.ecx.wrapping_add(cpu.eax), 0x78);
    set_low8(&mut cpu.ecx, 0);
    logic8(cpu, 0);
    mem.set_u8(at(cpu.eax, 1), 0)?;
    mem.set_u8(cpu.eax, 0)?;
    mem.set_u8(at(cpu.eax, 3), 0)?;
    mem.ret(cpu, 0).map_err(Trap::Memory)
}

/// EAX a slot, EDI its new weapon, the user on the stack: the old weapon's
/// effects leave and the new one's enter.
fn set_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = ld(mem, cpu.esp, 4)?;
    cpu.eax = imul(cpu, cpu.eax, SLOT);
    cpu.ecx = imul(cpu, cpu.ecx, USER);
    cpu.ecx = add(cpu, cpu.ecx, mem.u32(WEAPONS)?);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = at(cpu.eax.wrapping_add(cpu.ecx), 0x0c);
    cpu.eax = ld(mem, cpu.esi, 4)?;
    if is(cpu, cpu.edi, cpu.eax) {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 4).map_err(Trap::Memory);
    }
    if is(cpu, cpu.eax, u32::MAX) {
        return new_weapon(cpu, mem);
    }
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    let user = ld(mem, cpu.esp, 0x10)?;
    push(cpu, mem, user)?;
    mem.call(cpu, NOTIFY_EFFECTS, 0x16837d)
        .map_err(Trap::Memory)
}

fn new_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let none = is(cpu, cpu.edi, u32::MAX);
    st(mem, cpu.esi, 4, cpu.edi)?;
    if !none {
        push(cpu, mem, 1)?;
        push(cpu, mem, cpu.edi)?;
        let user = ld(mem, cpu.esp, 0x10)?;
        push(cpu, mem, user)?;
        return mem
            .call(cpu, NOTIFY_EFFECTS, 0x168391)
            .map_err(Trap::Memory);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4).map_err(Trap::Memory)
}

fn weapon_notified(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x16837d {
        return new_weapon(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4).map_err(Trap::Memory)
}

/// EAX a render model, (parent, out, capacity, matrices, table): each node's
/// matrix in the animation graph's order.
fn remap_nodes(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = ld(mem, cpu.eax, 0x48)?;
    let capacity = ld(mem, cpu.ebp, 0x10)?;
    if compare(cpu, cpu.ebx, capacity).is_gt() {
        cpu.ebx = capacity;
    }
    mem.u32(local(cpu, 4))?;
    mem.set_u32(local(cpu, 4), 0)?;
    logic_flags(cpu, 0);
    logic_flags(cpu, cpu.ebx);
    if cpu.ebx as i32 <= 0 {
        return remapped(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.ebp, 0x0c)?;
    push(cpu, mem, cpu.esi)?;
    st(mem, cpu.ebp, 0x10, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    remap(cpu, mem)
}

fn remap_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x1683e9 && !advance_node(cpu, mem)? {
        return finish_nodes(cpu, mem);
    }
    remap(cpu, mem)
}

// A missing node or a direct matrix copy needs no guest call. Do the
// walk iteratively and yield at the loop header on a long or aliased table.
fn remap(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..256 {
        cpu.eax = ld(mem, cpu.ebp, 0x18)?;
        cpu.ecx = mem.u32(local(cpu, 4))?;
        cpu.edx = mem.u32(at(cpu.eax, cpu.ecx.wrapping_mul(4)))?;
        if !is(cpu, cpu.edx, u32::MAX) {
            cpu.ecx = ld(mem, cpu.ebp, 8)?;
            logic_flags(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                let out = ld(mem, cpu.ebp, 0x10)?;
                push(cpu, mem, out)?;
                cpu.edx = imul(cpu, cpu.edx, 0x34);
                cpu.edx = add(cpu, cpu.edx, ld(mem, cpu.ebp, 0x14)?);
                return mem.call(cpu, MULTIPLY, 0x1683e9).map_err(Trap::Memory);
            }
            cpu.edi = ld(mem, cpu.ebp, 0x10)?;
            cpu.esi = cpu.edx;
            cpu.esi = imul(cpu, cpu.esi, 0x34);
            cpu.esi = add(cpu, cpu.esi, ld(mem, cpu.ebp, 0x14)?);
            push(cpu, mem, 0x0d)?;
            cpu.ecx = pop(cpu, mem)?;
            copy(cpu, mem)?;
        }
        if !advance_node(cpu, mem)? {
            return finish_nodes(cpu, mem);
        }
    }
    Ok(TransferAbi::resume(0x1683c6))
}

fn advance_node(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let node = mem.u32(local(cpu, 4))?;
    mem.set_u32(local(cpu, 4), node.wrapping_add(1))?;
    inc_flags(cpu, node);
    let out = ld(mem, cpu.ebp, 0x10)?;
    st(mem, cpu.ebp, 0x10, out.wrapping_add(0x34))?;
    add_flags(cpu, out, 0x34);
    let node = mem.u32(local(cpu, 4))?;
    Ok(compare(cpu, node, cpu.ebx).is_lt())
}

fn finish_nodes(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    remapped(cpu, mem)
}

fn remapped(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x14)
}

// ---- animations and hands ----

/// ECX a weapon, (state, sound out): EAX the animation the simulation times
/// that state by, the same on every machine.
fn deterministic_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = sub(cpu, cpu.esp, 0x94);
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.edx = ld(mem, cpu.eax, 0x44)?;
    mem.u32(local(cpu, 4))?;
    mem.set_u32(local(cpu, 4), 0)?;
    logic_flags(cpu, 0);
    cpu.eax = 0xffff;
    cpu.ecx = logic(cpu, cpu.ecx & cpu.eax);
    cpu.ecx *= 3;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = ld(mem, cpu.edx.wrapping_add(cpu.ecx * 4), 8)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.ecx = logic(cpu, cpu.ecx & cpu.eax);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = ld(mem, cpu.ecx.wrapping_add(cpu.esi), 8)?;
    cpu.ecx = ld(mem, cpu.ebx, 0x154)?;
    if is(cpu, cpu.ecx, u32::MAX) {
        return animation_return(cpu, mem);
    }
    cpu.ecx = logic(cpu, cpu.ecx & cpu.eax);
    cpu.ecx *= 3;
    cpu.edx = ld(mem, cpu.edx.wrapping_add(cpu.ecx * 4), 8)?;
    cpu.ecx = ld(mem, cpu.edx, 0x13c)?;
    if is(cpu, cpu.ecx, u32::MAX) {
        return animation_return(cpu, mem);
    }
    cpu.ecx = logic(cpu, cpu.ecx & cpu.eax);
    cpu.eax = mem.u32(PLAYERS)?;
    cpu.ecx = imul(cpu, cpu.ecx, 0x21c);
    cpu.eax = ld(mem, cpu.eax, 0x44)?;
    cpu.eax = sext8(mem.u8(at(cpu.ecx.wrapping_add(cpu.eax), 0x88))?);
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        return animation_return(cpu, mem);
    }
    let characters = ld(mem, cpu.edi, 0x2a8)?;
    if !compare(cpu, cpu.eax, characters).is_lt() {
        return animation_return(cpu, mem);
    }
    mem.call(cpu, CHARACTER, 0x1684ff).map_err(Trap::Memory)
}

fn animation_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x1684ff => {
            cpu.esi = cpu.eax;
            cpu.esi = shl(cpu, cpu.esi, 4);
            cpu.esi = add(cpu, cpu.esi, ld(mem, cpu.edi, 0x2ac)?);
            let graph = ld(mem, cpu.esi, 0x0c)?;
            if is(cpu, graph, u32::MAX) {
                return animation_return(cpu, mem);
            }
            cpu.eax = local(cpu, 0x94);
            mem.call(cpu, GRAPH_OPEN, 0x16851f).map_err(Trap::Memory)
        }
        0x16851f => {
            cpu.edi = ld(mem, cpu.esi, 0x0c)?;
            push(cpu, mem, 1)?;
            cpu.edx = logic(cpu, u32::MAX);
            cpu.esi = cpu.eax;
            mem.call(cpu, GRAPH_SELECT, 0x16852e).map_err(Trap::Memory)
        }
        0x16852e => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return close_graph(cpu, mem);
            }
            cpu.eax = ld(mem, cpu.ebx, 0x154)?;
            cpu.esi = 0x0700_0101;
            cpu.edi = cpu.esi;
            mem.call(cpu, DUAL_WIELDING, 0x168544).map_err(Trap::Memory)
        }
        0x168544 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edi = 0x0400_054b;
            }
            let state = ld(mem, cpu.ebp, 8)?;
            push(cpu, mem, state)?;
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.edi)?;
            cpu.esi = local(cpu, 0x94);
            mem.call(cpu, GRAPH_FIND, 0x16855e).map_err(Trap::Memory)
        }
        0x16855e => {
            cpu.ecx = cpu.eax;
            logic_flags(cpu, cpu.ecx);
            mem.set_u32(local(cpu, 4), cpu.ecx)?;
            if cpu.ecx == 0 {
                return close_graph(cpu, mem);
            }
            mem.call(cpu, SOUND_INDEX, 0x16856c).map_err(Trap::Memory)
        }
        0x16856c => {
            sub_flags(cpu, cpu.eax, 0xffff, 16);
            if cpu.eax as u16 == 0xffff {
                return close_graph(cpu, mem);
            }
            cpu.esi = ld(mem, cpu.ebp, 0x0c)?;
            logic_flags(cpu, cpu.esi);
            if cpu.esi == 0 {
                return close_graph(cpu, mem);
            }
            mem.call(cpu, SOUND_INDEX, 0x16857e).map_err(Trap::Memory)
        }
        0x16857e => {
            cpu.eax = sext16(cpu.eax as u16);
            cpu.ecx = local(cpu, 0x94);
            mem.call(cpu, GRAPH_SOUND, 0x16858c).map_err(Trap::Memory)
        }
        0x16858c => {
            cpu.eax = ld(mem, cpu.eax, 4)?;
            mem.set_u32(cpu.esi, cpu.eax)?;
            close_graph(cpu, mem)
        }
        _ => animation_return(cpu, mem),
    }
}

fn close_graph(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = local(cpu, 0x94);
    mem.call(cpu, GRAPH_CLOSE, 0x16859c).map_err(Trap::Memory)
}

fn animation_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 8)
}

/// EAX a user, (arms, weapon models): each hand the animation pins to the
/// weapon is solved onto it.
fn hand_ik(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp = sub(cpu, cpu.esp, 0x98);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    cpu.edi = imul(cpu, cpu.edi, USER);
    cpu.edi = add(cpu, cpu.edi, mem.u32(WEAPONS)?);
    cpu.esi = ld(mem, cpu.edi, 4)?;
    let none = is(cpu, cpu.esi, u32::MAX);
    mem.set_u32(local(cpu, 0x0c), cpu.edi)?;
    if none {
        return hand_ik_return(cpu, mem);
    }
    for (offset, want) in [(0x0c, true), (0x101c, false)] {
        let flags = mem.u8(at(cpu.edi, offset))?;
        logic8(cpu, flags & 1);
        if (flags & 1 != 0) != want {
            return hand_ik_return(cpu, mem);
        }
    }
    let weapon = ld(mem, cpu.edi, 0x10)?;
    if is(cpu, weapon, u32::MAX) {
        return hand_ik_return(cpu, mem);
    }
    cpu.eax = cpu.esi;
    mem.call(cpu, DUAL_WIELDING, 0x168694).map_err(Trap::Memory)
}

fn hand_ik_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x168694 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return hand_ik_return(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.ecx = ld(mem, cpu.ecx, 0x44)?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = 0xffff;
            cpu.esi = logic(cpu, cpu.esi & cpu.ebx);
            cpu.eax = cpu.esi * 3;
            cpu.eax = ld(mem, cpu.ecx.wrapping_add(cpu.eax * 4), 8)?;
            cpu.esi = sext16(read16(mem, at(cpu.eax, 0x33e))?);
            cpu.esi = add(cpu, cpu.esi, cpu.eax);
            cpu.eax = at(cpu.edi, 0x14);
            mem.set_u32(local(cpu, 4), cpu.eax)?;
            mem.call(cpu, HAS_HANDS, 0x1686c8).map_err(Trap::Memory)
        }
        0x1686c8 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return hand_ik_pop_ebx(cpu, mem);
            }
            let count = mem.u8(at(cpu.esi, 0x81))?;
            sub_flags(cpu, count.into(), 0, 8);
            if count == 0 {
                return hand_ik_pop_ebx(cpu, mem);
            }
            cpu.eax = at(cpu.esi, 0x80);
            mem.call(cpu, IK_RATIO, 0x1686e8).map_err(Trap::Memory)
        }
        0x1686e8 => {
            let ratio = local(cpu, 8);
            store(cpu, mem, ratio, 0)?;
            x87(cpu, mem, 0x1686ed, &[0xd9, 0x45, 0xf8], Some(ratio))?;
            x87(cpu, mem, 0x1686f0, &[0xd9, 0xe1], None)?;
            let bytes = [0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00];
            x87(cpu, mem, 0x1686f2, &bytes, Some(IK_EPSILON))?;
            x87(cpu, mem, 0x1686f8, &[0xdf, 0xf1], None)?;
            x87(cpu, mem, 0x1686fa, &[0xdd, 0xd8], None)?;
            // `ja`: neither CF nor ZF.
            if cpu.eflags & 0x41 == 0 {
                return hand_ik_pop_ebx(cpu, mem);
            }
            cpu.eax = local(cpu, 0x30);
            mem.call(cpu, IK_CLEAR, 0x16870a).map_err(Trap::Memory)
        }
        0x16870a => next_hand(cpu, mem),
        0x16875a => find_nodes(cpu, mem),
        0x1687bc => {
            cpu.edi = mem.u32(local(cpu, 0x2c))?;
            cpu.ecx = mem.u32(local(cpu, 0x14))?;
            mem.set_u32(local(cpu, 0x18), cpu.eax)?;
            mem.call(cpu, FIND_NODE, 0x1687ca).map_err(Trap::Memory)
        }
        0x1687ca => hand_chains(cpu, mem),
        0x168823 => {
            cpu.ecx = at(cpu.ebx, 0x10);
            cpu.esi = at(cpu.ebx, 4);
            cpu.edx = local(cpu, 0x64);
            mem.call(cpu, FROM_QUATERNION, 0x168831)
                .map_err(Trap::Memory)
        }
        0x168831 => {
            cpu.ecx = ld(mem, cpu.ebp, 0x0c)?;
            cpu.eax = local(cpu, 0x64);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u8(at(cpu.ebx, 2))?.into();
            cpu.eax = imul(cpu, cpu.eax, 0x34);
            cpu.ecx = at(cpu.eax.wrapping_add(cpu.ecx), 0x0c);
            cpu.edx = local(cpu, 0x64);
            mem.call(cpu, MULTIPLY, 0x16884b).map_err(Trap::Memory)
        }
        0x16884b => {
            cpu.eax = mem.u32(local(cpu, 0x10))?;
            let count = ld(mem, cpu.eax, 0x48)?;
            push(cpu, mem, count)?;
            let ratio = local(cpu, 8);
            x87(cpu, mem, 0x168851, &[0xd9, 0x45, 0xf8], Some(ratio))?;
            cpu.ebx = ld(mem, cpu.ebp, 8)?;
            cpu.esi = mem.u8(at(cpu.edi, 2))?.into();
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.edx;
            cpu.ebx = add(cpu, cpu.ebx, 0x0c);
            let top = cpu.esp;
            x87(cpu, mem, 0x168861, &[0xd9, 0x1c, 0x24], Some(top))?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, 0x98);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(local(cpu, 0x1c))?;
            mem.call(cpu, APPLY_IK, 0x168874).map_err(Trap::Memory)
        }
        0x168874 => {
            cpu.ebx = 0xffff;
            chain_done(cpu, mem)
        }
        _ => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return solve_hand(cpu, mem);
            }
            hand_ik_pop_ebx(cpu, mem)
        }
    }
}

/// The next of the animation's IK records.
fn next_hand(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.ecx = local(cpu, 0x30);
    mem.call(cpu, IK_NEXT, 0x168887).map_err(Trap::Memory)
}

fn solve_hand(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let kind = mem.u32(local(cpu, 0x2c))?;
    if is(cpu, kind, u32::MAX) {
        return next_hand(cpu, mem);
    }
    let kind = mem.u32(local(cpu, 0x2c))?;
    if is(cpu, kind, 0) {
        return next_hand(cpu, mem);
    }
    cpu.eax = ld(mem, cpu.edi, 8)?;
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        return next_hand(cpu, mem);
    }
    cpu.ecx = mem.u32(SCENARIO_GLOBALS)?;
    let count = ld(mem, cpu.ecx, 0x138)?;
    if !compare(cpu, cpu.eax, count).is_lt() {
        return next_hand(cpu, mem);
    }
    cpu.ecx = ld(mem, cpu.ecx, 0x13c)?;
    cpu.edx = cpu.eax;
    cpu.edx = imul(cpu, cpu.edx, 0xbc);
    cpu.edx = ld(mem, cpu.edx.wrapping_add(cpu.ecx), 4)?;
    mem.set_u32(local(cpu, 0x1c), cpu.edx)?;
    mem.call(cpu, CHARACTER, 0x16875a).map_err(Trap::Memory)
}

/// The hand's arm models, then its nodes in both.
fn find_nodes(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(OBJECTS)?;
    cpu.esi = ld(mem, cpu.esi, 0x44)?;
    cpu.ecx = cpu.eax;
    cpu.eax = ld(mem, cpu.edi, 0x10)?;
    cpu.eax = logic(cpu, cpu.eax & cpu.ebx);
    cpu.eax *= 3;
    cpu.eax = ld(mem, cpu.esi.wrapping_add(cpu.eax * 4), 8)?;
    cpu.eax = mem.u32(cpu.eax)?;
    cpu.esi = mem.u32(TAGS)?;
    cpu.eax = logic(cpu, cpu.eax & cpu.ebx);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.esi), 8)?;
    cpu.eax = ld(mem, cpu.eax, 0x2ac)?;
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    let none = is(cpu, cpu.edx, u32::MAX);
    cpu.eax = ld(mem, cpu.ecx.wrapping_add(cpu.eax), 4)?;
    mem.set_u32(local(cpu, 0x14), cpu.eax)?;
    if none || is(cpu, cpu.eax, u32::MAX) {
        return next_hand(cpu, mem);
    }
    cpu.edi = mem.u32(local(cpu, 0x30))?;
    cpu.eax = cpu.edx;
    cpu.eax = logic(cpu, cpu.eax & cpu.ebx);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.esi), 8)?;
    cpu.ecx = cpu.edx;
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    mem.call(cpu, FIND_NODE, 0x1687bc).map_err(Trap::Memory)
}

fn hand_chains(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(local(cpu, 0x18))?;
    if is(cpu, cpu.ecx, u32::MAX) {
        return chain_done(cpu, mem);
    }
    if is(cpu, cpu.eax, u32::MAX) {
        return chain_done(cpu, mem);
    }
    cpu.edx = mem.u32(local(cpu, 0x10))?;
    cpu.edx = ld(mem, cpu.edx, 0x5c)?;
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.ecx = at(cpu.edx, cpu.ecx.wrapping_mul(4));
    cpu.edx = mem.u32(local(cpu, 0x14))?;
    cpu.edx = logic(cpu, cpu.edx & cpu.ebx);
    cpu.edx = shl(cpu, cpu.edx, 4);
    let first = ld(mem, cpu.ecx, 4)?;
    let order = compare(cpu, first, 0);
    cpu.edx = ld(mem, cpu.edx.wrapping_add(cpu.esi), 8)?;
    cpu.edx = ld(mem, cpu.edx, 0x5c)?;
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = at(cpu.edx, cpu.eax.wrapping_mul(4));
    if !order.is_gt() {
        return chain_done(cpu, mem);
    }
    let second = ld(mem, cpu.eax, 4)?;
    if !compare(cpu, second, 0).is_gt() {
        return chain_done(cpu, mem);
    }
    cpu.edi = ld(mem, cpu.ecx, 8)?;
    cpu.ebx = ld(mem, cpu.eax, 8)?;
    cpu.ecx = at(cpu.edi, 0x10);
    cpu.esi = at(cpu.edi, 4);
    cpu.edx = local(cpu, 0x98);
    mem.call(cpu, FROM_QUATERNION, 0x168823)
        .map_err(Trap::Memory)
}

fn chain_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = mem.u32(local(cpu, 0x0c))?;
    next_hand(cpu, mem)
}

fn hand_ik_pop_ebx(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    hand_ik_return(cpu, mem)
}

fn hand_ik_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 8)
}

// ---- camera ----

/// Three dwords from `from` to `to`, loaded into ECX, EDX and EAX in turn.
fn move3(cpu: &mut CpuAbi, mem: &mut Guest, from: u32, to: u32) -> Result<(), GuestFault> {
    for (i, register) in [&mut cpu.ecx, &mut cpu.edx, &mut cpu.eax]
        .into_iter()
        .enumerate()
    {
        *register = ld(mem, from, i as u32 * 4)?;
        st(mem, to, i as u32 * 4, *register)?;
    }
    Ok(())
}

/// ECX a unit, (position, forward): the simulation's camera, from the unit's
/// aim and, seated, its camera marker.
fn camera_deterministic(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = ld(mem, cpu.edx, 0x44)?;
    cpu.esp = sub(cpu, cpu.esp, 0x70);
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = ld(mem, cpu.esp, 0x7c)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax *= 3;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = ld(mem, cpu.edx.wrapping_add(cpu.eax * 4), 8)?;
    cpu.eax = ld(mem, cpu.esp, 0x7c)?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, UNIT_CAMERA_POSITION, 0x23bcba)
        .map_err(Trap::Memory)
}

fn deterministic_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x23bcba => {
            cpu.eax = at(cpu.esi, 0x168);
            cpu.edx = mem.u32(cpu.eax)?;
            cpu.ecx = cpu.ebp;
            mem.set_u32(cpu.ecx, cpu.edx)?;
            cpu.edx = ld(mem, cpu.eax, 4)?;
            st(mem, cpu.ecx, 4, cpu.edx)?;
            cpu.eax = ld(mem, cpu.eax, 8)?;
            st(mem, cpu.ecx, 8, cpu.eax)?;
            cpu.edi = ld(mem, cpu.esi, 0x14)?;
            if is(cpu, cpu.edi, u32::MAX) {
                return deterministic_return(cpu, mem);
            }
            push(cpu, mem, 2)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, OBJECT_GET, 0x23bce7).map_err(Trap::Memory)
        }
        0x23bce7 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                return deterministic_return(cpu, mem);
            }
            cpu.ecx = mem.u32(cpu.eax)?;
            cpu.edx = mem.u32(TAGS)?;
            cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
            cpu.ecx = shl(cpu, cpu.ecx, 4);
            cpu.eax = ld(mem, cpu.ecx.wrapping_add(cpu.edx), 8)?;
            let seat = at(cpu.esi, 0x1fc);
            cpu.edx = ld(mem, cpu.eax, 0x1cc)?;
            if !seat_has_camera(cpu, mem, seat)? {
                return deterministic_return(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, 1)?;
            push(cpu, mem, 0x0f00_00db)?;
            push(cpu, mem, cpu.edi)?;
            set_low8(&mut cpu.ecx, 0);
            logic8(cpu, 0);
            cpu.ebx = at(cpu.esp, 0x1c);
            mem.call(cpu, OBJECT_MARKERS, 0x23bd31)
                .map_err(Trap::Memory)
        }
        _ => {
            logic16(cpu, cpu.eax as u16);
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax as u16 == 0 {
                return deterministic_return(cpu, mem);
            }
            // The marker's position, then its forward.
            cpu.eax = ld(mem, cpu.esp, 0x80)?;
            cpu.ecx = ld(mem, cpu.esp, 0x6c)?;
            cpu.edx = ld(mem, cpu.esp, 0x70)?;
            mem.set_u32(cpu.eax, cpu.ecx)?;
            cpu.ecx = ld(mem, cpu.esp, 0x74)?;
            st(mem, cpu.eax, 4, cpu.edx)?;
            cpu.edx = ld(mem, cpu.esp, 0x48)?;
            st(mem, cpu.eax, 8, cpu.ecx)?;
            cpu.eax = ld(mem, cpu.esp, 0x4c)?;
            cpu.ecx = ld(mem, cpu.esp, 0x50)?;
            mem.set_u32(cpu.ebp, cpu.edx)?;
            st(mem, cpu.ebp, 4, cpu.eax)?;
            st(mem, cpu.ebp, 8, cpu.ecx)?;
            deterministic_return(cpu, mem)
        }
    }
}

/// EDX a parent's seat block, `seat` the unit's seat index: whether the seat
/// has a first-person camera.
fn seat_has_camera(cpu: &mut CpuAbi, mem: &Guest, seat: u32) -> Result<bool, GuestFault> {
    cpu.ecx = sext16(read16(mem, seat)?);
    cpu.ecx = imul(cpu, cpu.ecx, 0xb0);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.edx))?;
    cpu.eax = shr(cpu, cpu.eax, 7);
    let set = cpu.eax as u8 & 1;
    logic8(cpu, set);
    Ok(set != 0)
}

fn deterministic_return(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x70);
    mem.ret(cpu, 8).map_err(Trap::Memory)
}

/// ECX a unit, EAX a facing, the camera command on the stack.
fn camera_for_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.xmm[0] = [0; 16];
    cpu.edx = mem.u32(FORWARD)?;
    cpu.esp = sub(cpu, cpu.esp, 0xb8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = ld(mem, cpu.esp, 0xc4)?;
    store(cpu, mem, at(cpu.ebp, 0x88), 0)?;
    mem.set_u32(cpu.ebp, 0)?;
    cpu.ebx = cpu.ecx;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx)?;
    cpu.ecx = at(cpu.ebp, 0x10);
    mem.set_u32(cpu.ecx, cpu.esi)?;
    cpu.esi = ld(mem, cpu.edx, 4)?;
    st(mem, cpu.ecx, 4, cpu.esi)?;
    cpu.edx = ld(mem, cpu.edx, 8)?;
    st(mem, cpu.ecx, 8, cpu.edx)?;
    store(cpu, mem, at(cpu.ebp, 0x24), 0)?;
    cpu.edx = mem.u32(cpu.eax)?;
    load(cpu, mem, 0, CAMERA_DEPTH)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = at(cpu.ebp, 0x2c);
    cpu.ecx = cpu.edi;
    mem.set_u32(cpu.ecx, cpu.edx)?;
    cpu.edx = ld(mem, cpu.eax, 4)?;
    st(mem, cpu.ecx, 4, cpu.edx)?;
    cpu.eax = ld(mem, cpu.eax, 8)?;
    cpu.edx = at(cpu.ebp, 0x38);
    st(mem, cpu.ecx, 8, cpu.eax)?;
    store(cpu, mem, at(cpu.ebp, 0x28), 0)?;
    mem.call(cpu, UP_VECTOR, 0x23bddd).map_err(Trap::Memory)
}

fn camera_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x23bddd => {
            if is(cpu, cpu.ebx, u32::MAX) {
                return validate_camera(cpu, mem);
            }
            cpu.edx = mem.u32(OBJECTS)?;
            cpu.eax = cpu.ebx;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.ecx = cpu.eax * 3;
            cpu.eax = ld(mem, cpu.edx, 0x44)?;
            cpu.ecx = ld(mem, cpu.eax.wrapping_add(cpu.ecx * 4), 8)?;
            st(mem, cpu.esp, 0x14, cpu.ecx)?;
            cpu.esi = at(cpu.ebp, 4);
            cpu.eax = cpu.esi;
            cpu.ecx = cpu.ebx;
            mem.call(cpu, UNIT_CAMERA_POSITION, 0x23be0d)
                .map_err(Trap::Memory)
        }
        0x23be0d => {
            push(cpu, mem, 0)?;
            cpu.ecx = at(cpu.ebp, 0x44);
            cpu.eax = cpu.ebx;
            mem.call(cpu, OBJECT_MOTION, 0x23be19).map_err(Trap::Memory)
        }
        0x23be19 => {
            cpu.edx = ld(mem, cpu.esp, 0x14)?;
            cpu.ebx = ld(mem, cpu.edx, 0x14)?;
            if is(cpu, cpu.ebx, u32::MAX) {
                return camera_ready(cpu, mem);
            }
            push(cpu, mem, 2)?;
            cpu.eax = cpu.ebx;
            mem.call(cpu, OBJECT_GET, 0x23be32).map_err(Trap::Memory)
        }
        0x23be32 => {
            logic_flags(cpu, cpu.eax);
            st(mem, cpu.esp, 0x10, cpu.eax)?;
            if cpu.eax == 0 {
                return camera_ready(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.eax)?;
            cpu.ecx = mem.u32(TAGS)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.edx = ld(mem, cpu.eax.wrapping_add(cpu.ecx), 8)?;
            cpu.eax = ld(mem, cpu.esp, 0x14)?;
            let seat = at(cpu.eax, 0x1fc);
            cpu.edx = ld(mem, cpu.edx, 0x1cc)?;
            if !seat_has_camera(cpu, mem, seat)? {
                cpu.esi = at(cpu.esp, 0x4c);
                cpu.eax = cpu.ebx;
                return mem
                    .call(cpu, OBJECT_POSITION, 0x23bef7)
                    .map_err(Trap::Memory);
            }
            push(cpu, mem, 1)?;
            push(cpu, mem, 0x0f00_00db)?;
            push(cpu, mem, cpu.ebx)?;
            set_low8(&mut cpu.ecx, 0);
            logic8(cpu, 0);
            cpu.ebx = at(cpu.esp, 0x64);
            mem.call(cpu, OBJECT_MARKERS, 0x23be86)
                .map_err(Trap::Memory)
        }
        0x23be86 => {
            logic16(cpu, cpu.eax as u16);
            if cpu.eax as u16 == 0 {
                return camera_ready(cpu, mem);
            }
            seat_marker(cpu, mem)?;
            camera_ready(cpu, mem)
        }
        0x23bef7 => {
            cpu.ecx = ld(mem, cpu.esp, 0x10)?;
            cpu.eax = at(cpu.ecx, 0x7c);
            cpu.ecx = add(cpu, cpu.ecx, 0x70);
            cpu.edx = at(cpu.esp, 0x18);
            mem.call(cpu, FROM_VECTORS, 0x23bf0a).map_err(Trap::Memory)
        }
        0x23bf0a => {
            into_parent(cpu, mem)?;
            cpu.edx = at(cpu.ebp, 0x38);
            cpu.ecx = cpu.edi;
            store(cpu, mem, at(cpu.edi, 8), 3)?;
            mem.call(cpu, UP_VECTOR, 0x23bfa8).map_err(Trap::Memory)
        }
        0x23bfa8 => {
            out_of_parent(cpu, mem)?;
            camera_ready(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0xb8);
            mem.ret(cpu, 4).map_err(Trap::Memory)
        }
    }
}

/// A seat with its own camera marker: its position, forward and up.
fn seat_marker(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let esp = cpu.esp;
    move3(cpu, mem, at(esp, 0xb8), cpu.esi)?;
    move3(cpu, mem, at(esp, 0x94), cpu.edi)?;
    move3(cpu, mem, at(esp, 0xac), at(cpu.ebp, 0x38))
}

/// The aim at EDI, taken into the parent's frame at `esp+0x18`: a 3x3 of
/// forward `+0x1c`, left `+0x28` and up `+0x34`.
fn into_parent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), Trap> {
    use SseOp::{AddSs, MulSs};
    let (esp, edi) = (cpu.esp, cpu.edi);
    load(cpu, mem, 1, at(edi, 4))?;
    load(cpu, mem, 2, at(edi, 8))?;
    load(cpu, mem, 0, edi)?;
    load(cpu, mem, 3, at(esp, 0x24))?;
    load(cpu, mem, 4, at(esp, 0x20))?;
    load(cpu, mem, 6, at(esp, 0x3c))?;
    load(cpu, mem, 7, at(esp, 0x38))?;
    rr(cpu, 0x23bf30, MulSs, 3, 2)?;
    rr(cpu, 0x23bf34, MulSs, 4, 1)?;
    rr(cpu, 0x23bf38, AddSs, 3, 4)?;
    load(cpu, mem, 4, at(esp, 0x1c))?;
    rr(cpu, 0x23bf42, MulSs, 4, 0)?;
    rr(cpu, 0x23bf46, AddSs, 3, 4)?;
    load(cpu, mem, 4, at(esp, 0x2c))?;
    store(cpu, mem, edi, 3)?;
    load(cpu, mem, 3, at(esp, 0x30))?;
    rr(cpu, 0x23bf5a, MulSs, 3, 2)?;
    rr(cpu, 0x23bf5e, MulSs, 4, 1)?;
    rr(cpu, 0x23bf62, AddSs, 3, 4)?;
    load(cpu, mem, 4, at(esp, 0x28))?;
    rr(cpu, 0x23bf6c, MulSs, 4, 0)?;
    rr(cpu, 0x23bf70, AddSs, 3, 4)?;
    store(cpu, mem, at(edi, 4), 3)?;
    cpu.xmm[3] = cpu.xmm[6];
    rr(cpu, 0x23bf7c, MulSs, 3, 2)?;
    cpu.xmm[2] = cpu.xmm[7];
    rr(cpu, 0x23bf83, MulSs, 2, 1)?;
    load(cpu, mem, 1, at(esp, 0x34))?;
    rr(cpu, 0x23bf8d, AddSs, 3, 2)?;
    rr(cpu, 0x23bf91, MulSs, 1, 0)?;
    rr(cpu, 0x23bf95, AddSs, 3, 1)
}

/// After the up vector of that aim: both back into the world by the frame.
fn out_of_parent(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), Trap> {
    use SseOp::{AddSs, MulSs};
    let (esp, edi, edx) = (cpu.esp, cpu.edi, cpu.edx);
    let spill = at(esp, 0x10);
    load(cpu, mem, 1, at(edi, 4))?;
    load(cpu, mem, 2, at(edi, 8))?;
    load(cpu, mem, 3, edi)?;
    load(cpu, mem, 0, at(esp, 0x34))?;
    load(cpu, mem, 5, at(esp, 0x28))?;
    rr(cpu, 0x23bfc2, MulSs, 5, 1)?;
    cpu.xmm[4] = cpu.xmm[0];
    rr(cpu, 0x23bfc9, MulSs, 4, 2)?;
    rr(cpu, 0x23bfcd, AddSs, 4, 5)?;
    load(cpu, mem, 5, at(esp, 0x1c))?;
    rr(cpu, 0x23bfd7, MulSs, 5, 3)?;
    rr(cpu, 0x23bfdb, AddSs, 4, 5)?;
    store(cpu, mem, edi, 4)?;
    store(cpu, mem, spill, 2)?;
    cpu.xmm[4] = cpu.xmm[7];
    rr(cpu, 0x23bfec, MulSs, 4, 2)?;
    load(cpu, mem, 2, at(esp, 0x2c))?;
    rr(cpu, 0x23bff6, MulSs, 2, 1)?;
    rr(cpu, 0x23bffa, AddSs, 4, 2)?;
    load(cpu, mem, 2, at(esp, 0x20))?;
    cpu.xmm[5] = cpu.xmm[2];
    rr(cpu, 0x23c007, MulSs, 5, 3)?;
    rr(cpu, 0x23c00b, AddSs, 4, 5)?;
    load(cpu, mem, 5, at(esp, 0x30))?;
    store(cpu, mem, at(edi, 4), 4)?;
    rr(cpu, 0x23c01a, MulSs, 5, 1)?;
    load(cpu, mem, 1, at(esp, 0x24))?;
    cpu.xmm[4] = cpu.xmm[6];
    rm(cpu, 0x23c027, mem, MulSs, 4, spill)?;
    rr(cpu, 0x23c02d, AddSs, 4, 5)?;
    cpu.xmm[5] = cpu.xmm[1];
    rr(cpu, 0x23c034, MulSs, 5, 3)?;
    rr(cpu, 0x23c038, AddSs, 4, 5)?;
    store(cpu, mem, at(edi, 8), 4)?;
    load(cpu, mem, 5, at(edx, 8))?;
    load(cpu, mem, 3, edx)?;
    load(cpu, mem, 4, at(edx, 4))?;
    store(cpu, mem, spill, 5)?;
    rr(cpu, 0x23c055, MulSs, 0, 5)?;
    load(cpu, mem, 5, at(esp, 0x28))?;
    rr(cpu, 0x23c05f, MulSs, 5, 4)?;
    rr(cpu, 0x23c063, AddSs, 0, 5)?;
    load(cpu, mem, 5, at(esp, 0x1c))?;
    rr(cpu, 0x23c06d, MulSs, 5, 3)?;
    rr(cpu, 0x23c071, AddSs, 0, 5)?;
    load(cpu, mem, 5, spill)?;
    store(cpu, mem, edx, 0)?;
    load(cpu, mem, 0, at(esp, 0x2c))?;
    rr(cpu, 0x23c085, MulSs, 0, 4)?;
    rr(cpu, 0x23c089, MulSs, 7, 5)?;
    rr(cpu, 0x23c08d, AddSs, 7, 0)?;
    load(cpu, mem, 0, at(esp, 0x30))?;
    rr(cpu, 0x23c097, MulSs, 6, 5)?;
    rr(cpu, 0x23c09b, MulSs, 0, 4)?;
    rr(cpu, 0x23c09f, MulSs, 2, 3)?;
    rr(cpu, 0x23c0a3, AddSs, 6, 0)?;
    rr(cpu, 0x23c0a7, MulSs, 1, 3)?;
    rr(cpu, 0x23c0ab, AddSs, 7, 2)?;
    rr(cpu, 0x23c0af, AddSs, 6, 1)?;
    store(cpu, mem, at(edx, 4), 7)?;
    store(cpu, mem, at(edx, 8), 6).map_err(Trap::Memory)
}

/// The command is filled: mark it, then have the observer check it.
fn camera_ready(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.ebp, 1)?;
    validate_camera(cpu, mem)
}

fn validate_camera(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ebp;
    mem.call(cpu, VALIDATE_CAMERA, 0x23c0cb)
        .map_err(Trap::Memory)
}

/// ECX a unit, the command on the stack and in EAX: the camera along the
/// unit's aim.
fn camera_fake(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.ecx;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.edx = cpu.eax * 3;
    cpu.eax = mem.u32(OBJECTS)?;
    cpu.eax = ld(mem, cpu.eax, 0x44)?;
    cpu.eax = ld(mem, cpu.eax.wrapping_add(cpu.edx * 4), 8)?;
    cpu.eax = add(cpu, cpu.eax, 0x168);
    mem.call(cpu, CAMERA_FOR_UNIT, 0x23c101)
        .map_err(Trap::Memory)
}

fn camera_faked(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.ret(cpu, 0).map_err(Trap::Memory)
}
