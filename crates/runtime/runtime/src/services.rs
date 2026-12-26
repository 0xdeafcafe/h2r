//! Shared memory and dispatch services. Locks end before handler calls.
use crate::{
    Dispatch, Guest, TransferAbi, abi,
    dispatch::Handler,
    handler::OriginalHandler,
    tsc::{GuestClock, Tsc},
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock, TryLockError};
use std::time::Duration;
use timeline::host_clock::Instant;

/// Year, month, day, hour, minute and second from the emulated system clock.
pub type Calendar = [u16; 6];
type CalendarSource = Arc<dyn Fn() -> Option<Calendar> + Send + Sync>;

pub struct Runtime {
    memory: crate::ffi::Memory,
    dispatch: RwLock<Dispatch>,
    /// Bumped by every [`edit_dispatch`](Self::edit_dispatch): execution
    /// contexts drop their resolve caches when it moves.
    dispatch_gen: AtomicU64,
    pub(crate) interrupts: crate::interrupt::InterruptQueue,
    tsc: Tsc,
    calendar: RwLock<Option<CalendarSource>>,
    /// Shared with the memory, which sets [`crate::preempt::PARK`] on the
    /// running context's word.
    pub(crate) words: Arc<crate::preempt::Words>,
    /// Shared with every [`SecondExecutor`](crate::executor::SecondExecutor) forked
    /// from this runtime, so what they run is recorded too.
    pub(crate) coverage: OnceLock<Arc<crate::coverage::Coverage>>,
    pub(crate) entry_counts: crate::entry_count::EntryCounts,
    pub(crate) dispatch_census: Option<crate::entry_stats::DispatchCensus>,
    /// The runner's trips over every context's finished runs
    /// ([`crate::trips`]).
    pub(crate) trips: crate::trips::Totals,
    fault_census: crate::fault_census::FaultCensus,
    /// The registered modules' features, OR-ed
    /// ([`Dispatch::module_features`]): kept in step with the dispatch by
    /// `new` and `edit_dispatch`, read without its lock.
    module_features: std::sync::atomic::AtomicU32,
    /// The entry table, once dispatch has a module with one
    /// ([`crate::direct`]).
    live: OnceLock<crate::direct::Live>,
    /// Dispatch has a flat-RAM module ([`Runtime::flat_ram`]).
    flat: std::sync::atomic::AtomicBool,
}

/// Waits on the guest memory lock that found it held by another thread.
#[derive(Debug, Default)]
pub(crate) struct LockContention {
    waits: AtomicU64,
    nanos: AtomicU64,
    /// The thread that took the lock last ([`thread_tag`]), 0 before any.
    holder: AtomicU32,
    /// Waits by (waiter, holder) tag: the holder as the waiter found it.
    by_pair: Mutex<BTreeMap<(u32, u32), PairCounts>>,
}

/// What [`Runtime::memory_contention`] reports: how often taking the guest
/// memory lock had to wait for another thread, and for how long in all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Contention {
    pub waits: u64,
    pub waited: Duration,
}

/// What [`Runtime::memory_waits`] reports for one pair of threads: the
/// waits `waiter` made on the guest memory lock while `holder` had it.
/// Threads go by their name, or `thread <n>` for an unnamed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockWait {
    pub waiter: String,
    pub holder: String,
    pub waits: u64,
    pub waited: Duration,
    /// The longest of those waits.
    pub longest: Duration,
}

#[derive(Debug, Clone, Copy, Default)]
struct PairCounts {
    waits: u64,
    nanos: u64,
    max: u64,
}

/// Each thread's name, by its [`thread_tag`] less one.
static THREAD_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    static TAG: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// This thread's tag for the lock's holder and waits: 1 and up, given the
/// first time a thread asks, with its name kept in [`THREAD_NAMES`].
#[inline]
fn thread_tag() -> u32 {
    TAG.with(|t| match t.get() {
        0 => {
            let tag = new_tag();
            t.set(tag);
            tag
        }
        tag => tag,
    })
}

#[cold]
#[inline(never)]
fn new_tag() -> u32 {
    let mut names = THREAD_NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let n = names.len() as u32 + 1;
    names.push(std::thread::current().name().map_or_else(|| format!("thread {n}"), str::to_owned));
    n
}

