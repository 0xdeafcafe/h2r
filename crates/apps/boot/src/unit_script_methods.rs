//! Unit methods behind scripts, melee and animation (`unit_scripting`,
//! `unit_animation`, `units`), as native Rust. Guest memory is read and
//! written in the retail order, registers, flags, XMM and MXCSR are left as
//! the original leaves them, and every guest callee stays one guest call.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Dispatch, ExecCtx, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:unit_script";
pub(crate) const NAME: &str = "Unit script method";

const NONE: u32 = u32::MAX;
const OBJECTS: u32 = 0x004e_0300;
const TAGS: u32 = 0x004e_3b44;
const PLAYER_CONTROL: u32 = 0x004e_8c20;
const PLAYERS: u32 = 0x004e_8c24;
const GAME_OPTIONS: u32 = 0x004e_6948;
const SIMULATION: u32 = 0x004d_e2f4;
const SCALE_VECTOR: u32 = 0x0046_8788;
const FORWARD: u32 = 0x0046_87a4;
const LEFT: u32 = 0x0046_87a8;
const UP: u32 = 0x0046_87b0;
const UNIT_SCALE: u32 = 0x0045_dbc0;
const EPSILON: u32 = 0x0045_dbd8;
const RAISE: u32 = 0x0045_dc68;
/// The animation channel's "melee" name and the "any" name.
const MELEE_NAME: u32 = 0x0400_054b;
const ANY_NAME: u32 = 0x0700_0101;

const AI_MELEE: u32 = 0x000c_f040;
const PLAYER_MELEE_DAMAGE: u32 = 0x000c_fc90;
const PROCESS_IK: u32 = 0x0011_3980;
const START_ACTION: u32 = 0x0011_3e90;
const CAN_BLINK: u32 = 0x0011_a7f0;
const BOARD_VEHICLE: u32 = 0x0011_af10;
const MAGIC_MELEE: u32 = 0x0011_b350;
const USER_ANIMATION: u32 = 0x0011_b520;
const CUSTOM_PLAYING: u32 = 0x0011_b930;

mod callee {
    pub(super) const DAMAGE_PACKET: u32 = 0x000d_6660;
    pub(super) const DAMAGE_OWNER: u32 = 0x000d_66d0;
    pub(super) const MARKERS: u32 = 0x000b_8d30;
    pub(super) const MELEE_RELEASE: u32 = 0x0010_7370;
    pub(super) const DAMAGE_OBJECT: u32 = 0x000d_7b80;
    pub(super) const BREAK_PANE: u32 = 0x0018_4060;
    pub(super) const MELEE_FINISHED: u32 = 0x000c_5740;
    pub(super) const BOARD_ACTION: u32 = 0x000e_68c0;
    pub(super) const PLAYER_ACTION: u32 = 0x000e_6900;
    pub(super) const SET_ANIMATION: u32 = 0x0011_01e0;
    pub(super) const CONNECT_MAP: u32 = 0x000b_7360;
    pub(super) const DISCONNECT_MAP: u32 = 0x000b_7290;
    pub(super) const INTERPOLATE: u32 = 0x000b_a350;
    pub(super) const STOP_INTERPOLATION: u32 = 0x000b_a3d0;
    pub(super) const DETACH: u32 = 0x000b_9a50;
    pub(super) const UNPARENT: u32 = 0x000b_8840;
    pub(super) const PLACE: u32 = 0x000b_75a0;
    pub(super) const FACE: u32 = 0x000b_77d0;
    pub(super) const PREDICT: u32 = 0x000b_8600;
    pub(super) const RESET_NODES: u32 = 0x000b_9b90;
    pub(super) const ACTIVATE: u32 = 0x000b_d020;
    pub(super) const GRAPH_ENTRY: u32 = 0x001d_aea0;
    pub(super) const PLAY_OVERLAY: u32 = 0x001c_b520;
    pub(super) const BLENDING: u32 = 0x001c_7300;
    pub(super) const DEFAULT_NAME: u32 = 0x0010_f630;
    pub(super) const SET_STATE: u32 = 0x0010_f430;
    pub(super) const NODE_COUNT: u32 = 0x001c_be90;
    pub(super) const NEXT_IK: u32 = 0x001d_cfa0;
    pub(super) const NEXT_WEAPON_IK: u32 = 0x001d_cf20;
    pub(super) const APPLY_IK: u32 = 0x001d_90e0;
    pub(super) const ACTOR_DEFINITION: u32 = 0x001e_5240;
    pub(super) const WEAPON_OBJECT: u32 = 0x000c_bd50;
    pub(super) const POSITION: u32 = 0x000b_9dd0;
    pub(super) const SWEEP: u32 = 0x0016_a040;
    pub(super) const DIRECTION: u32 = 0x000b_a300;
    pub(super) const MELEE_HIT: u32 = 0x000d_6c80;
    pub(super) const EFFECT_MATERIAL: u32 = 0x0018_86d0;
    pub(super) const MATERIAL_SOUND: u32 = 0x0018_8690;
    pub(super) const MELEE_SOUND: u32 = 0x000c_eee0;
}

type Step = Result<TransferAbi, GuestFault>;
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
    calls: &'static [u32],
}

