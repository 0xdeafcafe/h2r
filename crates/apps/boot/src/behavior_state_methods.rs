//! Decision tree construction, child selection, and the actor state used by
//! obedience, postcombat, search and cover. Guest calls resume at their
//! actual return addresses, including calls through the behaviour descriptor.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{finish_simd, fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

mod actions;
mod children;
mod decisions;

pub(crate) const FEATURE: &str = "host:behavior_state_methods";
pub(crate) const NAME: &str = "Behaviour state methods";

const ACTORS: u32 = 0x4f_55f0;
const OBJECTS: u32 = 0x4e_0300;
const SQUADS: u32 = 0x50_2414;
const REFS: u32 = 0x50_2418;
const TAGS: u32 = 0x4e_3b44;
const NEXT_DONE: u32 = 0x46_fbe4;
const NEXT_STAY: u32 = 0x46_fbe8;
const NEXT_FAIL: u32 = 0x46_fbec;
const BEHAVIORS: u32 = 0x46_eeb8;
const DISABLED: u32 = 0x46_f348;
const REQUIRED: u32 = 0x4e_e4ec;
const ENABLED: u32 = 0x55_7c40;
const GAME_TIME: u32 = 0x51_0c54;
const ACTOR_STRIDE: u32 = 0x888;
const NONE: u32 = u32::MAX;
const BEHAVIOR_COUNT: u32 = 0x83;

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

// Indirect targets come from the descriptor (impulse, desire and next).
#[rustfmt::skip]
const CALLEES: &[(u32,u32)] = &[
    (0x1a_6ea0,16), (0x1a_6fe0,0), (0x1a_7030,12), (0x1a_73c0,12),
    (0x1a_75f0,44), (0x1a_78a0,8), (0x1b_3e20,12), (0x1f_b7e0,8),
    (0x25_8a00,4), (0x25_d420,4), (0x26_bc60,0),
];

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(0x1a_6d80, 285, 0x4b01_5c82_989b_6216, &[0x1a_6e1e], children::initialize),
    method(0x1a_71f0, 453, 0x054e_61ce_02d6_15ac, &[0x1a_7280,0x1a_7315,0x1a_7360], children::attach_stimuli),
    method(0x1a_7430, 434, 0x2774_fea4_440f_693c, &[0x1a_753b,0x1a_75a7], decisions::test_child),
    method(0x1a_77a0, 249, 0xf9bc_f22c_b1ee_906b, &[0x1a_77f8,0x1a_7833,0x1a_7878], decisions::sequential),
    method(0x1a_79e0, 227, 0x4ed2_77e0_cf3c_fbd5, &[0x1a_7a29,0x1a_7a58,0x1a_7a8f], decisions::prioritized),
    method(0x1b_2e80, 356, 0x1463_ffd5_9ac4_4242, &[0x1b_2f48,0x1b_2f7c], actions::obey),
    method(0x1b_4390, 236, 0xcbcb_34c0_724d_00d1, &[0x1b_43d9,0x1b_4437,0x1b_446b], actions::postcombat),
    method(0x1b_5e00, 212, 0x8ef5_aada_66d2_3f11, &[0x1b_5eb1,0x1b_5eca], actions::search),
    method(0x1b_e040, 100, 0x5b28_65d5_509c_c4cd, &[], actions::destroy_obstacle),
    method(0x1b_e2b0, 137, 0x2ae0_ce96_91a1_4a34, &[], actions::destroy_cover),
    method(0x1b_f3f0, 144, 0x5aeb_d2b7_788c_179d, &[0x1b_f463], actions::cover_friend),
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

/// A failed scalar instruction traps before writing the destination.
fn scalar(c: &mut CpuAbi, pc: u32, op: SseOp, operand: u32) -> bool {
    let a = u128::from_le_bytes(c.xmm[0]);
    let Ok(result) = ir::interp::sse_op(&mut c.mxcsr, op, &[a, operand.into()]) else {
        c.eip = pc;
        return false;
    };
    if matches!(op, SseOp::Comiss) {
        c.eflags = c.eflags & !0x8d5 | (result as u32 & 0x8d5);
        c.eflags_defined |= 0x8d5;
    } else {
        c.xmm[0] = result.to_le_bytes();
    }
    true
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
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown behaviour state method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate behaviour state method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected behaviour state method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = (method.run)(method.entry, cpu, &mut ctx.memory())?;
            Ok(finish_simd(cpu, ctx, transfer))
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            let transfer = (method.run)(pc, cpu, &mut ctx.memory())?;
            Ok(finish_simd(cpu, ctx, transfer))
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
