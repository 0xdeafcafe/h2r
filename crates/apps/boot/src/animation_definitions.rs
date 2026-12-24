//! Retail's animation graph definition queries (`animation_definitions`):
//! key, node and transition searches, the graph and animation lookup, the IK
//! point walk, root offset accumulation and the sound precache walks.
//! Registers, flags, stack spills and guest memory are left as retail leaves
//! them; a callee stays one guest call. A site binds only the whole retail
//! body, by length and hash.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

#[cfg(test)]
mod tests;

pub(crate) const FEATURE: &str = "host:animation_definition";
pub(crate) const NAME: &str = "Animation definition";

/// The tag instances, 16 bytes each, `+8` the definition.
const TAGS: u32 = 0x4e_3b44;
/// The `mode` string id that always ends a precache walk's lookups.
const ANY: u32 = 0x0300_00d9;
const NONE: u32 = u32::MAX;

const GRAPH_ANIMATION: u32 = 0x1d_aea0;
const ANIMATION_VIEW: u32 = 0x1d_db40;
const SEARCH: u32 = 0x1d_d560;
const SOUND_REQUEST: u32 = 0x12_36f0;
const PRECACHE_GRAPH_SOUNDS: u32 = 0x1d_dab0;
const PRECACHE_WEAPON_TYPE: u32 = 0x1d_db90;
const PRECACHE_LOCAL: u32 = 0x1d_dc70;

type Exit = Result<TransferAbi, GuestFault>;
type Run = fn(&mut CpuAbi, &mut Guest) -> Exit;
type Resume = fn(&mut CpuAbi, &mut Guest, u32) -> Exit;

#[derive(Clone, Copy)]
struct Site {
    entry: u32,
    len: u32,
    /// FNV-1a of the retail body.
    hash: u32,
    run: Run,
    resume: Option<(&'static [u32], Resume)>,
    target_list: &'static [u32],
}

const fn site(entry: u32, len: u32, hash: u32, run: Run) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resume: None,
        target_list: &[],
    }
}

impl Site {
    const fn calling(
        mut self,
        targets: &'static [u32],
        resumes: &'static [u32],
        resume: Resume,
    ) -> Self {
        self.target_list = targets;
        self.resume = Some((resumes, resume));
        self
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x1dacb0, 248, 0x2590_7fa2, xaxis_offsets)
        .calling(&[GRAPH_ANIMATION, ANIMATION_VIEW], &[0x1dacd3, 0x1dacf0], xaxis_offsets_resume),
    site(0x1dadb0, 43, 0x0b24_1eda, first_key_of_type),
    site(0x1dae20, 39, 0xbf35_e5c0, primary_key_frame),
    site(0x1dae50, 39, 0x485e_7d3d, secondary_key_frame),
    site(0x1dae80, 17, 0x60a5_9485, sound_reference),
    site(0x1db070, 167, 0xad56_3b41, find_transition),
    site(0x1dcf20, 126, 0x7f07_2525, next_mode_ik_point).calling(&[SEARCH], &[0x1dcf5e], next_mode_ik_point_resume),
    site(0x1dd490, 38, 0x5a5d_8fc8, node_with_flags),
    site(0x1dd5d0, 88, 0xd412_0063, top_of_variation_chain)
        .calling(&[GRAPH_ANIMATION], &[0x1dd5ed, 0x1dd603], top_of_variation_chain_resume),
    site(0x1dd7a0, 25, 0xfd10_0705, clear_iterator),
    site(0x1dd880, 108, 0x8818_087b, graph_and_animation),
    site(0x1ddab0, 56, 0xdc76_8c1b, precache_graph_sounds)
        .calling(&[SOUND_REQUEST], &[0x1ddad7], precache_graph_sounds_resume),
    site(0x1ddaf0, 78, 0x05c0_b16d, precache_all)
        .calling(&[PRECACHE_GRAPH_SOUNDS], &[0x1ddaf9, 0x1ddb2f], precache_all_resume),
    site(0x1ddb90, 222, 0xa469_541c, precache_weapon_type)
        .calling(&[SEARCH, SOUND_REQUEST], &[0x1ddbb5, 0x1ddbcd, 0x1ddbe6, 0x1ddc20, 0x1ddc60], precache_weapon_type_resume),
    site(0x1ddc70, 131, 0x2b6b_6115, precache_local)
        .calling(&[PRECACHE_WEAPON_TYPE], &[0x1ddc96, 0x1ddcac, 0x1ddcbe, 0x1ddcd4, 0x1ddcee], precache_local_resume),
    site(0x1ddd00, 153, 0x3099_a0d5, precache_lists)
        .calling(&[PRECACHE_LOCAL], &[0x1ddd30, 0x1ddd7f], precache_lists_resume),
];

// Instruction effects. An undefined flag reads clear.

const CF: u32 = 1;
const PF: u32 = 4;
const AF: u32 = 0x10;
const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;

fn test8(cpu: &mut CpuAbi, v: u32) -> bool {
    logic_flags(cpu, v as i8 as u32);
    v as u8 != 0
}