// In address order.
#[rustfmt::skip]
const BODIES: &[Body] = &[
    Body { entry: AI_MELEE, len: 909, hash: 0xcd3b_f9fc_78ed_f37c, run: ai_melee,
        resumes: &[0x0c_f0bd, 0x0c_f154, 0x0c_f1ee, 0x0c_f251, 0x0c_f2b7, 0x0c_f300, 0x0c_f30b,
            0x0c_f316, 0x0c_f37e, 0x0c_f38d, 0x0c_f3a5, 0x0c_f3c1],
        resume: ai_melee_resume,
        calls: &[callee::ACTOR_DEFINITION, callee::WEAPON_OBJECT, callee::POSITION, callee::MARKERS,
            callee::SWEEP, callee::DAMAGE_PACKET, callee::DIRECTION, callee::DAMAGE_OWNER,
            callee::MELEE_HIT, callee::EFFECT_MATERIAL, callee::MATERIAL_SOUND,
            callee::MELEE_SOUND] },
    Body { entry: PLAYER_MELEE_DAMAGE, len: 432, hash: 0x7d13_e06b_f6b9_e1bd, run: player_melee_damage,
        resumes: &[0x0c_fcda, 0x0c_fd0c, 0x0c_fd22, 0x0c_fdf1, 0x0c_fe0e, 0x0c_fe2a, 0x0c_fe33],
        resume: player_melee_damage_resume,
        calls: &[callee::DAMAGE_PACKET, callee::DAMAGE_OWNER, callee::MARKERS,
            callee::MELEE_RELEASE, callee::DAMAGE_OBJECT, callee::BREAK_PANE,
            callee::MELEE_FINISHED] },
    Body { entry: PROCESS_IK, len: 539, hash: 0xa428_2485_369e_0545, run: process_ik,
        resumes: &[0x11_3a30, 0x11_3a9d, 0x11_3abb, 0x11_3af5, 0x11_3b38, 0x11_3b6f],
        resume: process_ik_resume,
        calls: &[callee::NODE_COUNT, callee::NEXT_IK, callee::NEXT_WEAPON_IK, callee::MARKERS,
            callee::APPLY_IK] },
    Body { entry: START_ACTION, len: 419, hash: 0x3204_2790_314a_6cbf, run: start_action,
        resumes: &[0x11_3f53, 0x11_3f74, 0x11_3f94, 0x11_3fa6, 0x11_3fd3, 0x11_4004],
        resume: start_action_resume,
        calls: &[callee::GRAPH_ENTRY, callee::PLAY_OVERLAY, callee::BLENDING, callee::INTERPOLATE,
            callee::DEFAULT_NAME, callee::SET_STATE] },
    Body { entry: CAN_BLINK, len: 63, hash: 0xffb5_b3b9_6e44_9d96, run: can_blink,
        resumes: &[], resume: no_resume, calls: &[] },
    Body { entry: BOARD_VEHICLE, len: 125, hash: 0x8306_9c35_dab3_f9ab, run: board_vehicle,
        resumes: &[0x11_af8c], resume: board_vehicle_resume, calls: &[callee::BOARD_ACTION] },
    Body { entry: MAGIC_MELEE, len: 144, hash: 0x9d10_a1ba_e24a_e5f2, run: magic_melee,
        resumes: &[0x11_b3db], resume: magic_melee_resume, calls: &[callee::PLAYER_ACTION] },
    Body { entry: USER_ANIMATION, len: 385, hash: 0xbae1_d6ad_be43_f4a8, run: user_animation,
        resumes: &[0x11_b57f, 0x11_b5b2, 0x11_b5b9, 0x11_b5cf, 0x11_b5d8, 0x11_b5f2, 0x11_b607,
            0x11_b622, 0x11_b62d, 0x11_b634, 0x11_b66a, 0x11_b671, 0x11_b679, 0x11_b67f],
        resume: user_animation_resume,
        calls: &[callee::SET_ANIMATION, callee::CONNECT_MAP, callee::DISCONNECT_MAP,
            callee::INTERPOLATE, callee::STOP_INTERPOLATION, callee::DETACH, callee::UNPARENT,
            callee::PLACE, callee::FACE, callee::PREDICT, callee::RESET_NODES, callee::ACTIVATE] },
    Body { entry: CUSTOM_PLAYING, len: 70, hash: 0x88cc_e384_78c4_a68d, run: custom_playing,
        resumes: &[], resume: no_resume, calls: &[] },
];