fn tag_name(names: &[String], tag: u32) -> String {
    match tag {
        0 => "unknown".to_owned(),
        t => names.get(t as usize - 1).cloned().unwrap_or_else(|| format!("thread {t}")),
    }
}

impl LockContention {
    #[inline]
    pub(crate) fn lock<'a>(&self, memory: &'a Mutex<Guest>) -> MutexGuard<'a, Guest> {
        let g = match memory.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return self.contended(memory),
        };
        self.holder.store(thread_tag(), Ordering::Relaxed);
        g
    }
    #[cold]
    #[inline(never)]
    fn contended<'a>(&self, memory: &'a Mutex<Guest>) -> MutexGuard<'a, Guest> {
        let _t = timeline::span(timeline::Cat::Lock, timeline::Track::Host, "memory lock wait");
        let holder = self.holder.load(Ordering::Relaxed);
        let start = Instant::now();
        let g = memory.lock().unwrap_or_else(|e| e.into_inner());
        let waited = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        let me = thread_tag();
        self.holder.store(me, Ordering::Relaxed);
        self.waits.fetch_add(1, Ordering::Relaxed);
        self.nanos.fetch_add(waited, Ordering::Relaxed);
        let mut pairs = self.by_pair.lock().unwrap_or_else(|e| e.into_inner());
        let p = pairs.entry((me, holder)).or_default();
        p.waits += 1;
        p.nanos += waited;
        p.max = p.max.max(waited);
        g
    }
    pub(crate) fn snapshot(&self) -> Contention {
        Contention {
            waits: self.waits.load(Ordering::Relaxed),
            waited: Duration::from_nanos(self.nanos.load(Ordering::Relaxed)),
        }
    }
    pub(crate) fn by_pair(&self) -> Vec<LockWait> {
        let pairs = self.by_pair.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let names = THREAD_NAMES.lock().unwrap_or_else(|e| e.into_inner());
        pairs
            .into_iter()
            .map(|((w, h), c)| LockWait {
                waiter: tag_name(&names, w),
                holder: tag_name(&names, h),
                waits: c.waits,
                waited: Duration::from_nanos(c.nanos),
                longest: Duration::from_nanos(c.max),
            })
            .collect()
    }
}

