//! A second executor: one guest call at a time, on whichever host thread
//! owns it, against a copy-on-write snapshot of the main runtime's guest
//! RAM (docs/runtime/second-executor.md, section 3).
//!
//! It is its own [`Runtime`] (own memory gate, page table, time-stamp
//! counter, interrupt queue) with its own [`ExecCtx`], over a view Guest
//! ([`Guest::cow_refresh`]). Its dispatch tables are copied once from the
//! main runtime: generated handlers and resumes as they are; every HLE
//! override the caller does not allow, and every kernel import, refused.
//! No kernel scheduler runs it: no slices, no interrupts, no waits. The
//! main runtime's guest coverage, when it has one, is shared: entries the
//! executor runs are recorded with the main runtime's.
//!
//! An executor can also run on the main runtime's live RAM itself, as an
//! alias ([`SecondExecutor::alias`]): no snapshot, a write journal instead,
//! and every byte put back when the alias ends (docs/runtime/second-executor.md,
//! "The alias and its journal").

use crate::dispatch::Handler;
use crate::guest::{FrozenRam, HandBack, PAGE_SIZE, RAM_SIZE, WrittenPage};
use crate::watch::{CONTIGUOUS_BASE, WatchId};
use crate::{
    CopyKind, CpuAbi, Event, ExecCtx, Guest, GuestFault, Runner, Runtime, TransferAbi, abi, kernel,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The `ExecCtx::thread_id` of an executor's context: no kernel thread has
/// it.
pub const EXECUTOR_THREAD_ID: u32 = 0xe0e0_0001;

/// An HLE entry or kernel import the executor would not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The address called: an override's guest address or a kernel import
    /// token ([`kernel::function_token`]).
    pub target: u32,
    /// The override's name, or the kernel import's.
    pub name: String,
    /// The kernel import's ordinal, for a kernel call.
    pub ordinal: Option<u32>,
    /// The return address on the guest stack at the call, if readable.
    pub return_pc: Option<u32>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum ExecutorError {
    #[error(
        "second executor refused {} ({:#010x}{}), called from {:x?}",
        .0.name,
        .0.target,
        .0.ordinal.map(|o| format!(", kernel ordinal {o}")).unwrap_or_default(),
        .0.return_pc
    )]
    Refused(Refusal),
    #[error("second executor stopped with {transfer:?}: {event:?}")]
    Fault {
        transfer: TransferAbi,
        event: Option<Event>,
    },
    #[error("second executor run cancelled")]
    Cancelled,
    #[error("second executor could not set up the call's stack: {0}")]
    Stack(GuestFault),
    #[error("second executor has no snapshot to run against")]
    NoSnapshot,
}

/// Why [`SecondExecutor::alias`] did not alias live RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AliasError {
    /// A flat-RAM module stores through its window with host instructions,
    /// which the journal cannot see: such an image keeps the snapshot path.
    #[error(
        "a flat-RAM image's generated code stores through its window, which a write journal cannot see"
    )]
    FlatRam,
    /// This executor has an alias open already.
    #[error("the executor already runs on live RAM")]
    Open,
}

/// A call that returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallOutcome {
    /// Guest memory accesses the call made: what the main thread's logical
    /// clock would have been charged for it.
    pub accesses: u64,
}

/// Stops an executor's run at its next safe point, from any thread.
#[derive(Clone)]
pub struct CancelHandle(Arc<Runtime>);
impl CancelHandle {
    pub fn cancel(&self) {
        self.0.request_preempt(crate::preempt::REQUEST);
    }
}

pub struct SecondExecutor {
    runtime: Arc<Runtime>,
    ctx: ExecCtx,
    watch: WatchId,
    base: Option<FrozenRam>,
    refused: Arc<Mutex<Option<(Refusal, CpuAbi)>>>,
    /// Write-watch owners whose subscriptions on the main Guest the view
    /// takes over at each snapshot ([`share_watch`](Self::share_watch)).
    shared_watches: Vec<&'static str>,
    /// The CPU at the refused call of the last run, if it was refused.
    refused_cpu: Option<CpuAbi>,
    last_accesses: u64,
    /// An [`Alias`] is open: calls run on the main runtime's live RAM.
    /// Shared with the alias, which clears it as it closes.
    aliased: Arc<AtomicBool>,
    pub max_transfers: u64,
}

/// Ids at and above this one are the executor's own write-watch
/// subscriptions; below it, ones adopted from the main Guest.
const OWN_WATCH_IDS: u32 = 0x4000_0000;

type RefusedSlot = Arc<Mutex<Option<(Refusal, CpuAbi)>>>;

fn refusal(refused: &RefusedSlot, target: u32, name: &str) -> Handler {
    let refused = refused.clone();
    let name = name.to_string();
    let import = target
        .checked_sub(kernel::KERNEL_TOKEN_BASE)
        .filter(|v| v.is_multiple_of(4))
        .and_then(|v| kernel::function(v / 4))
        .copied();
    Handler::Rust(Arc::new(
        move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _selector| {
            let return_pc = ctx.memory().u32(cpu.esp).ok();
            // The CPU as the call left it (return address pushed, `eip` the
            // target): a caller can carry the run on from here elsewhere.
            let at = CpuAbi {
                eip: target,
                ..*cpu
            };
            *refused.lock().unwrap_or_else(|e| e.into_inner()) = Some((
                Refusal {
                    target,
                    name: import.map_or_else(|| name.clone(), |i| i.name.to_string()),
                    ordinal: import.map(|i| i.ordinal),
                    return_pc,
                },
                at,
            ));
            // A kernel call keeps its usual record (arguments and all), as a
            // fault rather than a stop: nothing will service it.
            let event = match import {
                Some(i) => kernel::stop(cpu, ctx, i)?.event_id,
                None => ctx.emit(Event::UnsupportedTarget {
                    pc: return_pc.unwrap_or(cpu.eip),
                    target,
                    kind: abi::CALL,
                    route: abi::ENTRY,
                }),
            };
            Ok(TransferAbi::fault(event))
        },
    ))
}