fn no_resume(pc: u32, _: &mut CpuAbi, _: &mut Guest) -> Step {
    unreachable!("a leaf has no resume at {pc:#x}")
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    BODIES.iter().flat_map(|b| b.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown unit script body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body.resumes.iter().all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate unit script body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected unit script body at {entry:#x}"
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

// A zero-width execution fault carries #XM through the memory-only body.
fn simd_fault(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn finish(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: Step) -> Step {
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

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn szp(value: u32) -> u32 {
    (value >> 31) * SF
        | u32::from(value == 0) * ZF
        | u32::from((value as u8).count_ones() % 2 == 0) * PF
}

fn zero(c: &CpuAbi) -> bool {
    c.eflags & ZF != 0
}

/// `jbe`.
fn not_above(c: &CpuAbi) -> bool {
    c.eflags & (CF | ZF) != 0
}

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

/// Flags of an 8-bit `and`, `or`, `xor` or `test`.
fn logic8(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value as u8 as i8 as u32);
    value & 0xff
}

fn logic16(c: &mut CpuAbi, value: u32) {
    logic_flags(c, value as u16 as i16 as u32);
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

/// `inc` and `dec` keep CF.
fn count(c: &mut CpuAbi, value: u32, down: bool) -> u32 {
    let carry = (c.eflags & CF, c.eflags_defined & CF);
    let result = if down {
        sub(c, value, 1)
    } else {
        add(c, value, 1)
    };
    c.eflags = c.eflags & !CF | carry.0;
    c.eflags_defined = c.eflags_defined & !CF | carry.1;
    result
}

/// `shl` by `1 < n < 32`.
fn shl(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        return a;
    }
    let result = a << n;
    let carry = a >> (32 - n) & 1;
    let overflow = (result >> 31) ^ carry;
    if n == 1 {
        put(
            c,
            szp(result) | carry | overflow * OF,
            CF | PF | ZF | SF | OF,
            AF,
        );
    } else {
        put(c, szp(result) | carry, CF | PF | ZF | SF, AF | OF);
    }
    result
}

/// `shr` by `1 < n < 32`, and `sar` when `signed`.
fn shr(c: &mut CpuAbi, a: u32, n: u32, signed: bool) -> u32 {
    let result = if signed {
        ((a as i32) >> n) as u32
    } else {
        a >> n
    };
    put(
        c,
        szp(result) | (a >> (n - 1) & 1),
        CF | PF | ZF | SF,
        AF | OF,
    );
    result
}

fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn ld(m: &Guest, base: u32, offset: u32) -> Result<u32, GuestFault> {
    m.u32(at(base, offset))
}

fn st(m: &mut Guest, base: u32, offset: u32, value: u32) -> Result<(), GuestFault> {
    m.set_u32(at(base, offset), value)
}

fn half(m: &Guest, base: u32, offset: u32) -> Result<u16, GuestFault> {
    m.u16(at(base, offset))
}

fn byte(m: &Guest, base: u32, offset: u32) -> Result<u8, GuestFault> {
    m.u8(at(base, offset))
}

/// The dword at `esp + offset`.
fn local(c: &CpuAbi, m: &Guest, offset: u32) -> Result<u32, GuestFault> {
    ld(m, c.esp, offset)
}

fn set_local(c: &CpuAbi, m: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    st(m, c.esp, offset, value)
}

fn sext16(value: u16) -> u32 {
    value as i16 as i32 as u32
}

fn low8(register: &mut u32, value: u32) {
    *register = *register & !0xff | value & 0xff;
}

fn low16(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn low(c: &CpuAbi, register: usize) -> u32 {
    u128::from_le_bytes(c.xmm[register]) as u32
}

/// `movss` from memory.
fn load(c: &mut CpuAbi, m: &Guest, register: usize, address: u32) -> Result<(), GuestFault> {
    c.xmm[register] = u128::from(m.u32(address)?).to_le_bytes();
    Ok(())
}

fn scalar(
    c: &mut CpuAbi,
    pc: u32,
    op: SseOp,
    register: usize,
    source: u32,
) -> Result<u128, GuestFault> {
    let arguments = [u128::from_le_bytes(c.xmm[register]), source.into()];
    ir::interp::sse_op(&mut c.mxcsr, op, &arguments).map_err(|_| simd_fault(pc))
}

fn ss(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), GuestFault> {
    c.xmm[register] = scalar(c, pc, op, register, source)?.to_le_bytes();
    Ok(())
}

fn comiss(c: &mut CpuAbi, pc: u32, register: usize, source: u32) -> Result<(), GuestFault> {
    let flags = scalar(c, pc, SseOp::Comiss, register, source)? as u32;
    c.eflags = (c.eflags & !0x8d5) | flags;
    c.eflags_defined |= 0x8d5;
    Ok(())
}

// ---- can_blink, custom_playing, board_vehicle, magic_melee ----

fn can_blink(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.eax, NONE);
    if zero(c) {
        return m.ret(c, 4);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = ld(m, c.ecx, 0x44)?;
    low8(&mut c.ecx, u32::from(byte(m, c.esp, 4)?));
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.eax = ld(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = add(c, c.eax, 0x134);
    let blink = logic8(c, c.ecx) != 0;
    c.ecx = m.u32(c.eax)?;
    c.ecx = logic(
        c,
        if blink {
            c.ecx & 0xfffb_ffff
        } else {
            c.ecx | 0x0004_0000
        },
    );
    m.set_u32(c.eax, c.ecx)?;
    m.ret(c, 4)
}

fn custom_playing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = logic(c, NONE);
    let al = logic8(c, 0);
    low8(&mut c.eax, al);
    cmp(c, c.ecx, c.edx);
    if zero(c) {
        return m.ret(c, 0);
    }
    c.ecx = logic(c, c.ecx & 0xffff);
    c.eax = c.ecx * 3;
    c.ecx = m.u32(OBJECTS)?;
    c.ecx = ld(m, c.ecx, 0x44)?;
    c.ecx = ld(m, c.ecx.wrapping_add(c.eax * 4), 8)?;
    c.eax = sext16(half(m, c.ecx, 0x12a)?);
    c.eax = add(c, c.eax, c.ecx);
    cmp(c, ld(m, c.eax, 0x68)?, c.edx);
    c.ecx = c.edx;
    if !zero(c) {
        cmp(c, m.u32(c.eax)?, c.edx);
        if !zero(c) {
            sub_flags(c, u32::from(half(m, c.eax, 6)?), c.edx, 16);
            if !zero(c) {
                c.ecx = ld(m, c.eax, 0x7c)?;
            }
        }
    }
    cmp(c, c.ecx, 0x0e00_00c2);
    let same = u32::from(zero(c));
    low8(&mut c.eax, same);
    m.ret(c, 0)
}

fn board_vehicle(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if logic(c, c.edi) == 0 {
        return m.ret(c, 0);
    }
    c.eax = m.u32(OBJECTS)?;
    c.ecx = ld(m, c.eax, 0x44)?;
    c.eax = c.esi;
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax * 3;
    c.eax = ld(m, c.ecx.wrapping_add(c.edx * 4), 8)?;
    c.eax = ld(m, c.eax, 0x14)?;
    cmp(c, c.eax, NONE);
    if zero(c) {
        return m.ret(c, 0);
    }
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.ecx = ld(m, c.ecx.wrapping_add(c.eax * 4), 8)?;
    sub_flags(c, u32::from(byte(m, c.ecx, 0xaa)?), 1, 8);
    if !zero(c) {
        return m.ret(c, 0);
    }
    c.ecx = m.u32(c.ecx)?;
    c.edx = m.u32(TAGS)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = ld(m, c.ecx.wrapping_add(c.edx), 8)?;
    c.edx = ld(m, c.ecx, 0x1c8)?;
    c.eax = logic(c, 0);
    logic(c, c.edx);
    if c.edx as i32 <= 0 {
        return m.ret(c, 0);
    }
    c.ecx = ld(m, c.ecx, 0x1cc)?;
    c.ecx = add(c, c.ecx, 4);
    loop {
        cmp(c, c.edi, m.u32(c.ecx)?);
        if zero(c) {
            break;
        }
        c.eax = count(c, c.eax, false);
        c.ecx = add(c, c.ecx, 0xb0);
        cmp(c, c.eax, c.edx);
        if c.eax as i32 >= c.edx as i32 {
            return m.ret(c, 0);
        }
    }
    push(c, m, c.esi)?;
    c.ecx = 0x1f;
    m.call(c, callee::BOARD_ACTION, 0x11_af8c)
}

fn board_vehicle_resume(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.ret(c, 0)
}

fn magic_melee(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(PLAYER_CONTROL)?;
    c.esp = sub(c, c.esp, 0x20);
    c.eax = logic(c, 0);
    c.ecx = at(c.edx, 0x0c);
    push(c, m, c.edi)?;
    loop {
        cmp(c, m.u32(c.ecx)?, NONE);
        if !zero(c) {
            break;
        }
        c.eax = count(c, c.eax, false);
        c.ecx = add(c, c.ecx, 4);
        cmp(c, c.eax, 4);
        if c.eax == 4 {
            return magic_melee_leave(c, m);
        }
    }
    cmp(c, c.eax, NONE);
    c.eax = ld(m, c.edx.wrapping_add(c.eax * 4), 0x0c)?;
    cmp(c, c.eax, NONE);
    let present = u32::from(!zero(c));
    low8(&mut c.ecx, present);
    if logic8(c, c.ecx) == 0 {
        return magic_melee_leave(c, m);
    }
    c.ecx = m.u32(PLAYERS)?;
    c.edx = ld(m, c.ecx, 0x44)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = imul(c, c.eax, 0x21c);
    c.eax = ld(m, c.eax.wrapping_add(c.edx), 0x2c)?;
    cmp(c, c.eax, NONE);
    if zero(c) {
        return magic_melee_leave(c, m);
    }
    c.ecx = logic(c, 0);
    for offset in (4..=0x1c).step_by(4) {
        set_local(c, m, offset, c.ecx)?;
    }
    c.edi = at(c.esp, 4);
    set_local(c, m, 0x20, c.ecx)?;
    set_local(c, m, 4, 0x1a)?;
    m.set_u16(at(c.esp, 8), c.ecx as u16)?;
    m.call(c, callee::PLAYER_ACTION, 0x11_b3db)
}

fn magic_melee_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x20);
    m.ret(c, 0)
}

fn magic_melee_resume(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    magic_melee_leave(c, m)
}

// ---- user_animation ----

fn user_animation(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 8);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    let bl = logic8(c, 0);
    low8(&mut c.ebx, bl);
    cmp(c, c.esi, NONE);
    let mut refused = zero(c);
    if !refused {
        cmp(c, c.eax, NONE);
        refused = zero(c);
    }
    if refused {
        c.esi = pop(c, m)?;
        return user_animation_refused(c, m);
    }
    push(c, m, c.ebp)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ebp = c.ecx * 3;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = ld(m, c.ecx, 0x44)?;
    c.ecx = m.u32(SIMULATION)?;
    push(c, m, c.edi)?;
    c.ebp = shl(c, c.ebp, 2);
    c.edi = ld(m, c.edx.wrapping_add(c.ebp), 8)?;
    low8(&mut c.edx, u32::from(byte(m, c.ecx, 0x80)?));
    m.set_u8(at(c.esp, 0x10), c.edx as u8)?;
    c.ecx = local(c, m, 0x10)?;
    c.edx = local(c, m, 0x28)?;
    push(c, m, c.ecx)?;
    c.ecx = local(c, m, 0x20)?;
    push(c, m, c.edx)?;
    push(c, m, c.ecx)?;
    push(c, m, c.esi)?;
    set_local(c, m, 0x24, c.edi)?;
    m.call(c, callee::SET_ANIMATION, 0x11_b57f)
}

fn user_animation_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, c.ebx);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 0x10)
}

