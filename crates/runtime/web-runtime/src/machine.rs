//! The machine under the page's step loop: the image loaded into guest
//! RAM, the lifted module registered, the kernel with the browser's
//! storage, and [`WebMachine::step`], which runs scheduler slices until a
//! frame is done.
//!
//! The renderer's seam is [`PresentSignal`] and [`Presenter`]. Whatever
//! turns the guest's swap into a picture (the D3D glue, when it runs in
//! the browser) calls [`PresentSignal::presented`]; the step that sees the
//! count move ends there and hands its [`Presenter`] a [`Presented`]. The
//! renderer that draws to the worker's `OffscreenCanvas` implements
//! [`Presenter`].

use crate::abi;
use crate::clock::{HostClock, nt_time_100ns};
use crate::disc::DiscSource;
use crate::frame::{FrameClock, StepOutcome};
use crate::options::Options;
use crate::storage::{self, Storage};
use crate::table::ModuleTable;
use kernel::{Machine, RunOutcome};
use runtime::{GuestFn, H2GenEntry, H2GenModule, H2GenResume, Runtime};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The helpers in [`abi`]'s slot order, as the addresses a lifted module's
/// imports resolve to. On wasm32 each is this module's function table
/// index of the helper; the page binds slot `n`'s import to that table
/// entry (`h2rt_imports`).
pub fn import_table() -> [usize; abi::SLOTS] {
    use runtime::ffi;
    use x87::abi::ffi as x;
    [
        ffi::h2abi_v1_read as *const () as usize,
        ffi::h2abi_v1_write as *const () as usize,
        runtime::generated::h2shim_v1_event as *const () as usize,
        runtime::generated::h2shim_v1_unsupported as *const () as usize,
        runtime::generated::h2shim_v1_rdtsc as *const () as usize,
        ffi::h2abi_v1_atomic_rmw as *const () as usize,
        ffi::h2abi_v1_xchg as *const () as usize,
        ffi::h2abi_v1_cmpxchg as *const () as usize,
        x::h2x87_v1_ld_f32 as *const () as usize,
        x::h2x87_v1_ld_f64 as *const () as usize,
        x::h2x87_v1_ld_f80 as *const () as usize,
        x::h2x87_v1_ld_i16 as *const () as usize,
        x::h2x87_v1_ld_i32 as *const () as usize,
        x::h2x87_v1_ld_i64 as *const () as usize,
        x::h2x87_v1_ld_bcd as *const () as usize,
        x::h2x87_v1_ld_const as *const () as usize,
        x::h2x87_v1_ld_st as *const () as usize,
        x::h2x87_v1_st_f32 as *const () as usize,
        x::h2x87_v1_st_f64 as *const () as usize,
        x::h2x87_v1_st_f80 as *const () as usize,
        x::h2x87_v1_st_i16 as *const () as usize,
        x::h2x87_v1_st_i32 as *const () as usize,
        x::h2x87_v1_st_i64 as *const () as usize,
        x::h2x87_v1_st_bcd as *const () as usize,
        x::h2x87_v1_st_i32_trunc as *const () as usize,
        x::h2x87_v1_store_commit as *const () as usize,
        x::h2x87_v1_st_st as *const () as usize,
        x::h2x87_v1_ftol2 as *const () as usize,
        x::h2x87_v1_arith as *const () as usize,
        x::h2x87_v1_unary as *const () as usize,
        x::h2x87_v1_cmp as *const () as usize,
        x::h2x87_v1_xam as *const () as usize,
        x::h2x87_v1_xch as *const () as usize,
        x::h2x87_v1_free as *const () as usize,
        x::h2x87_v1_adj_top as *const () as usize,
        x::h2x87_v1_cmov as *const () as usize,
        x::h2x87_v1_ldcw as *const () as usize,
        x::h2x87_v1_wait as *const () as usize,
        x::h2x87_v1_clex as *const () as usize,
        x::h2x87_v1_init as *const () as usize,
        x::h2x87_v1_save_image as *const () as usize,
        x::h2x87_v1_save_commit as *const () as usize,
        x::h2x87_v1_load_env as *const () as usize,
        ir::interp::sse_helper as *const () as usize,
    ]
}

