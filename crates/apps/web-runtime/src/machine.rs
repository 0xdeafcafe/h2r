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

use crate::clock::{HostClock, nt_time_100ns};
use crate::disc::DiscSource;
use crate::frame::{FrameClock, StepOutcome};
use crate::lifted::{self, Handlers, Lifted};
use crate::options::Options;
use crate::storage::{self, Storage};
use kernel::{Machine, RunOutcome};
use runtime::Runtime;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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

    /// A page frame with no present: draws the frame between the last two
    /// ticks that is due, if any (the native frame owner's display frames).
    /// Whether one was drawn and shown.
    fn between(&mut self) -> bool {
        false
    }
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
    /// Host time this step spent in each phase.
    pub phases: Phases,
}

/// Host time (nanoseconds, the machine's [`HostClock`]) a step spends in
/// each of its phases; [`WebMachine::spent`] sums them over every step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Phases {
    /// The background work queued since the last step (`background::run_queued`).
    pub queued: u64,
    /// Guest scheduler slices, the present's draw left out.
    pub slices: u64,
    /// The present's draw ([`Presenter::present`]).
    pub present: u64,
    /// Frames drawn between ticks ([`WebMachine::draw_between`]), outside
    /// the steps; 0 in a step's own.
    pub between: u64,
}

impl Phases {
    fn add(&mut self, other: Phases) {
        self.queued += other.queued;
        self.slices += other.slices;
        self.present += other.present;
        self.between += other.between;
    }

    /// The phase by the page's index (`h2rt_phase_ns`): 0 queued, 1 slices,
    /// 2 present, 3 between.
    pub fn get(&self, which: u32) -> Option<u64> {
        match which {
            0 => Some(self.queued),
            1 => Some(self.slices),
            2 => Some(self.present),
            3 => Some(self.between),
            _ => None,
        }
    }
}

/// A title launch the guest asked for (XLaunchNewImageA, queued by
/// `xapi::Xapi::launch_new_image`): the image's path, or `None` for the
/// dashboard. Halo 2 asks for the dashboard when the player signs out and
/// quits from its main menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub path: Option<String>,
}

impl Launch {
    /// The step's detail for [`StepOutcome::Launch`]: `launch=dashboard`,
    /// or `launch=<path>`.
    pub fn detail(&self) -> String {
        match &self.path {
            None => "launch=dashboard".into(),
            Some(p) => format!("launch={p}"),
        }
    }
}

/// Where a stopped step finds a launch the guest asked for: the services'
/// XAPI (`services::take_launch`).
pub type Launches = Box<dyn FnMut() -> Option<Launch>>;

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
    /// The visitor's other discs (`crate::extra`), as the page gave them before init.
    extras: crate::extra::ExtraDiscs,
    /// Halo 2's disc as one shared reader (`storage::open_disc_shared`), for
    /// the import of another game's disc that reads it (`crate::halo1`).
    halo2_disc: Option<Arc<dyn vfs::ReadAt + Send + Sync>>,
    launches: Option<Launches>,
    finished: Option<(StepOutcome, String)>,
    spent: Phases,
    /// Holds logical time to wall time between steps ([`WebMachine::due`]);
    /// `None` with option `pace=off`.
    pace: Option<kernel::pacer::Pacer>,
}

/// How far the page may fall behind wall time before the pacer counts
/// again from the present, dropping the time rather than hurrying the game
/// through it: two 30 Hz ticks. A hidden tab, whose animation frames stop,
/// comes back this way.
pub const MAX_CATCH_UP: std::time::Duration = std::time::Duration::from_nanos(2 * 1_000_000_000 / 30);

