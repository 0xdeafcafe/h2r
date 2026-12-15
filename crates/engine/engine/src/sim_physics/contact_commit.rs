//! The contact commit `0x00318c10` as a take-over arm (`parity`,
//! docs/engine/sim-havok/havok-convex.md, "The commit arm").
//!
//! [`Drive`] is the arm: `sim_havok::commit::Commit` advanced one journal
//! at a time, each journal applied before the guest call it stops at. A
//! `Step::Call` (an activation, constraint or contact listener no port
//! answers) and a `Step::Remove` (a removal the port does not answer) are
//! made at retail's esp, with ecx the listener or manager and the argument
//! at `esp + 4`; the guest's return comes back to [`Drive::resume`]. A
//! `Step::Done` returns the call. Halo's contact listener `0x00277a00` and
//! the manager's removal `0x00318e60` run in Rust; one whose port declines
//! in this call is made as a guest call instead ([`Ports`]).
//!
//! [`capture`] is the differential tests' model of the call's head:
//! `sim_havok::commit::head` on a journal up to its world listener walk
//! (`0x00318320`), every store it makes (the constraint's point, property
//! and ID, the island's sizes, the frame with the event, the walk's two
//! arguments and its return to `0x00318d9b`) with the registers at the
//! walk's entry.
//!
//! The x87 stack is empty at the entry, at each guest call and at the
//! return; the x87 condition codes, the sticky exception flags and the
//! XMM registers are not modelled.
use super::alloc::View;
use super::answer::{Answer, Reg};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use sim_havok::commit::{self as model, Args, Callout, Calls, Commit, Committed, Fallback, Head, Step};
use sim_havok::halo::calls::Halo;
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};
use std::collections::BTreeMap;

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

/// The float environment, the return address and the call's arguments at
/// its entry, or the reason it declines.
fn entry(cpu: &CpuAbi, g: &Guest) -> Result<(Args, Fpu), Fallback> {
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
    Ok((args, Fpu { mxcsr: cpu.mxcsr, control: cpu.x87.control }))
}

/// The model's state at the walk for the call at its entry, or the reason
/// it declines.
pub fn capture(cpu: &CpuAbi, g: &Guest) -> Result<Prediction, Fallback> {
    let (args, fpu) = entry(cpu, g)?;
    let view = View(g);
    let mut j = Journal::new(&view);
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

/// The most listeners in one commit whose port may decline before the arm
/// stops handing them to the guest: a listener array is no longer than
/// `sim_havok::commit`'s bound.
const MAX_GUEST_LISTENERS: usize = 64;

/// What failed inside a port during one advance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failed {
    Listener(u32),
    Removal,
}

/// Halo's ports ([`Halo`]) as the commit's calls out, less the listeners
/// and the removal whose port declined earlier in this call: those are
/// guest calls (`Step::Call`, `Step::Remove`), as for a listener no port
/// transcribes. The guest's copy of Halo's listener and of the removal is
/// the lifted function, which retail calls in the same place.
#[derive(Clone, Debug)]
struct Ports {
    halo: Halo,
    guest: Vec<u32>,
    guest_removal: bool,
    /// The port that declined in the advance being made.
    failed: Option<Failed>,
}

impl Ports {
    fn new(fpu: Fpu) -> Self {
        Self { halo: Halo::new(fpu), guest: Vec::new(), guest_removal: false, failed: None }
    }

    /// The port that declined the last advance handed to the guest from
    /// now on; `false` when there is none to hand over (the decline is the
    /// kernel's own).
    fn hand_over(&mut self) -> bool {
        match self.failed.take() {
            Some(Failed::Listener(l)) if !self.guest.contains(&l) && self.guest.len() < MAX_GUEST_LISTENERS => {
                self.guest.push(l);
                true
            }
            Some(Failed::Removal) if !self.guest_removal => {
                self.guest_removal = true;
                true
            }
            _ => false,
        }
    }
}