fn test32(cpu: &mut CpuAbi, v: u32) -> i32 {
    logic_flags(cpu, v);
    v as i32
}

fn zero(cpu: &mut CpuAbi) -> u32 {
    logic_flags(cpu, 0);
    0
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `cmp`, answering the signed `a < b`.
fn below(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < b as i32
}

/// `cmp` of the low `bits`, answering equality.
fn same(cpu: &mut CpuAbi, a: u32, b: u32, bits: u32) -> bool {
    sub_flags(cpu, a, b, bits);
    a << (32 - bits) == b << (32 - bits)
}

fn keeping_carry(cpu: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (value, defined) = (cpu.eflags & CF, cpu.eflags_defined & CF);
    op(cpu);
    cpu.eflags = cpu.eflags & !CF | value;
    cpu.eflags_defined = cpu.eflags_defined & !CF | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// The flags of a shift by more than one: AF and OF undefined.
fn shifted(cpu: &mut CpuAbi, result: u32, carry: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags = cpu.eflags & !(CF | OF) | carry & 1;
    cpu.eflags_defined = (cpu.eflags_defined | CF) & !(AF | OF);
    result
}

fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    shifted(cpu, a << count, a >> (32 - count))
}

/// `imul r32, r32, imm`.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let over = i64::from(wide as i32) != wide;
    cpu.eflags = cpu.eflags & !(CF | PF | AF | ZF | SF | OF) | if over { CF | OF } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined | CF | OF) & !(PF | AF | ZF | SF);
    wide as u32
}

/// MOVSS replaces the low lane and clears the high lanes before ADDSS.
/// A trap leaves the loaded value in XMM0 and the accumulator untouched.
fn addss(cpu: &mut CpuAbi, accumulated: u32) -> Option<u32> {
    let args = [u128::from_le_bytes(cpu.xmm[0]), accumulated.into()];
    let sum = ir::interp::sse_op(&mut cpu.mxcsr, ir::SseOp::AddSs, &args).ok()?;
    cpu.xmm[0] = sum.to_le_bytes();
    Some(sum as u32)
}

fn sx8(v: u8) -> u32 {
    v as i8 as u32
}

fn sx16(v: u16) -> u32 {
    v as i16 as u32
}

fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
}

fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

fn u16_at(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn set_u16(mem: &mut Guest, at: u32, v: u32) -> Result<(), GuestFault> {
    mem.write(at, (v as u16).to_le_bytes())
}

/// The dword at `esp + off`.
fn stack(cpu: &CpuAbi, mem: &Guest, off: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(off))
}

/// The definition of the graph an element of the graph at `graph` inherits
/// from: `and eax, 0xffff; shl eax, 4` over the tag instances.
fn tag_slot(cpu: &mut CpuAbi, datum: u32) -> u32 {
    let index = datum & 0xffff;
    logic_flags(cpu, index);
    shl(cpu, index, 4)
}

/// `0x1dacb0`: the animation's root x offsets, summed over all frames and up
/// to the key frame, into the two optional floats.
fn xaxis_offsets(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let esp = cpu.esp;
    sub_flags(cpu, esp, 0x14, 32);
    cpu.esp = esp.wrapping_sub(0x14);
    cpu.xmm[0] = [0; 16];
    for r in [cpu.ebx, cpu.esi, cpu.edi] {
        push(cpu, mem, r)?;
    }
    cpu.edi = stack(cpu, mem, 0x24)?;
    cpu.esi = cpu.eax;
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esi;
    mem.set_u32(cpu.esp.wrapping_add(0x10), 0)?;
    mem.set_u32(cpu.esp.wrapping_add(0x14), 0)?;
    mem.call(cpu, GRAPH_ANIMATION, 0x1dacd3)
}

fn xaxis_offsets_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1dacd3 {
        push(cpu, mem, cpu.edi)?;
        push(cpu, mem, cpu.esi)?;
        cpu.edi = cpu.esp.wrapping_add(0x1c);
        cpu.ebx = cpu.eax;
        mem.set_u32(cpu.esp.wrapping_add(0x1c), 0)?;
        mem.set_u32(cpu.esp.wrapping_add(0x20), 0)?;
        return mem.call(cpu, ANIMATION_VIEW, 0x1dacf0);
    }
    cpu.eax = stack(cpu, mem, 0x18)?;
    if !same(cpu, u32::from(u16_at(mem, cpu.eax.wrapping_add(2))?), 0, 16)
        && let Some(fault) = sum_offsets(cpu, mem)?
    {
        return Ok(fault);
    }
    cpu.eax = stack(cpu, mem, 0x2c)?;
    let total = test32(cpu, cpu.eax);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    if total != 0 {
        store_float(cpu, mem, 0)?;
    }
    cpu.eax = stack(cpu, mem, 0x1c)?;
    if test32(cpu, cpu.eax) != 0 {
        store_float(cpu, mem, 4)?;
    }
    cpu.esp = add(cpu, cpu.esp, 0x14);
    mem.ret(cpu, 0xc)
}