impl WebMachine {
    /// Boot from `disc`: its `default.xbe` loaded at its base with Halo 2's
    /// physical arena, the lifted module's rows registered to run through
    /// `handlers` ([`lifted::register`]), the kernel attached with the disc
    /// on D: and the partitions in memory (restored from `saves`, a
    /// [`crate::store`] blob, when the page has one).
    pub fn init<S: DiscSource + Send + 'static>(
        disc: S,
        lifted: &Lifted,
        handlers: Arc<dyn Handlers>,
        options: &Options,
        clock: Box<dyn HostClock>,
        saves: Option<&[u8]>,
    ) -> Result<Self, String> {
        push_host_clocks(&*clock);
        let (halo2_reader, mut disc) = storage::open_disc_shared(disc)?;
        let xbe_bytes = storage::read_file(&mut disc, "default.xbe")?;
        let title_id = xbe::Xbe::parse(&xbe_bytes)
            .map_err(|e| format!("default.xbe: {e:?}"))?
            .certificate
            .title_id;
        // The packages' bumps are kept by the disc's own list of directions
        // (packages are served with the services alone, src/content.rs).
        #[cfg(feature = "services")]
        if let Err(why) = workspace::bumps::lend_from(&xbe_bytes) {
            eprintln!("packages: bumps are kept whole: {why}");
        }
        let store = Storage::new(title_id)?;
        if let Some(saves) = saves {
            store.restore(saves)?;
        }
        // The visitor's other discs, as the page gave them before init
        // (`crate::extra`), and what installs from them onto the hard disk
        // (`crate::map_pack`).
        let extras = crate::extra::take();
        crate::map_pack::install_logged(&extras, &store);
        // The install's files are made again each boot: not a change to keep.
        let _ = store.take_changed();
        // Install one catalogue for the menu, content offers and DVD paths.
        #[cfg(feature = "halo1")]
        let data = content::store::default_data_root();
        #[cfg(feature = "services")]
        let packages = crate::services::content_set();
        #[cfg(feature = "services")]
        let (levels, menu) = crate::halo1::at_boot(&data, Arc::clone(&halo2_reader), &store, &packages)
            .map(|installed| (installed.files, installed.menu))
            .unzip();
        #[cfg(all(feature = "halo1", not(feature = "services")))]
        let _ = crate::halo1::at_boot(&data, Arc::clone(&halo2_reader), &store);
        let mut loaded = runtime::load_xbe_with(&xbe_bytes, &runtime::loader::LoadOptions::halo2())
            .map_err(|e| format!("default.xbe: load: {e:?}"))?;
        lifted::register(&loaded.runtime, lifted, handlers)?;
        // The fast page table from the start, whether or not the lifted
        // handlers get a view (`fastmem`): the Rust layers' accesses
        // (Guest::read_bytes, write_bytes, the execute check) find a whole
        // RAM page with one lookup. The runtime keeps it current on every
        // map and permission change.
        loaded.runtime.memory().prepare_fast_pages();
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
        // The level the page plays at once, read from the disc as it is: the
        // packages change nothing its start needs.
        #[cfg(feature = "services")]
        let (level, played) = {
            let given = crate::play::take();
            let level = match &options.play {
                Some(wanted) => {
                    let file = given.clone().or_else(|| crate::play::on_disc(&mut disc, &wanted.stem))
                        .ok_or_else(|| format!("play {}: the disc has no level by that name", wanted.stem))?;
                    let listed = crate::play::on_disc(&mut disc, "mainmenu");
                    let mut level = crate::play::request(&file, listed.as_ref(), wanted)?;
                    if wanted.forge {
                        crate::forge::start(&mut level)?;
                    }
                    Some(level)
                }
                None => None,
            };
            (level, options.play.as_ref().map(|p| p.stem.as_str()).zip(given))
        };
        // The content set's rewrite: its per-map items, and its kits on the
        // page's inputs (`services::content_disc`).
        #[cfg(feature = "services")]
        let disc = crate::services::content_disc(disc, packages, menu.as_ref());
        // A level Studio hands over stands in for the disc's, above the
        // packages: the page built it with everything that is in it.
        #[cfg(feature = "services")]
        let played_size = played.as_ref().map_or(0, |(_, file)| file.len());
        #[cfg(feature = "services")]
        let disc = crate::play::PlayDisc::new(disc, played);
        kernel
            .set_vfs({
                #[cfg(feature = "services")]
                let vfs = store.vfs_with(disc, levels, Some((game::new_maps::mounted_packages(), content::store::maps_dir(&data))))?;
                #[cfg(not(feature = "services"))]
                let vfs = store.vfs(disc)?;
                vfs
            })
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
        web.extras = extras;
        web.halo2_disc = Some(halo2_reader);
        #[cfg(feature = "services")]
        crate::services::attach(&web, &xbe_bytes, options, menu, level, played_size)?;
        #[cfg(not(feature = "services"))]
        crate::services::attach(&web, &xbe_bytes, options.live.as_ref())?;
        #[cfg(feature = "services")]
        web.set_launches(Box::new(crate::services::take_launch));
        Ok(web)
    }

    /// A machine already set up (tests, tools): `options` gives its
    /// scheduler settings and frame rate.
    pub fn from_machine(mut machine: Machine, options: &Options, clock: Box<dyn HostClock>) -> Self {
        machine.preempt_slice = options.preempt_slice;
        machine.max_transfers_per_slice = options.max_transfers_per_slice;
        machine.transfer_yields = options.transfer_yields;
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
            extras: crate::extra::ExtraDiscs::none(),
            halo2_disc: None,
            launches: None,
            finished: None,
            spent: Phases::default(),
            pace: options.pace.then(|| {
                let mut pacer = kernel::pacer::Pacer::real_time();
                pacer.max_lag = MAX_CATCH_UP;
                pacer
            }),
        }
    }

    /// Whether the next step is due now: logical time has not run ahead of
    /// wall time since the pacer started counting (`kernel::pacer::Pacer`,
    /// the native machine's, here asked rather than slept on). The page
    /// steps only while this holds, so the game runs at its own speed at
    /// any display rate; between due steps it draws the frames between
    /// ticks ([`WebMachine::draw_between`]). Always with `pace=off`.
    pub fn due(&mut self) -> bool {
        self.due_at(kernel::pacer::wall_now())
    }

    /// [`WebMachine::due`] at wall time `now`.
    pub fn due_at(&mut self, now: kernel::pacer::WallInstant) -> bool {
        let ticks = self.machine.kernel.clock().counter();
        self.pace.as_mut().is_none_or(|p| !p.ahead(ticks, now))
    }

    /// A page frame with no step that presented: the presenter draws the
    /// frame between ticks that is due ([`Presenter::between`]). Whether
    /// one was drawn. Timed into [`Phases::between`].
    pub fn draw_between(&mut self) -> bool {
        let Some(p) = self.presenter.as_mut() else {
            return false;
        };
        let at = self.clock.monotonic_ns();
        let drawn = p.between();
        self.spent.between += self.clock.monotonic_ns().saturating_sub(at);
        drawn
    }

    /// How many times the page fell over [`MAX_CATCH_UP`] behind and the
    /// pacer counted again.
    pub fn reanchors(&self) -> u64 {
        self.pace.as_ref().map_or(0, |p| p.reanchors())
    }

    /// Host time every step so far spent in each phase.
    pub fn spent(&self) -> Phases {
        self.spent
    }

    /// Where a stopped step looks for a launch the guest asked for: one
    /// found ends the machine as [`StepOutcome::Launch`] rather than
    /// [`StepOutcome::Stopped`].
    pub fn set_launches(&mut self, launches: Launches) {
        self.launches = Some(launches);
    }

    /// The visitor's other discs the page gave (`crate::extra`).
    pub fn extras(&self) -> &crate::extra::ExtraDiscs {
        &self.extras
    }

    /// Halo 2's disc as one shared reader, when the machine booted from one
    /// ([`WebMachine::init`]).
    pub fn halo2_disc(&self) -> Option<Arc<dyn vfs::ReadAt + Send + Sync>> {
        self.halo2_disc.clone()
    }

    /// The signal the guest's swap raises; clone it into the D3D glue.
    pub fn present_signal(&self) -> PresentSignal {
        self.signal.clone()
    }

    /// Presents the steps have seen so far.
    pub fn presents(&self) -> u64 {
        self.seen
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

    /// The native map cache can use any utility partition. Give each
    /// partition the space reserved by the configured slot table.
    #[cfg(feature = "services")]
    pub(crate) fn grow_caches(&self, extra: u32) {
        if let Some(storage) = &self.storage {
            for n in 3..=5 {
                storage.volume(n, |v| v.grow_capacity(storage::partition_capacity(n) + u64::from(extra)));
            }
        }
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
        let started = self.clock.monotonic_ns();
        // The background work the last frame queued (a map's world and
        // objects, its lights), as threads would have run it meanwhile.
        background::run_queued();
        let queued = self.clock.monotonic_ns();
        let mut present = 0;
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
                Ok(RunOutcome::Stopped { thread, transfer }) => 'stopped: {
                    // XLaunchNewImageA stops its thread with the request
                    // queued (`xapi::register`, `Leave::Launch`).
                    if let Some(launch) = self.launches.as_mut().and_then(|f| f()) {
                        self.finish(StepOutcome::Launch, launch.detail());
                        break 'stopped;
                    }
                    let event = self
                        .machine
                        .thread(thread)
                        .or_else(|| self.machine.dpc_thread().filter(|_| thread == kernel::threads::DPC_THREAD_ID))
                        .and_then(|t| t.ctx.event(transfer.event_id))
                        .map(|e| format!("{e:?}"));
                    // A fault's or a stop's transfer has no target (0): the
                    // guest pc is the event's (decimal in its Debug).
                    let at = match transfer.target_pc {
                        0 => String::new(),
                        pc => format!(" at {pc:#010x}"),
                    };
                    let detail = format!(
                        "thread {thread} stopped{at}: {}",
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
                    let at = self.clock.monotonic_ns();
                    p.present(Presented {
                        frame: count,
                        logical_ticks: now,
                    });
                    present = self.clock.monotonic_ns().saturating_sub(at);
                }
                break StepOutcome::Frame { presented: true };
            }
            if self.frames.due(now) {
                skipped = self.frames.end(now);
                break StepOutcome::Frame { presented: false };
            }
            // A thread spent its transfers without ending its slice: the
            // page gets its thread back, the next step runs the background
            // work the thread may be waiting on, then resumes it first
            // (`kernel::Machine::transfer_yields`).
            if self.machine.held().is_some() {
                break StepOutcome::Budget;
            }
        };
        let phases = Phases {
            queued: queued.saturating_sub(started),
            slices: self.clock.monotonic_ns().saturating_sub(queued).saturating_sub(present),
            present,
            between: 0,
        };
        self.spent.add(phases);
        StepReport {
            outcome,
            slices,
            logical_ticks: self.machine.kernel.clock().counter(),
            frames: self.seen,
            skipped,
            detail: self.finished.as_ref().map(|f| f.1.clone()).unwrap_or_default(),
            phases,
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
    use crate::frame::TICKS_PER_SECOND;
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

    type Read = unsafe extern "C" fn(*mut ExecCtxOpaque, u32, u32, u32, u32, *mut u8) -> u32;
    type Write = unsafe extern "C" fn(*mut ExecCtxOpaque, u32, u32, u32, u32, *const u8) -> u32;

    #[test]
    fn the_import_tables_memory_slots_are_the_checked_accessors() {
        let rt = runtime();
        rt.memory().set_u32(DATA, 0x1234_5678).unwrap();
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let exec = std::ptr::from_mut(&mut ctx).cast::<ExecCtxOpaque>();
        let table = lifted::import_table();
        let slot = |name: &str| table[wasmgen_abi::import_index(name).unwrap() as usize].1;
        // SAFETY: the two slots are h2abi_v1_read and h2abi_v1_write
        // (wasmgen_abi::IMPORTS), and the buffers are 4 bytes.
        let (read, write) = unsafe {
            (
                std::mem::transmute::<usize, Read>(slot("h2abi_v1_read")),
                std::mem::transmute::<usize, Write>(slot("h2abi_v1_write")),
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
        sleeper_for(options, 1_000_000)
    }

    /// [`sleeper`], sleeping `delay` 100 ns ticks.
    fn sleeper_for(options: &Options, delay: i64) -> WebMachine {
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
            m.set_u64(DELAY, delay.wrapping_neg() as u64).unwrap();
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

    /// Logical time after `frames` animation frames at `hz` on a fake wall
    /// clock, each running the steps due (at most 8, as the worker does).
    fn logical_after(options: &Options, hz: u64, frames: u64) -> u64 {
        let mut web = sleeper_for(options, 50_000_000);
        let t0 = kernel::pacer::wall_now();
        for frame in 1..=frames {
            let now = t0 + std::time::Duration::from_nanos(frame * 1_000_000_000 / hz);
            for _ in 0..if options.pace { 8 } else { 1 } {
                if !web.due_at(now) {
                    break;
                }
                assert!(web.step().outcome.runnable());
            }
        }
        web.machine().kernel.clock().counter()
    }

    /// Half a second of a 60 Hz and of a 120 Hz display both run half a
    /// second of the game; unpaced, the 120 Hz one runs it twice as fast.
    #[test]
    fn paced_steps_hold_the_game_to_wall_time_at_any_display_rate() {
        let paced = Options::default();
        let half = TICKS_PER_SECOND / 2;
        let tick = TICKS_PER_SECOND / 60;
        for (hz, frames) in [(60, 30), (120, 60), (144, 72)] {
            let logical = logical_after(&paced, hz, frames);
            assert!(logical.abs_diff(half) <= tick, "{hz} Hz: {logical} ticks after half a second");
        }
        let unpaced = Options { pace: false, ..Options::default() };
        let logical = logical_after(&unpaced, 120, 60);
        assert!(logical >= 2 * half - tick, "unpaced at 120 Hz: {logical}");
    }

    /// A stall (a hidden tab) drops the time rather than hurrying through it.
    #[test]
    fn a_stall_is_dropped_not_caught_up() {
        let mut web = sleeper_for(&Options::default(), 50_000_000);
        let t0 = kernel::pacer::wall_now();
        let ms = std::time::Duration::from_millis;
        while web.due_at(t0) {
            web.step();
        }
        let before = web.machine().kernel.clock().counter();
        // A second later: one step is due, then logical time is ahead again.
        assert!(web.due_at(t0 + ms(1000)));
        web.step();
        assert!(!web.due_at(t0 + ms(1000)));
        assert!(web.machine().kernel.clock().counter() - before < TICKS_PER_SECOND / 10);
        assert_eq!(web.reanchors(), 1);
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

    /// A clock the test and the machine share.
    struct Shared(Arc<ManualClock>);
    impl HostClock for Shared {
        fn monotonic_ns(&self) -> u64 {
            self.0.monotonic_ns()
        }
        fn wall_unix_ns(&self) -> u64 {
            self.0.wall_unix_ns()
        }
    }

    #[test]
    fn a_step_times_its_present_apart_from_its_slices() {
        struct Slow(Arc<ManualClock>);
        impl Presenter for Slow {
            fn present(&mut self, _: Presented) {
                self.0.advance(5_000_000);
            }
        }
        let mut web = sleeper(&Options::default());
        let clock = Arc::new(ManualClock::new(0, 0));
        web.clock = Box::new(Shared(clock.clone()));
        web.set_presenter(Box::new(Slow(clock)));
        let r = (0..100)
            .map(|_| web.step())
            .find(|r| r.outcome == StepOutcome::Frame { presented: true })
            .expect("a present");
        assert_eq!(r.phases, Phases { queued: 0, slices: 0, present: 5_000_000, between: 0 });
        assert_eq!(web.spent().get(2), Some(5_000_000));
        assert_eq!(web.spent().get(4), None);
    }

    #[test]
    fn a_frame_between_ticks_is_the_presenters_and_timed_apart() {
        struct Between(Arc<ManualClock>, u32);
        impl Presenter for Between {
            fn present(&mut self, _: Presented) {}
            fn between(&mut self) -> bool {
                self.0.advance(2_000_000);
                self.1 += 1;
                self.1 % 2 == 1
            }
        }
        let mut web = sleeper(&Options::default());
        assert!(!web.draw_between(), "no presenter, nothing drawn");
        let clock = Arc::new(ManualClock::new(0, 0));
        web.clock = Box::new(Shared(clock.clone()));
        web.set_presenter(Box::new(Between(clock, 0)));
        assert!(web.draw_between());
        assert!(!web.draw_between(), "none due");
        assert_eq!(web.spent().get(3), Some(4_000_000));
        assert_eq!(web.spent().present, 0);
    }

    /// Thread 1 calls a stand-in for XLaunchNewImageA at `CODE`: it stops
    /// on an `Unsupported` event, as `xapi::register`'s launch does. With
    /// `launch` the stand-in queues that request where `set_launches` finds it.
    fn launcher(launch: Option<Launch>) -> WebMachine {
        let rt = runtime();
        let kernel = kernel::Kernel::install(&rt, kernel::Config::default()).unwrap();
        let cpu = CpuAbi {
            eip: CODE,
            esp: STACK_TOP - 4,
            ..CpuAbi::xbox_thread()
        };
        rt.memory().set_u32(cpu.esp, runtime::exec::HARNESS_EXIT).unwrap();
        let queued = Arc::new(std::sync::Mutex::new(None));
        let queue = queued.clone();
        rt.edit_dispatch(|d| {
            d.register_override(CODE, "xapi::XLaunchNewImageA", move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                *queue.lock().unwrap() = launch.clone();
                let backtrace = ctx.backtrace(cpu.eip);
                let id = ctx.emit(runtime::Event::Unsupported {
                    pc: cpu.eip,
                    mnemonic: "xapi::XLaunchNewImageA".into(),
                    detail: "hle: title launch requested".into(),
                    backtrace,
                });
                Ok(runtime::TransferAbi::stop(id))
            });
        });
        let machine = Machine::new(rt, kernel, cpu, STACK_BOTTOM, STACK_TOP).unwrap();
        let mut web = WebMachine::from_machine(machine, &Options::default(), Box::new(ManualClock::new(0, 0)));
        web.set_launches(Box::new(move || queued.lock().unwrap().take()));
        web
    }

    #[test]
    fn a_launch_to_the_dashboard_ends_the_machine_as_a_launch() {
        let mut web = launcher(Some(Launch { path: None }));
        let r = web.step();
        assert_eq!(r.outcome, StepOutcome::Launch, "{r:?}");
        assert_eq!(r.outcome.code(), 8);
        assert!(!r.outcome.runnable());
        assert_eq!(r.detail, "launch=dashboard");
        // An ended machine answers the same again.
        assert_eq!(web.step().outcome, StepOutcome::Launch);
    }

    #[test]
    fn a_launch_of_an_image_names_it() {
        let mut web = launcher(Some(Launch { path: Some(r"D:\update.xbe".into()) }));
        let r = web.step();
        assert_eq!(r.outcome, StepOutcome::Launch, "{r:?}");
        assert_eq!(r.detail, r"launch=D:\update.xbe");
    }

    #[test]
    fn a_stop_with_no_launch_queued_is_a_stop() {
        let mut web = launcher(None);
        let r = web.step();
        assert_eq!(r.outcome, StepOutcome::Stopped, "{r:?}");
        assert!(r.detail.contains("XLaunchNewImageA"), "{r:?}");
    }

    /// Thread 1 calls a spinner from an atomic continuation (an async hook
    /// body), and the spinner waits for a flag only the page's work between
    /// steps sets: a background job (`background::run_queued`), natively a
    /// thread of its own. One transfer a trip and no counted access, so no
    /// preemption ends its slice; `ready` is the flag.
    fn spinner(options: &Options) -> (WebMachine, Arc<std::sync::atomic::AtomicBool>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        const SPIN: u32 = CODE + 0x100;
        let rt = runtime();
        let kernel = kernel::Kernel::install(&rt, kernel::Config::default()).unwrap();
        let cpu = CpuAbi {
            eip: CODE,
            esp: STACK_TOP - 4,
            ..CpuAbi::xbox_thread()
        };
        rt.memory().set_u32(cpu.esp, runtime::exec::HARNESS_EXIT).unwrap();
        let ready = Arc::new(AtomicBool::new(false));
        let seen = ready.clone();
        rt.edit_dispatch(|d| {
            d.register_override(CODE, "hook body", |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                let rt = ctx.runtime().clone();
                let mut memory = rt.memory();
                ctx.call_guest_atomic(cpu, &mut memory, SPIN, "test body", |cpu: &mut CpuAbi, ctx: &mut ExecCtx| {
                    ctx.memory().ret(cpu, 0)
                })
            });
            d.register_override(SPIN, "spin", move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, _| {
                if !seen.load(Ordering::SeqCst) {
                    return Ok(runtime::TransferAbi::jump(SPIN));
                }
                cpu.eax = 1;
                ctx.memory().ret(cpu, 0)
            });
        });
        let machine = Machine::new(rt, kernel, cpu, STACK_BOTTOM, STACK_TOP).unwrap();
        (WebMachine::from_machine(machine, options, Box::new(ManualClock::new(0, 0))), ready)
    }

    #[test]
    fn a_slice_that_spends_its_transfers_hands_the_page_back_and_resumes() {
        let options = Options {
            max_transfers_per_slice: 1000,
            ..Options::default()
        };
        let (mut web, ready) = spinner(&options);
        for _ in 0..3 {
            let r = web.step();
            assert_eq!((r.outcome, r.slices), (StepOutcome::Budget, 1), "{r:?}");
            assert_eq!(web.machine().held(), Some(1));
        }
        // What the next step's background work would do.
        ready.store(true, std::sync::atomic::Ordering::SeqCst);
        let last = (0..10).map(|_| web.step()).find(|r| !r.outcome.runnable()).expect("the thread ends");
        assert_eq!(last.outcome, StepOutcome::Exited, "{last:?}");
        assert_eq!(last.detail, "{1: 1}");
    }

    #[test]
    fn a_thread_that_never_ends_its_slice_still_stops_on_the_limit() {
        let options = Options {
            max_transfers_per_slice: 1000,
            transfer_yields: Some(2),
            ..Options::default()
        };
        let (mut web, _) = spinner(&options);
        assert_eq!(web.step().outcome, StepOutcome::Budget);
        assert_eq!(web.step().outcome, StepOutcome::Budget);
        let r = web.step();
        assert_eq!(r.outcome, StepOutcome::Stopped, "{r:?}");
        assert!(r.detail.contains("thread 1 stopped") && r.detail.contains("TransferLimit"), "{r:?}");

        let off = Options {
            transfer_yields: None,
            ..options
        };
        let (mut web, _) = spinner(&off);
        let r = web.step();
        assert_eq!(r.outcome, StepOutcome::Stopped, "{r:?}");
        assert!(r.detail.contains("TransferLimit"), "{r:?}");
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