fn user_animation_resume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x11_b57f => {
            if logic8(c, c.eax) == 0 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.esi = pop(c, m)?;
                return user_animation_refused(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = ld(m, c.edx, 0x44)?;
            c.eax = ld(m, c.eax.wrapping_add(c.ebp), 8)?;
            c.ebx = sext16(half(m, c.edi, 0x33e)?);
            c.ecx = ld(m, c.eax, 4)?;
            c.ecx >>= 1;
            c.ebx = add(c, c.ebx, c.edi);
            if logic8(c, c.ecx & 1) != 0 {
                return user_animation_blend(c, m);
            }
            let flags = logic(c, ld(m, c.eax, 4)? | 2);
            st(m, c.eax, 4, flags)?;
            c.eax = c.esi;
            m.call(c, callee::CONNECT_MAP, 0x11_b5b2)
        }
        0x11_b5b2 => {
            c.edi = c.esi;
            m.call(c, callee::DISCONNECT_MAP, 0x11_b5b9)
        }
        0x11_b5b9 => {
            c.edi = local(c, m, 0x14)?;
            user_animation_blend(c, m)
        }
        0x11_b5cf | 0x11_b5d8 => {
            c.eax = local(c, m, 0x24)?;
            let flags = logic8(c, u32::from(m.u8(c.ebx)?) | 0x11);
            m.set_u8(c.ebx, flags as u8)?;
            cmp(c, c.eax, NONE);
            st(m, c.ebx, 0x28, c.eax)?;
            if zero(c) {
                return user_animation_reset(c, m);
            }
            c.eax = c.esi;
            m.call(c, callee::DETACH, 0x11_b5f2)
        }
        0x11_b5f2 => {
            low8(&mut c.edx, u32::from(byte(m, c.edi, 0xc0)?));
            let dl = shr(c, c.edx & 0xff, 6, false);
            low8(&mut c.edx, dl);
            if logic8(c, c.edx & 1) != 0 {
                c.eax = c.esi;
                return m.call(c, callee::UNPARENT, 0x11_b607);
            }
            user_animation_place(c, m)
        }
        0x11_b607 => user_animation_place(c, m),
        0x11_b622 => {
            c.eax = m.u32(FORWARD)?;
            push(c, m, c.eax)?;
            m.call(c, callee::FACE, 0x11_b62d)
        }
        0x11_b62d => {
            c.eax = c.esi;
            m.call(c, callee::CONNECT_MAP, 0x11_b634)
        }
        0x11_b634 => {
            c.eax = m.u32(OBJECTS)?;
            c.ecx = ld(m, c.eax, 0x44)?;
            c.ebp = ld(m, c.ecx.wrapping_add(c.ebp), 8)?;
            c.edx = ld(m, c.ebp, 4)?;
            c.edx = logic(c, c.edx & 0xffff_ff7f);
            st(m, c.ebp, 4, c.edx)?;
            c.edx = shr(c, c.edx, 8, false);
            if logic8(c, c.edx & 1) == 0 {
                c.eax = m.u32(SIMULATION)?;
                if logic(c, c.eax) != 0 {
                    sub_flags(c, u32::from(m.u8(c.eax)?), 0, 8);
                    if !zero(c) {
                        push(c, m, 0)?;
                        push(c, m, c.esi)?;
                        return m.call(c, callee::PREDICT, 0x11_b66a);
                    }
                }
            }
            user_animation_disconnect(c, m)
        }
        0x11_b66a => user_animation_disconnect(c, m),
        0x11_b671 => user_animation_reset(c, m),
        0x11_b679 => {
            push(c, m, c.esi)?;
            m.call(c, callee::ACTIVATE, 0x11_b67f)
        }
        0x11_b67f => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.esi = pop(c, m)?;
            low8(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 8);
            m.ret(c, 0x10)
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

/// Starts or stops the position blend into the animation.
fn user_animation_blend(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, u32::from(byte(m, c.esp, 0x20)?));
    if logic8(c, c.eax) != 0 {
        push(c, m, 0x3e88_b439)?;
        return m.call(c, callee::INTERPOLATE, 0x11_b5cf);
    }
    c.eax = c.esi;
    m.call(c, callee::STOP_INTERPOLATION, 0x11_b5d8)
}

fn user_animation_place(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(UP)?;
    c.ecx = m.u32(LEFT)?;
    c.eax = m.u32(SCALE_VECTOR)?;
    push(c, m, 0)?;
    push(c, m, 0)?;
    push(c, m, c.esi)?;
    m.call(c, callee::PLACE, 0x11_b622)
}

fn user_animation_disconnect(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = c.esi;
    m.call(c, callee::DISCONNECT_MAP, 0x11_b671)
}

fn user_animation_reset(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.esi)?;
    low8(&mut c.edx, 1);
    m.call(c, callee::RESET_NODES, 0x11_b679)
}

// ---- start_action ----

fn start_action(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, 4)?;
    c.edx = m.u32(OBJECTS)?;
    c.edx = ld(m, c.edx, 0x44)?;
    c.esp = sub(c, c.esp, 0x0c);
    c.eax = logic(c, c.eax & 0xffff);
    push(c, m, c.ebx)?;
    c.eax *= 3;
    push(c, m, c.ebp)?;
    c.ebp = ld(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = sext16(half(m, c.ebp, 0x33e)?);
    push(c, m, c.esi)?;
    c.esi = sext16(half(m, c.ebp, 0x12a)?);
    c.eax = add(c, c.eax, c.ebp);
    c.esi = add(c, c.esi, c.ebp);
    cmp(c, c.ecx, 3);
    push(c, m, c.edi)?;
    if zero(c) {
        c.edi = at(c.eax, 0xbc);
        set_local(c, m, 0x10, c.edi)?;
    } else {
        c.edx = at(c.eax, 0x9c);
        set_local(c, m, 0x10, c.edx)?;
        c.edi = c.edx;
    }
    cmp(c, c.ecx, 1);
    c.edx = ANY_NAME;
    set_local(c, m, 0x18, c.edx)?;
    set_local(c, m, 0x14, c.edx)?;
    let mut melee = zero(c);
    if !melee {
        cmp(c, c.ecx, 3);
        melee = zero(c);
    }
    if melee {
        c.ecx = ld(m, c.eax, 0x98)?;
        set_local(c, m, 0x18, MELEE_NAME)?;
        set_local(c, m, 0x14, c.ecx)?;
    } else {
        cmp(c, c.ecx, 2);
        if zero(c) {
            cmp(c, ld(m, c.esi, 0x74)?, MELEE_NAME);
            if zero(c) {
                c.eax = ld(m, c.eax, 0x94)?;
                set_local(c, m, 0x18, c.eax)?;
                set_local(c, m, 0x14, c.edx)?;
            }
        }
    }
    c.eax = m.u32(c.edi)?;
    cmp(c, c.eax, NONE);
    low8(&mut c.ebx, 1);
    if !zero(c) {
        sub_flags(c, u32::from(half(m, c.edi, 6)?), 0xffff, 16);
        if !zero(c) {
            c.edx = m.u32(TAGS)?;
            c.ecx = ld(m, c.edi, 4)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.eax = ld(m, c.eax.wrapping_add(c.edx), 8)?;
            push(c, m, c.ecx)?;
            c.edx = c.eax;
            return m.call(c, callee::GRAPH_ENTRY, 0x11_3f53);
        }
    }
    start_action_overlay(c, m)
}

fn start_action_overlay(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = local(c, m, 0x14)?;
    c.ecx = local(c, m, 0x18)?;
    push(c, m, 0x803f)?;
    push(c, m, c.edi)?;
    c.edi = local(c, m, 0x2c)?;
    m.call(c, callee::PLAY_OVERLAY, 0x11_3f74)
}