impl Calls for Ports {
    fn world_add(&mut self, j: &mut Journal, world: u32, constraint: u32, esp: u32) -> Result<(), Fallback> {
        <Halo as Calls>::world_add(&mut self.halo, j, world, constraint, esp)
    }

    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, esp: u32) -> Result<(), Fallback> {
        <Halo as Calls>::reserve(&mut self.halo, j, array, capacity, bytes, esp)
    }

    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, esp: u32) -> Result<(), Fallback> {
        <Halo as Calls>::expand(&mut self.halo, j, array, bytes, esp)
    }

    fn listener(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32) -> Result<(), Fallback> {
        let done = <Halo as Calls>::listener(&mut self.halo, j, listener, event, esp);
        if done.is_err() {
            self.failed = Some(Failed::Listener(listener));
        }
        done
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<u32, Fallback> {
        let done = <Halo as Calls>::remove(&mut self.halo, j, manager, id, esp);
        if done.is_err() {
            self.failed = Some(Failed::Removal);
        }
        done
    }

    fn answers(&mut self, j: &Journal, listener: u32) -> bool {
        !self.guest.contains(&listener) && <Halo as Calls>::answers(&mut self.halo, j, listener)
    }

    fn answers_removal(&mut self, j: &Journal, manager: u32) -> bool {
        !self.guest_removal && <Halo as Calls>::answers_removal(&mut self.halo, j, manager)
    }
}

/// Guest memory with the stores of earlier advances over it, for the
/// probe that runs the call ahead of its guest calls.
struct Over<'a> {
    g: &'a Guest,
    writes: &'a BTreeMap<u32, u32>,
}

impl Words for Over<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        match self.writes.get(&addr) {
            Some(&v) => Some(v),
            None => self.g.u32(addr).ok(),
        }
    }
}

/// One advance of `c` on a journal over `base`: its step and stores. A
/// port that declines is handed to the guest and the advance made again
/// from where it began, its journal discarded; any other decline is the
/// kernel's, with `c` as it was.
fn advance(c: &mut Commit, base: &dyn Words, fpu: Fpu, ports: &mut Ports) -> Result<(Step, BTreeMap<u32, u32>), Fallback> {
    loop {
        let from = c.clone();
        let mut j = Journal::new(base);
        ports.failed = None;
        match c.advance(&mut j, fpu, ports) {
            Ok(step) => return Ok((step, j.finish())),
            Err(why) => {
                *c = from;
                if !ports.hand_over() {
                    return Err(why);
                }
            }
        }
    }
}

/// The call run ahead to its end with each guest call skipped, so that a
/// decline the kernel would report after a guest call has run is reported
/// before the first, while the lifted body can still take the call. Ends
/// at a guest removal (the call returns after it). The listeners and the
/// removal whose port declines are handed to the guest in `ports`.
fn probe(args: Args, g: &Guest, fpu: Fpu, ports: &mut Ports) -> Result<(), Fallback> {
    let mut c = Commit::new(args);
    let mut writes = BTreeMap::new();
    loop {
        let (step, more) = {
            let over = Over { g, writes: &writes };
            advance(&mut c, &over, fpu, ports)?
        };
        writes.extend(more);
        match step {
            Step::Call(_) => {}
            Step::Remove(_) | Step::Done(_) => return Ok(()),
            // `Ports` answers no listener as a resumable one, so the kernel
            // gives the arm no call inside a listener.
            Step::Guest(_) => return Err(Fallback::First),
        }
    }
}

/// What [`Drive`] leaves the call at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// A guest call: its stores made, esp at `call.esp + 4` with the
    /// argument there, ecx `call.this`. The caller pushes its return (in
    /// place of retail's `call.ret`), enters `call.target` and, when the
    /// callee returns, calls [`Drive::resume`].
    Call(Callout),
    /// The call returned: its stores made, eax (and ecx and edx where the
    /// exit sets them), the callee-saved registers as at the entry, esp
    /// past the return and the four arguments. The caller returns to
    /// [`Drive::target`].
    Done(Committed),
}

/// The contact commit between its guest calls: plain values, owned by the
/// continuation of the guest call it waits on.
#[derive(Clone, Debug)]
pub struct Drive {
    commit: Commit,
    args: Args,
    fpu: Fpu,
    ports: Ports,
    /// The return address at the entry.
    pub target: u32,
    /// The guest calls made so far.
    pub calls: u32,
    /// The guest call made is the manager's removal.
    removing: bool,
}