/// `movss xmm0, [esp+off]; movss [eax], xmm0`.
fn store_float(cpu: &mut CpuAbi, mem: &mut Guest, off: u32) -> Result<(), GuestFault> {
    let v = stack(cpu, mem, off)?;
    load_float(cpu, v);
    mem.set_u32(cpu.eax, v)
}

fn load_float(cpu: &mut CpuAbi, v: u32) {
    cpu.xmm[0] = [0; 16];
    cpu.xmm[0][..4].copy_from_slice(&v.to_le_bytes());
}

fn sum_offsets(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    let view = cpu.eax;
    cpu.edx = sx8(mem.u8(view.wrapping_add(1))?);
    cpu.ecx = sx16(u16_at(mem, view.wrapping_add(6))?);
    cpu.esi = mem.u32(view.wrapping_add(0xc))?;
    cpu.eax = sx8(mem.u8(view)?);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.edx = stack(cpu, mem, 0x14)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.esi);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    cpu.ecx = zero(cpu);
    // The key frame of type 0, or -1.
    let mut found = None;
    if test32(cpu, cpu.edx) > 0 {
        cpu.esi = mem.u32(cpu.ebx.wrapping_add(0x50))?;
        loop {
            if same(cpu, u32::from(u16_at(mem, cpu.esi)?), 0, 16) {
                found = Some(u16_at(mem, cpu.esi.wrapping_add(2))?);
                break;
            }
            cpu.ecx = inc(cpu, cpu.ecx);
            cpu.esi = add(cpu, cpu.esi, 4);
            if !below(cpu, cpu.ecx, cpu.edx) {
                break;
            }
        }
    }
    match found {
        Some(frame) => cpu.esi = low16(cpu.esi, frame.into()),
        None => {
            logic_flags(cpu, NONE);
            cpu.esi = NONE;
        }
    }
    cpu.edi = low16(cpu.edi, u16_at(mem, cpu.ebx.wrapping_add(0x14))?.into());
    cpu.edx = zero(cpu);
    logic_flags(cpu, sx16(cpu.edi as u16));
    if cpu.edi as i16 <= 0 {
        return Ok(None);
    }
    cpu.ebx = sx8(mem.u8(cpu.ebx.wrapping_add(0x11))?);
    loop {
        cpu.ecx = cpu.ebx;
        let mut moves = false;
        for _ in 0..3 {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                moves = true;
                break;
            }
        }
        if moves {
            let step = mem.u32(cpu.eax)?;
            load_float(cpu, step);
            let accumulated = stack(cpu, mem, 0xc)?;
            let Some(sum) = addss(cpu, accumulated) else {
                cpu.eip = 0x1d_ad50;
                return Ok(Some(TransferAbi::fault(0)));
            };
            mem.set_u32(cpu.esp.wrapping_add(0xc), sum)?;
            cpu.eax = add(cpu, cpu.eax, 4);
        }
        if same(cpu, cpu.edx, cpu.esi, 16) {
            let sum = stack(cpu, mem, 0xc)?;
            load_float(cpu, sum);
            mem.set_u32(cpu.esp.wrapping_add(0x10), sum)?;
        }
        cpu.edx = inc(cpu, cpu.edx);
        sub_flags(cpu, cpu.edx, cpu.edi, 16);
        if (cpu.edx as i16) >= cpu.edi as i16 {
            return Ok(None);
        }
    }
}

/// `0x1dadb0`: the frame of the first key of type `esi`, in `ax`.
fn first_key_of_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x4c))?;
    cpu.eax = zero(cpu);
    let count = test32(cpu, cpu.edx);
    push(cpu, mem, cpu.edi)?;
    if count > 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x50))?;
        loop {
            cpu.edi = sx16(u16_at(mem, cpu.ecx)?);
            if same(cpu, cpu.edi, cpu.esi, 32) {
                cpu.eax = low16(cpu.eax, u16_at(mem, cpu.ecx.wrapping_add(2))?.into());
                cpu.edi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 4);
            if !below(cpu, cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    logic_flags(cpu, NONE);
    cpu.eax = low16(cpu.eax, NONE);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn key_frame(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32) -> Exit {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x4c))?;
    cpu.eax = zero(cpu);
    if test32(cpu, cpu.edx) > 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x50))?;
        loop {
            if same(cpu, u32::from(u16_at(mem, cpu.ecx)?), kind, 16) {
                cpu.eax = low16(cpu.eax, u16_at(mem, cpu.ecx.wrapping_add(2))?.into());
                return mem.ret(cpu, 0);
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 4);
            if !below(cpu, cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    logic_flags(cpu, NONE);
    cpu.eax = NONE;
    mem.ret(cpu, 0)
}

fn primary_key_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    key_frame(cpu, mem, 0)
}

fn secondary_key_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    key_frame(cpu, mem, 1)
}

/// `0x1dae80`: the animation's first sound reference index, or -1.
fn sound_reference(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x54))?;
    logic_flags(cpu, NONE);
    cpu.eax = NONE;
    if test32(cpu, cpu.edx) > 0 {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x58))?;
        cpu.eax = sx16(u16_at(mem, cpu.eax)?);
    }
    mem.ret(cpu, 0)
}