impl SecondExecutor {
    /// An executor sharing `main`'s generated code. `allow(addr, name)`
    /// picks the HLE overrides it may run (on its own thread, against its
    /// own memory); kernel imports are refused unless allowed the same way
    /// by their token address. Nothing runs until [`snapshot`](Self::snapshot).
    pub fn new(main: &Runtime, allow: impl Fn(u32, &str) -> bool) -> Self {
        Self::fork(main, true, allow)
    }

    /// Like `new`, for callers starting with a journaled alias. Until a
    /// snapshot sets a base, `written` is empty and only the journal needs
    /// every store. Leave native callees' own subscriptions intact.
    pub fn for_alias(main: &Runtime, allow: impl Fn(u32, &str) -> bool) -> Self {
        let exec = Self::new(main, allow);
        exec.runtime.memory().unwatch_writes(exec.watch, CONTIGUOUS_BASE, RAM_SIZE as u32)
            .expect("the executor's own subscription");
        exec
    }

    /// A preparation pass that can discard its private execution and retry
    /// on the owner. Even a context-only host observer can count or emit a
    /// draw, so stop before every installed override.
    pub fn generated_only(main: &Runtime) -> Self {
        Self::fork(main, false, |_, _| false)
    }

    /// Stop before executing this generated entry, with its actual call
    /// registers and pushed arguments available through `refused_cpu`.
    pub fn stop_before(&mut self, at: u32, name: &str) {
        self.runtime.edit_dispatch(|d| {
            d.register_override_handler(at, name.into(), refusal(&self.refused, at, name));
        });
    }

    fn fork(main: &Runtime, context_only: bool, allow: impl Fn(u32, &str) -> bool) -> Self {
        let refused = Arc::new(Mutex::new(None));
        let mut dispatch = main.fork_dispatch(context_only, &allow, |addr, name| {
            refusal(&refused, addr, name)
        });
        if !context_only {
            dispatch.clear_stop_recovery();
        }
        for import in kernel::FUNCTION_IMPORTS {
            let token = kernel::function_token(import.ordinal);
            if dispatch.override_name(token).is_none() || !allow(token, import.name) {
                dispatch.register_override_handler(
                    token,
                    import.name.to_string(),
                    refusal(&refused, token, import.name),
                );
            }
        }
        let mut guest = Guest::new();
        guest.watch.number_from(OWN_WATCH_IDS);
        let watch = guest.subscribe_writes("second executor");
        guest
            .watch_writes(watch, CONTIGUOUS_BASE, RAM_SIZE as u32)
            .expect("all of RAM is a valid watch range");
        let runtime = Runtime::new(guest, dispatch);
        // A host audit counts what the executor runs as the main runtime's
        // (docs/live/sim-bench/sim.md, "Host audit corpus"): it runs the same generated
        // handlers. Shared before the context is built, so the context
        // routes direct calls through the runner as an audited one does.
        runtime.share_coverage(main);
        let mut ctx = ExecCtx::new(runtime.clone(), EXECUTOR_THREAD_ID);
        // Count accesses and take host requests (cancel); never expire.
        ctx.arm_preemption(0);
        Self {
            runtime,
            ctx,
            watch,
            base: None,
            refused,
            shared_watches: Vec::new(),
            refused_cpu: None,
            last_accesses: 0,
            aliased: Arc::new(AtomicBool::new(false)),
            max_transfers: Runner::default().max_transfers,
        }
    }

    /// At every [`snapshot`](Self::snapshot), take over the main Guest's
    /// write-watch subscriptions named `owner` ([`Guest::adopt_watch`]): an
    /// allowed override that drains its subscription by id (the D3D write
    /// barrier) then sees, on the view, the main side's writes it had not
    /// drained and the view's own.
    pub fn share_watch(&mut self, owner: &'static str) {
        if !self.shared_watches.contains(&owner) {
            self.shared_watches.push(owner);
        }
    }

    /// The CPU at the refused call, after a run that ended in
    /// [`ExecutorError::Refused`]: `eip` the target, `esp` at the pushed
    /// return address, every other register as the caller had it. With the
    /// view's writes handed back (the stack included), a context on the main
    /// runtime can make the call itself and carry the run on from there.
    pub fn refused_cpu(&self) -> Option<CpuAbi> {
        self.refused_cpu
    }

    /// Guest memory accesses the last [`call`](Self::call) made, whether it
    /// returned or not.
    pub fn last_accesses(&self) -> u64 {
        self.last_accesses
    }

    /// The snapshot's bytes: what the view started from.
    pub fn base(&self) -> Option<&FrozenRam> {
        self.base.as_ref()
    }

    /// Undo the view's changes to physical `[physical, physical + len)`
    /// (back to the snapshot's bytes), so [`written`](Self::written) and
    /// [`hand_back`](Self::hand_back) leave them out. Takes this executor's
    /// memory guard.
    pub fn revert(&mut self, physical: u32, len: u32) {
        let Some(base) = &self.base else {
            return;
        };
        self.runtime.memory().restore_from(base, physical, len);
    }