fn start_action_resume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x11_3f53 => {
            low8(&mut c.ebx, u32::from(byte(m, c.eax, 0x18)?));
            let bl = !((c.ebx & 0xff) >> 1) & 1;
            let bl = logic8(c, bl);
            low8(&mut c.ebx, bl);
            start_action_overlay(c, m)
        }
        0x11_3f74 => {
            if logic8(c, c.eax) != 0 {
                load(c, m, 0, at(c.esp, 0x28))?;
                comiss(c, 0x11_3f7e, 0, m.u32(EPSILON)?)?;
                if not_above(c) || logic8(c, c.ebx) == 0 {
                    return start_action_succeeded(c, m, 0x2c, false);
                }
                c.esi = local(c, m, 0x10)?;
                return m.call(c, callee::BLENDING, 0x11_3f94);
            }
            c.edi = local(c, m, 0x20)?;
            c.edx = at(c.esp, 0x20);
            c.esi = at(c.esp, 0x18);
            c.eax = c.edi;
            m.call(c, callee::DEFAULT_NAME, 0x11_3fd3)
        }
        0x11_3f94 => {
            if logic8(c, c.eax) == 0 {
                return start_action_succeeded(c, m, 0x2c, false);
            }
            c.edx = local(c, m, 0x28)?;
            c.esi = local(c, m, 0x20)?;
            push(c, m, c.edx)?;
            m.call(c, callee::INTERPOLATE, 0x11_3fa6)
        }
        0x11_3fa6 => start_action_succeeded(c, m, 0x2c, false),
        0x11_3fd3 => {
            if logic8(c, c.eax) != 0 {
                c.edx = local(c, m, 0x20)?;
                cmp(c, c.edx, local(c, m, 0x24)?);
                if zero(c) {
                    return start_action_succeeded(c, m, 0x2c, true);
                }
            }
            c.edx = local(c, m, 0x28)?;
            c.eax = local(c, m, 0x24)?;
            push(c, m, 0)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            for _ in 0..3 {
                push(c, m, ANY_NAME)?;
            }
            push(c, m, c.edi)?;
            c.eax = logic(c, 0);
            m.call(c, callee::SET_STATE, 0x11_4004)
        }
        0x11_4004 => {
            if logic8(c, c.eax) != 0 {
                return start_action_succeeded(c, m, 0x2c, true);
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            let al = logic8(c, 0);
            low8(&mut c.eax, al);
            start_action_leave(c, m)
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

/// Stores the channel, or the animation block, to the out argument.
fn start_action_succeeded(c: &mut CpuAbi, m: &mut Guest, out: u32, block: bool) -> Step {
    c.eax = local(c, m, out)?;
    if logic(c, c.eax) != 0 {
        if block {
            c.ecx = sext16(half(m, c.ebp, 0x12a)?);
            c.ecx = add(c, c.ecx, c.ebp);
        } else {
            c.ecx = local(c, m, 0x10)?;
        }
        m.set_u32(c.eax, c.ecx)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, 1);
    start_action_leave(c, m)
}

fn start_action_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x0c);
    m.ret(c, 0x10)
}

// ---- process_ik ----

fn process_ik(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, 4)?;
    c.esp = sub(c, c.esp, 0x104);
    cmp(c, c.eax, NONE);
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x120)?;
    if zero(c) {
        return process_ik_leave(c, m);
    }
    cmp(c, local(c, m, 0x110)?, NONE);
    if zero(c) {
        return process_ik_leave(c, m);
    }
    load(c, m, 0, at(c.esp, 0x118))?;
    comiss(c, 0x11_39b2, 0, m.u32(EPSILON)?)?;
    if not_above(c) {
        return process_ik_leave(c, m);
    }
    push(c, m, c.ebx)?;
    c.ebx = m.u32(TAGS)?;
    push(c, m, c.esi)?;
    c.esi = local(c, m, 0x124)?;
    c.ecx = ld(m, c.esi, 0x68)?;
    c.ecx = logic(c, c.ecx & 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    c.ecx = ld(m, c.ecx.wrapping_add(c.ebx), 8)?;
    if logic(c, c.ecx) == 0 {
        return process_ik_done(c, m);
    }
    c.ecx = sext16(half(m, c.ecx, 0x0c)?);
    if logic(c, c.ecx) == 0 {
        return process_ik_done(c, m);
    }
    c.eax = logic(c, c.eax & 0xffff);
    c.edx = c.eax * 3;
    c.eax = m.u32(OBJECTS)?;
    c.ecx = ld(m, c.eax, 0x44)?;
    c.edx = ld(m, c.ecx.wrapping_add(c.edx * 4), 8)?;
    c.eax = m.u32(c.edx)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ecx = ld(m, c.eax.wrapping_add(c.ebx), 8)?;
    c.edx = ld(m, c.ecx, 0x38)?;
    c.edx = logic(c, c.edx & 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.eax = ld(m, c.edx.wrapping_add(c.ebx), 8)?;
    push(c, m, c.edi)?;
    c.ecx = c.esi;
    set_local(c, m, 0x10, c.eax)?;
    m.call(c, callee::NODE_COUNT, 0x11_3a30)
}

fn process_ik_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    process_ik_leave(c, m)
}

fn process_ik_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x104);
    m.ret(c, 0x20)
}

/// One step of the walk over the graph's IK points.
fn process_ik_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, u32::from(byte(m, c.esp, 0x120)?));
    c.ecx = ld(m, c.esi, 0x70)?;
    let weapon = logic8(c, c.eax) == 0;
    c.eax = ld(m, c.esi, 0x68)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ebx = ld(m, c.eax.wrapping_add(c.ebx), 8)?;
    st(m, c.ebp, 0x0c, c.ecx)?;
    c.edx = ld(m, c.esi, 0x74)?;
    c.esi = c.ebp;
    st(m, c.ebp, 0x10, c.edx)?;
    if weapon {
        m.call(c, callee::NEXT_WEAPON_IK, 0x11_3abb)
    } else {
        m.call(c, callee::NEXT_IK, 0x11_3a9d)
    }
}

fn process_ik_again(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = local(c, m, 0x128)?;
    c.ebx = m.u32(TAGS)?;
    process_ik_next(c, m)
}

