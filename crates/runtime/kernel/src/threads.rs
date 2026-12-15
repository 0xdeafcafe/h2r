//! A single host thread drives separate guest CPUs and execution contexts.
//! Blocking HLE calls save an explicit return transfer, never a host stack.
use crate::layout::{ethread, kpcr, kthread};
use crate::ord;
use crate::{
    Action, Core, Error, Kernel,
    abi::{Args, Value},
    memory::round_up,
    periodic, status,
    sync::{self, Object, Wait},
    timers,
};
use runtime::{
    CpuAbi, Event, ExecCtx, Guest, GuestFault, LoadedImage, Runner, Runtime, TransferAbi,
    guest::{Access, PAGE_SIZE},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const FX_SAVE_SIZE: u32 = 0x210;
/// The title process's base priority (NORMAL_BASE_PRIORITY); every thread
/// starts at it. The scheduler runs the highest-priority ready thread.
pub const PROCESS_BASE_PRIORITY: i8 = 8;
/// LOW_REALTIME_PRIORITY and HIGH_PRIORITY bound the two priority classes.
const LOW_REALTIME_PRIORITY: i32 = 16;
const HIGH_PRIORITY: i32 = 31;
/// ExecCtx thread ID used while a DPC routine runs. No KTHREAD has it, so
/// blocking calls and thread-only services stop inside a DPC.
pub const DPC_THREAD_ID: u32 = 0;
/// Kernel-owned DPC stack.
const DPC_STACK_SIZE: u32 = 0x4000;

struct ThreadLayout {
    tid: u32,
    bottom: u32,
    top: u32,
    tls: u32,
    esp: u32,
    start: u32,
}

#[derive(Debug, Clone)]
pub(crate) enum State {
    Ready,
    Running,
    Suspended,
    Waiting(Wait),
    Sleeping(u64),
    Terminated(u32),
}
pub(crate) struct Record {
    pub object: u32,
    pub tls: u32,
    pub state: State,
    pub suspend_count: u32,
    pub initial_cpu: Option<CpuAbi>,
    pub resume: TransferAbi,
    pub wake_value: Option<Value>,
    pub tib: [u32; 7],
    pub irql: u8,
    pub polling: bool,
    /// Charged accesses since the thread last yielded or polled.
    pub work_since_poll: u64,
    /// The last poll followed at least [`POLL_WORK`] of charged work: a
    /// cooperative handoff by a thread that is getting things done, which
    /// may let timers and sleeps arrive but not a periodic deadline.
    pub productive: bool,
    /// KeSetBasePriorityThread state: base priority and saturation (-1/0/1).
    pub base_priority: i8,
    /// KTHREAD Priority, the one the scheduler orders ready threads by.
    pub priority: i8,
    pub saturation: i8,
}

pub struct Thread {
    pub id: u32,
    pub object: u32,
    pub tls: u32,
    pub cpu: CpuAbi,
    pub ctx: ExecCtx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Complete {
        exits: BTreeMap<u32, u32>,
    },
    Stopped {
        thread: u32,
        transfer: TransferAbi,
    },
    /// No runnable thread and no timed wake. This is a diagnostic, not success.
    Deadlock {
        threads: Vec<u32>,
    },
    SliceLimit,
}

pub struct Machine {
    pub kernel: Arc<Kernel>,
    pub runtime: Arc<Runtime>,
    threads: BTreeMap<u32, Thread>,
    schedule: Vec<u32>,
    dropped_schedule: u64,
    stopped: Option<RunOutcome>,
    /// Context of the most recent DPC routine, kept for stop inspection.
    dpc: Option<Thread>,
    dpc_stack_top: u32,
    /// DPCs already run in the current drain (since the last thread slice).
    drained: BTreeSet<timers::Queued>,
    pub max_transfers_per_slice: u64,
    /// Guest memory accesses a thread may make before generated code gives
    /// up its slice at a loop header or transfer (`runtime::preempt`).
    /// `None` keeps the purely cooperative schedule: threads switch only
    /// in blocking kernel calls.
    /// With a slice set, every thread slice also charges the accesses it
    /// made to logical time ([`ACCESSES_PER_TICK`]).
    pub preempt_slice: Option<u64>,
    /// Slices that ended in preemption rather than a kernel call.
    preemptions: u64,
    /// What a slice that spends `max_transfers_per_slice` does. `None`, the
    /// default: the machine stops on `Event::TransferLimit`. `Some(n)`, for
    /// a host that steps the machine on its own one thread (the browser's
    /// page): the slice ends there, `run` returns `SliceLimit` at once, and
    /// the thread is held: the next `run` resumes it first, before any DPC
    /// or other thread, as if the slice had gone on. A thread held `n`
    /// times in a row stops on `TransferLimit` at the next spent budget.
    /// The host's own work between the two runs (its background jobs and
    /// services, which natively run on threads of their own) is what a
    /// thread spinning on that work waits for.
    pub transfer_yields: Option<u64>,
    /// The thread a spent transfer budget held, for the next `run`.
    held: Option<u32>,
    /// Slices in a row that ended on a spent budget.
    held_runs: u64,
    /// Slices that ended on a spent budget, all told.
    transfer_yields_taken: u64,
    /// Holds the host back so logical time does not run ahead of wall time
    /// (`crate::pacer`). None, the default, runs as fast as the host can.
    pub pacer: Option<crate::pacer::Pacer>,
}

/// The rate at which executed guest work moves logical time: accesses by
/// generated code per 100 ns clock tick, one per nanosecond. A harness
/// rate, not a calibrated Xbox timing model: simple and reproducible, about
/// 66 us per default slice (15 slices per guest millisecond). Accesses are
/// not cycles; register-only work, access width and cache behaviour are
/// not costed.
pub const ACCESSES_PER_TICK: u64 = 100;

/// Charged accesses between two yields (or Delay(0)s) above which the second
/// is a productive handoff, not an idle poll: one clock tick of work. A
/// polling loop reads its flag and calls back in with a handful; a worker
/// handing off between units of work does more. Uncharged work (Rust
/// overrides) looks idle.
pub const POLL_WORK: u64 = ACCESSES_PER_TICK;

/// The timeline counter of logical time, in microseconds, sampled after
/// every slice's charge and every idle advance ([`timeline::Cat::Sched`]).
/// Its rise over a frame against the frame's wall time is the pacing
/// ratio `h2 profile budget` reports.
pub const LOGICAL_COUNTER: &str = "logical us";

impl Record {
    /// The thread is about to poll (NtYieldExecution, Delay(0)): classify
    /// the work it did since its last poll.
    pub(crate) fn poll(&mut self) {
        self.polling = true;
        self.productive = self.work_since_poll >= POLL_WORK;
        self.work_since_poll = 0;
    }
}

impl Machine {
    /// Attach before executing image entry; CPU must still have its initial
    /// single return word. Startup arithmetic and the TLS index store stay guest.
    pub fn new(
        runtime: Arc<Runtime>,
        kernel: Arc<Kernel>,
        mut cpu: CpuAbi,
        stack_bottom: u32,
        stack_top: u32,
    ) -> Result<Self, Error> {
        {
            let mut core = kernel.lock();
            if !core.threads.is_empty() {
                return Err(Error::Invalid("kernel already has attached threads"));
            }
            if !cpu.valid_abi()
                || cpu.esp
                    != stack_top
                        .checked_sub(4)
                        .ok_or(Error::Invalid("entry stack"))?
            {
                return Err(Error::Invalid("attach requires pristine entry stack"));
            }
            let mut memory = runtime.memory();
            let template = core.tls_template(&memory)?;
            let tls_size = template
                .as_ref()
                .map_or(0, |v| round_up(v.len() as u32, 16).unwrap() + 4);
            let tib_top = stack_top
                .checked_sub(FX_SAVE_SIZE)
                .ok_or(Error::Invalid("entry stack size"))?;
            let new_esp = tib_top
                .checked_sub(tls_size + 4)
                .filter(|v| *v >= stack_bottom)
                .ok_or(Error::Invalid("entry stack too small"))?;
            memory.check(new_esp, (stack_top - new_esp) as usize, Access::Write, 1)?;
            let return_pc = memory.u32(cpu.esp)?;
            let object = core
                .memory
                .internal(&mut memory, ethread::SIZE)
                .map_err(Error::Resource)?;
            let tls = if tls_size == 0 { 0 } else { tib_top - tls_size };
            core.initialize_stack(&mut memory, stack_top, tls, template.as_deref())?;
            cpu.esp = new_esp;
            cpu.fs_base = core.kpcr;
            memory.set_u32(new_esp, return_pc)?;
            core.initialize_thread(
                &mut memory,
                object,
                ThreadLayout {
                    tid: 1,
                    bottom: stack_bottom,
                    top: stack_top,
                    tls,
                    esp: cpu.esp,
                    start: cpu.eip,
                },
            )?;
            let kpcr = core.kpcr;
            core.threads.insert(
                1,
                Record {
                    object,
                    tls,
                    state: State::Ready,
                    suspend_count: 0,
                    initial_cpu: Some(cpu),
                    resume: TransferAbi::jump(cpu.eip),
                    wake_value: None,
                    tib: [u32::MAX, tib_top, stack_bottom, 0, 0, 0, kpcr],
                    irql: 0,
                    polling: false,
                    work_since_poll: 0,
                    productive: false,
                    base_priority: PROCESS_BASE_PRIORITY,
                    priority: PROCESS_BASE_PRIORITY,
                    saturation: 0,
                },
            );
            core.objects.insert(object, Object::Thread { tid: 1 });
            core.unstarted = true;
            core.ready.push_back(1);
            core.next_tid = 2;
        }
        let mut machine = Self {
            kernel,
            runtime,
            threads: BTreeMap::new(),
            schedule: Vec::new(),
            dropped_schedule: 0,
            stopped: None,
            dpc: None,
            dpc_stack_top: 0,
            drained: BTreeSet::new(),
            max_transfers_per_slice: 1_000_000,
            preempt_slice: Some(runtime::preempt::DEFAULT_SLICE),
            preemptions: 0,
            transfer_yields: None,
            held: None,
            held_runs: 0,
            transfer_yields_taken: 0,
            pacer: None,
        };
        machine.collect_threads()?;
        Ok(machine)
    }
    pub fn from_image(image: &mut LoadedImage) -> Result<Self, Error> {
        let kernel = Kernel::for_image(image)?;
        Self::new(
            Arc::clone(&image.runtime),
            kernel,
            image.cpu,
            image.stack_bottom,
            image.stack_top,
        )
    }
    pub fn thread(&self, id: u32) -> Option<&Thread> {
        self.threads.get(&id)
    }
    #[cfg(test)]
    pub(crate) fn thread_mut(&mut self, id: u32) -> Option<&mut Thread> {
        self.threads.get_mut(&id)
    }
    /// The machine stopped: `run` returns the same outcome again.
    pub fn is_stopped(&self) -> bool {
        self.stopped.is_some()
    }
    /// The CPU/context of the last DPC routine run (`DPC_THREAD_ID`). A
    /// `RunOutcome::Stopped` naming that thread refers to this context.
    pub fn dpc_thread(&self) -> Option<&Thread> {
        self.dpc.as_ref()
    }
    pub fn threads(&self) -> impl Iterator<Item = &Thread> {
        self.threads.values()
    }
    /// Retained scheduled thread IDs, oldest first (`limits::MAX_SCHEDULE`).
    pub fn schedule(&self) -> &[u32] {
        &self.schedule
    }
    /// Scheduled entries dropped from the front of `schedule()` by its budget.
    pub fn dropped_schedule(&self) -> u64 {
        self.dropped_schedule
    }
    /// How many slices ended because the thread was preempted.
    pub fn preemptions(&self) -> u64 {
        self.preemptions
    }
    /// The thread a spent transfer budget is holding for the next `run`
    /// ([`Machine::transfer_yields`]).
    pub fn held(&self) -> Option<u32> {
        self.held
    }
    /// How many slices ended on a spent transfer budget and were held.
    pub fn transfer_yields_taken(&self) -> u64 {
        self.transfer_yields_taken
    }
    /// After installing a missing HLE handler, retry the stopped kernel frame.
    /// Faults, bugchecks and firmware exits retain their terminal diagnostics.
    pub fn retry_kernel_call(&mut self) -> Result<(), Error> {
        let Some(RunOutcome::Stopped { thread, transfer }) = self.stopped.as_ref() else {
            return Err(Error::Invalid("machine is not stopped at a kernel call"));
        };
        let Some(guest) = self.threads.get(thread) else {
            return Err(Error::Invalid("a stopped DPC routine cannot be retried"));
        };
        let Some(Event::KernelCall(call)) = guest.ctx.event(transfer.event_id) else {
            return Err(Error::Invalid("faults cannot be retried as kernel entries"));
        };
        if matches!(
            call.ordinal,
            ord::HAL_RETURN_TO_FIRMWARE
                | ord::KE_BUG_CHECK
                | ord::KE_BUG_CHECK_EX
                | ord::PS_TERMINATE_SYSTEM_THREAD
        ) || transfer.kind != runtime::abi::STOP
        {
            return Err(Error::Invalid("terminal kernel call cannot be retried"));
        }
        let mut core = self.kernel.lock();
        let record = core.threads.get_mut(thread).unwrap();
        self.runtime
            .memory()
            .set_u8(record.object + kthread::STATE, 1)?;
        record.resume = TransferAbi::jump(guest.cpu.eip);
        record.state = State::Ready;
        core.ready.push_front(*thread);
        self.stopped = None;
        Ok(())
    }
    fn collect_threads(&mut self) -> Result<(), Error> {
        let mut core = self.kernel.lock();
        if !core.unstarted {
            return Ok(());
        }
        // Cleared first: a fault below leaves the rest for the next call
        // only if it sets the flag again, so set it back on the way out.
        core.unstarted = false;
        let core = &mut *core;
        for (&id, record) in &mut core.threads {
            if let Some(mut cpu) = record.initial_cpu.take() {
                let mut ctx = ExecCtx::new(Arc::clone(&self.runtime), id);
                if id != 1 {
                    let entry = cpu.eip;
                    // Owned completion survives child waits/stops and runs
                    // only when the guest SystemRoutine actually returns.
                    // A snapshot load makes it again at the same token.
                    record.resume = ctx.call_guest_rebuildable(
                        &mut cpu,
                        &mut self.runtime.memory(),
                        entry,
                        crate::quiesce::THREAD_RETURN,
                        [0; 4],
                        crate::snapshot::thread_return(&self.kernel),
                    )?;
                    self.runtime
                        .memory()
                        .set_u32(record.object + kthread::KERNEL_STACK, cpu.esp)?;
                }
                self.threads.insert(
                    id,
                    Thread {
                        id,
                        object: record.object,
                        tls: record.tls,
                        cpu,
                        ctx,
                    },
                );
            }
        }
        Ok(())
    }
    /// Run until all threads terminate, an unsupported boundary/fault, deadlock,
    /// or this many cooperative slices. The limit never implies guest success.
    pub fn run(&mut self, max_slices: u64) -> Result<RunOutcome, Error> {
        if let Some(outcome) = &self.stopped {
            return Ok(outcome.clone());
        }
        for _ in 0..max_slices {
            // The whole iteration: what the slice and DPC spans inside it
            // leave is scheduler work (docs/live/sim-bench/notes/menu-budget.md).
            let _machine = timeline::sim_loop::host("scheduler");
            let _schedule = timeline::span(timeline::Cat::Sched, timeline::Track::Host, "schedule");
            self.collect_threads()?;
            let live = {
                let mut core = self.kernel.lock();
                let mut memory = self.runtime.memory();
                // Completions queued under a Guest guard are applied here, with
                // kernel state then guest memory locked in the usual order.
                self.kernel
                    .drain_deferred_into_failures(&mut core, &mut memory);
                core.wake(&mut memory)?;
                let live = core
                    .threads
                    .values()
                    .any(|r| !matches!(r.state, State::Terminated(_)));
                // A ready poller sees what a drain did before the clock
                // moves on: no advance between a DPC and the next slice.
                if live
                    && core.dpcs.is_empty()
                    && (self.drained.is_empty() || core.ready.is_empty())
                    && core.idle()
                {
                    let deadline = core.idle_deadline();
                    if let Some(deadline) = deadline {
                        timeline::instant_arg(
                            timeline::Cat::Kernel,
                            timeline::Track::Host,
                            "idle: clock to deadline",
                            "ticks",
                            deadline.saturating_sub(core.clock.counter()),
                        );
                        core.clock.advance_to(deadline)?;
                        timeline::counter(
                            timeline::Cat::Sched,
                            LOGICAL_COUNTER,
                            core.clock.counter() / 10,
                        );
                        core.write_tick(&mut memory)?;
                        // A new instant starts a new drain: a DPC run at
                        // the last deadline (a periodic source's, say) may
                        // run again for this one before any thread.
                        self.drained.clear();
                        // The polling threads have had their idle time: each
                        // gets a slice before the clock may move again, so a
                        // periodic timer cannot keep the clock (and its DPC)
                        // ahead of a yielding thread forever.
                        let core = &mut *core;
                        for id in &core.ready {
                            core.threads.get_mut(id).unwrap().polling = false;
                        }
                        core.wake(&mut memory)?;
                    }
                }
                live
            };
            if let Some(pacer) = &mut self.pacer {
                // After any idle advance and before the DPC or thread that
                // runs at that time, with no lock held: what the guest does
                // next happens no earlier in wall time than in logical time,
                // and a host thread reading guest memory is not held up.
                let now = self.kernel.lock().clock.counter();
                let _p = timeline::phase::enter(timeline::phase::Phase::Pace);
                let _t = timeline::span(timeline::Cat::Sched, timeline::Track::Host, "pacer wait");
                let _pace = timeline::sim_loop::host("pacer");
                pacer.wait(now);
            }
            // A held thread goes on before anything else: nothing ran on
            // the guest's CPU while the host had it back.
            let held = self.held.take();
            let tid = {
                let mut core = self.kernel.lock();
                let mut memory = self.runtime.memory();
                // DISPATCH_LEVEL work runs before any thread gets a slice, and
                // a drain runs every queued DPC, chains of distinct DPCs
                // included, in queue order. Only a DPC that comes round again
                // in the same drain (one that re-arms its own timer due now,
                // say) stays queued until a ready thread's next slice; DPCs
                // queued behind it still run now. So a DPC cycle cannot
                // starve threads, and finite DPC work still precedes them.
                let next = if held.is_some() {
                    None
                } else if core.ready.is_empty() {
                    (!core.dpcs.is_empty()).then_some(0)
                } else {
                    core.dpcs.iter().position(|d| !self.drained.contains(d))
                };
                if live && let Some(index) = next {
                    let work = core.take_dpc(&mut memory, index)?.expect("queued DPC");
                    drop(memory);
                    drop(core);
                    let outcome = match work {
                        timers::DpcWork::Guest(call) => {
                            self.drained.insert(timers::Queued::Kdpc(call.arguments[0]));
                            self.run_dpc(call)?
                        }
                        timers::DpcWork::Host(id) => {
                            self.drained.insert(timers::Queued::Host(id));
                            self.run_periodic(id)?
                        }
                    };
                    if let Some(outcome) = outcome {
                        return Ok(outcome);
                    }
                    continue;
                }
                self.drained.clear();
                let picked = held
                    .and_then(|t| core.take_ready(t))
                    .or_else(|| core.pop_ready());
                let Some(tid) = picked else {
                    let pending: Vec<_> = core
                        .threads
                        .iter()
                        .filter(|(_, r)| !matches!(r.state, State::Terminated(_)))
                        .map(|(&id, _)| id)
                        .collect();
                    if pending.is_empty() {
                        let exits = core
                            .threads
                            .iter()
                            .map(|(&id, r)| {
                                (
                                    id,
                                    match r.state {
                                        State::Terminated(s) => s,
                                        _ => unreachable!(),
                                    },
                                )
                            })
                            .collect();
                        return Ok(RunOutcome::Complete { exits });
                    }
                    return Ok(RunOutcome::Deadlock { threads: pending });
                };
                let kpcr = core.kpcr;
                let record = core.threads.get_mut(&tid).unwrap();
                if !matches!(record.state, State::Ready) {
                    return Err(Error::Invalid("ready queue state mismatch"));
                }
                record.state = State::Running;
                record.polling = false;
                timeline::wait_end(tid);
                let thread = self.threads.get_mut(&tid).unwrap();
                if let Some(value) = record.wake_value.take() {
                    match value {
                        Value::U32(v) => thread.cpu.eax = v,
                        Value::U64(v) => {
                            thread.cpu.eax = v as u32;
                            thread.cpu.edx = (v >> 32) as u32;
                        }
                        Value::Void => {}
                    }
                }
                for (i, value) in record.tib.iter().enumerate() {
                    memory.set_u32(kpcr + i as u32 * 4, *value)?;
                }
                memory.set_u32(kpcr + kpcr::SELF_PCR, kpcr)?;
                memory.set_u32(kpcr + kpcr::PRCB, kpcr + kpcr::CURRENT_THREAD)?;
                memory.set_u8(kpcr + kpcr::IRQL, record.irql)?;
                memory.set_u32(kpcr + kpcr::CURRENT_THREAD, record.object)?;
                memory.set_u32(record.object + kthread::KERNEL_STACK, thread.cpu.esp)?;
                memory.set_u8(record.object + kthread::STATE, 2)?; // Running
                tid
            };
            crate::push_bounded(
                &mut self.schedule,
                crate::limits::MAX_SCHEDULE,
                &mut self.dropped_schedule,
                tid,
            );
            let thread = self.threads.get_mut(&tid).unwrap();
            let mut resume = self.kernel.lock().threads[&tid].resume;
            let mut slice =
                timeline::span(timeline::Cat::Guest, timeline::Track::Guest(tid), "slice");
            let mut charged = 0u64;
            // Frame stats charge a guest scope (the render front-end) only
            // to the thread that opened it.
            let slice_began = timeline::host_clock::Instant::now();
            timeline::phase::guest_thread(Some(tid));
            let running = timeline::sim_loop::runner(tid);
            let yields = self.transfer_yields.is_some_and(|n| self.held_runs < n);
            let (transfer, preempted, spent) = loop {
                if let Some(accesses) = self.preempt_slice {
                    thread.ctx.arm_preemption(accesses);
                }
                thread.ctx.yield_at_transfer_limit(yields);
                let transfer = Runner {
                    max_transfers: self.max_transfers_per_slice,
                }
                .run_from(&mut thread.cpu, &mut thread.ctx, resume);
                // The run's work moves logical time, whether it ended in a
                // preemption or a kernel call (which settled the work before
                // it on entry) and whether or not the thread keeps the CPU,
                // so a thread spinning on memory reaches a deadline by
                // running and work never lets time leap ahead of it.
                let kpcr = {
                    let mut core = self.kernel.lock();
                    let spent = thread.ctx.take_slice_spent();
                    charged = charged.saturating_add(spent);
                    core.charge_work(&mut self.runtime.memory(), tid, spent)?;
                    timeline::counter(
                        timeline::Cat::Sched,
                        LOGICAL_COUNTER,
                        core.clock.counter() / 10,
                    );
                    core.kpcr
                };
                thread.ctx.disarm_preemption();
                thread.ctx.yield_at_transfer_limit(false);
                let Some(next) = thread.ctx.take_preempted() else {
                    break (transfer, None, false);
                };
                if thread.ctx.take_transfer_limit_yield() {
                    break (transfer, Some(next), true);
                }
                // At DISPATCH_LEVEL or above nothing else may run on the
                // one Xbox CPU: the thread carries on with a fresh slice.
                if self.runtime.memory().u8(kpcr + kpcr::IRQL)? < 2 {
                    break (transfer, Some(next), false);
                }
                resume = next;
            };
            drop(running);
            timeline::phase::guest_thread(None);
            // The frame ledger's thread rows (engine::frame_ledger).
            timeline::frame_rows::slice(
                tid,
                u64::try_from(slice_began.elapsed().as_nanos()).unwrap_or(u64::MAX),
            );
            slice.set_arg("accesses", charged);
            drop(slice);
            {
                let mut core = self.kernel.lock();
                let mut memory = self.runtime.memory();
                let kpcr = core.kpcr;
                let record = core.threads.get_mut(&tid).unwrap();
                for i in 0..7 {
                    record.tib[i] = memory.u32(kpcr + i as u32 * 4)?;
                }
                record.irql = memory.u8(kpcr + kpcr::IRQL)?;
                memory.set_u32(record.object + kthread::KERNEL_STACK, thread.cpu.esp)?;
                if spent && let Some(resume) = preempted {
                    // The budget is spent: the host gets its thread back
                    // and the next run resumes this one before anything
                    // else (`transfer_yields`).
                    memory.set_u8(record.object + kthread::STATE, 1)?;
                    record.resume = resume;
                    record.state = State::Ready;
                    record.polling = false;
                    core.ready.push_front(tid);
                    self.held = Some(tid);
                    self.held_runs += 1;
                    self.transfer_yields_taken += 1;
                    return Ok(RunOutcome::SliceLimit);
                }
                self.held_runs = 0;
                if let Some(resume) = preempted {
                    // Preempted at a safe point: back of the ready queue,
                    // passed over once while another thread is ready, as
                    // NtYieldExecution does. It is runnable, not idle: it
                    // never lets the clock jump to the next deadline, only
                    // the work it does moves time (above).
                    memory.set_u8(record.object + kthread::STATE, 1)?;
                    record.resume = resume;
                    record.state = State::Ready;
                    record.polling = false;
                    if core.ready.iter().any(|other| *other != tid) {
                        core.yielder = Some(tid);
                    }
                    core.ready.push_back(tid);
                    timeline::sim_loop::preempted();
                    self.preemptions += 1;
                    continue;
                }
                let yielded = core.yielded.remove(&tid);
                if transfer.kind == runtime::abi::STOP
                    && let Some(resume) = yielded
                {
                    core.threads.get_mut(&tid).unwrap().resume = resume;
                    continue;
                }
                if matches!(
                    thread.ctx.event(transfer.event_id),
                    Some(Event::HarnessExit)
                ) {
                    core.terminate(tid, thread.cpu.eax, &mut memory)?;
                    continue;
                }
            }
            let outcome = RunOutcome::Stopped {
                thread: tid,
                transfer,
            };
            self.stopped = Some(outcome.clone());
            return Ok(outcome);
        }
        Ok(RunOutcome::SliceLimit)
    }
    /// Call DeferredRoutine(Dpc, DeferredContext, SystemArgument1,
    /// SystemArgument2) (stdcall) on the DPC stack at DISPATCH_LEVEL, then
    /// restore the interrupted IRQL. Returns a stop outcome if the routine
    /// does not return.
    fn run_dpc(&mut self, call: timers::DpcCall) -> Result<Option<RunOutcome>, Error> {
        self.run_on_dpc_stack(call.routine, &call.arguments, None, "DPC")
    }
    /// Deliver up to `max_catch_up` of the periods periodic source `id`
    /// owes, one guest call each (`crate::periodic`), and queue it again if
    /// it still owes some: they run in a later drain, after a thread slice
    /// when a thread is ready. The source's handler builds each call, with
    /// the scratch area just above the arguments on the DPC stack.
    fn run_periodic(&mut self, id: u32) -> Result<Option<RunOutcome>, Error> {
        let mut budget = u64::MAX;
        loop {
            let (mut handler, missed, name) = {
                let mut core = self.kernel.lock();
                let core = &mut *core;
                let Some(source) = core.periodic.get_mut(&id) else {
                    return Ok(None);
                };
                budget = budget.min(source.max_catch_up);
                if source.owed == 0 {
                    return Ok(None);
                }
                if budget == 0 {
                    if !source.queued {
                        source.queued = true;
                        core.dpcs.push_back(timers::Queued::Host(id));
                    }
                    return Ok(None);
                }
                budget -= 1;
                let Some(handler) = source.handler.take() else {
                    return Err(Error::Invalid("periodic handler re-entered"));
                };
                source.owed -= 1;
                source.stats.owed = source.owed;
                source.stats.delivered += 1;
                (handler, std::mem::take(&mut source.missed), source.name)
            };
            let top = self.dpc_stack()?;
            let scratch = top - periodic::SCRATCH_SIZE;
            let built = handler(&mut self.runtime.memory(), scratch, missed);
            if let Some(source) = self.kernel.lock().periodic.get_mut(&id) {
                source.handler = Some(handler);
            }
            let Some(call) = built? else {
                continue;
            };
            let words = call.args.len() as u32 * 4;
            let esp = scratch - words;
            let expected = match call.convention {
                runtime::CallConvention::Cdecl => esp,
                runtime::CallConvention::Stdcall => scratch,
            };
            let outcome = self.run_on_dpc_stack(call.target, &call.args, Some(expected), name)?;
            if outcome.is_some() {
                return Ok(outcome);
            }
        }
    }
    /// The DPC stack's top, allocated on first use.
    fn dpc_stack(&mut self) -> Result<u32, Error> {
        if self.dpc_stack_top == 0 {
            let mut core = self.kernel.lock();
            let base = core
                .memory
                .internal(&mut self.runtime.memory(), DPC_STACK_SIZE)
                .map_err(Error::Resource)?;
            self.dpc_stack_top = base + DPC_STACK_SIZE;
        }
        Ok(self.dpc_stack_top)
    }
    /// Call `routine(arguments)` on the DPC stack at DISPATCH_LEVEL, below
    /// [`periodic::SCRATCH_SIZE`] bytes of scratch, then restore the
    /// interrupted IRQL. With `expected_esp`, the routine must return with
    /// that ESP: a mismatch faults with `Event::InterruptImbalance` naming
    /// `name`. Returns a stop outcome if the routine does not return.
    fn run_on_dpc_stack(
        &mut self,
        routine: u32,
        arguments: &[u32],
        expected_esp: Option<u32>,
        name: &'static str,
    ) -> Result<Option<RunOutcome>, Error> {
        let mut cpu = CpuAbi::xbox_thread();
        let top = self.dpc_stack()?;
        // Dropping an old callback can run its captured state's destructors.
        // Restart before taking the kernel and guest-memory locks.
        let mut ctx = match self.dpc.take() {
            Some(previous) => previous.ctx.restart(),
            None => ExecCtx::new(Arc::clone(&self.runtime), DPC_THREAD_ID),
        };
        let (resume, old_irql) = {
            let mut core = self.kernel.lock();
            let mut memory = self.runtime.memory();
            cpu.fs_base = core.kpcr;
            cpu.esp = top - periodic::SCRATCH_SIZE - arguments.len() as u32 * 4;
            for (i, argument) in arguments.iter().enumerate() {
                memory.set_u32(cpu.esp + i as u32 * 4, *argument)?;
            }
            core.dpc_complete = false;
            let old_irql = core.dispatch_level(&mut memory)?;
            let kernel = Arc::clone(&self.kernel);
            let resume = ctx.call_guest_named(
                &mut cpu,
                &mut memory,
                routine,
                crate::quiesce::DPC_RETURN,
                move |cpu, ctx| {
                    if let Some(expected_esp) = expected_esp
                        && cpu.esp != expected_esp
                    {
                        return Ok(TransferAbi::fault(ctx.emit(Event::InterruptImbalance {
                            name,
                            target: routine,
                            expected_esp,
                            actual_esp: cpu.esp,
                        })));
                    }
                    kernel.lock().dpc_complete = true;
                    Ok(TransferAbi::stop(0))
                },
            )?;
            (resume, old_irql)
        };
        crate::push_bounded(
            &mut self.schedule,
            crate::limits::MAX_SCHEDULE,
            &mut self.dropped_schedule,
            DPC_THREAD_ID,
        );
        let dpc = timeline::span(
            timeline::Cat::Interrupt,
            timeline::Track::Guest(DPC_THREAD_ID),
            name,
        )
        .arg("routine", routine as u64);
        let transfer = Runner {
            max_transfers: self.max_transfers_per_slice,
        }
        .run_from(&mut cpu, &mut ctx, resume);
        drop(dpc);
        let completed = {
            let mut core = self.kernel.lock();
            let completed =
                transfer.kind == runtime::abi::STOP && std::mem::take(&mut core.dpc_complete);
            if completed {
                self.runtime
                    .memory()
                    .set_u8(core.kpcr + kpcr::IRQL, old_irql)?;
            }
            completed
        };
        self.dpc = Some(Thread {
            id: DPC_THREAD_ID,
            object: 0,
            tls: 0,
            cpu,
            ctx,
        });
        if completed {
            return Ok(None);
        }
        let outcome = RunOutcome::Stopped {
            thread: DPC_THREAD_ID,
            transfer,
        };
        self.stopped = Some(outcome.clone());
        Ok(Some(outcome))
    }
}

impl Core {
    /// Take the next thread to run: the highest KTHREAD priority ready,
    /// first queued among equals (so equal priorities round-robin). A thread
    /// that has just yielded its slice is passed over while any other thread
    /// is ready, whatever that thread's priority (KiSelectReadyThread(1)).
    /// Take `tid` out of the ready queue, if it is there.
    fn take_ready(&mut self, tid: u32) -> Option<u32> {
        let index = self.ready.iter().position(|id| *id == tid)?;
        self.yielder = None;
        self.ready.remove(index)
    }
    fn pop_ready(&mut self) -> Option<u32> {
        let index = self.next_ready()?;
        self.yielder = None;
        self.ready.remove(index)
    }
    /// Index in `ready` of the thread `pop_ready` would take.
    fn next_ready(&self) -> Option<usize> {
        let yielder = self.yielder.filter(|y| self.ready.iter().any(|id| id != y));
        self.ready
            .iter()
            .enumerate()
            .filter(|(_, id)| Some(**id) != yielder)
            .max_by_key(|(i, id)| (self.threads[*id].priority, std::cmp::Reverse(*i)))
            .map(|(i, _)| i)
    }
    /// Whether logical time may advance: no thread is ready, or the threads
    /// that would be scheduled are all polling. Those are the next pick and
    /// every ready thread of its priority or higher; lower-priority threads
    /// cannot run before them, so one that is never scheduled does not hold
    /// the clock (and the timers that would release the pollers) still.
    fn idle(&self) -> bool {
        self.scheduled_ready().all(|r| r.polling)
    }
    /// The next pick and every ready thread of its priority or higher.
    fn scheduled_ready(&self) -> impl Iterator<Item = &Record> {
        let floor = self
            .next_ready()
            .map(|index| self.threads[&self.ready[index]].priority);
        self.ready
            .iter()
            .map(|id| &self.threads[id])
            .filter(move |r| floor.is_some_and(|f| r.priority >= f))
    }
    /// Where an idle advance goes: the next sleep, wait or timer deadline,
    /// or a periodic deadline before it. A periodic source alone moves the
    /// clock only for ready (polling) threads: with none ready and no other
    /// deadline the machine still reports Deadlock rather than ticking
    /// vblanks forever. And only for idle polls: when any thread that would
    /// be scheduled handed off after real work ([`Record::productive`]),
    /// the next vblank arrives through charged work, not a jump, so a
    /// round of cooperating workers is not charged a display period.
    fn idle_deadline(&self) -> Option<u64> {
        let now = self.clock.counter();
        let periodic = self
            .next_periodic_deadline()
            .filter(|d| *d > now && !self.scheduled_ready().any(|r| r.productive));
        match self.next_deadline() {
            Some(d) => Some(periodic.map_or(d, |p| p.min(d))),
            None if !self.ready.is_empty() => periodic,
            None => None,
        }
    }
    fn next_deadline(&self) -> Option<u64> {
        self.threads
            .values()
            .filter_map(|r| match &r.state {
                State::Sleeping(d) => Some(*d),
                State::Waiting(Wait::Objects { deadline, .. }) => *deadline,
                _ => None,
            })
            .chain(self.next_timer_deadline())
            .filter(|d| *d > self.clock.counter())
            .min()
    }
    fn tls_template(&self, memory: &Guest) -> Result<Option<Vec<u8>>, Error> {
        let Some(tls) = self.tls else {
            return Ok(None);
        };
        let raw_size = tls
            .raw_end
            .checked_sub(tls.raw_start)
            .ok_or(Error::Invalid("TLS raw bounds"))?;
        let total = raw_size
            .checked_add(tls.zero_fill)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or(Error::Invalid("TLS size"))?;
        if tls.callbacks_addr != 0 && memory.u32(tls.callbacks_addr)? != 0 {
            return Err(Error::Invalid("TLS callbacks unsupported"));
        }
        let mut bytes = vec![0; total as usize];
        memory.read_bytes(tls.raw_start, &mut bytes[..raw_size as usize], 1)?;
        Ok(Some(bytes))
    }
    fn initialize_stack(
        &self,
        memory: &mut Guest,
        stack_top: u32,
        tls: u32,
        template: Option<&[u8]>,
    ) -> Result<(), GuestFault> {
        memory.set_u16(stack_top - FX_SAVE_SIZE, 0x027f)?;
        memory.set_u32(stack_top - FX_SAVE_SIZE + 24, 0x1f80)?;
        if tls != 0 {
            memory.set_u32(tls, tls + 4)?;
            if let Some(bytes) = template {
                memory.write_bytes(tls + 4, bytes, 1)?;
            }
        }
        Ok(())
    }
    fn initialize_thread(
        &self,
        memory: &mut Guest,
        object: u32,
        layout: ThreadLayout,
    ) -> Result<(), GuestFault> {
        let ThreadLayout {
            tid,
            bottom,
            top,
            tls,
            esp,
            start,
        } = layout;
        sync::header(memory, object, 6, (kthread::SIZE / 4) as u8, 0)?;
        memory.set_u32(object + kthread::MUTANT_LIST, object + kthread::MUTANT_LIST)?;
        memory.set_u32(
            object + kthread::MUTANT_LIST_BLINK,
            object + kthread::MUTANT_LIST,
        )?;
        memory.set_u32(object + kthread::STACK_BASE, top)?;
        memory.set_u32(object + kthread::STACK_LIMIT, bottom)?;
        memory.set_u32(object + kthread::KERNEL_STACK, esp)?;
        memory.set_u32(object + kthread::TLS_DATA, tls)?;
        memory.set_u8(object + kthread::PRIORITY, PROCESS_BASE_PRIORITY as u8)?;
        memory.set_u8(object + kthread::BASE_PRIORITY, PROCESS_BASE_PRIORITY as u8)?;
        memory.set_u8(object + kthread::STATE, 1)?; // Ready
        memory.set_u64(object + ethread::CREATE_TIME, self.clock.system_time())?;
        memory.set_u32(object + ethread::UNIQUE_THREAD, tid)?;
        memory.set_u32(object + ethread::START_ADDRESS, start)?;
        memory.set_u32(object + ethread::IRP_LIST, object + ethread::IRP_LIST)?;
        memory.set_u32(object + ethread::IRP_LIST_BLINK, object + ethread::IRP_LIST)
    }
    pub(crate) fn terminate(
        &mut self,
        tid: u32,
        status: u32,
        memory: &mut Guest,
    ) -> Result<(), GuestFault> {
        if !self.threads.contains_key(&tid) {
            return Ok(());
        }
        self.abandon_mutants(memory, tid)?;
        let record = self.threads.get_mut(&tid).unwrap();
        record.state = State::Terminated(status);
        memory.set_u32(record.object + kthread::SIGNAL_STATE, 1)?;
        memory.set_u8(record.object + kthread::STATE, 4)?;
        memory.set_u8(record.object + kthread::HAS_TERMINATED, 1)?;
        memory.set_u64(record.object + ethread::EXIT_TIME, self.clock.system_time())?;
        memory.set_u32(record.object + ethread::EXIT_STATUS, status)?;
        self.wake(memory)
    }
    pub(crate) fn thread_call(
        &mut self,
        memory: &mut Guest,
        a: &Args,
        tid: u32,
    ) -> Result<Action, GuestFault> {
        Ok(match a.export.ordinal {
            ord::KE_GET_CURRENT_THREAD => match self.threads.get(&tid) {
                Some(r) => Action::value(r.object),
                None => Action::Stop("thread lookup requires Machine"),
            },
            ord::KE_ENTER_CRITICAL_REGION | ord::KE_LEAVE_CRITICAL_REGION => {
                let Some(record) = self.threads.get(&tid) else {
                    return Ok(Action::Stop("critical region requires Machine"));
                };
                let address = record.object + kthread::KERNEL_APC_DISABLE;
                let old = memory.u32(address)? as i32;
                let new = if a.export.ordinal == ord::KE_ENTER_CRITICAL_REGION {
                    old.checked_sub(1)
                } else {
                    old.checked_add(1).filter(|v| *v <= 0)
                };
                let Some(new) = new else {
                    return Ok(Action::Stop("unbalanced critical region"));
                };
                memory.set_u32(address, new as u32)?;
                Action::Complete(Value::Void)
            }
            ord::KE_SET_BASE_PRIORITY_THREAD => {
                let thread = a.get(0);
                let Some(Object::Thread { tid: target }) = self.ensure_object(memory, thread)?
                else {
                    return Ok(Action::Stop("KeSetBasePriorityThread requires a KTHREAD"));
                };
                memory.check(thread + kthread::SATURATION, 2, Access::Write, 1)?;
                memory.check(thread + kthread::BASE_PRIORITY, 1, Access::Write, 1)?;
                let increment = a.get(1) as i32;
                let record = self.threads.get_mut(&target).unwrap();
                let process = PROCESS_BASE_PRIORITY as i32;
                // KeSetBasePriorityThread: the old increment, where a
                // saturated thread reports +/-16.
                let old = if record.saturation != 0 {
                    (HIGH_PRIORITY + 1) / 2 * record.saturation as i32
                } else {
                    record.base_priority as i32 - process
                };
                record.saturation =
                    if increment.unsigned_abs() >= (HIGH_PRIORITY as u32).div_ceil(2) {
                        increment.signum() as i8
                    } else {
                        0
                    };
                let (low, high) = if process >= LOW_REALTIME_PRIORITY {
                    (LOW_REALTIME_PRIORITY, HIGH_PRIORITY)
                } else {
                    (1, LOW_REALTIME_PRIORITY - 1)
                };
                let base = process.saturating_add(increment).clamp(low, high);
                record.base_priority = base as i8;
                // A saturated thread runs at the top or bottom of its class.
                let priority = match record.saturation {
                    1 => high,
                    -1 => low,
                    _ => base,
                };
                record.priority = priority as i8;
                memory.set_u8(thread + kthread::SATURATION, record.saturation as u8)?;
                memory.set_u8(thread + kthread::PRIORITY, priority as u8)?;
                memory.set_u8(thread + kthread::BASE_PRIORITY, base as u8)?;
                Action::value(old as u32)
            }
            ord::PS_TERMINATE_SYSTEM_THREAD => {
                if self.threads.contains_key(&tid) {
                    Action::Exit(a.get(0))
                } else {
                    Action::Stop("termination outside Machine")
                }
            }
            ord::NT_YIELD_EXECUTION => {
                if !self.threads.contains_key(&tid) {
                    return Ok(Action::Stop("yield requires Machine"));
                }
                if memory.u8(self.kpcr + crate::layout::kpcr::IRQL)? != 0 {
                    return Ok(Action::Stop("yield above PASSIVE_LEVEL"));
                }
                // Another ready thread of any priority takes the slice
                // (SUCCESS). Alone, the yield is a poll: with a deadline
                // pending the scheduler may advance idle time to it, run what
                // that delivers and then resume this thread with
                // NO_YIELD_PERFORMED; with none it returns at once.
                let has_other = self.ready.iter().any(|other| *other != tid);
                if !has_other
                    && self.next_deadline().is_none()
                    && self.next_periodic_deadline().is_none()
                {
                    Action::status(status::NO_YIELD_PERFORMED)
                } else {
                    memory.set_u8(self.threads[&tid].object + kthread::STATE, 1)?;
                    let record = self.threads.get_mut(&tid).unwrap();
                    record.state = State::Ready;
                    record.poll();
                    self.ready.push_back(tid);
                    if has_other {
                        self.yielder = Some(tid);
                    }
                    Action::Block(Value::U32(if has_other {
                        status::SUCCESS
                    } else {
                        status::NO_YIELD_PERFORMED
                    }))
                }
            }
            ord::KE_DELAY_EXECUTION_THREAD => {
                if a.get(0) as u8 > 1 {
                    return Ok(Action::status(status::INVALID_PARAMETER));
                }
                if a.boolean(1) {
                    return Ok(Action::Stop("alertable delay requires APC/alert delivery"));
                }
                let deadline = match self.clock.deadline(memory.u64(a.get(2))? as i64) {
                    Ok(v) => v,
                    Err(_) => return Ok(Action::status(status::INVALID_PARAMETER)),
                };
                if !self.threads.contains_key(&tid) {
                    return Ok(Action::Stop("delay requires Machine"));
                }
                if memory.u8(self.kpcr + crate::layout::kpcr::IRQL)? > 1 {
                    return Ok(Action::Stop("delay above APC_LEVEL"));
                }
                memory.set_u8(self.threads[&tid].object + kthread::STATE, 5)?;
                let record = self.threads.get_mut(&tid).unwrap();
                timeline::wait_begin(tid, "sleep");
                record.state = State::Sleeping(deadline);
                if deadline <= self.clock.counter() {
                    record.poll();
                } else {
                    record.polling = false;
                }
                Action::Block(Value::U32(status::SUCCESS))
            }
            ord::NT_RESUME_THREAD => {
                let object = if a.get(0) == 0xffff_fffe {
                    match self.threads.get(&tid) {
                        Some(r) => r.object,
                        None => return Ok(Action::status(status::INVALID_HANDLE)),
                    }
                } else {
                    match self.handles.get(a.get(0)) {
                        Ok(v) => v,
                        Err(s) => return Ok(Action::status(s)),
                    }
                };
                let target = match self.ensure_object(memory, object)? {
                    Some(Object::Thread { tid }) => tid,
                    Some(_) => return Ok(Action::status(status::OBJECT_TYPE_MISMATCH)),
                    None => return Ok(Action::Stop("invalid thread dispatcher header")),
                };
                if a.get(1) != 0 {
                    memory.check(a.get(1), 4, Access::Write, 1)?;
                }
                let record = self.threads.get_mut(&target).unwrap();
                let old = record.suspend_count;
                if old > 0 {
                    record.suspend_count -= 1;
                    memory.set_u8(
                        record.object + kthread::SUSPEND_COUNT,
                        record.suspend_count as u8,
                    )?;
                    if record.suspend_count == 0 && matches!(record.state, State::Suspended) {
                        memory.set_u8(record.object + kthread::STATE, 1)?;
                        record.state = State::Ready;
                        self.ready.push_back(target);
                    }
                }
                if a.get(1) != 0 {
                    memory.set_u32(a.get(1), old)?;
                }
                Action::status(status::SUCCESS)
            }
            ord::PS_CREATE_SYSTEM_THREAD_EX => {
                if !self.threads.contains_key(&tid) {
                    return Ok(Action::Stop("thread creation requires Machine"));
                }
                memory.check(a.get(0), 4, Access::Write, 1)?;
                if a.get(4) != 0 {
                    memory.check(a.get(4), 4, Access::Write, 1)?;
                }
                if a.boolean(8) {
                    return Ok(Action::Stop("debugger thread memory policy unsupported"));
                }
                if a.get(1) != 0 {
                    return Ok(Action::Stop("thread extension layout unverified"));
                }
                if a.get(5) == 0 {
                    return Ok(Action::status(status::INVALID_PARAMETER));
                }
                let template = match self.tls_template(memory) {
                    Ok(v) => v,
                    Err(Error::Fault(f)) => return Err(f),
                    Err(_) => return Ok(Action::Stop("invalid or unsupported TLS directory")),
                };
                let required = template
                    .as_ref()
                    .map_or(0, |v| round_up(v.len() as u32, 16).unwrap() + 4);
                let tls_size = if a.get(3) == 0 {
                    0
                } else {
                    match a
                        .get(3)
                        .checked_sub(4)
                        .and_then(|n| round_up(n, 16))
                        .and_then(|n| n.checked_add(4))
                    {
                        Some(n) => n,
                        None => return Ok(Action::status(status::INVALID_PARAMETER)),
                    }
                };
                if tls_size != 0 && tls_size < required {
                    return Ok(Action::status(status::INVALID_PARAMETER));
                }
                let Some(stack_size) = round_up(a.get(2).max(0x4000), PAGE_SIZE) else {
                    return Ok(Action::status(status::NO_MEMORY));
                };
                if stack_size < tls_size.saturating_add(FX_SAVE_SIZE + 64) {
                    return Ok(Action::status(status::INVALID_PARAMETER));
                }
                let Some(next_tid) = self.next_tid.checked_add(1) else {
                    return Ok(Action::status(status::INSUFFICIENT_RESOURCES));
                };
                // The stack, guard and object mappings are not undone on a
                // later failure, so the handle must be known to fit first.
                if let Err(s) = self.handles.check_capacity() {
                    return Ok(Action::status(s));
                }
                let (object, bottom, top) = match self.memory.guarded_thread(memory, stack_size) {
                    Ok(v) => v,
                    Err(s) => return Ok(Action::status(s)),
                };
                let id = self.next_tid;
                self.next_tid = next_tid;
                let tib_top = top - FX_SAVE_SIZE;
                let tls = if tls_size == 0 { 0 } else { tib_top - tls_size };
                self.initialize_stack(memory, top, tls, template.as_deref())?;
                let stack = if tls == 0 { tib_top } else { tls };
                let system_routine = a.get(9);
                let (entry, esp) = if system_routine == 0 {
                    memory.set_u32(stack - 4, a.get(6))?;
                    (a.get(5), stack - 4)
                } else {
                    memory.set_u32(stack - 8, a.get(5))?;
                    memory.set_u32(stack - 4, a.get(6))?;
                    (system_routine, stack - 8)
                };
                self.initialize_thread(
                    memory,
                    object,
                    ThreadLayout {
                        tid: id,
                        bottom,
                        top,
                        tls,
                        esp,
                        start: a.get(5),
                    },
                )?;
                memory.set_u8(object + kthread::SUSPEND_COUNT, a.boolean(7) as u8)?;
                let mut cpu = CpuAbi::xbox_thread();
                cpu.eip = entry;
                cpu.esp = esp;
                cpu.fs_base = self.kpcr;
                let handle = match self.handles.insert(object) {
                    Ok(v) => v,
                    Err(s) => return Ok(Action::status(s)),
                };
                let suspended = a.boolean(7);
                memory.set_u8(object + kthread::STATE, if suspended { 5 } else { 1 })?;
                self.threads.insert(
                    id,
                    Record {
                        object,
                        tls,
                        state: if suspended {
                            State::Suspended
                        } else {
                            State::Ready
                        },
                        suspend_count: suspended as u32,
                        initial_cpu: Some(cpu),
                        resume: TransferAbi::jump(entry),
                        wake_value: None,
                        tib: [u32::MAX, tib_top, bottom, 0, 0, 0, self.kpcr],
                        irql: 0,
                        polling: false,
                        work_since_poll: 0,
                        productive: false,
                        base_priority: PROCESS_BASE_PRIORITY,
                        priority: PROCESS_BASE_PRIORITY,
                        saturation: 0,
                    },
                );
                self.objects.insert(object, Object::Thread { tid: id });
                self.unstarted = true;
                if !suspended {
                    self.ready.push_back(id);
                }
                memory.set_u32(a.get(0), handle)?;
                if a.get(4) != 0 {
                    memory.set_u32(a.get(4), id)?;
                }
                Action::status(status::SUCCESS)
            }
            _ => Action::Stop("declared export has no handler"),
        })
    }
}

impl Kernel {
    /// Compute [[StackBase + signed_tls_index * 4]] + 8 for a saved guest
    /// thread, following its own TIB rather than another thread's live FS.
    pub fn last_error_cell(&self, thread_id: u32, tls_index: i32) -> Result<u32, Error> {
        let runtime = self.runtime()?;
        let core = self.lock();
        let record = core
            .threads
            .get(&thread_id)
            .ok_or(Error::Resource(status::INVALID_HANDLE))?;
        let memory = runtime.memory();
        let directory = core.tls.ok_or(Error::Invalid("thread has no XBE TLS"))?;
        let payload_size = directory
            .raw_end
            .checked_sub(directory.raw_start)
            .and_then(|v| v.checked_add(directory.zero_fill))
            .ok_or(Error::Invalid("TLS size"))?;
        let base = if matches!(record.state, State::Running) {
            memory.u32(core.kpcr + 4)?
        } else {
            record.tib[1]
        };
        let slot = (base as i64)
            .checked_add(tls_index as i64 * 4)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(Error::Invalid("TLS slot arithmetic"))?;
        if record.tls == 0 || slot != record.tls || payload_size < 12 {
            return Err(Error::Invalid(
                "TLS index does not select this thread's last-error cell",
            ));
        }
        let payload = memory.u32(slot)?;
        if payload != record.tls + 4 {
            return Err(Error::Invalid("TLS payload pointer changed"));
        }
        let cell = payload
            .checked_add(8)
            .ok_or(Error::Invalid("TLS cell arithmetic"))?;
        memory.check(cell, 4, Access::Write, 1)?;
        Ok(cell)
    }
}

impl crate::snapshot::Persist for State {
    fn put(&self, w: &mut snapshot::codec::Writer) {
        match self {
            State::Ready => {
                w.u8(0);
            }
            State::Running => {
                w.u8(1);
            }
            State::Suspended => {
                w.u8(2);
            }
            State::Waiting(wait) => {
                w.u8(3);
                wait.put(w);
            }
            State::Sleeping(deadline) => {
                w.u8(4).u64(*deadline);
            }
            State::Terminated(status) => {
                w.u8(5).u32(*status);
            }
        }
    }
    fn get(r: &mut snapshot::codec::Reader<'_>) -> Result<Self, crate::snapshot::CodecError> {
        use crate::snapshot::Persist;
        Ok(match r.u8()? {
            0 => State::Ready,
            1 => State::Running,
            2 => State::Suspended,
            3 => State::Waiting(Persist::get(r)?),
            4 => State::Sleeping(r.u64()?),
            5 => State::Terminated(r.u32()?),
            _ => return Err(crate::snapshot::corrupt("thread state")),
        })
    }
}
crate::snapshot::persist_struct!(Record {
    object,
    tls,
    state,
    suspend_count,
    initial_cpu,
    resume,
    wake_value,
    tib,
    irql,
    polling,
    work_since_poll,
    productive,
    base_priority,
    priority,
    saturation,
});

/// The machine's own scheduling state, for a snapshot.
pub(crate) struct ScheduleState {
    schedule: Vec<u32>,
    dropped_schedule: u64,
    dpc_stack_top: u32,
    drained: BTreeSet<timers::Queued>,
    preemptions: u64,
}
crate::snapshot::persist_struct!(ScheduleState {
    schedule,
    dropped_schedule,
    dpc_stack_top,
    drained,
    preemptions,
});

impl Machine {
    pub(crate) fn save_schedule(&self, w: &mut snapshot::codec::Writer) {
        use crate::snapshot::Persist;
        ScheduleState {
            schedule: self.schedule.clone(),
            dropped_schedule: self.dropped_schedule,
            dpc_stack_top: self.dpc_stack_top,
            drained: self.drained.clone(),
            preemptions: self.preemptions,
        }
        .put(w);
    }
    pub(crate) fn read_schedule(
        &self,
        r: &mut snapshot::codec::Reader<'_>,
    ) -> Result<ScheduleState, crate::snapshot::CodecError> {
        <ScheduleState as crate::snapshot::Persist>::get(r)
    }
    /// Install loaded threads and scheduling state. Nothing is stopped and
    /// no DPC context is kept: a snapshot is only taken when neither is so.
    pub(crate) fn replace_threads(&mut self, threads: BTreeMap<u32, Thread>, s: ScheduleState) {
        self.threads = threads;
        self.schedule = s.schedule;
        self.dropped_schedule = s.dropped_schedule;
        self.dpc_stack_top = s.dpc_stack_top;
        self.drained = s.drained;
        self.preemptions = s.preemptions;
        self.stopped = None;
        self.dpc = None;
    }
}