    /// The executor's own runtime (its view's memory, its dispatch).
    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.runtime
    }
    /// The executor's context, between calls.
    pub fn context(&mut self) -> &mut ExecCtx {
        &mut self.ctx
    }
    pub fn cancel_handle(&self) -> CancelHandle {
        CancelHandle(self.runtime.clone())
    }

    /// Freeze `main`'s guest RAM as it is now: the view the next calls run
    /// against, and the base its writes are compared with. Takes `main`'s
    /// memory guard (so no store is in flight), after reading its guest
    /// time, which takes the kernel lock: call it with no runtime lock held.
    /// The executor's time-stamp counter continues from `main`'s and its
    /// clock stands at `main`'s guest time now.
    pub fn snapshot(&mut self, main: &Runtime) -> CopyKind {
        debug_assert!(!self.aliased(), "a snapshot waits for the open alias");
        self.snapshot_clocks(main);
        let mut view = self.runtime.memory();
        let mut live = main.memory();
        self.runtime.restore_tsc_last(main.tsc_last());
        if self.base.is_none() {
            // Idempotent for a regular executor. An alias-first executor
            // needs this subscription from its first snapshot onwards.
            view.watch_writes(self.watch, CONTIGUOUS_BASE, RAM_SIZE as u32)
                .expect("the executor's own subscription");
        }
        let kind = view.cow_refresh(&live);
        for owner in &self.shared_watches {
            view.adopt_watch(&mut live, owner);
        }
        self.base = Some(live.freeze_ram().0);
        kind
    }

    fn snapshot_clocks(&self, main: &Runtime) {
        let time = main.guest_time();
        self.runtime.set_guest_clock(time.map(|t| Arc::new(move || Some(t)) as crate::tsc::GuestClock));
        let date = main.calendar();
        self.runtime.set_calendar(Some(Arc::new(move || date)));
    }

    /// A snapshot or an open alias to run against.
    fn ready(&self) -> bool {
        self.base.is_some() || self.aliased()
    }

    /// An [`Alias`] is open.
    pub fn aliased(&self) -> bool {
        self.aliased.load(Ordering::Acquire)
    }

    /// Run on `main`'s live RAM, in place, until the returned [`Alias`]
    /// drops: the executor's Guest takes `main`'s RAM block (no mapping
    /// call, no copy) and journals every store ([`Guest::begin_journal`]);
    /// [`undo`](Self::undo) puts back every byte, and so does the alias
    /// as it drops, on every path out, a panic's unwinding included. The
    /// alias holds `main`'s memory guard throughout, so no other host
    /// thread reads the bound state and no guest code runs there. The alias
    /// does not borrow the executor: [`call`](Self::call) and the
    /// executor's memory are used as with a snapshot while it is open, and
    /// [`snapshot`](Self::snapshot), which takes `main`'s guard, must wait
    /// until it closes.
    ///
    /// The time-stamp counter and guest clock start as
    /// [`snapshot`](Self::snapshot) starts them: the counter from
    /// `main`'s, the clock at `main`'s guest time now (read first, under
    /// the kernel lock: call it with no runtime lock held).
    /// [`alias_continued`](Self::alias_continued) keeps them running on
    /// from the last run instead. A flat-RAM image cannot be journaled:
    /// [`AliasError::FlatRam`], and nothing changes.
    pub fn alias<'m>(&mut self, main: &'m Runtime) -> Result<Alias<'m>, AliasError> {
        self.open_alias(main, true)
    }

    /// [`alias`](Self::alias), with the time-stamp counter and guest clock
    /// running on from this executor's last run, as later calls on one
    /// snapshot run on.
    pub fn alias_continued<'m>(&mut self, main: &'m Runtime) -> Result<Alias<'m>, AliasError> {
        self.open_alias(main, false)
    }

    fn open_alias<'m>(&mut self, main: &'m Runtime, fresh: bool) -> Result<Alias<'m>, AliasError> {
        if main.flat_ram() || self.runtime.flat_ram() {
            return Err(AliasError::FlatRam);
        }
        if self.aliased() {
            return Err(AliasError::Open);
        }
        if fresh {
            self.snapshot_clocks(main);
        }
        // Live, then the executor's: the alias keeps live's guard and takes
        // the executor's many times over. The executor is one thread's.
        let mut live = main.memory();
        {
            let mut own = self.runtime.memory();
            if fresh {
                self.runtime.restore_tsc_last(main.tsc_last());
            }
            own.alias_ram(&mut live);
        }
        self.aliased.store(true, Ordering::Release);
        Ok(Alias {
            runtime: self.runtime.clone(),
            aliased: self.aliased.clone(),
            live: Some(live),
        })
    }

    /// Put back every byte the open alias's runs stored to, and journal
    /// the next store to each page afresh. Returns the pages restored. A
    /// no-op with no alias open.
    pub fn undo(&mut self) -> usize {
        if !self.aliased() {
            return 0;
        }
        self.runtime.memory().journal_undo()
    }

    /// The physical pages the open alias's runs stored to since it opened
    /// or since the last [`undo`](Self::undo), page-aligned, in the order
    /// they were first stored to.
    pub fn journaled(&self) -> Vec<u32> {
        self.runtime.memory().journaled_pages()
    }

    /// Call guest `entry` with `args` (pushed right to left, then a return
    /// to [`crate::exec::HARNESS_EXIT`]) on `cpu`'s stack in the view, and
    /// run it on this thread until it returns. `cpu.esp` must be in the
    /// view's writable memory. `cpu` is left as the call left it.
    pub fn call(
        &mut self,
        cpu: &mut CpuAbi,
        entry: u32,
        args: &[u32],
    ) -> Result<CallOutcome, ExecutorError> {
        if !self.ready() {
            return Err(ExecutorError::NoSnapshot);
        }
        // A new call from the host's own state: a fault an earlier run
        // ended with is dropped, not gone on from (fault_census).
        self.ctx.discard_fault();
        {
            let mut memory = self.ctx.memory();
            for &v in args.iter().rev().chain([crate::exec::HARNESS_EXIT].iter()) {
                let esp = cpu.esp.wrapping_sub(4);
                memory.set_u32(esp, v).map_err(ExecutorError::Stack)?;
                cpu.esp = esp;
            }
        }
        self.run_from(cpu, TransferAbi::jump(entry))
    }

    /// Enter a callee whose caller and return address are already in the
    /// COW stack. The outer frame returns to `HARNESS_EXIT` as in `call`.
    pub fn enter(&mut self, cpu: &mut CpuAbi) -> Result<CallOutcome, ExecutorError> {
        if !self.ready() {
            return Err(ExecutorError::NoSnapshot);
        }
        let entry = cpu.eip;
        self.ctx.discard_fault();
        self.run_from(cpu, TransferAbi::jump(entry))
    }

    /// Carry a run on by returning to `cpu.eip` with `cpu` as it is (nothing
    /// pushed; generated code's resume points take it):
    /// after an [`ExecutorError::Refused`] whose call someone else made, with
    /// `eip` the call's return address, `esp` past its arguments and the
    /// result in `eax`/`edx`. The run ends where the first [`call`](Self::call)
    /// would have: at its return to [`crate::exec::HARNESS_EXIT`]. The view
    /// and the context's continuations are as the refusal left them.
    pub fn resume(&mut self, cpu: &mut CpuAbi) -> Result<CallOutcome, ExecutorError> {
        if !self.ready() {
            return Err(ExecutorError::NoSnapshot);
        }
        self.run_from(cpu, TransferAbi::ret(cpu.eip))
    }

    fn run_from(
        &mut self,
        cpu: &mut CpuAbi,
        transfer: TransferAbi,
    ) -> Result<CallOutcome, ExecutorError> {
        self.execute(cpu, transfer, None)
    }

    /// Execute a segment up to its existing caller, or the first refused entry.
    pub fn run_to_return(
        &mut self,
        cpu: &mut CpuAbi,
        transfer: TransferAbi,
        entry_esp: u32,
        return_pc: u32,
    ) -> Result<CallOutcome, ExecutorError> {
        self.execute(cpu, transfer, Some((entry_esp, return_pc)))
    }

    fn execute(
        &mut self,
        cpu: &mut CpuAbi,
        transfer: TransferAbi,
        scope: Option<(u32, u32)>,
    ) -> Result<CallOutcome, ExecutorError> {
        if !self.ready() {
            return Err(ExecutorError::NoSnapshot);
        }
        *self.refused.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.refused_cpu = None;
        self.ctx.take_slice_spent();
        let runner = Runner {
            max_transfers: self.max_transfers,
        };
        let t = match scope {
            Some((esp, pc)) => runner.scoped(cpu, &mut self.ctx, transfer, esp, pc),
            None => runner.run_from(cpu, &mut self.ctx, transfer),
        };
        let accesses = self.ctx.take_slice_spent();
        self.last_accesses = accesses;
        if t.kind == abi::STOP && cpu.eip == crate::exec::HARNESS_EXIT {
            return Ok(CallOutcome { accesses });
        }
        if t.kind == abi::STOP && t.event_id == 0 && self.ctx.take_preempted().is_some() {
            return Err(ExecutorError::Cancelled);
        }
        if let Some((r, at)) = self
            .refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            self.refused_cpu = Some(at);
            return Err(ExecutorError::Refused(r));
        }
        Err(ExecutorError::Fault {
            transfer: t,
            event: self.ctx.event(t.event_id).cloned(),
        })
    }

    /// The physical pages the view stored to since the snapshot (or the
    /// last call of this), with the lines that differ from the snapshot,
    /// in address order.
    pub fn written(&mut self) -> Vec<WrittenPage> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        // Taking the guard publishes the inline C stores' dirty bits.
        let mut view = self.runtime.memory();
        let ranges = view
            .take_dirty(self.watch)
            .expect("the executor's own subscription");
        ranges
            .into_iter()
            .flat_map(|r| (r.addr..r.addr + r.len).step_by(PAGE_SIZE as usize))
            .map(|a| a & !CONTIGUOUS_BASE)
            .map(|physical| WrittenPage {
                physical,
                lines: view.changed_lines(base, physical),
            })
            .collect()
    }

    /// Merge what the view changed since the last flush (or the snapshot)
    /// into `main`'s live RAM now, in the middle of a run, so another
    /// guest thread there can read it: every page stored to since the last
    /// [`written`](Self::written) or flush, against `flushed`'s copy of it
    /// (the view's bytes at its last flush) or the snapshot's, except the
    /// physical ranges `skip`. `flushed` then holds the view's bytes of
    /// those pages. Before the final [`hand_back`](Self::hand_back), call
    /// [`unflush`](Self::unflush) so that bytes already merged are not
    /// merged again over what live RAM did since.
    pub fn flush(
        &mut self,
        main: &Runtime,
        flushed: &mut std::collections::BTreeMap<u32, Box<[u8]>>,
        skip: &[(u32, u32)],
    ) -> HandBack {
        let pages: Vec<u32> = self.written().iter().map(|w| w.physical).collect();
        let Some(base) = &self.base else {
            return HandBack::default();
        };
        let view = self.runtime.memory();
        let mut live = main.memory();
        let mut out = HandBack::default();
        for p in pages {
            let p = p & !(PAGE_SIZE - 1);
            let start = p as usize;
            let reference: &[u8] = match flushed.get(&p) {
                Some(r) => r,
                None => match base.bytes().get(start..start + PAGE_SIZE as usize) {
                    Some(b) => b,
                    None => continue,
                },
            };
            let h = live.merge_page(&view, reference, p, skip);
            out.bytes += h.bytes;
            out.conflicts += h.conflicts;
            out.lines += h.lines;
            if let Some(now) = view.physical_page(p) {
                flushed.insert(p, now.into());
            }
        }
        out
    }

    /// Before the final [`hand_back`](Self::hand_back) of a run that was
    /// [`flush`](Self::flush)ed: every byte of a flushed page the view has
    /// not changed since its flush goes back to the snapshot's value in the
    /// view (outside `skip`), so the hand-back leaves live RAM's byte there.
    pub fn unflush(
        &mut self,
        flushed: &std::collections::BTreeMap<u32, Box<[u8]>>,
        skip: &[(u32, u32)],
    ) {
        let Some(base) = &self.base else {
            return;
        };
        let mut view = self.runtime.memory();
        for (&p, copy) in flushed {
            let Some(now) = view.physical_page(p).map(<[u8]>::to_vec) else {
                continue;
            };
            let page: Vec<(u32, u32)> = skip
                .iter()
                .map(|&(s, n)| (s, s + n))
                .filter(|&(s, e)| s < p + PAGE_SIZE && e > p)
                .collect();
            let skipped = |at: u32| page.iter().any(|&(s, e)| (s..e).contains(&at));
            let mut i = 0usize;
            while i < now.len() {
                if now[i] != copy[i] || skipped(p + i as u32) {
                    i += 1;
                    continue;
                }
                let run = i;
                while i < now.len() && now[i] == copy[i] && !skipped(p + i as u32) {
                    i += 1;
                }
                view.restore_from(base, p + run as u32, (i - run) as u32);
            }
        }
    }

    /// Merge `written` (from [`written`](Self::written), filtered as the
    /// caller likes) into `main`'s live RAM ([`Guest::hand_back`]). Takes
    /// this executor's memory guard, then `main`'s.
    /// The bytes a [`hand_back`](Self::hand_back) of `written` would count
    /// as conflicts (both sides changed them, to different values), without
    /// merging: `(physical, live, view, base)` each, at most `limit`.
    pub fn conflicts(
        &self,
        main: &Runtime,
        written: &[WrittenPage],
        limit: usize,
    ) -> Vec<(u32, u8, u8, u8)> {
        let Some(base) = &self.base else {
            return Vec::new();
        };
        let view = self.runtime.memory();
        let live = main.memory();
        live.conflicts_with(&view, base, written, limit)
    }

    pub fn hand_back(&mut self, main: &Runtime, written: &[WrittenPage]) -> HandBack {
        self.hand_back_owned(main, written, &[])
    }

    /// [`hand_back`](Self::hand_back) with the physical ranges `owned`
    /// view-owned ([`Guest::hand_back_owned`]).
    pub fn hand_back_owned(
        &mut self,
        main: &Runtime,
        written: &[WrittenPage],
        owned: &[(u32, u32)],
    ) -> HandBack {
        let Some(base) = &self.base else {
            return HandBack::default();
        };
        let view = self.runtime.memory();
        let mut live = main.memory();
        live.hand_back_owned(&view, base, written, owned)
    }
}