impl Runtime {
    pub fn new(memory: Guest, dispatch: Dispatch) -> Arc<Self> {
        let module_features = dispatch.module_features();
        let memory = crate::ffi::Memory::new(memory);
        let words = memory.words.clone();
        let rt = Arc::new(Self {
            memory,
            dispatch: RwLock::new(dispatch),
            dispatch_gen: AtomicU64::new(1),
            interrupts: Default::default(),
            tsc: Tsc::default(),
            calendar: RwLock::default(),
            words,
            coverage: OnceLock::new(),
            entry_counts: Default::default(),
            dispatch_census: (std::env::var("H2_DISPATCH_STATS").as_deref() == Ok("1"))
                .then(crate::entry_stats::DispatchCensus::default),
            fault_census: Default::default(),
            trips: Default::default(),
            module_features: module_features.into(),
            live: OnceLock::new(),
            flat: Default::default(),
        });
        let d = rt.dispatch.read().unwrap_or_else(|e| e.into_inner());
        rt.adopt_entry_table(&d);
        let flat = rt.adopt_flat_dispatch(&d);
        drop(d);
        if flat {
            rt.memory.make_flat();
        }
        rt
    }
    /// Dispatch has (or has just gained) a flat-RAM module
    /// ([`crate::generated::FEATURE_FLAT_RAM`]): send window faults to the
    /// fixups, make the null window, and park generated code for memory
    /// guards, all before any flat handler can be resolved. Called with
    /// the dispatch lock; true the first time, when the caller then moves
    /// RAM into an aliasable backing ([`crate::ffi::Memory::make_flat`])
    /// once the lock is dropped. Until then the window guards every page,
    /// which is slow but right.
    fn adopt_flat_dispatch(&self, d: &Dispatch) -> bool {
        use std::sync::atomic::Ordering::AcqRel;
        if !d.flat_ram() || self.flat.swap(true, AcqRel) {
            return false;
        }
        let window = self
            .memory
            .window()
            .expect("a flat-RAM module needs this runtime's flat RAM window, which the system refused");
        if let Err(e) = window.catch_faults() {
            panic!("a flat-RAM module needs window faults caught: {e}");
        }
        crate::window::null_window()
            .expect("a flat-RAM module needs the null window, which the system refused");
        self.memory.enable_parking();
        true
    }
    /// Dispatch has a flat-RAM module: generated code reads and writes
    /// guest RAM through the window ([`Runtime::flat_base`]) and parks for
    /// memory guards.
    pub fn flat_ram(&self) -> bool {
        self.flat.load(Ordering::Acquire)
    }
    /// Where a flat-RAM handler's block points for one call: the window
    /// and its cards, or the null window while the context's fast memory
    /// is off (`ExecCtx::enable_fast_memory`).
    #[inline]
    pub(crate) fn flat_block_target(&self, fast: bool) -> (*mut u8, *mut u8) {
        match self.memory.window() {
            Some(w) if fast => (w.base(), w.cards()),
            _ => {
                let null = crate::window::null_window().expect("made with the flat-RAM module");
                (null.base(), null.cards())
            }
        }
    }
    /// Dispatch has (or has just gained) a module with an entry table: the
    /// leave word goes on before the table can hold anything, then the
    /// table follows dispatch's overrides. Called with the dispatch lock.
    fn adopt_entry_table(&self, d: &Dispatch) {
        let Some(rows) = d.entry_table() else {
            return;
        };
        let live = self.live.get_or_init(|| {
            // Before any element is filled: a direct call's quiet test
            // reads the word alone (direct.rs).
            self.enable_leave_word();
            crate::direct::Live::new(rows.clone())
        });
        live.sync_overrides(d);
    }
    /// The entry table, if dispatch has a module with one.
    #[inline]
    pub(crate) fn live(&self) -> Option<&crate::direct::Live> {
        self.live.get()
    }
    /// The entry table, checked against the guest's lifted code as the
    /// last memory guard left it: re-read when the code identity moved.
    #[inline]
    pub(crate) fn live_checked(&self) -> Option<&crate::direct::Live> {
        let live = self.live.get()?;
        if live.checked() != self.memory.code() {
            self.check_live(live);
        }
        Some(live)
    }
    /// Read each row's lifted-code execute bit under one memory guard, then
    /// rewrite the table under the dispatch read lock (lock order: the two
    /// are never held together here; dispatch before the table's own).
    #[cold]
    #[inline(never)]
    fn check_live(&self, live: &crate::direct::Live) {
        let (code, executable) = {
            let g = self.memory();
            let executable = live.addrs().iter().map(|&a| g.lifted_executable(a)).collect();
            (g.code_id(), executable)
        };
        let d = self.dispatch.read().unwrap_or_else(|e| e.into_inner());
        live.check_code(code, executable, &d);
    }
    /// The registered generated modules' features, OR-ed
    /// (`crate::generated::FEATURE_*`).
    #[inline]
    pub fn module_features(&self) -> u32 {
        self.module_features.load(Ordering::Relaxed)
    }
    /// Whether the registered generated modules count with the block clock
    /// (docs/runtime/block-clock-imprecise-faults.md): then a Rust handler
    /// the runner invokes charges [`crate::preempt::HLE_COST`].
    #[inline]
    pub fn block_clock(&self) -> bool {
        self.module_features() & crate::generated::FEATURE_BLOCK_CLOCK != 0
    }
    /// Every memory fault and what became of its state
    /// ([`crate::fault_census`]; the agent's `profile.faults`).
    pub fn fault_census(&self) -> &crate::fault_census::FaultCensus {
        &self.fault_census
    }
    /// Count entries to `addrs` from now on, adding to those already
    /// counted ([`crate::entry_count`]; the agent's `profile.entries`).
    /// Refused when the set spans more than `entry_count::MAX_SPAN` bytes.
    pub fn watch_entries(&self, addrs: &[u32]) -> Result<(), String> {
        self.entry_counts.watch(addrs)?;
        // Edits dispatch so the entry table sends direct calls to the runner.
        self.edit_dispatch(|d| d.watch_entries(addrs.iter().copied()));
        Ok(())
    }
    /// Stop counting entries and drop the counts.
    pub fn clear_watched_entries(&self) {
        self.entry_counts.clear();
        self.edit_dispatch(|d| d.clear_watched_entries());
    }
    /// `(addr, entries)` for each of `addrs`, 0 where not counted;
    /// `reset` zeroes the counts read.
    pub fn entry_counts(&self, addrs: &[u32], reset: bool) -> Vec<(u32, u64)> {
        self.entry_counts.read(addrs, reset)
    }
    /// `(addr, entries)` for every counted entry entered at least once,
    /// ascending; counts are kept (the coverage ledger diffs them).
    pub fn entered_entries(&self) -> Vec<(u32, u64)> {
        self.entry_counts.entered()
    }
    /// The addresses counted now, ascending.
    pub fn watched_entries(&self) -> Vec<u32> {
        self.entry_counts.watched()
    }
    /// Runtime dispatch counters, enabled when constructed with
    /// `H2_DISPATCH_STATS=1`.
    pub fn dispatch_counts(&self) -> Option<crate::DispatchCounts> {
        self.dispatch_census.as_ref().map(|census| census.snapshot())
    }