impl Drive {
    /// The call at its entry, up to its first guest call or its return,
    /// or the reason it declines with nothing written.
    pub fn begin(cpu: &mut CpuAbi, g: &mut Guest) -> Result<(Self, Next), Fallback> {
        let (args, fpu) = entry(cpu, g)?;
        let target = g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
        let mut ports = Ports::new(fpu);
        let mut commit = Commit::new(args);
        let (step, writes) = {
            let view = View(g);
            advance(&mut commit, &view, fpu, &mut ports)?
        };
        if !matches!(step, Step::Done(_)) {
            probe(args, g, fpu, &mut ports)?;
        }
        let mut drive = Self { commit, args, fpu, ports, target, calls: 0, removing: false };
        let next = drive.make(step, writes, cpu, g)?;
        Ok((drive, next))
    }

    /// After the guest call [`Next::Call`] asked for has returned (`cpu`
    /// as the callee left it): on to the next guest call or the return.
    /// A decline here comes after a guest call has run, so the lifted
    /// body cannot take the call; nothing of this advance is written.
    pub fn resume(&mut self, cpu: &mut CpuAbi, g: &mut Guest) -> Result<Next, Fallback> {
        if self.removing {
            self.removing = false;
            let done = self.commit.removed(cpu.eax);
            return self.make(Step::Done(done), BTreeMap::new(), cpu, g);
        }
        let (step, writes) = {
            let view = View(g);
            advance(&mut self.commit, &view, self.fpu, &mut self.ports)?
        };
        self.make(step, writes, cpu, g)
    }

    /// The call's end after a decline past a guest call: the exit a full
    /// manager takes (eax the entry's with `0xffff` in the low half, a
    /// refusal to the add-point call), with the callee-saved registers and
    /// esp as a return leaves them. Nothing more is stored.
    pub fn refuse(&self, cpu: &mut CpuAbi) {
        cpu.eax = self.args.eax | 0xffff;
        self.restore(cpu);
    }

    fn restore(&self, cpu: &mut CpuAbi) {
        cpu.ebx = self.args.ebx;
        cpu.ebp = self.args.ebp;
        cpu.esi = self.args.esi;
        cpu.edi = self.args.edi;
        cpu.esp = self.args.esp.wrapping_add(4 + ARGS);
    }

    /// Store an advance and set the registers for its step.
    fn make(&mut self, step: Step, writes: BTreeMap<u32, u32>, cpu: &mut CpuAbi, g: &mut Guest) -> Result<Next, Fallback> {
        let (regs, esp, next) = match step {
            Step::Done(done) => {
                let mut regs = match done {
                    Committed::Added { eax, ecx, edx } | Committed::Full { eax, ecx, edx } => {
                        vec![(Reg::Eax, eax), (Reg::Ecx, ecx), (Reg::Edx, edx)]
                    }
                    // The removal's ecx and edx are not read by the callers.
                    Committed::Rejected { eax } => vec![(Reg::Eax, eax)],
                };
                let a = &self.args;
                regs.extend([(Reg::Ebx, a.ebx), (Reg::Ebp, a.ebp), (Reg::Esi, a.esi), (Reg::Edi, a.edi)]);
                (regs, a.esp.checked_add(4 + ARGS).ok_or(Fallback::Memory)?, Next::Done(done))
            }
            Step::Call(call) | Step::Remove(call) => {
                self.removing = matches!(step, Step::Remove(_));
                (vec![(Reg::Ecx, call.this)], call.esp.wrapping_add(4), Next::Call(call))
            }
            Step::Guest(_) => return Err(Fallback::First),
        };
        let answer = Answer::new(writes, regs, esp, g).ok_or(Fallback::Memory)?;
        if !answer.apply(cpu, g) {
            return Err(Fallback::Memory);
        }
        if let Next::Call(_) = next {
            self.calls += 1;
        }
        Ok(next)
    }
}