/// The lifted module's ABI probe: a web module table carries its version
/// in the header, which [`register_module`] checks against this.
unsafe extern "C" fn module_version() -> u32 {
    runtime::cpu::ABI_VERSION
}

/// Register `table`'s rows with `rt`'s dispatch.
///
/// # Safety
/// Each row's `function` must be a table index (on wasm32, a function
/// pointer) of a loaded handler with [`GuestFn`]'s signature that obeys the
/// ABI v2 contract, and stay loaded for as long as `rt` lives. On a 64-bit
/// host no index is a function pointer: register only an empty table.
pub unsafe fn register_module(rt: &Runtime, table: &ModuleTable) -> Result<(), String> {
    let mut entries: Vec<H2GenEntry> = table
        .entries
        .iter()
        .map(|e| H2GenEntry {
            addr: e.addr,
            kind: e.kind,
            // SAFETY: the caller's contract; table.rs refuses index 0, so
            // the pointer is never null.
            handler: Some(unsafe { std::mem::transmute::<usize, GuestFn>(e.function as usize) }),
            abi_version: Some(module_version),
        })
        .collect();
    entries.push(H2GenEntry {
        addr: 0,
        kind: 0,
        handler: None,
        abi_version: None,
    });
    let mut resumes: Vec<H2GenResume> = table
        .resumes
        .iter()
        .map(|r| H2GenResume {
            pc: r.pc,
            owner: r.owner,
            start: r.start,
        })
        .collect();
    resumes.push(H2GenResume { pc: 0, owner: 0, start: 0 });
    let module = H2GenModule {
        abi_version: table.abi_version,
        entry_count: table.entries.len() as u32,
        resume_count: table.resumes.len() as u32,
        features: table.features,
        entries: entries.as_ptr(),
        resumes: resumes.as_ptr(),
    };
    // SAFETY: both tables have their counts plus the zero row and outlive
    // the call (registration copies the rows); no extended-layout feature
    // gets past ModuleTable::parse; handlers are the caller's contract.
    unsafe { rt.edit_dispatch(|d| d.register_generated_module(&module, module_version)) }
        .map(|_| ())
        .map_err(|e| format!("module table: {e:?}"))
}

/// How many times the guest has presented. Clone it into whatever sees the
/// guest's swap (the D3D glue); [`WebMachine::step`] watches it.
#[derive(Debug, Clone, Default)]
pub struct PresentSignal(Arc<AtomicU64>);

impl PresentSignal {
    /// The guest finished a frame (its `Present`/swap returned).
    pub fn presented(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }
    pub fn count(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

/// A frame the guest presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presented {
    /// Presents so far, this one included.
    pub frame: u64,
    /// The kernel clock (100 ns ticks) when the step saw it.
    pub logical_ticks: u64,
}

/// The renderer: shows a presented frame (on the worker's
/// `OffscreenCanvas`). Called inside the step that saw the present, before
/// it returns to the page.
pub trait Presenter {
    fn present(&mut self, frame: Presented);
}

/// What one step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepReport {
    pub outcome: StepOutcome,
    /// Scheduler slices this step ran.
    pub slices: u64,
    /// The kernel clock when it returned, in 100 ns ticks.
    pub logical_ticks: u64,
    /// Presents so far.
    pub frames: u64,
    /// Frame deadlines logical time passed besides the one that ended the
    /// step (an idle advance over several).
    pub skipped: u64,
    /// For the terminal outcomes, what happened: the exit codes, the stop,
    /// the deadlocked threads, the error.
    pub detail: String,
}

/// The browser's machine.
pub struct WebMachine {
    machine: Machine,
    clock: Box<dyn HostClock>,
    frames: FrameClock,
    max_slices: u64,
    signal: PresentSignal,
    seen: u64,
    presenter: Option<Box<dyn Presenter>>,
    storage: Option<Storage>,
    finished: Option<(StepOutcome, String)>,
}

