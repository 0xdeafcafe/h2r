//! The convex agent's process call `0x002eeb40` as a take-over arm
//! (`parity`, docs/rewrites/sim-havok/havok-convex.md). The model is
//! `sim_havok::convex::process_full`: [`capture`] runs the call on a
//! journal, the separated-pair path and the closest-feature path (the
//! query, the contact, the manifold's add-point and refresh, the manager's
//! add and removal in Rust), and holds every store outside the dead stack
//! with the registers the call leaves; a call a part of it cannot answer
//! declines to the guest.
//!
//! Registers: eax is the agent's point-count address (`0x002eee48`), ecx
//! the monitor head (`0x002eee58`), edx the agent's manager word
//! (`0x002eee44`), or the last point removal's eax and edx when the
//! manifold held points, which the manager's removal takes out in Rust; ebx, ebp, esi and edi are restored, and esp is past the
//! return and the four arguments. The arithmetic flags are scratch: the
//! callers (the pair pass's `vt[+0x10]` calls, `0x002db5e0`) write before
//! they test. The frame is below esp at the return, so its stores are left
//! out ([`DEAD_STACK`]). The x87 stack is empty
//! on both sides; the x87 condition codes, the sticky exception flags and
//! the XMM registers are not modelled, as for the island integrate.
use super::alloc::View;
use super::answer::{Answer, Reg, callee_saved};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use sim_havok::convex::{self as model, Fallback, Full};
use sim_havok::halo::calls::Halo;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::Journal;

/// The stack bytes the call's `ret 0x10` pops, besides the return address.
pub const ARGS: u32 = 0x10;

/// The bytes below the entry's esp the call and its callees use as
/// frames: the call's `0x230`, the query's penetration solver's `0x3004`
/// and the commit's, with their pushes, fit with room.
pub const DEAD_STACK: u32 = 0x1_0000;

/// The monitor stream's head, which the call leaves in ecx.
const MONITOR_HEAD: u32 = 0x0048_0154;

pub struct Prediction {
    answer: Answer,
    /// The bound stored.
    pub bound: u32,
}

impl Prediction {
    pub fn matches(&self, cpu: &CpuAbi, g: &Guest) -> bool {
        self.answer.matches(cpu, g)
    }

    pub fn apply(&self, cpu: &mut CpuAbi, g: &mut Guest) -> bool {
        self.answer.apply(cpu, g)
    }
}

/// The model's answer for the call at its entry, or the reason it declines.
pub fn capture(cpu: &CpuAbi, g: &Guest) -> Result<Prediction, Fallback> {
    if !super::world::monitor_off(g) {
        return Err(Fallback::Monitor);
    }
    if !det::x87_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, 8) {
        return Err(Fallback::Float);
    }
    g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
    let arg = |n: u32| g.u32(cpu.esp.wrapping_add(4 + 4 * n)).map_err(|_| Fallback::Memory);
    let f = Full { agent: cpu.ecx, a: arg(0)?, b: arg(1)?, input: arg(2)?, collector: arg(3)?, esp: cpu.esp };
    let end_sp = cpu.esp.checked_add(4 + ARGS).ok_or(Fallback::Memory)?;
    let dead = cpu.esp.checked_sub(DEAD_STACK).ok_or(Fallback::Memory)?;
    let head = g.u32(MONITOR_HEAD).map_err(|_| Fallback::Memory)?;
    let view = View(g);
    let mut j = Journal::new(&view);
    let fpu = Fpu { mxcsr: cpu.mxcsr, control: cpu.x87.control };
    let mut calls = Halo::new(fpu);
    let separated = match model::process_full(&mut j, &f, fpu, &mut calls) {
        Ok(s) => s,
        // A manager call the ports do not transcribe leaves the call to the guest.
        Err(_) if calls.called => return Err(Fallback::Points),
        Err(f) => return Err(f),
    };
    let mut regs = vec![(Reg::Eax, separated.eax), (Reg::Ecx, head), (Reg::Edx, separated.edx)];
    regs.extend(callee_saved(cpu));
    let mut writes = j.finish();
    writes.retain(|&at, _| !(dead..cpu.esp).contains(&at));
    let answer = Answer::new(writes, regs, end_sp, g).ok_or(Fallback::Memory)?;
    Ok(Prediction { answer, bound: separated.bound })
}