fn process_ik_resume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x11_3a30 => {
            c.ecx = c.eax;
            c.ecx = add(c, c.ecx, 0x1f);
            c.ecx = shr(c, c.ecx, 5, true);
            c.ecx = shl(c, c.ecx, 2);
            c.edx = c.ecx;
            c.ecx = shr(c, c.ecx, 2, false);
            c.eax = logic(c, 0);
            c.edi = at(c.esp, 0x14);
            let step = if c.eflags & 0x400 != 0 {
                4u32.wrapping_neg()
            } else {
                4
            };
            while c.ecx != 0 {
                m.set_u32(c.edi, c.eax)?;
                c.edi = at(c.edi, step);
                c.ecx -= 1;
            }
            c.ecx = c.edx;
            c.ecx = logic(c, c.ecx & 3);
            c.edi = local(c, m, 0x124)?;
            process_ik_next(c, m)
        }
        0x11_3a9d | 0x11_3abb => {
            if logic8(c, c.eax) == 0 {
                c.edi = pop(c, m)?;
                return process_ik_done(c, m);
            }
            for offset in [4, 0] {
                c.eax = ld(m, c.ebp, offset)?;
                cmp(c, c.eax, NONE);
                if zero(c) || logic(c, c.eax) == 0 {
                    return process_ik_again(c, m);
                }
            }
            push(c, m, 1)?;
            push(c, m, c.eax)?;
            c.eax = local(c, m, 0x120)?;
            push(c, m, c.eax)?;
            let cl = logic8(c, 0);
            low8(&mut c.ecx, cl);
            c.ebx = at(c.esp, 0x40);
            m.call(c, callee::MARKERS, 0x11_3af5)
        }
        0x11_3af5 => {
            logic16(c, c.eax);
            if zero(c) {
                return process_ik_again(c, m);
            }
            c.eax = sext16(half(m, c.esp, 0x34)?);
            c.ecx = c.eax;
            c.ecx = logic(c, c.ecx & 0x1f);
            c.edx = 1;
            c.edx = shl(c, c.edx, c.ecx);
            c.eax = shr(c, c.eax, 5, true);
            let set = ld(m, c.esp.wrapping_add(c.eax.wrapping_mul(4)), 0x14)?;
            if logic(c, set & c.edx) != 0 {
                return process_ik_again(c, m);
            }
            c.eax = ld(m, c.ebp, 4)?;
            push(c, m, 1)?;
            push(c, m, c.eax)?;
            c.eax = local(c, m, 0x124)?;
            push(c, m, c.eax)?;
            let cl = logic8(c, 0);
            low8(&mut c.ecx, cl);
            c.ebx = at(c.esp, 0xb0);
            m.call(c, callee::MARKERS, 0x11_3b38)
        }
        0x11_3b38 => {
            logic16(c, c.eax);
            if zero(c) {
                return process_ik_again(c, m);
            }
            c.ecx = local(c, m, 0x130)?;
            c.esi = sext16(half(m, c.esp, 0x34)?);
            c.ebx = local(c, m, 0x134)?;
            push(c, m, c.ecx)?;
            c.ecx = local(c, m, 0x14)?;
            push(c, m, c.edi)?;
            c.edx = at(c.esp, 0xe4);
            push(c, m, c.edx)?;
            c.eax = at(c.esp, 0x44);
            push(c, m, c.eax)?;
            c.eax = ld(m, c.ecx, 4)?;
            m.call(c, callee::APPLY_IK, 0x11_3b6f)
        }
        0x11_3b6f => {
            c.ecx = sext16(half(m, c.esp, 0x34)?);
            c.edx = c.ecx;
            c.edx = shr(c, c.edx, 5, true);
            c.eax = c.esp.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(0x14);
            c.ecx = logic(c, c.ecx & 0x1f);
            c.edx = 1;
            c.edx = shl(c, c.edx, c.ecx);
            let set = logic(c, m.u32(c.eax)? | c.edx);
            m.set_u32(c.eax, set)?;
            process_ik_again(c, m)
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

// ---- player_melee_damage ----

fn player_melee_damage(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xf8);
    c.ecx = m.u32(OBJECTS)?;
    c.edx = ld(m, c.ecx, 0x44)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    c.ebp = local(c, m, 0x10c)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.edi = local(c, m, 0x10c)?;
    c.eax = c.edi;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax *= 3;
    c.esi = ld(m, c.edx.wrapping_add(c.eax * 4), 8)?;
    c.eax = local(c, m, 0x110)?;
    push(c, m, c.eax)?;
    c.edx = at(c.esp, 0x14);
    m.set_u16(at(c.esp, 0x90), 0xffff)?;
    m.call(c, callee::DAMAGE_PACKET, 0x0c_fcda)
}

fn player_melee_damage_resume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0c_fcda => {
            c.ebx = local(c, m, 0x14)?;
            low8(&mut c.ecx, u32::from(byte(m, c.ebp, 0x18)?));
            m.set_u8(at(c.esp, 0x94), c.ecx as u8)?;
            set_local(c, m, 0x28, c.edi)?;
            c.ebx = logic(c, c.ebx | 1);
            set_local(c, m, 0x14, c.ebx)?;
            c.edx = ld(m, c.esi, 0x28)?;
            c.ecx = at(c.esp, 0x18);
            set_local(c, m, 0x2c, c.edx)?;
            c.eax = ld(m, c.esi, 0x2c)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edi)?;
            set_local(c, m, 0x38, c.eax)?;
            m.call(c, callee::DAMAGE_OWNER, 0x0c_fd0c)
        }
        0x0c_fd0c => {
            push(c, m, 1)?;
            push(c, m, 0x0400_0095)?;
            push(c, m, c.edi)?;
            let cl = logic8(c, 0);
            low8(&mut c.ecx, cl);
            c.ebx = at(c.esp, 0xa4);
            m.call(c, callee::MARKERS, 0x0c_fd22)
        }
        0x0c_fd22 => {
            c.edx = local(c, m, 0xf8)?;
            c.eax = local(c, m, 0xfc)?;
            c.ecx = local(c, m, 0x100)?;
            set_local(c, m, 0x34, c.edx)?;
            set_local(c, m, 0x38, c.eax)?;
            set_local(c, m, 0x3c, c.ecx)?;
            c.edx = at(c.esi, 0x30);
            c.eax = m.u32(c.edx)?;
            set_local(c, m, 0x40, c.eax)?;
            c.ecx = ld(m, c.edx, 4)?;
            set_local(c, m, 0x44, c.ecx)?;
            c.edx = ld(m, c.edx, 8)?;
            load(c, m, 0, at(c.ebp, 0x14))?;
            c.eax = at(c.esi, 0x168);
            set_local(c, m, 0x48, c.edx)?;
            c.ecx = c.eax;
            c.edx = m.u32(c.ecx)?;
            set_local(c, m, 0x4c, c.edx)?;
            c.edx = ld(m, c.ecx, 4)?;
            set_local(c, m, 0x50, c.edx)?;
            c.ecx = ld(m, c.ecx, 8)?;
            set_local(c, m, 0x54, c.ecx)?;
            c.edx = m.u32(c.eax)?;
            set_local(c, m, 0x58, c.edx)?;
            c.ecx = ld(m, c.eax, 4)?;
            set_local(c, m, 0x5c, c.ecx)?;
            c.edx = ld(m, c.eax, 8)?;
            low16(&mut c.eax, u32::from(half(m, c.ebp, 0x10)?));
            m.set_u16(at(c.esp, 0x8c), c.eax as u16)?;
            c.eax = m.u32(c.ebp)?;
            cmp(c, c.eax, NONE);
            set_local(c, m, 0x60, c.edx)?;
            set_local(c, m, 0x64, low(c, 0))?;
            if zero(c) {
                c.eax = ld(m, c.ebp, 4)?;
                cmp(c, c.eax, NONE);
                if zero(c) {
                    return player_melee_damage_finish(c, m);
                }
                c.edx = ld(m, c.ebp, 0x0c)?;
                push(c, m, c.edx)?;
                c.ecx = at(c.esp, 0x14);
                push(c, m, c.ecx)?;
                push(c, m, c.eax)?;
                c.eax = ld(m, c.ebp, 8)?;
                return m.call(c, callee::BREAK_PANE, 0x0c_fe2a);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = ld(m, c.ecx, 0x44)?;
            c.ecx = c.eax;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx *= 3;
            c.ecx = ld(m, c.edx.wrapping_add(c.ecx * 4), 8)?;
            sub_flags(c, u32::from(byte(m, c.ecx, 0xaa)?), 7, 8);
            if zero(c) {
                c.ecx = c.eax;
                c.ecx = logic(c, c.ecx & 0xffff);
                c.ecx *= 3;
                c.edx = ld(m, c.edx.wrapping_add(c.ecx * 4), 8)?;
                if logic8(c, u32::from(byte(m, c.edx, 0x1cc)?) & 0x20) != 0 {
                    load(c, m, 0, UNIT_SCALE)?;
                    c.edi = c.eax;
                    return m.call(c, callee::MELEE_RELEASE, 0x0c_fdf1);
                }
            }
            player_melee_damage_object(c, m)
        }
        0x0c_fdf1 => {
            c.edi = local(c, m, 0x10c)?;
            player_melee_damage_object(c, m)
        }
        0x0c_fe0e | 0x0c_fe2a => player_melee_damage_finish(c, m),
        0x0c_fe33 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0xf8);
            m.ret(c, 0x0c)
        }
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