impl WebMachine {
    /// Boot from `disc`: its `default.xbe` loaded at its base with Halo 2's
    /// physical arena, `table`'s handlers registered, the kernel attached
    /// with the disc on D: and the partitions in memory (restored from
    /// `saves`, a [`crate::store`] blob, when the page has one).
    ///
    /// # Safety
    /// As [`register_module`] for `table`.
    pub unsafe fn init<S: DiscSource + Send + 'static>(
        disc: S,
        table: &ModuleTable,
        options: &Options,
        clock: Box<dyn HostClock>,
        saves: Option<&[u8]>,
    ) -> Result<Self, String> {
        push_host_clocks(&*clock);
        let mut disc = storage::open_disc(disc)?;
        let xbe_bytes = storage::read_file(&mut disc, "default.xbe")?;
        let title_id = xbe::Xbe::parse(&xbe_bytes)
            .map_err(|e| format!("default.xbe: {e:?}"))?
            .certificate
            .title_id;
        let store = Storage::new(title_id)?;
        if let Some(saves) = saves {
            store.restore(saves)?;
        }
        let mut loaded = runtime::load_xbe_with(&xbe_bytes, &runtime::loader::LoadOptions::halo2())
            .map_err(|e| format!("default.xbe: load: {e:?}"))?;
        // SAFETY: the caller's contract.
        unsafe { register_module(&loaded.runtime, table)? };
        let epoch_100ns = options
            .epoch_100ns
            .unwrap_or_else(|| nt_time_100ns(clock.wall_unix_ns()));
        let kernel = kernel::Kernel::for_image_with(
            &mut loaded,
            kernel::Config {
                epoch_100ns,
                utility_partition: options.utility_partition,
                ..Default::default()
            },
        )
        .map_err(|e| format!("kernel: {e:?}"))?;
        kernel
            .set_vfs(store.vfs(disc)?)
            .map_err(|e| format!("kernel: storage: {e:?}"))?;
        let machine = Machine::new(
            loaded.runtime.clone(),
            kernel,
            loaded.cpu,
            loaded.stack_bottom,
            loaded.stack_top,
        )
        .map_err(|e| format!("kernel: attach: {e:?}"))?;
        let mut web = Self::from_machine(machine, options, clock);
        web.storage = Some(store);
        crate::services::attach(&web, &xbe_bytes)?;
        Ok(web)
    }

    /// A machine already set up (tests, tools): `options` gives its
    /// scheduler settings and frame rate.
    pub fn from_machine(mut machine: Machine, options: &Options, clock: Box<dyn HostClock>) -> Self {
        machine.preempt_slice = options.preempt_slice;
        machine.max_transfers_per_slice = options.max_transfers_per_slice;
        machine.pacer = None;
        let mut frames = FrameClock::new(options.frame_hz);
        frames.deadline(machine.kernel.clock().counter());
        Self {
            machine,
            clock,
            frames,
            max_slices: options.max_slices_per_step,
            signal: PresentSignal::default(),
            seen: 0,
            presenter: None,
            storage: None,
            finished: None,
        }
    }

    /// The signal the guest's swap raises; clone it into the D3D glue.
    pub fn present_signal(&self) -> PresentSignal {
        self.signal.clone()
    }

    pub fn set_presenter(&mut self, presenter: Box<dyn Presenter>) {
        self.presenter = Some(presenter);
    }

    pub fn machine(&self) -> &Machine {
        &self.machine
    }
    pub fn machine_mut(&mut self) -> &mut Machine {
        &mut self.machine
    }
    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.machine.runtime
    }
    pub fn kernel(&self) -> &Arc<kernel::Kernel> {
        &self.machine.kernel
    }

    /// Guest physical RAM's place in this module's memory: the pointer and
    /// length of `Guest::physical_ram`. Read it between steps only; it is
    /// the guest's, not a copy.
    pub fn ram_region(&self) -> (usize, usize) {
        let memory = self.machine.runtime.memory();
        let ram = memory.physical_ram();
        (ram.as_ptr() as usize, ram.len())
    }

    /// The partitions as a [`crate::store`] blob when the guest changed
    /// them since the last call; `None` when nothing changed or the
    /// machine has no browser storage.
    pub fn changed_saves(&self) -> Option<Vec<u8>> {
        let s = self.storage.as_ref()?;
        s.take_changed().then(|| s.export())
    }

    /// Run slices until a frame is done, the budget is spent or the
    /// machine ends. A machine that ended answers with the same outcome
    /// again.
    pub fn step(&mut self) -> StepReport {
        push_host_clocks(&*self.clock);
        let mut slices = 0;
        let mut skipped = 0;
        let outcome = loop {
            if let Some((outcome, _)) = &self.finished {
                break *outcome;
            }
            if slices >= self.max_slices {
                break StepOutcome::Budget;
            }
            let ran = self.machine.run(1);
            slices += 1;
            match ran {
                Ok(RunOutcome::SliceLimit) => {}
                Ok(RunOutcome::Complete { exits }) => self.finish(StepOutcome::Exited, format!("{exits:?}")),
                Ok(RunOutcome::Stopped { thread, transfer }) => {
                    let event = self
                        .machine
                        .thread(thread)
                        .or_else(|| self.machine.dpc_thread().filter(|_| thread == kernel::threads::DPC_THREAD_ID))
                        .and_then(|t| t.ctx.event(transfer.event_id))
                        .map(|e| format!("{e:?}"));
                    let detail = format!(
                        "thread {thread} stopped at {:#010x}: {}",
                        transfer.target_pc,
                        event.unwrap_or_else(|| format!("event {}", transfer.event_id))
                    );
                    self.finish(StepOutcome::Stopped, detail);
                }
                Ok(RunOutcome::Deadlock { threads }) => {
                    self.finish(StepOutcome::Deadlock, format!("threads {threads:?}"));
                }
                Err(e) => self.finish(StepOutcome::Failed, format!("{e:?}")),
            }
            if self.finished.is_some() {
                continue;
            }
            let now = self.machine.kernel.clock().counter();
            let count = self.signal.count();
            if count != self.seen {
                self.seen = count;
                self.frames.restart(now);
                if let Some(p) = self.presenter.as_mut() {
                    p.present(Presented {
                        frame: count,
                        logical_ticks: now,
                    });
                }
                break StepOutcome::Frame { presented: true };
            }
            if self.frames.due(now) {
                skipped = self.frames.end(now);
                break StepOutcome::Frame { presented: false };
            }
        };
        StepReport {
            outcome,
            slices,
            logical_ticks: self.machine.kernel.clock().counter(),
            frames: self.seen,
            skipped,
            detail: self.finished.as_ref().map(|f| f.1.clone()).unwrap_or_default(),
        }
    }

    fn finish(&mut self, outcome: StepOutcome, detail: String) {
        self.finished = Some((outcome, detail));
    }
}

