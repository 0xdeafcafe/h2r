//! The contact commit `0x00318c10` as a take-over arm (`parity`,
//! docs/engine/sim-havok/havok-convex.md, "The commit arm").
//!
//! [`Drive`] is the arm: `sim_havok::commit::Commit` advanced one journal
//! at a time, each journal applied before the guest call it stops at. A
//! `Step::Call` (an activation, constraint or contact listener no port
//! answers) and a `Step::Remove` (a removal the port does not answer) are
//! made at retail's esp, with ecx the listener or manager and the argument
//! at `esp + 4`; the guest's return comes back to [`Drive::resume`]. A
//! `Step::Guest` (a call out inside Halo's contact listener or the
//! manager's removal, both answered as resumable: an effect call, a
//! listener the removal does not transcribe, a constraint's destructor) is
//! made at the callee's esp with the
//! registers its convention reads; its eax goes to `Commit::returned` and
//! the listener replays past it on the next advance. A `Step::Done`
//! returns the call. The manager's removal `0x00318e60` runs in Rust; one
//! whose port declines in this call before any of its guest calls is made
//! as a guest call whole instead ([`Ports`]). Halo's contact listener
//! `0x00277a00` is a guest call (`Step::Call`): its port leaves a biped's
//! contact array empty in play.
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
//! XMM registers are not modelled, but for xmm0's low lane at an effect
//! call that reads it (`0x0017b030`'s level).
use super::alloc::View;
use super::answer::{Answer, Reg};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use sim_havok::commit::{self as model, Args, Callout, Calls, Commit, Committed, Fallback, GuestCall, Head, Resume, Step};
use sim_havok::halo::activity_hold::{self, NoCalls};
use sim_havok::halo::calls::{Halo, commit_decline};
use sim_havok::halo::resume;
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
    // Both commit::point and commit::seed use the guest's x87 rounding mode.
    if !det::x87_soft_env(cpu.x87.control, cpu.x87.status, cpu.x87.tag, 8) {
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

/// A contact listener's walk in Rust, as `sim_havok::halo::callback::listener_with`:
/// the journal, the float environment, the effect calls it makes out
/// (each after its `activity_hold::Calls::site`), the listener, the event
/// and esp at its entry.
pub type Walk = fn(&mut Journal, Fpu, &mut dyn activity_hold::Calls, u32, u32, u32) -> Result<(), sim_havok::halo::Fallback>;

/// A contact listener the arm answers in Rust besides Halo's: the listener
/// whose `vt[+0x00]` is `entry` runs as `walk`, resumable across its
/// effect calls as Halo's is ([`Drive::begin_with`]).
#[derive(Clone, Copy)]
pub struct Listener {
    pub entry: u32,
    pub walk: Walk,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listener").field("entry", &format_args!("{:#010x}", self.entry)).finish_non_exhaustive()
    }
}

/// Halo's ports ([`Halo`]) as the commit's calls out, less the listeners
/// and the removal whose port declined earlier in this call: those are
/// guest calls (`Step::Call`, `Step::Remove`), as for a listener no port
/// transcribes. The guest's copy of Halo's listener and of the removal is
/// the lifted function, which retail calls in the same place.
///
/// Halo's listener (and a [`Listener`] given to the arm) and the removal
/// are answered as resumable: each effect call under their holds, and each
/// listener or destructor the removal calls out to, is a `Step::Guest`. A
/// port that declines before its first guest call is handed to the guest
/// whole; one that declines after it is not (the guest call has run), and
/// the decline is the kernel's.
#[derive(Clone, Debug)]
struct Ports {
    halo: Halo,
    fpu: Fpu,
    extra: Option<Listener>,
    guest: Vec<u32>,
    guest_removal: bool,
    /// The port that declined in the advance being made.
    failed: Option<Failed>,
}

impl Ports {
    fn new(fpu: Fpu, extra: Option<Listener>) -> Self {
        Self { halo: Halo::new(fpu), fpu, extra, guest: Vec::new(), guest_removal: false, failed: None }
    }

    /// The [`Listener`] given to the arm, when `listener` is it.
    fn extra_for(&self, j: &Journal, listener: u32) -> Option<Listener> {
        self.extra.filter(|l| j.get(listener).and_then(|vt| j.get(vt)) == Some(l.entry))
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

    // The commit calls `listener_resumable`; this answers the listener
    // whole, an effect call a decline.
    fn listener(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32) -> Result<(), Fallback> {
        let done = match self.extra_for(j, listener) {
            Some(l) => (l.walk)(j, self.fpu, &mut NoCalls, listener, event, esp).map_err(commit_decline),
            None => <Halo as Calls>::listener(&mut self.halo, j, listener, event, esp),
        };
        if done.is_err() {
            self.failed = Some(Failed::Listener(listener));
        }
        done
    }

    fn listener_resumable(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32, state: &mut Resume) -> Result<Option<GuestCall>, Fallback> {
        // No effect call of this listener has run yet: a decline can still
        // hand it to the guest whole.
        let fresh = state.answers.is_empty();
        let done = match self.extra_for(j, listener) {
            Some(l) => {
                let fpu = self.fpu;
                resume::resumable(j, state, |inner, calls| (l.walk)(inner, fpu, calls, listener, event, esp)).map_err(commit_decline)
            }
            None => <Halo as Calls>::listener_resumable(&mut self.halo, j, listener, event, esp, state),
        };
        if done.is_err() && fresh {
            self.failed = Some(Failed::Listener(listener));
        }
        done
    }

    // The commit calls `remove_resumable`; this answers the removal whole,
    // a call out a decline.
    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<u32, Fallback> {
        let done = <Halo as Calls>::remove(&mut self.halo, j, manager, id, esp);
        if done.is_err() {
            self.failed = Some(Failed::Removal);
        }
        done
    }

    fn remove_resumable(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32, state: &mut Resume) -> Result<model::Removed, Fallback> {
        // No guest call of the removal has run yet: a decline can still
        // hand it to the guest whole.
        let fresh = state.answers.is_empty();
        let done = <Halo as Calls>::remove_resumable(&mut self.halo, j, manager, id, esp, state);
        if done.is_err() && fresh {
            self.failed = Some(Failed::Removal);
        }
        done
    }

    // Halo's own contact listener (`0x00277a00`) is the guest's: its port
    // leaves a biped's component contact array (`+0x88`, `+0x8c`) empty in
    // play, so the ground test `0x001f19c0` never lands it (bipeds float
    // and slide). The guest's listener fills the array; the port answers
    // again once a differential on a live commit matches it.
    fn answers(&mut self, j: &Journal, listener: u32) -> bool {
        !self.guest.contains(&listener) && self.extra_for(j, listener).is_some()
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

/// The call run ahead to its end with each guest listener and removal
/// skipped, so that a decline the kernel would report after a guest call
/// has run is reported before the first, while the lifted body can still
/// take the call. Ends at a guest removal (the call returns after it).
/// The listeners and the removal whose port declines are handed to the
/// guest in `ports`.
///
/// Ends, accepting the call, at the first call out inside a Rust listener
/// or removal (`Step::Guest`): the probe runs no guest code, and the rest
/// of that walk reads what the call out leaves (its eax, its stores), so
/// nothing past it can be run ahead. What the probe checked is the call
/// up to that call out; a kernel decline after it is a
/// stranded call ([`Drive::resume`]).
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
            Step::Remove(_) | Step::Done(_) | Step::Guest(_) => return Ok(()),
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
    /// A call out inside a Rust listener or removal: its stores made (the return
    /// address and arguments at `call.esp`), esp at `call.esp + 4`, eax,
    /// ecx, edx, ebx, esi, edi and xmm0's low lane as `call` names them.
    /// The caller pushes its return (in place of retail's `call.ret`),
    /// enters `call.target` and, when the callee returns, calls
    /// [`Drive::resume`], which hands its eax to the listener or removal.
    Guest(GuestCall),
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
    /// The guest call made is a call out inside a Rust listener or removal.
    effect: bool,
}

impl Drive {
    /// The call at its entry, up to its first guest call or its return,
    /// or the reason it declines with nothing written.
    pub fn begin(cpu: &mut CpuAbi, g: &mut Guest) -> Result<(Self, Next), Fallback> {
        Self::begin_with(cpu, g, None)
    }

    /// [`Drive::begin`] with `listener` answered in Rust besides Halo's.
    pub fn begin_with(cpu: &mut CpuAbi, g: &mut Guest, listener: Option<Listener>) -> Result<(Self, Next), Fallback> {
        let (args, fpu) = entry(cpu, g)?;
        let target = g.u32(cpu.esp).map_err(|_| Fallback::Memory)?;
        let mut ports = Ports::new(fpu, listener);
        let mut commit = Commit::new(args);
        let (step, writes) = {
            let view = View(g);
            advance(&mut commit, &view, fpu, &mut ports)?
        };
        if !matches!(step, Step::Done(_)) {
            probe(args, g, fpu, &mut ports)?;
        }
        let mut drive = Self { commit, args, fpu, ports, target, calls: 0, removing: false, effect: false };
        let next = drive.make(step, writes, cpu, g)?;
        Ok((drive, next))
    }

    /// After the guest call [`Next::Call`] asked for has returned (`cpu`
    /// as the callee left it): on to the next guest call or the return.
    /// After an effect call its eax goes to the listener first
    /// (`Commit::returned`). A decline here comes after a guest call has
    /// run, so the lifted body cannot take the call; nothing of this
    /// advance is written.
    pub fn resume(&mut self, cpu: &mut CpuAbi, g: &mut Guest) -> Result<Next, Fallback> {
        if self.removing {
            self.removing = false;
            let done = self.commit.removed(cpu.eax);
            return self.make(Step::Done(done), BTreeMap::new(), cpu, g);
        }
        if std::mem::take(&mut self.effect) {
            self.commit.returned(cpu.eax);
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
            Step::Guest(call) => {
                let regs = vec![
                    (Reg::Eax, call.eax),
                    (Reg::Ecx, call.ecx),
                    (Reg::Edx, call.edx),
                    (Reg::Ebx, call.ebx),
                    (Reg::Esi, call.esi),
                    (Reg::Edi, call.edi),
                ];
                (regs, call.esp.wrapping_add(4), Next::Guest(call))
            }
        };
        let answer = Answer::new(writes, regs, esp, g).ok_or(Fallback::Memory)?;
        if !answer.apply(cpu, g) {
            return Err(Fallback::Memory);
        }
        match next {
            Next::Call(_) => self.calls += 1,
            Next::Guest(call) => {
                // `movss xmm0`: the callee reads the low lane only.
                cpu.xmm[0][..4].copy_from_slice(&call.xmm0.to_le_bytes());
                self.effect = true;
                self.calls += 1;
            }
            Next::Done(_) => {}
        }
        Ok(next)
    }
}