    /// Install the generated registry before any execution contexts are built.
    pub fn enable_guest_coverage(&self, entries: &[crate::H2GenEntry], resumes: &[crate::H2GenResume]) {
        let _ = self.coverage.set(Arc::new(crate::coverage::Coverage::new(entries, resumes)));
    }

    /// Record into `main`'s coverage, if it has one: for a runtime forked
    /// from it ([`crate::executor::SecondExecutor`]), which runs the same generated
    /// handlers. Call it before any execution context of this runtime is
    /// built, as [`enable_guest_coverage`](Self::enable_guest_coverage).
    pub(crate) fn share_coverage(&self, main: &Runtime) {
        if let Some(coverage) = main.coverage.get() {
            let _ = self.coverage.set(Arc::clone(coverage));
        }
    }

    pub fn guest_coverage(&self) -> Option<crate::GuestCoverage> {
        self.coverage.get().map(|c| c.snapshot())
    }

    /// Install (or with `None` remove) the guest-time source the
    /// time-stamp counter follows; see [`crate::tsc`].
    pub fn set_guest_clock(&self, clock: Option<GuestClock>) {
        self.tsc.set_clock(clock);
    }
    /// Guest time in [`crate::tsc::GUEST_CLOCK_HZ`] ticks from the clock
    /// [`Runtime::set_guest_clock`] installed (the kernel's logical clock),
    /// or `None` without one. Reading it changes nothing. Call it with no
    /// runtime lock held: the kernel's clock takes the kernel lock, which
    /// comes before guest memory.
    pub fn guest_time(&self) -> Option<u64> {
        self.tsc.guest_time()
    }
    /// Install the kernel's calendar separately from the elapsed tick counter.
    pub fn set_calendar(&self, source: Option<CalendarSource>) {
        *self.calendar.write().unwrap_or_else(|e| e.into_inner()) = source;
    }

    /// Read outside any guest memory guard, in kernel-before-memory lock order.
    pub fn calendar(&self) -> Option<Calendar> {
        let read = self.calendar.read().unwrap_or_else(|e| e.into_inner()).clone()?;
        read()
    }

