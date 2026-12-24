//! The add-point call `0x00302c70` as a take-over arm (`parity`,
//! docs/engine/sim-havok/havok-convex.md, "The add-point arm"). The model is
//! `sim_havok::contact_point::answer`: [`capture`] runs the call on a
//! journal in every way it ends (a point that moves the slot it matches,
//! one that takes a new slot, one the manager refuses, one that cuts the
//! manifold back to four), the manager's add and removal through Halo's
//! ports, and holds its stores with the registers the call leaves. A
//! manager call the ports decline (`commit`) runs the lifted call, whose
//! add then goes through the commit's own arm.
//!
//! Registers: eax is the slot, the count or the manager's refusal. A moved
//! point leaves its distance and weight words in ecx and edx (`0x00302d5d`,
//! `0x00302d63`), a taken one the count and the ID word; after a refusal
//! or a cut they are whatever the manager's add or the cut left, which is
//! not modelled: the two callers (`0x002eede4`, `0x002fa965`) write eax,
//! ecx, edx and the arithmetic flags before they read them. ebx, ebp, esi
//! and edi are restored, and esp is past the return only (cdecl). The x87
//! stack is empty on both sides; the x87 condition codes, the sticky
//! exception flags and the XMM registers are not modelled, as for the
//! convex arm.
use super::alloc::View;
use super::answer::{Answer, Reg, callee_saved};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use sim_havok::contact_point::{self as model, Fallback};
use sim_havok::jacobian::Fpu;
use sim_havok::manifold::{Added, PointArgs};
use sim_havok::mem::Journal;

/// The bytes below the entry's esp the call and the manager's calls use as
/// their frames.
const FRAME: u32 = 0x1000;

pub struct Prediction {
    answer: Answer,
    pub added: Added,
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
    // manifold::add_point and the manager's commit use the guest's x87 mode.
    if !det::x87_soft_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, 8) {
        return Err(Fallback::Float);
    }
    g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
    let arg = |n: u32| g.u32(cpu.esp.wrapping_add(4 + 4 * n)).map_err(|_| Fallback::Memory);
    let args = PointArgs {
        a: arg(0)?,
        b: arg(1)?,
        input: arg(2)?,
        point: arg(3)?,
        manager: arg(4)?,
        slots: arg(5)?,
        count: arg(6)?,
        esp: cpu.esp,
    };
    let end_sp = cpu.esp.checked_add(4).ok_or(Fallback::Memory)?;
    let dead = cpu.esp.checked_sub(FRAME).ok_or(Fallback::Memory)?;
    let view = View(g);
    let mut j = Journal::new(&view);
    let fpu = Fpu { mxcsr: cpu.mxcsr, control: cpu.x87.control };
    let added = model::answer(&mut j, &args, fpu)?;
    let mut writes = j.finish();
    writes.retain(|&at, _| !(dead..cpu.esp).contains(&at));
    let mut regs = vec![(Reg::Eax, added.eax())];
    if let Some((ecx, edx)) = added.ecx_edx() {
        regs.extend([(Reg::Ecx, ecx), (Reg::Edx, edx)]);
    }
    regs.extend(callee_saved(cpu));
    let answer = Answer::new(writes, regs, end_sp, g).ok_or(Fallback::Memory)?;
    Ok(Prediction { answer, added })
}