/// The host clocks the runtime's crates read: the timeline's span clock,
/// and the VFS's file timestamps. Only wasm32 has them as settable cells;
/// elsewhere they read the OS.
fn push_host_clocks(clock: &dyn HostClock) {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        timeline::set_now_ns(clock.monotonic_ns());
        vfs::Timestamp::set_web_now(vfs::Timestamp(nt_time_100ns(clock.wall_unix_ns())));
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let _ = clock;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use kernel::periodic::{Rate, Source};
    use runtime::guest::Permissions;
    use runtime::{CallConvention, CpuAbi, Dispatch, ExecCtx, ExecCtxOpaque, Guest, GuestInterrupt};

    const DATA: u32 = 0x10000;
    const CODE: u32 = 0x400000;
    const STACK_BOTTOM: u32 = 0x6fff0000;
    const STACK_TOP: u32 = 0x70000000;
    const CALLBACK: u32 = 0x800;
    const COUNT: u32 = DATA + 0x100;
    const DELAY: u32 = DATA + 0x120;

    fn runtime() -> Arc<Runtime> {
        let mut memory = Guest::new();
        memory.map_zeroed(DATA, 0x20000, Permissions::RW).unwrap();
        memory.map_zeroed(CODE, 0x10000, Permissions::RWX).unwrap();
        memory
            .map_zeroed(STACK_BOTTOM, STACK_TOP - STACK_BOTTOM, Permissions::RW)
            .unwrap();
        Runtime::new(memory, Dispatch::default())
    }

    #[test]
    fn the_preempt_default_is_the_runtimes() {
        assert_eq!(crate::options::DEFAULT_PREEMPT_SLICE, runtime::preempt::DEFAULT_SLICE);
    }

    #[test]
    fn the_extended_features_are_the_runtimes() {
        use runtime::generated::{FEATURE_DIRECT_CALLS, FEATURE_ENTRY_TABLE, FEATURE_FLAT_RAM};
        assert_eq!(
            crate::table::EXTENDED_FEATURES,
            FEATURE_DIRECT_CALLS | FEATURE_ENTRY_TABLE | FEATURE_FLAT_RAM
        );
    }

    #[test]
    fn an_empty_module_table_registers() {
        let rt = runtime();
        let table = ModuleTable {
            abi_version: runtime::cpu::ABI_VERSION,
            features: 0,
            entries: vec![],
            resumes: vec![],
        };
        // SAFETY: no handlers.
        unsafe { register_module(&rt, &table) }.unwrap();
        let stale = ModuleTable { abi_version: 1, ..table };
        // SAFETY: as above.
        assert!(unsafe { register_module(&rt, &stale) }.is_err());
    }

    type Read = unsafe extern "C" fn(*mut ExecCtxOpaque, u32, u32, u32, u32, *mut u8) -> u32;
    type Write = unsafe extern "C" fn(*mut ExecCtxOpaque, u32, u32, u32, u32, *const u8) -> u32;

    #[test]
    fn the_import_tables_memory_slots_are_the_checked_accessors() {
        let rt = runtime();
        rt.memory().set_u32(DATA, 0x1234_5678).unwrap();
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let exec = std::ptr::from_mut(&mut ctx).cast::<ExecCtxOpaque>();
        let table = import_table();
        assert!(table.iter().all(|&f| f != 0));
        // SAFETY: slots 0 and 1 are h2abi_v1_read and h2abi_v1_write
        // (abi::CORE), and the buffers are 4 bytes.
        let (read, write) = unsafe {
            (
                std::mem::transmute::<usize, Read>(table[abi::slot("h2abi_v1_read").unwrap()]),
                std::mem::transmute::<usize, Write>(table[abi::slot("h2abi_v1_write").unwrap()]),
            )
        };
        let mut out = [0u8; 4];
        // SAFETY: as above; `exec` is the live, exclusive context.
        unsafe {
            assert_eq!(read(exec, CODE, DATA, 4, 1, out.as_mut_ptr()), 0);
            assert_eq!(u32::from_le_bytes(out), 0x1234_5678);
            assert_eq!(write(exec, CODE, DATA + 4, 4, 1, 7u32.to_le_bytes().as_ptr()), 0);
            out = [0xaa; 4];
            // Unmapped: a nonzero event, the buffer untouched.
            assert_ne!(read(exec, CODE, 0x5000_0000, 4, 1, out.as_mut_ptr()), 0);
        }
        assert_eq!(out, [0xaa; 4]);
        assert_eq!(rt.memory().u32(DATA + 4).unwrap(), 7);
    }

    struct Frames(Arc<std::sync::Mutex<Vec<Presented>>>);
    impl Presenter for Frames {
        fn present(&mut self, frame: Presented) {
            self.0.lock().unwrap().push(frame);
        }
    }

    /// Thread 1 sleeps 100 ms and exits with the count of vblank callbacks,
    /// each of which presents: pacing.rs's sleeper with a swap.
    fn sleeper(options: &Options) -> WebMachine {
        let rt = runtime();
        let kernel = kernel::Kernel::install(&rt, kernel::Config::default()).unwrap();
        let cpu = CpuAbi {
            eip: CODE,
            esp: STACK_TOP - 4,
            ..CpuAbi::xbox_thread()
        };
        {
            let mut m = rt.memory();
            m.set_u32(cpu.esp, runtime::exec::HARNESS_EXIT).unwrap();
            m.set_u64(DELAY, (1_000_000i64).wrapping_neg() as u64).unwrap();
        }
        let signal = PresentSignal::default();
        let swap = signal.clone();
        rt.edit_dispatch(|d| {
            d.register_override(CODE, "sleep", |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                let mut m = ctx.memory();
                let esp = cpu.esp - 12;
                for (i, w) in [0, 0, DELAY].into_iter().enumerate() {
                    m.set_u32(esp + i as u32 * 4, w)?;
                }
                cpu.esp = esp;
                // KeDelayExecutionThread
                m.call(cpu, runtime::kernel::function_token(99), CODE + 0x100)
            });
            d.register_override(CODE + 0x100, "exit", |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                cpu.eax = ctx.memory().u32(COUNT)?;
                ctx.memory().ret(cpu, 0)
            });
            d.register_override(CODE + CALLBACK, "vblank", move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                let mut m = ctx.memory();
                let n = m.u32(COUNT)?;
                m.set_u32(COUNT, n + 1)?;
                swap.presented();
                m.ret(cpu, 0)
            });
        });
        kernel
            .add_periodic(Source {
                name: "test vblank",
                rate: Rate::HZ_60,
                max_catch_up: 4,
                handler: Box::new(|_guest, scratch, _missed| {
                    Ok(Some(GuestInterrupt {
                        target: CODE + CALLBACK,
                        args: vec![scratch],
                        convention: CallConvention::Cdecl,
                        thread: None,
                        coalesce: false,
                        name: "test vblank",
                    }))
                }),
            })
            .unwrap();
        let machine = Machine::new(rt, kernel, cpu, STACK_BOTTOM, STACK_TOP).unwrap();
        let mut web = WebMachine::from_machine(machine, options, Box::new(ManualClock::new(0, 0)));
        web.signal = signal;
        web
    }

    #[test]
    fn steps_end_at_each_present_and_then_at_the_exit() {
        let mut web = sleeper(&Options::default());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        web.set_presenter(Box::new(Frames(seen.clone())));
        let mut presented = 0;
        let last = loop {
            let r = web.step();
            assert!(r.slices >= 1);
            match r.outcome {
                StepOutcome::Frame { presented: true } => {
                    presented += 1;
                    assert_eq!(r.frames, presented);
                }
                StepOutcome::Frame { presented: false } => {}
                _ => break r,
            }
            assert!(presented <= 6, "{r:?}");
        };
        assert_eq!(last.outcome, StepOutcome::Exited);
        assert_eq!(last.detail, "{1: 6}");
        assert!(last.logical_ticks >= 1_000_000, "{last:?}");
        assert_eq!(presented, 6);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 6);
        assert_eq!(seen[0].frame, 1);
        // The first vblank is due at ceil(10^7 / 60) ticks.
        assert!(seen[0].logical_ticks >= 166_667, "{:?}", seen[0]);
        // An ended machine answers the same again.
        assert_eq!(web.step().outcome, StepOutcome::Exited);
    }

    #[test]
    fn a_budget_of_one_slice_returns_before_the_frame() {
        let options = Options {
            max_slices_per_step: 1,
            ..Options::default()
        };
        let mut web = sleeper(&options);
        let first = web.step();
        assert_eq!(first.slices, 1);
        assert!(first.outcome.runnable(), "{first:?}");
        let mut budget = first.outcome == StepOutcome::Budget;
        for _ in 0..1000 {
            let r = web.step();
            budget |= r.outcome == StepOutcome::Budget;
            if !r.outcome.runnable() {
                assert_eq!(r.outcome, StepOutcome::Exited);
                break;
            }
        }
        assert!(budget, "no step ran out of slices");
    }
}