/// `0x1db070`: the transition out of a state that matches six keys, written
/// to the out argument, or -1.
fn find_transition(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ecx.wrapping_add(0x1c))?;
    logic_flags(cpu, NONE);
    cpu.edx = NONE;
    push(cpu, mem, cpu.esi)?;
    cpu.ebx = zero(cpu);
    let states = test32(cpu, cpu.ebp);
    push(cpu, mem, cpu.edi)?;
    set_u16(mem, cpu.esp.wrapping_add(0x10), cpu.edx)?;
    set_u16(mem, cpu.esp.wrapping_add(0x12), cpu.edx)?;
    let mut found = None;
    if states > 0 {
        cpu.edi = mem.u32(cpu.ecx.wrapping_add(0x20))?;
        cpu.edi = add(cpu, cpu.edi, 0xa);
        loop {
            found = match_state(cpu, mem)?;
            if found.is_some() {
                break;
            }
            cpu.ebx = inc(cpu, cpu.ebx);
            cpu.edi = add(cpu, cpu.edi, 0x14);
            if !below(cpu, cpu.ebx, cpu.ebp) {
                break;
            }
        }
    }
    let value = match found {
        Some(record) => {
            cpu.ecx = mem.u32(record.wrapping_add(0x10))?;
            cpu.ecx
        }
        None => {
            cpu.edx = stack(cpu, mem, 0x10)?;
            cpu.edx
        }
    };
    cpu.eax = stack(cpu, mem, 0x18)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, value)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x24)
}

/// The record of the state at `edi` whose transition matches, if any.
fn match_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<u32>, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_sub(6))?;
    if !same(cpu, cpu.eax, stack(cpu, mem, 0x1c)?, 32) {
        return Ok(None);
    }
    cpu.ecx = low8(cpu.ecx, mem.u8(cpu.edi)?.into());
    if !same(cpu, cpu.ecx, mem.u8(cpu.esp.wrapping_add(0x20))?.into(), 8) {
        return Ok(None);
    }
    cpu.edx = low8(cpu.edx, mem.u8(cpu.edi.wrapping_add(1))?.into());
    if !same(cpu, cpu.edx, mem.u8(cpu.esp.wrapping_add(0x24))?.into(), 8) {
        return Ok(None);
    }
    cpu.esi = mem.u32(cpu.edi.wrapping_add(2))?;
    cpu.edx = zero(cpu);
    if test32(cpu, cpu.esi) <= 0 {
        return Ok(None);
    }
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(6))?;
    loop {
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
        if same(cpu, cpu.eax, stack(cpu, mem, 0x28)?, 32) {
            cpu.eax = stack(cpu, mem, 0x2c)?;
            if same(cpu, mem.u32(cpu.ecx.wrapping_add(8))?, cpu.eax, 32) && match_bytes(cpu, mem)? {
                return Ok(Some(cpu.ecx));
            }
        }
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ecx = add(cpu, cpu.ecx, 0x14);
        if !below(cpu, cpu.edx, cpu.esi) {
            return Ok(None);
        }
    }
}

fn match_bytes(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    for (arg, field) in [(0x30, 0xe), (0x34, 0xf), (0x38, 0xc)] {
        cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(arg))?.into());
        let have = mem.u8(cpu.ecx.wrapping_add(field))?;
        if !same(cpu, have.into(), cpu.eax, 8) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `0x1dcf20`: advances the iterator at `esi` to its next IK point.
fn next_mode_ik_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = sx16(u16_at(mem, cpu.esi.wrapping_add(8))?);
    push(cpu, mem, cpu.edi)?;
    cpu.ebp = inc(cpu, cpu.ebp);
    ik_from_top(cpu, mem)
}

/// Whether the iterator's source (`+a`) is still below 2.
fn sources_left(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let source = u16_at(mem, cpu.esi.wrapping_add(0xa))?;
    sub_flags(cpu, source.into(), 2, 16);
    Ok((source as i16) < 2)
}

fn ik_from_top(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = zero(cpu);
    if !sources_left(cpu, mem)? {
        return ik_done(cpu, mem);
    }
    ik_search(cpu, mem)
}

fn ik_search(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        if test32(cpu, cpu.eax) != 0 {
            return ik_point(cpu, mem);
        }
        cpu.edi = low16(cpu.edi, u16_at(mem, cpu.esi.wrapping_add(0xa))?.into());
        cpu.ecx = sx16(cpu.edi as u16);
        sub_flags(cpu, cpu.ecx, cpu.eax, 32);
        cpu.ecx = cpu.ecx.wrapping_sub(cpu.eax);
        let mut name = None;
        if cpu.ecx == 0 {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0xc))?;
            push(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = cpu.ebx.wrapping_add(0x34);
            name = Some(cpu.edx);
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                push(cpu, mem, 0x14)?;
                push(cpu, mem, ANY)?;
                cpu.eax = cpu.ebx.wrapping_add(0x34);
                name = Some(cpu.eax);
            }
        }
        if let Some(table) = name {
            push(cpu, mem, table)?;
            return mem.call(cpu, SEARCH, 0x1dcf5e);
        }
        if !ik_next_source(cpu, mem)? {
            return ik_done(cpu, mem);
        }
    }
}

