//! The contact commit `0x00318c10` as a take-over arm (`parity`,
//! docs/rewrites/sim-havok/havok-convex.md, "The commit arm"). The model is
//! `sim_havok::commit::head`: [`capture`] runs the call on a journal up to
//! its world listener walk (`0x00318320`), and holds every store it makes
//! (the constraint's point, property and ID, the island's sizes, the
//! frame with the event, the walk's two arguments and its return to
//! `0x00318d9b`) with the registers at the walk's entry.
//!
//! The walk calls Halo's contact callback, which stays guest code: an
//! answered commit is left at the walk's entry and the caller makes the
//! call in place, the lifted tail running from its site. An audited
//! commit is compared at the same point, when the guest's own walk is
//! entered from that site. The x87 stack is empty there, as at the
//! entry; the x87 condition codes, the sticky exception flags and the XMM
//! registers are not modelled.
use super::alloc::View;
use super::answer::{Answer, Reg, callee_saved};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use sim_havok::commit::{self as model, Args, Calls, Committed, Fallback, Head};
use sim_havok::halo::calls::Halo;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::Journal;

pub use sim_havok::commit::{WALK_SITE, WORLD_WALK};

/// The calls the head makes out: the array growth is answered on the
/// journal, and the first point's world add when no listener array it
/// walks holds an entry; the contact listeners stay the guest's.
struct Refuse;

impl Calls for Refuse {
    fn world_add(&mut self, j: &mut Journal, world: u32, constraint: u32, _: u32) -> Result<(), Fallback> {
        model::world_add(j, world, constraint)
    }

    // The array growth runs through the allocator model on the journal.
    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, _: u32) -> Result<(), Fallback> {
        model::grow_array(j, array, Some(capacity), bytes)
    }

    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, _: u32) -> Result<(), Fallback> {
        model::grow_array(j, array, None, bytes)
    }

    // The head reaches neither.
    fn listener(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<(), Fallback> {
        Err(Fallback::Memory)
    }

    fn remove(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<u32, Fallback> {
        Err(Fallback::Memory)
    }
}

pub struct Prediction {
    answer: Answer,
    pub head: Head,
}

impl Prediction {
    /// At the walk's entry: esp, the seven registers and every store.
    pub fn matches(&self, cpu: &CpuAbi, g: &Guest) -> bool {
        self.answer.matches(cpu, g)
    }

    /// Leave the call at the walk's entry: the stores, the registers, esp
    /// at the pushed return.
    pub fn apply(&self, cpu: &mut CpuAbi, g: &mut Guest) -> bool {
        self.answer.apply(cpu, g)
    }
}

/// The model's state at the walk for the call at its entry, or the reason
/// it declines.
pub fn capture(cpu: &CpuAbi, g: &Guest) -> Result<Prediction, Fallback> {
    if !det::x87_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, 8) {
        return Err(Fallback::Float);
    }
    g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
    let arg = |n: u32| g.u32(cpu.esp.wrapping_add(4 + 4 * n)).map_err(|_| Fallback::Memory);
    let args = Args {
        manager: cpu.ecx,
        a: arg(0)?,
        b: arg(1)?,
        input: arg(2)?,
        contact: arg(3)?,
        esp: cpu.esp,
        eax: cpu.eax,
        ebx: cpu.ebx,
        ebp: cpu.ebp,
        esi: cpu.esi,
        edi: cpu.edi,
    };
    let view = View(g);
    let mut j = Journal::new(&view);
    let fpu = Fpu { mxcsr: cpu.mxcsr, control: cpu.x87.control };
    let head = match model::head(&mut j, &args, fpu, &mut Refuse)? {
        Ok(head) => head,
        Err(_) => return Err(Fallback::Full),
    };
    let writes = j.finish();
    let [eax, ecx, edx, ebx, ebp, esi, edi] = head.walk_regs(&args);
    let regs = vec![
        (Reg::Eax, eax),
        (Reg::Ecx, ecx),
        (Reg::Edx, edx),
        (Reg::Ebx, ebx),
        (Reg::Ebp, ebp),
        (Reg::Esi, esi),
        (Reg::Edi, edi),
    ];
    let answer = Answer::new(writes, regs, head.walk_esp(), g).ok_or(Fallback::Memory)?;
    Ok(Prediction { answer, head })
}

/// The stack bytes the call's `ret 0x10` pops, besides the return address.
pub const ARGS: u32 = 0x10;

/// The whole call answered: [`model::add`] with Halo's contact callback
/// and the manager's removal run in Rust ([`Halo`]).
pub struct Whole {
    answer: Answer,
}

impl Whole {
    pub fn matches(&self, cpu: &CpuAbi, g: &Guest) -> bool {
        self.answer.matches(cpu, g)
    }

    /// Return from the call: the stores, eax (and ecx and edx where the
    /// exit sets them), the callee-saved registers, esp past the return
    /// and the four arguments.
    pub fn apply(&self, cpu: &mut CpuAbi, g: &mut Guest) -> bool {
        self.answer.apply(cpu, g)
    }
}

/// The whole call at its entry, or the reason it declines. A listener or
/// class the ports do not transcribe declines as [`Fallback::First`]; the
/// guest then runs the call from its start.
pub fn capture_call(cpu: &CpuAbi, g: &Guest) -> Result<Whole, Fallback> {
    if !det::x87_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, 8) {
        return Err(Fallback::Float);
    }
    g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
    let arg = |n: u32| g.u32(cpu.esp.wrapping_add(4 + 4 * n)).map_err(|_| Fallback::Memory);
    let args = Args {
        manager: cpu.ecx,
        a: arg(0)?,
        b: arg(1)?,
        input: arg(2)?,
        contact: arg(3)?,
        esp: cpu.esp,
        eax: cpu.eax,
        ebx: cpu.ebx,
        ebp: cpu.ebp,
        esi: cpu.esi,
        edi: cpu.edi,
    };
    let end_sp = cpu.esp.checked_add(4 + ARGS).ok_or(Fallback::Memory)?;
    let view = View(g);
    let mut j = Journal::new(&view);
    let fpu = Fpu { mxcsr: cpu.mxcsr, control: cpu.x87.control };
    let committed = model::add(&mut j, &args, fpu, &mut Halo::new(fpu))?;
    let mut regs = match committed {
        Committed::Added { eax, ecx, edx } | Committed::Full { eax, ecx, edx } => {
            vec![(Reg::Eax, eax), (Reg::Ecx, ecx), (Reg::Edx, edx)]
        }
        // The removal's ecx and edx are not read by the callers.
        Committed::Rejected { eax } => vec![(Reg::Eax, eax)],
    };
    regs.extend(callee_saved(cpu));
    let answer = Answer::new(j.finish(), regs, end_sp, g).ok_or(Fallback::Memory)?;
    Ok(Whole { answer })
}