fn player_melee_damage_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.ebp)?;
    push(c, m, 0)?;
    for _ in 0..3 {
        push(c, m, NONE)?;
    }
    push(c, m, c.eax)?;
    c.ecx = at(c.esp, 0x24);
    push(c, m, c.ecx)?;
    m.call(c, callee::DAMAGE_OBJECT, 0x0c_fe0e)
}

fn player_melee_damage_finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, 0)?;
    c.eax = c.edi;
    m.call(c, callee::MELEE_FINISHED, 0x0c_fe33)
}

// ---- ai_melee ----

/// Where the chosen damage effect waits.
const EFFECT: u32 = 0x0c;

fn ai_melee(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(GAME_OPTIONS)?;
    low8(&mut c.ecx, u32::from(byte(m, c.eax, 0x0c)?));
    c.esp = sub(c, c.esp, 0x104);
    sub_flags(c, c.ecx, 4, 8);
    if zero(c) {
        c.esp = add(c, c.esp, 0x104);
        return m.ret(c, 4);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = ld(m, c.ecx, 0x44)?;
    c.ecx = m.u32(TAGS)?;
    push(c, m, c.ebx)?;
    c.eax = c.edi;
    c.eax = logic(c, c.eax & 0xffff);
    c.ebx = c.eax * 3;
    c.ebx = shl(c, c.ebx, 2);
    push(c, m, c.ebp)?;
    c.ebp = ld(m, c.ebx.wrapping_add(c.edx), 8)?;
    c.eax = m.u32(c.ebp)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ecx = ld(m, c.eax.wrapping_add(c.ecx), 8)?;
    c.eax = sext16(half(m, c.esp, 0x110)?);
    c.eax = count(c, c.eax, true);
    push(c, m, c.esi)?;
    set_local(c, m, 0x1c, c.ecx)?;
    if zero(c) {
        c.ecx = ld(m, c.ecx, 0x180)?;
        set_local(c, m, EFFECT, c.ecx)?;
        return ai_melee_strike(c, m);
    }
    c.eax = count(c, c.eax, true);
    if zero(c) {
        c.eax = ld(m, c.ecx, 0x188)?;
        set_local(c, m, EFFECT, c.eax)?;
        return ai_melee_strike(c, m);
    }
    c.esi = ld(m, c.ebp, 0x12c)?;
    cmp(c, c.esi, NONE);
    c.edx = ld(m, c.ecx, 0x168)?;
    set_local(c, m, EFFECT, c.edx)?;
    if zero(c) {
        return ai_melee_weapon(c, m);
    }
    m.call(c, callee::ACTOR_DEFINITION, 0x0c_f0bd)
}

/// The effect a carried or mounted weapon puts in place of the unit's.
fn ai_melee_weapon(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = ld(m, c.ebp, 0x14)?;
    cmp(c, c.eax, NONE);
    if !zero(c) {
        low16(&mut c.edx, u32::from(half(m, c.ebp, 0x1fc)?));
        sub_flags(c, c.edx, 0xffff, 16);
        if !zero(c) {
            c.esi = m.u32(OBJECTS)?;
            c.esi = ld(m, c.esi, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax *= 3;
            c.eax = ld(m, c.esi.wrapping_add(c.eax * 4), 8)?;
            c.eax = m.u32(c.eax)?;
            c.esi = m.u32(TAGS)?;
            c.edx = sext16(c.edx as u16);
            c.edx = imul(c, c.edx, 0xb0);
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.eax = ld(m, c.eax.wrapping_add(c.esi), 8)?;
            c.eax = ld(m, c.eax, 0x1cc)?;
            c.edx = m.u32(c.edx.wrapping_add(c.eax))?;
            c.edx = shr(c, c.edx, 0x0b, false);
            if logic8(c, c.edx & 1) != 0 {
                c.eax = ld(m, c.ecx, 0x170)?;
                set_local(c, m, EFFECT, c.eax)?;
            }
            return ai_melee_strike(c, m);
        }
    }
    c.ecx = m.u32(OBJECTS)?;
    c.esi = ld(m, c.ecx, 0x44)?;
    c.edx = ld(m, c.esi.wrapping_add(c.ebx), 8)?;
    low16(&mut c.ecx, byte(m, c.edx, 0x212)? as i8 as u32);
    c.eax = c.edi;
    m.call(c, callee::WEAPON_OBJECT, 0x0c_f154)
}

/// Builds the blow's point and strikes with the effect.
fn ai_melee_strike(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = local(c, m, EFFECT)?;
    c.esi = logic(c, NONE);
    cmp(c, c.eax, c.esi);
    if zero(c) {
        return ai_melee_leave(c, m);
    }
    c.edx = at(c.ebp, 0x70);
    c.eax = m.u32(c.edx)?;
    c.ecx = ld(m, c.edx, 4)?;
    c.edx = ld(m, c.edx, 8)?;
    set_local(c, m, 0x20, c.eax)?;
    c.eax = sext16(half(m, c.esp, 0x114)?);
    c.eax = sub(c, c.eax, 0);
    set_local(c, m, 0x24, c.ecx)?;
    set_local(c, m, 0x28, c.edx)?;
    if zero(c) {
        push(c, m, 1)?;
        push(c, m, 0x0500_000a)?;
        push(c, m, c.edi)?;
        let cl = logic8(c, 0);
        low8(&mut c.ecx, cl);
        c.ebx = at(c.esp, 0x38);
        return m.call(c, callee::MARKERS, 0x0c_f251);
    }
    c.eax = count(c, c.eax, true);
    if !zero(c) {
        return ai_melee_from_body(c, m);
    }
    c.esi = at(c.esp, 0x10);
    c.eax = c.edi;
    m.call(c, callee::POSITION, 0x0c_f1ee)
}

fn ai_melee_from_body(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = at(c.ebp, 0x30);
    c.edx = m.u32(c.ecx)?;
    c.eax = ld(m, c.ecx, 4)?;
    c.ecx = ld(m, c.ecx, 8)?;
    set_local(c, m, 0x10, c.edx)?;
    set_local(c, m, 0x14, c.eax)?;
    set_local(c, m, 0x18, c.ecx)?;
    ai_melee_packet(c, m)
}

fn ai_melee_packet(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = local(c, m, EFFECT)?;
    push(c, m, c.edx)?;
    c.edx = at(c.esp, 0x30);
    m.set_u16(at(c.esp, 0xac), 0xffff)?;
    m.call(c, callee::DAMAGE_PACKET, 0x0c_f300)
}

fn ai_melee_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x104);
    m.ret(c, 4)
}