/// An executor running on the main runtime's live RAM
/// ([`SecondExecutor::alias`]). The executor runs calls and
/// [`undo`](SecondExecutor::undo)es between rounds while it is open.
/// Dropping it undoes the last round, gives the main Guest its RAM back,
/// then lets go of the main runtime's memory guard, so live RAM is byte for
/// byte as it was when the alias opened, and the main Guest's write watch
/// has seen nothing. Drop the executor's own memory guards first.
pub struct Alias<'m> {
    runtime: Arc<Runtime>,
    aliased: Arc<AtomicBool>,
    live: Option<crate::ffi::MemoryGuard<'m>>,
}

impl Alias<'_> {
    /// Undo, give the RAM back and release the main guard now. Returns the
    /// pages the undo restored.
    pub fn close(mut self) -> usize {
        self.finish()
    }

    fn finish(&mut self) -> usize {
        let Some(mut live) = self.live.take() else {
            return 0;
        };
        let restored = self.runtime.memory().end_alias(&mut live);
        self.aliased.store(false, Ordering::Release);
        drop(live);
        restored
    }
}

impl Drop for Alias<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dispatch;
    use crate::guest::Permissions;

    const CODE: u32 = 0x10000;
    const DATA: u32 = 0x20000;
    const STACK: u32 = 0x30000;
    const HOOK: u32 = 0x11000;

    fn assert_send<T: Send>() {}

    fn main_runtime() -> Arc<Runtime> {
        let mut g = Guest::new();
        g.map_zeroed(CODE, 0x2000, Permissions::RX).unwrap();
        g.map_zeroed(DATA, 0x1000, Permissions::RW).unwrap();
        g.map_zeroed(STACK - 0x1000, 0x1000, Permissions::RW)
            .unwrap();
        let mut d = Dispatch::default();
        // A Rust "guest function": reads [DATA], writes it + arg at DATA+4,
        // returns it in eax (stdcall, one argument).
        d.register_override(CODE, "body", |cpu, ctx, _| {
            let mut m = ctx.memory();
            let arg = m.u32(cpu.esp + 4)?;
            let v = m.u32(DATA)?;
            m.set_u32(DATA + 4, v + arg)?;
            let ret = m.u32(cpu.esp)?;
            cpu.esp += 8;
            cpu.eax = v;
            Ok(TransferAbi::ret(ret))
        });
        d.register_override(HOOK, "hle hook", |cpu, ctx, _| {
            let ret = ctx.memory().u32(cpu.esp)?;
            cpu.esp += 4;
            Ok(TransferAbi::ret(ret))
        });
        d.register_override(
            kernel::function_token(128),
            "KeQuerySystemTime",
            |_, _, _| unreachable!(),
        );
        Runtime::new(g, d)
    }

    #[test]
    fn executor_is_send() {
        assert_send::<SecondExecutor>();
        assert_send::<CancelHandle>();
    }

    #[test]
    fn scoped_return_pops_the_original_slot_and_stops_before_the_caller() {
        let main = main_runtime();
        let esp = STACK - 8;
        {
            let mut m = main.memory();
            m.set_u32(esp, HOOK).unwrap();
            m.set_u32(esp + 4, 17).unwrap();
        }
        main.edit_dispatch(|d| assert!(d.mark_context_only(CODE)));
        let mut exec = SecondExecutor::generated_only(&main);
        exec.snapshot(&main);
        let mut cpu = CpuAbi {
            esp,
            ..Default::default()
        };
        assert!(
            matches!(exec.run_to_return(&mut cpu, TransferAbi::jump(CODE), esp, HOOK),
            Err(ExecutorError::Refused(r)) if r.target == CODE)
        );
        assert_eq!(exec.runtime().memory().u32(DATA + 4), Ok(0));

        let mut exec = SecondExecutor::new(&main, |_, _| false);
        exec.snapshot(&main);
        exec.run_to_return(&mut cpu, TransferAbi::jump(CODE), esp, HOOK)
            .unwrap();
        assert_eq!(cpu.esp, STACK);
        let view = exec.runtime().memory();
        assert_eq!(view.u32(esp), Ok(HOOK));
        assert_eq!(view.u32(DATA + 4), Ok(17));
    }

    #[test]
    fn a_call_runs_on_the_snapshot_and_its_writes_stay_private() {
        let main = main_runtime();
        main.memory().set_u32(DATA, 5).unwrap();
        let mut exec = SecondExecutor::new(&main, |addr, _| addr == CODE);
        assert!(matches!(
            exec.call(&mut CpuAbi::default(), CODE, &[]),
            Err(ExecutorError::NoSnapshot)
        ));
        exec.snapshot(&main);
        main.memory().set_u32(DATA, 9).unwrap();
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        let out = exec.call(&mut cpu, CODE, &[3]).unwrap();
        assert_eq!(
            (cpu.eax, cpu.esp),
            (5, STACK),
            "read the frozen 5, stdcall popped its argument"
        );
        assert!(
            out.accesses == 0,
            "a Rust override is not charged; generated code is"
        );
        assert_eq!(exec.runtime().memory().u32(DATA + 4).unwrap(), 8);
        assert_eq!(
            main.memory().u32(DATA + 4).unwrap(),
            0,
            "the view's write did not leak"
        );
        let written = exec.written();
        // DATA's page and the stack page.
        assert_eq!(written.len(), 2, "{written:x?}");
        let data_page = written
            .iter()
            .find(|p| p.lines == 1)
            .expect("DATA's line 0 changed");
        let merged = exec.hand_back(&main, &[*data_page]);
        assert_eq!(merged.bytes, 1);
        assert_eq!(main.memory().u32(DATA + 4).unwrap(), 8);
        assert_eq!(
            main.memory().u32(DATA).unwrap(),
            9,
            "the live side's own write stays"
        );
    }

    #[test]
    fn kernel_calls_and_disallowed_hle_are_refused_by_name() {
        let main = main_runtime();
        let mut exec = SecondExecutor::new(&main, |addr, _| addr == CODE);
        exec.snapshot(&main);
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        match exec.call(&mut cpu, HOOK, &[]) {
            Err(ExecutorError::Refused(r)) => {
                assert_eq!(
                    r,
                    Refusal {
                        target: HOOK,
                        name: "hle hook".into(),
                        ordinal: None,
                        return_pc: Some(crate::exec::HARNESS_EXIT)
                    }
                );
            }
            other => panic!("{other:?}"),
        }
        // Registered on main (KeQuerySystemTime) and not (KeTickCount's
        // neighbour KeBugCheck, 95): both refused, never run.
        for (ordinal, name) in [(128, "KeQuerySystemTime"), (95, "KeBugCheck")] {
            let mut cpu = CpuAbi {
                esp: STACK,
                ..CpuAbi::default()
            };
            let e = exec
                .call(&mut cpu, kernel::function_token(ordinal), &[0x1234])
                .unwrap_err();
            let ExecutorError::Refused(r) = &e else {
                panic!("{e:?}")
            };
            assert_eq!((r.ordinal, r.name.as_str()), (Some(ordinal), name));
            assert!(e.to_string().contains(name), "{e}");
        }
    }

    #[test]
    fn a_refusal_keeps_the_cpu_at_the_call_and_revert_undoes_a_change() {
        let main = main_runtime();
        let mut exec = SecondExecutor::new(&main, |addr, _| addr == CODE);
        exec.snapshot(&main);
        let mut cpu = CpuAbi {
            esp: STACK,
            ebx: 0x1234,
            ..CpuAbi::default()
        };
        exec.call(&mut cpu, CODE, &[3]).unwrap();
        assert!(exec.refused_cpu().is_none());
        let mut cpu = CpuAbi {
            esp: STACK,
            ebx: 0x1234,
            ..CpuAbi::default()
        };
        let e = exec
            .call(&mut cpu, kernel::function_token(128), &[0x99])
            .unwrap_err();
        assert!(matches!(e, ExecutorError::Refused(_)));
        let at = exec.refused_cpu().expect("the CPU at the refused call");
        assert_eq!(
            (at.eip, at.esp, at.ebx),
            (kernel::function_token(128), STACK - 8, 0x1234)
        );
        assert_eq!(
            exec.runtime().memory().u32(at.esp).unwrap(),
            crate::exec::HARNESS_EXIT,
            "the return address is on the view's stack"
        );
        // The first call wrote DATA+4 (= 0 + 3); revert puts the snapshot's
        // bytes back, so nothing of that page is handed back.
        let physical = main.memory().fold_address(DATA).unwrap() & !CONTIGUOUS_BASE;
        exec.revert(physical + 4, 4);
        assert_eq!(exec.runtime().memory().u32(DATA + 4).unwrap(), 0);
        let written = exec.written();
        assert!(
            written
                .iter()
                .all(|p| p.physical != physical || p.lines == 0),
            "{written:x?}"
        );
    }

    #[test]
    fn a_shared_watch_moves_the_main_sides_dirty_pages_to_the_view() {
        let main = main_runtime();
        let id = {
            let mut g = main.memory();
            let id = g.subscribe_writes("d3d");
            g.watch_writes(id, CONTIGUOUS_BASE, RAM_SIZE as u32)
                .unwrap();
            id
        };
        let mut exec = SecondExecutor::new(&main, |addr, _| addr == CODE);
        exec.share_watch("d3d");
        main.memory().set_u32(DATA, 1).unwrap();
        exec.snapshot(&main);
        assert!(
            main.memory().take_dirty(id).unwrap().is_empty(),
            "moved to the view"
        );
        let mut view = exec.runtime().memory();
        let moved = view.take_dirty(id).expect("the same id on the view");
        assert_eq!(moved.len(), 1, "{moved:x?}");
        view.set_u32(DATA + 8, 2).unwrap();
        assert_eq!(
            view.take_dirty(id).unwrap().len(),
            1,
            "the view's own write"
        );
        drop(view);
        // The executor's own subscription is unaffected.
        assert!(!exec.written().is_empty());
    }

    #[test]
    fn an_allowed_override_runs_and_cancel_stops_a_run() {
        let main = main_runtime();
        let mut exec = SecondExecutor::new(&main, |addr, _| addr == HOOK);
        exec.snapshot(&main);
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        exec.call(&mut cpu, HOOK, &[]).unwrap();
        assert_eq!(cpu.esp, STACK);
        exec.cancel_handle().cancel();
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        assert!(matches!(
            exec.call(&mut cpu, HOOK, &[]),
            Err(ExecutorError::Cancelled)
        ));
    }

    /// Four RW pages, and a second virtual mapping of the first one's
    /// physical page.
    const WIDE: u32 = 0x40000;
    const MIRROR: u32 = 0x50000;
    /// A Rust "guest function": `count` pseudo-random stores from `seed`
    /// into WIDE and MIRROR, one 8-byte store across WIDE's first two
    /// pages, then, when `refuse` is set, a call to a kernel import, which
    /// the executor refuses (stdcall, three arguments).
    const SCRIBBLE: u32 = CODE + 0x200;

    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    fn alias_runtime() -> Arc<Runtime> {
        let main = main_runtime();
        main.edit_dispatch(|d| {
            d.register_override(SCRIBBLE, "scribble", |cpu, ctx, _| {
                let mut m = ctx.memory();
                let count = m.u32(cpu.esp + 4)?;
                let mut state = u64::from(m.u32(cpu.esp + 8)?) | 1 << 40;
                let refuse = m.u32(cpu.esp + 12)? != 0;
                for _ in 0..count {
                    let r = next(&mut state);
                    let at = if r & 7 == 0 {
                        MIRROR + (r >> 8) as u32 % 0xffc
                    } else {
                        WIDE + (r >> 8) as u32 % 0x3ffc
                    };
                    m.set_u32(at, (r >> 32) as u32)?;
                }
                m.write(WIDE + 0xffc, [0xab; 8])?;
                if refuse {
                    let ret = m.u32(cpu.esp)?;
                    return m.call(cpu, kernel::function_token(128), ret);
                }
                m.ret(cpu, 12)
            });
        });
        {
            let mut g = main.memory();
            g.map_zeroed(WIDE, 0x4000, Permissions::RW).unwrap();
            let physical = g.fold_address(WIDE).unwrap() & !CONTIGUOUS_BASE;
            g.map(MIRROR, 0x1000, physical, Permissions::RW).unwrap();
            let mut state = 0x9e37_79b9_7f4a_7c15;
            for at in (WIDE..WIDE + 0x4000).step_by(4) {
                g.set_u32(at, next(&mut state) as u32).unwrap();
            }
        }
        main
    }

    fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
        a.iter().zip(b).position(|(x, y)| x != y)
    }

    #[test]
    fn alias_first_keeps_native_watches_and_restores_snapshot_tracking() {
        let main = alias_runtime();
        let mut exec = SecondExecutor::for_alias(&main, |_, _| false);
        let before = main.memory().u32(WIDE).unwrap();
        let alias = exec.alias(&main).unwrap();
        {
            let mut g = exec.runtime().memory();
            g.prepare_fast_pages();
            let native = g.subscribe_writes("native");
            g.watch_writes(native, CONTIGUOUS_BASE, RAM_SIZE as u32).unwrap();
            g.set_u32(WIDE, !before).unwrap();
            assert!(g.has_dirty(native));
            assert!(!g.has_dirty(exec.watch));
        }
        assert_eq!(alias.close(), 1);
        assert_eq!(main.memory().u32(WIDE).unwrap(), before);
        exec.snapshot(&main);
        exec.runtime().memory().set_u32(WIDE, !before).unwrap();
        assert_eq!(exec.written().len(), 1);
        assert_eq!(main.memory().u32(WIDE).unwrap(), before);
    }

    #[test]
    fn an_alias_stores_to_live_ram_in_place_and_undo_puts_every_byte_back() {
        for fast in [false, true] {
            let main = alias_runtime();
            let watch = {
                let mut g = main.memory();
                let id = g.subscribe_writes("live");
                g.watch_writes(id, CONTIGUOUS_BASE, RAM_SIZE as u32).unwrap();
                id
            };
            let wide = main.memory().fold_address(WIDE).unwrap() & !CONTIGUOUS_BASE;
            let stack = (main.memory().fold_address(STACK - 4).unwrap() & !CONTIGUOUS_BASE)
                & !(PAGE_SIZE - 1);
            let before = main.memory().physical_ram().to_vec();
            let mut exec = SecondExecutor::new(&main, |addr, _| addr == SCRIBBLE);
            if fast {
                // The page table generated code would build; Rust stores use it too.
                exec.runtime().memory().prepare_fast_pages();
            }
            let mut rounds = Vec::new();
            for round in 0..3 {
                let alias = exec.alias(&main).unwrap();
                let mut state = 0x2545_f491_4f6c_dd1d;
                {
                    let mut m = exec.runtime().memory();
                    for _ in 0..300 {
                        let r = next(&mut state);
                        let len = 1 + (r & 15) as usize;
                        let at = WIDE + (r >> 8) as u32 % (0x4000 - len as u32);
                        m.write_bytes(at, &r.to_le_bytes().repeat(2)[..len], 1).unwrap();
                    }
                    // Across a page boundary, and through the second mapping.
                    m.write_bytes(WIDE + 0x1ffe, &[1, 2, 3, 4], 1).unwrap();
                    m.set_u32(MIRROR + 8, 0x5a5a_5a5a).unwrap();
                    assert_eq!(m.u32(WIDE + 8), Ok(0x5a5a_5a5a), "one physical page");
                }
                let mut cpu = CpuAbi {
                    esp: STACK,
                    ..CpuAbi::default()
                };
                exec.call(&mut cpu, SCRIBBLE, &[200, 7, 0]).unwrap();
                assert_eq!(cpu.esp, STACK);
                assert_eq!(exec.runtime().memory().read::<8>(WIDE + 0xffc), Ok([0xab; 8]));
                // A call refused part way, after its stores.
                let mut cpu = CpuAbi {
                    esp: STACK,
                    ..CpuAbi::default()
                };
                let e = exec.call(&mut cpu, SCRIBBLE, &[50, 9, 1]).unwrap_err();
                assert!(matches!(e, ExecutorError::Refused(_)), "{e:?}");
                let mut pages = exec.journaled();
                let listed = pages.len();
                pages.sort_unstable();
                pages.dedup();
                assert_eq!(pages.len(), listed, "round {round}: each page saved once");
                if round == 1 {
                    // An undo in the middle of an alias, then stores again.
                    assert_eq!(exec.undo(), listed);
                    assert!(exec.journaled().is_empty());
                    let m = exec.runtime().memory();
                    assert_eq!(first_difference(m.physical_ram(), &before), None);
                    drop(m);
                    exec.runtime().memory().set_u32(WIDE, 1).unwrap();
                    assert_eq!(exec.journaled(), vec![wide]);
                }
                drop(alias);
                let mut m = main.memory();
                assert_eq!(
                    first_difference(m.physical_ram(), &before),
                    None,
                    "fast {fast}, round {round}: live RAM is as it was"
                );
                assert!(m.take_dirty(watch).unwrap().is_empty(), "the live watch saw nothing");
                drop(m);
                rounds.push(pages);
            }
            let mut want = vec![wide, wide + 0x1000, wide + 0x2000, wide + 0x3000, stack];
            want.sort_unstable();
            for (round, pages) in rounds.iter().enumerate() {
                assert_eq!(pages, &want, "fast {fast}, round {round}: the same pages again");
            }
            assert!(
                matches!(
                    exec.call(&mut CpuAbi::default(), SCRIBBLE, &[]),
                    Err(ExecutorError::NoSnapshot)
                ),
                "no alias open, no snapshot"
            );
        }
    }

    #[test]
    fn an_alias_undoes_on_a_panic() {
        let main = alias_runtime();
        let before = main.memory().physical_ram().to_vec();
        let mut exec = SecondExecutor::new(&main, |_, _| false);
        exec.runtime().memory().prepare_fast_pages();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _alias = exec.alias(&main).unwrap();
            exec.runtime().memory().set_u32(WIDE + 0x100, 7).unwrap();
            exec.runtime().memory().set_u32(DATA, 7).unwrap();
            panic!("a build bug");
        }));
        assert!(caught.is_err());
        assert_eq!(first_difference(main.memory().physical_ram(), &before), None);
        // The journal is armed again: the next alias saves the page afresh.
        let alias = exec.alias(&main).unwrap();
        exec.runtime().memory().set_u32(WIDE + 0x100, 8).unwrap();
        assert_eq!(exec.journaled().len(), 1);
        assert_eq!(alias.close(), 1);
        assert_eq!(first_difference(main.memory().physical_ram(), &before), None);
    }

    #[test]
    fn a_snapshot_after_an_alias_does_not_journal() {
        let main = alias_runtime();
        let mut exec = SecondExecutor::new(&main, |_, _| false);
        exec.runtime().memory().prepare_fast_pages();
        exec.alias(&main).unwrap().close();
        exec.snapshot(&main);
        exec.runtime().memory().set_u32(WIDE, 3).unwrap();
        assert!(!exec.runtime().memory().journaling());
        assert_eq!(exec.runtime().memory().u32(WIDE), Ok(3), "the view keeps its store");
        assert_ne!(main.memory().u32(WIDE), Ok(3), "in its own copy");
    }

    /// Generated code that returns to its caller, as a native fixture.
    #[allow(unsafe_code)]
    unsafe extern "C" fn native_return(
        cpu: *mut CpuAbi,
        exec: *mut crate::ExecCtxOpaque,
        _: u32,
    ) -> TransferAbi {
        // SAFETY: the runner's exclusive pair, for this call only.
        unsafe {
            crate::ffi::with_context(cpu, exec, |cpu, ctx| {
                ctx.memory().ret(cpu, 0).expect("the return address is on the stack")
            })
        }
    }

    /// A host audit's coverage lives on the main runtime; a generated entry
    /// that only the executor runs (the phantom bots' input builder) is
    /// counted there too, or a slim host built from the audit leaves it to
    /// the interpreter.
    #[test]
    #[allow(unsafe_code)]
    fn a_host_audit_counts_generated_entries_the_executor_runs() {
        const NATIVE: u32 = CODE + 0x100;
        let mut g = Guest::new();
        g.map_zeroed(CODE, 0x2000, Permissions::RX).unwrap();
        g.map_zeroed(STACK - 0x1000, 0x1000, Permissions::RW)
            .unwrap();
        let mut d = Dispatch::default();
        // SAFETY: the fixture keeps the handler ABI and touches only the
        // pair it is given.
        unsafe {
            d.register_generated(NATIVE, crate::cpu::ABI_VERSION, native_return)
                .unwrap()
        };
        let main = Runtime::new(g, d);
        main.enable_guest_coverage(
            &[crate::H2GenEntry {
                addr: NATIVE,
                kind: 0,
                handler: Some(native_return as crate::GuestFn),
                abi_version: None,
            }],
            &[],
        );
        let mut exec = SecondExecutor::new(&main, |_, _| false);
        exec.snapshot(&main);
        let mut cpu = CpuAbi {
            esp: STACK,
            ..CpuAbi::default()
        };
        exec.call(&mut cpu, NATIVE, &[]).unwrap();
        assert_eq!(cpu.esp, STACK);
        let coverage = main.guest_coverage().unwrap();
        assert_eq!(coverage.functions, std::collections::BTreeSet::from([NATIVE]));
        assert_eq!(
            coverage.selectors,
            std::collections::BTreeSet::from([(NATIVE, NATIVE)])
        );
        assert_eq!(coverage.unmapped, 0);
        assert_eq!(exec.runtime().guest_coverage(), Some(coverage));
    }
}