    /// What `rdtsc` reads next; see [`crate::tsc`].
    pub fn read_tsc(&self) -> u64 {
        self.tsc.read()
    }
    /// The time-stamp counter's last value, for a machine snapshot.
    pub fn tsc_last(&self) -> u64 {
        self.tsc.last()
    }
    /// Continue the time-stamp counter from a snapshot's
    /// [`Runtime::tsc_last`], while no guest code runs.
    pub fn restore_tsc_last(&self, last: u64) {
        self.tsc.restore_last(last);
    }
    /// Compound HLE operations use this guard, including Guest::call/ret.
    /// Release it before dispatching or invoking callbacks.
    /// Mutex contention is counted separately from the inline-memory gate.
    #[inline]
    pub fn memory(&self) -> crate::ffi::MemoryGuard<'_> {
        self.memory.lock()
    }
    /// Contended waits on the guest mutex since the runtime was made.
    pub fn memory_contention(&self) -> Contention {
        self.memory.contention()
    }
    /// [`memory_contention`](Self::memory_contention)'s waits by the thread
    /// that waited and the thread that held the lock when it began to, in
    /// all since the runtime was made.
    pub fn memory_waits(&self) -> Vec<LockWait> {
        self.memory.waits()
    }
    /// The guest layout as the last memory guard left it ([`Guest`]'s
    /// layout identity): an execute check that passed under this value
    /// still passes while it stays the same.
    #[inline]
    pub(crate) fn layout_epoch(&self) -> u64 {
        self.memory.layout()
    }
    pub(crate) fn check_execute(&self, addr: u32) -> Result<(), crate::GuestFault> {
        if self.memory.allows_execute(addr) {
            Ok(())
        } else {
            self.memory().check(addr, 1, crate::guest::Access::Execute, 1)
        }
    }
    pub(crate) fn fast_memory(&self) -> *const crate::ffi::MemoryShared {
        self.memory.fast_shared()
    }
    /// The memory itself, for [`crate::ffi::call_native`]'s state word.
    pub(crate) fn memory_state(&self) -> &crate::ffi::Memory {
        &self.memory
    }
    /// Use the memory's state word and [`crate::preempt::PARK`] in place
    /// of the gate from now on (docs/runtime/contract-thin-transfers-flat-ram.md,
    /// section 4.1, "No gate in generated code"; `ffi::memory`'s module
    /// docs). For the flat model, which has no gate: a paged image keeps
    /// the gate and never needs it. It cannot be turned off again.
    pub fn enable_parking(&self) {
        self.memory.enable_parking();
    }
    /// The host address of guest address 0 in this runtime's flat RAM
    /// window ([`crate::window`]), fixed for the runtime's life, or `None`
    /// where there is no window. A page is readable there only while the
    /// window holds it; anything else faults.
    pub fn flat_base(&self) -> Option<*mut u8> {
        self.memory.window().map(|w| w.base())
    }
    /// The window's cards (`cards[va >> 12]`, one byte per 4 KiB page;
    /// one per 4 MiB region at `cards - 1024`; zero means written), made on
    /// first use, or `None` without a window. Written cards are folded into
    /// the write watch before it is read or changed.
    pub fn flat_cards(&self) -> Option<*mut u8> {
        self.memory.window().map(|w| w.cards())
    }
    /// Send faults inside the window to the fixup rows registered with
    /// `hostfault`, counting them ([`crate::window::WindowStats::fixups`]).
    /// Idempotent. Without a window, `Ok` and nothing to catch.
    pub fn catch_window_faults(&self) -> Result<(), hostfault::Error> {
        self.memory
            .window()
            .map_or(Ok(()), |w| w.catch_faults())
    }
    /// This runtime's window counters (zeros without a window).
    pub fn window_stats(&self) -> crate::window::WindowStats {
        self.memory
            .window()
            .map(|w| w.stats())
            .unwrap_or_default()
    }
    /// Reads the dispatch tables (override names, say) without a new
    /// generation.
    pub fn read_dispatch<R>(&self, f: impl FnOnce(&Dispatch) -> R) -> R {
        f(&self.dispatch.read().unwrap_or_else(|e| e.into_inner()))
    }
    /// The pruned range holding `pc` ([`Dispatch::pruned_at`]).
    pub fn pruned_at(&self, pc: u32) -> Option<crate::pruned::Hit> {
        self.read_dispatch(|d| d.pruned_at(pc))
    }
    pub fn edit_dispatch<R>(&self, f: impl FnOnce(&mut Dispatch) -> R) -> R {
        let mut d = self.dispatch.write().unwrap_or_else(|e| e.into_inner());
        let r = f(&mut d);
        self.module_features.store(d.module_features(), Ordering::Relaxed);
        // Under the write lock: an override registered, enabled or
        // disabled reaches the entry table before the edit returns, so no
        // direct call made after it skips the override.
        self.adopt_entry_table(&d);
        // Under the write lock: no flat handler is resolved before its
        // faults are caught and parking is on.
        let flat = self.adopt_flat_dispatch(&d);
        // Under the write lock: a context that resolves after this sees the
        // new tables and the new generation together.
        self.dispatch_gen.fetch_add(1, Ordering::AcqRel);
        drop(d);
        // The memory lock, after the dispatch lock.
        if flat {
            self.memory.make_flat();
        }
        r
    }
    /// The hook for a generated handler's STOP
    /// ([`Dispatch::set_stop_recovery`]); read only when one happens.
    pub(crate) fn stop_recovery(&self) -> Option<std::sync::Arc<crate::dispatch::StopRecovery>> {
        self.dispatch
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .stop_recovery()
    }
    /// The dispatch tables' generation (see [`edit_dispatch`](Self::edit_dispatch)).
    pub fn dispatch_generation(&self) -> u64 {
        self.dispatch_gen.load(Ordering::Acquire)
    }
    /// Resolve a transfer to (handler, start selector, function), plus the
    /// dispatch generation the answer belongs to (read under the same lock,
    /// so the two agree). Entry routes start at the target; resumes start at
    /// the registered selector of their owner. A RETURN_TARGET checks the
    /// exact resume table first, so an entry override never runs in place of
    /// a caller's continuation.
    pub(crate) fn resolve_with_generation(
        &self,
        t: TransferAbi,
    ) -> (u64, Option<(Handler, u32, u32)>) {
        loop {
            let d = self.dispatch.read().unwrap_or_else(|e| e.into_inner());
            let generation = self.dispatch_gen.load(Ordering::Acquire);
            let found = Self::resolve_in(&d, t);
            if found.is_some() || !matches!(t.route, abi::ENTRY | abi::RETURN_TARGET) {
                return (generation, found);
            }
            // Left-out code goes to the entry fallback, which interprets the
            // original and logs a named gap; under `H2_GAPS=panic` the
            // runner stops by name instead (docs/recompiler/emit/lift-pruning.md,
            // "Boot safety").
            if d.pruned_at(t.target_pc).is_some() && logging::gap::panics() {
                return (generation, None);
            }
            let Some(fallback) = d.entry_fallback() else {
                return (generation, None);
            };
            drop(d);
            let pc = t.target_pc;
            let found = fallback(pc).map(|h| (h, pc, pc));
            // A slow entry fallback can race a new explicit registration.
            if self.dispatch_generation() == generation {
                return (generation, found);
            }
        }
    }
    /// Whether `h` is the original registered for `function`: lifted
    /// code, of whatever tier, rather than an override, a kernel export or
    /// the entry fallback.
    pub(crate) fn is_original(&self, h: &Handler, function: u32) -> bool {
        let d = self.dispatch.read().unwrap_or_else(|e| e.into_inner());
        match (h, d.resolve_original(function)) {
            (Handler::Native(a), Some(Handler::Native(b))) | (Handler::NativeAdapter(a), Some(Handler::NativeAdapter(b))) => {
                *a as usize == b as usize
            }
            (Handler::Rust(a), Some(Handler::Rust(b))) => Arc::ptr_eq(a, &b),
            _ => false,
        }
    }
    fn resolve_in(d: &Dispatch, t: TransferAbi) -> Option<(Handler, u32, u32)> {
        let entry = |pc: u32| d.resolve(pc).map(|h| (h, pc, pc));
        match t.route {
            abi::ENTRY => entry(t.target_pc),
            abi::RESUME => d.resolve_resume(t.target_pc),
            abi::RETURN_TARGET => d.resolve_resume(t.target_pc).or_else(|| entry(t.target_pc)),
            _ => None,
        }
    }
    /// [`Dispatch::fork`] of this runtime's tables, under their read lock.
    pub(crate) fn fork_dispatch(
        &self,
        context_only: bool,
        keep: impl Fn(u32, &str) -> bool,
        refuse: impl Fn(u32, &str) -> Handler,
    ) -> Dispatch {
        self.dispatch
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .fork(context_only, keep, refuse)
    }
    /// Original owner and selector for a guest return or loop checkpoint.
    pub fn resolve_original_resume(&self, pc: u32) -> Option<(OriginalHandler,u32)> {
        self.dispatch.read().unwrap_or_else(|e| e.into_inner()).original_resume(pc)
            .map(|(handler,selector)| (OriginalHandler(handler),selector))
    }
    /// Whether an image's generated functions are registered. A runtime
    /// built only to plan hooks (`boot::registration::profiles`) has none,
    /// so a wrapper of an original has nothing to wrap there.
    pub fn has_generated(&self) -> bool {
        self.dispatch.read().unwrap_or_else(|e| e.into_inner()).has_any_generated()
    }
    pub fn resolve_original(&self, pc: u32) -> Option<OriginalHandler> {
        self.dispatch
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .hook_original(pc)
            .map(OriginalHandler)
    }
}