fn ai_melee_resume(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0c_f0bd => {
            if logic(c, c.eax) != 0 {
                c.eax = ld(m, c.eax, 0xc8)?;
                cmp(c, c.eax, NONE);
                if !zero(c) {
                    set_local(c, m, EFFECT, c.eax)?;
                }
            }
            c.ecx = local(c, m, 0x1c)?;
            ai_melee_weapon(c, m)
        }
        0x0c_f154 => {
            cmp(c, c.eax, NONE);
            if !zero(c) {
                c.eax = logic(c, c.eax & 0xffff);
                c.eax *= 3;
                c.ecx = ld(m, c.esi.wrapping_add(c.eax * 4), 8)?;
                c.edx = m.u32(c.ecx)?;
                c.eax = m.u32(TAGS)?;
                c.edx = logic(c, c.edx & 0xffff);
                c.edx = shl(c, c.edx, 4);
                c.eax = ld(m, c.edx.wrapping_add(c.eax), 8)?;
                c.ecx = ld(m, c.eax, 0x12c)?;
                c.ecx = shr(c, c.ecx, 0x0f, false);
                if logic8(c, c.ecx & 1) != 0 {
                    c.edx = ld(m, c.eax, 0x190)?;
                    set_local(c, m, EFFECT, c.edx)?;
                }
            }
            ai_melee_strike(c, m)
        }
        0x0c_f1ee => {
            c.eax = m.u32(UP)?;
            load(c, m, 0, RAISE)?;
            for (axis, scale_at, add_at) in [
                (0, 0x0c_f1ff, 0x0c_f203),
                (1, 0x0c_f214, 0x0c_f218),
                (2, 0x0c_f229, 0x0c_f22d),
            ] {
                load(c, m, 1, at(c.eax, 4 * axis))?;
                let scale = low(c, 0);
                ss(c, scale_at, SseOp::MulSs, 1, scale)?;
                let position = local(c, m, 0x10 + 4 * axis)?;
                ss(c, add_at, SseOp::AddSs, 1, position)?;
                set_local(c, m, 0x10 + 4 * axis, low(c, 1))?;
            }
            ai_melee_packet(c, m)
        }
        0x0c_f251 => {
            sub_flags(c, c.eax, 1, 16);
            if !zero(c) {
                return ai_melee_from_body(c, m);
            }
            c.eax = local(c, m, 0x8c)?;
            c.ecx = local(c, m, 0x90)?;
            c.edx = local(c, m, 0x94)?;
            set_local(c, m, 0x10, c.eax)?;
            c.eax = local(c, m, 0x68)?;
            set_local(c, m, 0x20, c.eax)?;
            c.eax = at(c.esp, 0xb4);
            push(c, m, c.eax)?;
            set_local(c, m, 0x18, c.ecx)?;
            c.ecx = local(c, m, 0x70)?;
            set_local(c, m, 0x1c, c.edx)?;
            c.edx = local(c, m, 0x74)?;
            m.set_u16(at(c.esp, 0xdc), c.esi as u16)?;
            push(c, m, c.edi)?;
            set_local(c, m, 0x2c, c.ecx)?;
            set_local(c, m, 0x30, c.edx)?;
            c.esi = at(c.ebp, 0x30);
            push(c, m, 0x3480_000f)?;
            c.edx = logic(c, NONE);
            c.ecx = at(c.esp, 0x1c);
            c.eax = c.esi;
            m.call(c, callee::SWEEP, 0x0c_f2b7)
        }
        0x0c_f2b7 => {
            if logic8(c, c.eax) != 0 {
                c.ecx = m.u32(c.esi)?;
                c.edx = ld(m, c.esi, 4)?;
                c.eax = ld(m, c.esi, 8)?;
                set_local(c, m, 0x10, c.ecx)?;
                set_local(c, m, 0x14, c.edx)?;
                set_local(c, m, 0x18, c.eax)?;
            }
            ai_melee_packet(c, m)
        }
        0x0c_f300 => {
            c.eax = at(c.esp, 0x48);
            c.ecx = c.edi;
            m.call(c, callee::DIRECTION, 0x0c_f30b)
        }
        0x0c_f30b => {
            c.eax = at(c.esp, 0x34);
            push(c, m, c.eax)?;
            push(c, m, c.edi)?;
            m.call(c, callee::DAMAGE_OWNER, 0x0c_f316)
        }
        0x0c_f316 => {
            c.ecx = local(c, m, 0x10)?;
            c.edx = local(c, m, 0x14)?;
            c.eax = local(c, m, 0x18)?;
            set_local(c, m, 0x50, c.ecx)?;
            c.ebp = add(c, c.ebp, 0x30);
            c.ecx = m.u32(c.ebp)?;
            set_local(c, m, 0x54, c.edx)?;
            c.edx = ld(m, c.ebp, 4)?;
            set_local(c, m, 0x5c, c.ecx)?;
            c.ecx = local(c, m, 0x20)?;
            set_local(c, m, 0x58, c.eax)?;
            c.eax = ld(m, c.ebp, 8)?;
            set_local(c, m, 0x98, c.ecx)?;
            set_local(c, m, 0x60, c.edx)?;
            c.edx = local(c, m, 0x24)?;
            set_local(c, m, 0x64, c.eax)?;
            c.eax = local(c, m, 0x28)?;
            push(c, m, c.edi)?;
            c.ecx = at(c.esp, 0x30);
            push(c, m, c.ecx)?;
            m.set_u8(at(c.esp, 0xb8), 3)?;
            set_local(c, m, 0x4c, c.edi)?;
            set_local(c, m, 0xa4, c.edx)?;
            set_local(c, m, 0xa8, c.eax)?;
            m.call(c, callee::MELEE_HIT, 0x0c_f37e)
        }
        0x0c_f37e => {
            cmp(c, c.eax, NONE);
            if zero(c) {
                return ai_melee_sound(c, m);
            }
            c.edx = at(c.esp, 0x1c);
            push(c, m, c.edx)?;
            m.call(c, callee::EFFECT_MATERIAL, 0x0c_f38d)
        }
        0x0c_f38d => {
            let material = m.u16(c.eax)?;
            low16(&mut c.eax, u32::from(material));
            m.set_u16(at(c.esp, 0xa8), c.eax as u16)?;
            ai_melee_sound(c, m)
        }
        0x0c_f3a5 => {
            if logic(c, c.eax) == 0 {
                return ai_melee_leave(c, m);
            }
            c.ecx = m.u32(UP)?;
            c.eax = local(c, m, EFFECT)?;
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x14);
            push(c, m, c.edx)?;
            push(c, m, c.esi)?;
            push(c, m, c.eax)?;
            push(c, m, c.edi)?;
            m.call(c, callee::MELEE_SOUND, 0x0c_f3c1)
        }
        0x0c_f3c1 => ai_melee_leave(c, m),
        _ => unreachable!("no resume at {pc:#x}"),
    }
}

fn ai_melee_sound(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = local(c, m, 0xa8)?;
    push(c, m, c.esi)?;
    m.call(c, callee::MATERIAL_SOUND, 0x0c_f3a5)
}