fn ik_next_source(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edi = inc(cpu, cpu.edi);
    set_u16(mem, cpu.esi.wrapping_add(0xa), cpu.edi)?;
    cpu.ebp = zero(cpu);
    sources_left(cpu, mem)
}

fn next_mode_ik_point_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if test32(cpu, cpu.eax) == 0 {
        if ik_next_source(cpu, mem)? {
            return ik_search(cpu, mem);
        }
        return ik_done(cpu, mem);
    }
    sources_left(cpu, mem)?;
    ik_point(cpu, mem)
}

/// The mode at `eax`: its next point, or the next source.
fn ik_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    if !below(cpu, cpu.ebp, mem.u32(cpu.eax.wrapping_add(0xc))?) {
        // `inc word [esi+a]`; the walk's `xor` replaces its flags.
        let at = cpu.esi.wrapping_add(0xa);
        let source = u16_at(mem, at)?;
        set_u16(mem, at, u32::from(source).wrapping_add(1))?;
        return ik_from_top(cpu, mem);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
    let point = cpu.eax.wrapping_add(cpu.ebp.wrapping_mul(8));
    cpu.ecx = mem.u32(point)?;
    cpu.eax = point;
    mem.set_u32(cpu.esi, cpu.ecx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.edi = pop(cpu, mem)?;
    set_u16(mem, cpu.esi.wrapping_add(8), cpu.ebp)?;
    mem.set_u32(cpu.esi.wrapping_add(4), cpu.edx)?;
    cpu.eax = low8(cpu.eax, 1);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn ik_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    logic_flags(cpu, 0);
    cpu.eax = low8(cpu.eax, 0);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1dd490`: the index of the first node with all of `esi`'s flags, or -1.
fn node_with_flags(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    cpu.eax = zero(cpu);
    let count = test32(cpu, cpu.edx);
    push(cpu, mem, cpu.edi)?;
    if count > 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
        cpu.ecx = add(cpu, cpu.ecx, 0xa);
        loop {
            cpu.edi = u32::from(mem.u8(cpu.ecx)?) & cpu.esi;
            logic_flags(cpu, cpu.edi);
            if same(cpu, cpu.edi, cpu.esi, 32) {
                cpu.edi = pop(cpu, mem)?;
                return mem.ret(cpu, 0);
            }
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = add(cpu, cpu.ecx, 0x20);
            if !below(cpu, cpu.eax, cpu.edx) {
                break;
            }
        }
    }
    logic_flags(cpu, NONE);
    cpu.eax = NONE;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `0x1dd7a0`: resets the iterator at `eax`.
fn clear_iterator(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    logic_flags(cpu, NONE);
    cpu.ecx = NONE;
    mem.set_u32(cpu.eax, NONE)?;
    mem.set_u32(cpu.eax.wrapping_add(4), NONE)?;
    set_u16(mem, cpu.eax.wrapping_add(8), NONE)?;
    set_u16(mem, cpu.eax.wrapping_add(0xa), 0)?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), NONE)?;
    mem.set_u32(cpu.eax.wrapping_add(0x10), NONE)?;
    mem.ret(cpu, 0)
}

/// `0x1dd880`: splits an animation id into its graph (`[esi]`) and its
/// animation record (`[edi]`).
fn graph_and_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = stack(cpu, mem, 4)?;
    let own = same(cpu, cpu.eax, NONE, 16);
    mem.set_u32(cpu.esi, 0)?;
    mem.set_u32(cpu.edi, 0)?;
    if own {
        mem.set_u32(cpu.esi, cpu.ecx)?;
    } else {
        cpu.eax = sx16(cpu.eax as u16);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x4c))?;
        cpu.edx = zero(cpu);
        if below(cpu, cpu.eax, cpu.ebx) {
            cpu.ebx = mem.u32(cpu.ecx.wrapping_add(0x50))?;
            cpu.eax = shl(cpu, cpu.eax, 5);
            cpu.eax = add(cpu, cpu.eax, cpu.ebx);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
            if !same(cpu, cpu.eax, NONE, 32) {
                cpu.ecx = mem.u32(TAGS)?;
                cpu.eax = tag_slot(cpu, cpu.eax);
                cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
            }
        }
        mem.set_u32(cpu.esi, cpu.edx)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    let id = stack(cpu, mem, 4)?;
    cpu.eax = shifted(cpu, ((id as i32) >> 16) as u32, id >> 15);
    cpu.ecx = zero(cpu);
    if same(cpu, cpu.eax, NONE, 32) {
        mem.set_u32(cpu.edi, cpu.ecx)?;
    } else {
        cpu.edx = mem.u32(cpu.esi)?;
        cpu.eax = imul(cpu, cpu.eax, 0x6c);
        cpu.eax = add(cpu, cpu.eax, mem.u32(cpu.edx.wrapping_add(0x30))?);
        mem.set_u32(cpu.edi, cpu.eax)?;
    }
    mem.ret(cpu, 4)
}

/// `0x1dd5d0`: the first animation of `[esp+4]`'s variation chain, into
/// `[edi]`.
fn top_of_variation_chain(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    cpu.eax = shifted(cpu, cpu.esi >> 16, cpu.esi >> 15);
    let none = same(cpu, cpu.eax, NONE, 16);
    mem.set_u32(cpu.esp.wrapping_add(4), cpu.esi)?;
    if none {
        return variation_unchanged(cpu, mem);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.edx = cpu.ebx;
    mem.call(cpu, GRAPH_ANIMATION, 0x1dd5ed)
}

fn variation_unchanged(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    mem.set_u32(cpu.edi, cpu.esi)?;
    variation_leave(cpu, mem)
}

fn variation_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = cpu.edi;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn top_of_variation_chain_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1dd5ed {
        let linked = |cpu: &mut CpuAbi, mem: &Guest, off| {
            let v = u16_at(mem, cpu.eax.wrapping_add(off))?;
            Ok::<_, GuestFault>(!same(cpu, v.into(), NONE, 16))
        };
        if !linked(cpu, mem, 0x30)? && !linked(cpu, mem, 0x32)? {
            return variation_unchanged(cpu, mem);
        }
        push(cpu, mem, cpu.esi)?;
        cpu.edx = cpu.ebx;
        return mem.call(cpu, GRAPH_ANIMATION, 0x1dd603);
    }
    cpu.eax = low16(cpu.eax, u16_at(mem, cpu.eax.wrapping_add(0x30))?.into());
    if same(cpu, cpu.eax, NONE, 16) {
        return variation_unchanged(cpu, mem);
    }
    set_u16(mem, cpu.esp.wrapping_add(6), cpu.eax)?;
    cpu.eax = stack(cpu, mem, 4)?;
    mem.set_u32(cpu.edi, cpu.eax)?;
    variation_leave(cpu, mem)
}

/// `0x1ddab0`: unflags each referenced sound of the graph at `edi`.
fn precache_graph_sounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0xac))?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = zero(cpu);
    if test32(cpu, cpu.eax) <= 0 {
        cpu.ebx = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    push(cpu, mem, cpu.esi)?;
    cpu.esi = zero(cpu);
    graph_sounds_loop(cpu, mem)
}

fn graph_sounds_loop(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(0xb0))?;
        cpu.ecx = low8(
            cpu.ecx,
            mem.u8(cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x10))?
                .into(),
        );
        cpu.eax = add(cpu, cpu.eax, cpu.esi);
        if test8(cpu, cpu.ecx) {
            logic_flags(cpu, 0);
            cpu.ecx = low8(cpu.ecx, 0);
            return mem.call(cpu, SOUND_REQUEST, 0x1ddad7);
        }
        if !next_graph_sound(cpu, mem)? {
            return graph_sounds_leave(cpu, mem);
        }
    }
}

fn next_graph_sound(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0xac))?;
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.esi = add(cpu, cpu.esi, 0x14);
    Ok(below(cpu, cpu.ebx, cpu.eax))
}

fn graph_sounds_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn precache_graph_sounds_resume(cpu: &mut CpuAbi, mem: &mut Guest, _: u32) -> Exit {
    if next_graph_sound(cpu, mem)? {
        graph_sounds_loop(cpu, mem)
    } else {
        graph_sounds_leave(cpu, mem)
    }
}

/// `0x1ddaf0`: the graph at `ebx` and each graph it inherits from.
fn precache_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.ebx;
    mem.call(cpu, PRECACHE_GRAPH_SOUNDS, 0x1ddaf9)
}

fn precache_all_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1ddaf9 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
        cpu.esi = zero(cpu);
        if test32(cpu, cpu.eax) <= 0 {
            return precache_all_leave(cpu, mem);
        }
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = zero(cpu);
    } else {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
        cpu.esi = inc(cpu, cpu.esi);
        cpu.ebp = add(cpu, cpu.ebp, 0x20);
        if !below(cpu, cpu.esi, cpu.eax) {
            cpu.ebp = pop(cpu, mem)?;
            return precache_all_leave(cpu, mem);
        }
    }
    cpu.edi = zero(cpu);
    if below(cpu, cpu.esi, cpu.eax) {
        inherited_graph(cpu, mem, cpu.ebp, InheritedInto::Edi)?;
    }
    mem.call(cpu, PRECACHE_GRAPH_SOUNDS, 0x1ddb2f)
}

fn precache_all_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

#[derive(Clone, Copy)]
enum InheritedInto {
    /// The tags through `ecx`, the graph into `edi`.
    Edi,
    /// The tags through `edx`, the graph into `esi`.
    Esi,
}

/// The definition of the graph that the inheritance entry at byte `offset`
/// of the graph at `ebx` names, if it names one.
fn inherited_graph(
    cpu: &mut CpuAbi,
    mem: &Guest,
    offset: u32,
    into: InheritedInto,
) -> Result<(), GuestFault> {
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x50))?;
    cpu.eax = add(cpu, cpu.eax, offset);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    if same(cpu, cpu.eax, NONE, 32) {
        return Ok(());
    }
    let tags = mem.u32(TAGS)?;
    cpu.eax = tag_slot(cpu, cpu.eax);
    let graph = mem.u32(cpu.eax.wrapping_add(tags).wrapping_add(8))?;
    match into {
        InheritedInto::Edi => (cpu.ecx, cpu.edi) = (tags, graph),
        InheritedInto::Esi => (cpu.edx, cpu.esi) = (tags, graph),
    }
    Ok(())
}

fn search(cpu: &mut CpuAbi, mem: &mut Guest, args: [u32; 3], resume: u32) -> Exit {
    for v in args.into_iter().rev() {
        push(cpu, mem, v)?;
    }
    mem.call(cpu, SEARCH, resume)
}

/// `0x1ddb90`: one graph's sounds for a weapon class and type. `bl` asks for
/// the first sound list, the fifth argument for the second.
fn precache_weapon_type(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    let first = test8(cpu, cpu.ebx);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 8)?;
    if !first {
        cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(0x18))?.into());
        if !test8(cpu, cpu.eax) {
            return weapon_type_leave(cpu, mem);
        }
    }
    cpu.eax = stack(cpu, mem, 0xc)?;
    push(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.eax)?;
    cpu.ecx = cpu.ebp.wrapping_add(0x34);
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, SEARCH, 0x1ddbb5)
}

fn weapon_type_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x14)
}

fn weapon_type_found_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    weapon_type_leave(cpu, mem)
}

fn precache_weapon_type_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x1ddbb5 => {
            if test32(cpu, cpu.eax) == 0 {
                return weapon_type_leave(cpu, mem);
            }
            cpu.edx = stack(cpu, mem, 0x10)?;
            push(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.edx)?;
            cpu.eax = add(cpu, cpu.eax, 4);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, SEARCH, 0x1ddbcd)
        }
        0x1ddbcd => {
            if test32(cpu, cpu.eax) == 0 {
                return weapon_type_leave(cpu, mem);
            }
            cpu.ecx = stack(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = add(cpu, cpu.eax, 4);
            search(cpu, mem, [cpu.eax, cpu.ecx, 0x34], 0x1ddbe6)
        }
        0x1ddbe6 => {
            cpu.esi = cpu.eax;
            if test32(cpu, cpu.esi) == 0 {
                return weapon_type_found_leave(cpu, mem);
            }
            let first = test8(cpu, cpu.ebx);
            push(cpu, mem, cpu.edi)?;
            if first {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x24))?;
                cpu.edi = zero(cpu);
                if test32(cpu, cpu.eax) > 0 {
                    return first_sounds(cpu, mem);
                }
            }
            second_list(cpu, mem)
        }
        0x1ddc20 => {
            if next_weapon_sound(cpu, mem, 0x24)? {
                first_sounds(cpu, mem)
            } else {
                second_list(cpu, mem)
            }
        }
        _ => {
            if next_weapon_sound(cpu, mem, 0x2c)? {
                second_sounds(cpu, mem)
            } else {
                weapon_type_done(cpu, mem)
            }
        }
    }
}

/// `eax` the sound reference that entry `edi` of the list at `list` names.
/// Whether it is flagged.
fn weapon_sound(cpu: &mut CpuAbi, mem: &Guest, list: u32) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(cpu.esi.wrapping_add(list))?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.edi.wrapping_mul(4)))?;
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0xb0))?;
    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(20));
    cpu.ecx = low8(cpu.ecx, mem.u8(cpu.eax.wrapping_add(0x10))?.into());
    Ok(test8(cpu, cpu.ecx))
}

fn next_weapon_sound(cpu: &mut CpuAbi, mem: &Guest, count: u32) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(count))?;
    cpu.edi = inc(cpu, cpu.edi);
    Ok(below(cpu, cpu.edi, cpu.eax))
}

fn first_sounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        if weapon_sound(cpu, mem, 0x28)? {
            cpu.ecx = low8(cpu.ecx, 1);
            return mem.call(cpu, SOUND_REQUEST, 0x1ddc20);
        }
        if !next_weapon_sound(cpu, mem, 0x24)? {
            return second_list(cpu, mem);
        }
    }
}

fn second_list(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(0x20))?.into());
    if test8(cpu, cpu.eax) {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x2c))?;
        cpu.edi = zero(cpu);
        if test32(cpu, cpu.eax) > 0 {
            return second_sounds(cpu, mem);
        }
    }
    weapon_type_done(cpu, mem)
}

fn second_sounds(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    loop {
        if weapon_sound(cpu, mem, 0x30)? {
            logic_flags(cpu, 0);
            cpu.ecx = low8(cpu.ecx, 0);
            return mem.call(cpu, SOUND_REQUEST, 0x1ddc60);
        }
        if !next_weapon_sound(cpu, mem, 0x2c)? {
            return weapon_type_done(cpu, mem);
        }
    }
}

fn weapon_type_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    weapon_type_found_leave(cpu, mem)
}

/// Pushes the arguments, last first, and calls `0x1ddb90`.
fn weapon_type(cpu: &mut CpuAbi, mem: &mut Guest, args: [u32; 5], resume: u32) -> Exit {
    for v in args.into_iter().rev() {
        push(cpu, mem, v)?;
    }
    mem.call(cpu, PRECACHE_WEAPON_TYPE, resume)
}

/// `0x1ddc70`: a graph's sounds for a weapon class and type, then each
/// fallback to `any`.
fn precache_local(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = low8(cpu.ebx, cpu.eax);
    let first = test8(cpu, cpu.ebx);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0x10)?;
    if !first {
        cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(0x14))?.into());
        if !test8(cpu, cpu.eax) {
            return local_leave(cpu, mem);
        }
    }
    cpu.eax = stack(cpu, mem, 0x14)?;
    cpu.ecx = stack(cpu, mem, 0xc)?;
    let args = [cpu.esi, cpu.edi, cpu.ecx, cpu.ebp, cpu.eax];
    weapon_type(cpu, mem, args, 0x1ddc96)
}

fn local_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn precache_local_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    match pc {
        0x1ddc96 => {
            cpu.edx = stack(cpu, mem, 0x14)?;
            cpu.eax = stack(cpu, mem, 0xc)?;
            let args = [cpu.esi, cpu.edi, cpu.eax, ANY, cpu.edx];
            weapon_type(cpu, mem, args, 0x1ddcac)
        }
        0x1ddcac => {
            cpu.ecx = stack(cpu, mem, 0x14)?;
            let args = [cpu.esi, cpu.edi, ANY, cpu.ebp, cpu.ecx];
            weapon_type(cpu, mem, args, 0x1ddcbe)
        }
        0x1ddcbe => {
            cpu.edx = stack(cpu, mem, 0x14)?;
            let args = [cpu.esi, cpu.edi, ANY, ANY, cpu.edx];
            weapon_type(cpu, mem, args, 0x1ddcd4)
        }
        0x1ddcd4 => {
            cpu.eax = stack(cpu, mem, 0x14)?;
            let args = [cpu.esi, ANY, ANY, ANY, cpu.eax];
            weapon_type(cpu, mem, args, 0x1ddcee)
        }
        _ => local_leave(cpu, mem),
    }
}

/// `0x1ddd00`: the sounds of the graph at `eax` and of each graph the one at
/// `ebx` inherits from.
fn precache_lists(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(0x14))?.into());
    if !test8(cpu, cpu.eax) {
        cpu.ecx = low8(cpu.ecx, mem.u8(cpu.esp.wrapping_add(0x18))?.into());
        if !test8(cpu, cpu.ecx) {
            return lists_leave(cpu, mem);
        }
    }
    cpu.ecx = stack(cpu, mem, 0x18)?;
    cpu.edx = stack(cpu, mem, 0x10)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x18)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.ecx)?;
    cpu.esi = cpu.ebx;
    mem.call(cpu, PRECACHE_LOCAL, 0x1ddd30)
}

fn lists_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.edi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn lists_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Exit {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    lists_leave(cpu, mem)
}

fn precache_lists_resume(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Exit {
    if pc == 0x1ddd30 {
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
        cpu.ebp = zero(cpu);
        sub_flags(cpu, cpu.eax, cpu.ebp, 32);
        if cpu.eax as i32 <= cpu.ebp as i32 {
            return lists_done(cpu, mem);
        }
        mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.ebp)?;
    } else {
        cpu.edx = stack(cpu, mem, 0xc)?;
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0x4c))?;
        cpu.ebp = inc(cpu, cpu.ebp);
        cpu.edx = add(cpu, cpu.edx, 0x20);
        let more = below(cpu, cpu.ebp, cpu.eax);
        mem.set_u32(cpu.esp.wrapping_add(0xc), cpu.edx)?;
        if !more {
            return lists_done(cpu, mem);
        }
    }
    cpu.esi = zero(cpu);
    if below(cpu, cpu.ebp, cpu.eax) {
        let offset = stack(cpu, mem, 0xc)?;
        inherited_graph(cpu, mem, offset, InheritedInto::Esi)?;
    }
    cpu.eax = stack(cpu, mem, 0x20)?;
    cpu.ecx = stack(cpu, mem, 0x18)?;
    cpu.edx = stack(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = low8(cpu.eax, mem.u8(cpu.esp.wrapping_add(0x20))?.into());
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)?;
    mem.call(cpu, PRECACHE_LOCAL, 0x1ddd7f)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.target_list.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown animation definition query at {entry:#x}"))?;
        let site = &SITES[index];
        let resumes = site.resume.map_or(&[][..], |(r, _)| r);
        ensure!(
            dispatch.override_name(entry).is_none()
                && !resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate animation definition query or resume at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, site.len as usize)?) == site.hash,
            "unexpected animation definition query at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((resumes, resume)) = site.resume {
            dispatch.implement_resumes(entry, resumes, move |cpu, ctx, pc| {
                let transfer = resume(cpu, &mut ctx.memory(), pc)?;
                Ok(crate::callback_abi::finish_simd(cpu, ctx, transfer))
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}
