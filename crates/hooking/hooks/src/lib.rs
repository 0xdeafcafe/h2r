//! The feature registry (docs/hooking/hooks/feature-engine.md, "Hooks").
//!
//! A feature declares what it attaches to through a [`Builder`]: frame and
//! game events (the [`frame`](Builder::frame) and [`game`](Builder::game)
//! bridges), or raw hooks on named [`points`](guest_layout::points). Nothing is
//! installed while features build. [`Registry::build`] turns every
//! declaration into a [`Plan`]: one ordered chain per guest address, or a
//! list of [`Conflict`]s naming both parties. It is pure (no runtime, no
//! guest), so the conflicts are unit-tested. [`Plan::install`] then places
//! exactly one override per address, and refuses an address that already
//! has an override the plan did not place.
//!
//! Chain order at one address, outermost first: observers before, `before`
//! hooks, the implementation (or the generated original), `after` hooks in
//! reverse, observers after. See [`plan`].

pub mod arena;
pub mod bridge;
pub mod entry;
pub mod install;
pub mod leaves;
pub mod locale;
pub mod plan;
pub mod verify;
pub mod snapshot;
pub mod switches;
pub mod tick;
pub mod render_rows;

use std::sync::Arc;

pub use guest_layout::points;
use guest_layout::points::Point;
use runtime::guest::Permissions;
use runtime::{CpuAbi, ExecCtx, GuestFault, Runtime, TransferAbi};

pub use arena::Arena;
pub use bridge::{Frame, Game};
pub use guest_layout::entry::{Cx, EntryFuture, GuestCall, Ret};
pub use entry::Entry;
pub use install::{InstallError, Installed};
pub use plan::{Base, Conflict, ImageAddrs, Plan, Remap, replaced_in_every};
pub use snapshot::{FeatureSnapshot, SnapshotPolicy};
pub use switches::Switches;
pub use tick::{At, TickCall, TickCtx, TickFlow, TickHost};

/// Log the full startup plan and first use of each hook. Read once.
pub fn plan_verbose() -> bool {
    static VERBOSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERBOSE.get_or_init(|| {
        std::env::var("H2_FEATURE_PLAN").as_deref() == Ok("1")
            || std::env::var_os("H2_BOOT_VERBOSE").is_some()
    })
}

/// Whether `H2_NATIVE_VERBOSE=1`: the native renderer's per-definition
/// and per-material load lines print. Without
/// it each stage prints one summary line per level load (the environment
/// table in `docs/runtime/boot.md`). Read once.
pub fn native_verbose() -> bool {
    static VERBOSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VERBOSE.get_or_init(|| std::env::var("H2_NATIVE_VERBOSE").as_deref() == Ok("1"))
}

/// What a feature is, for switches and the plan text.
#[derive(Clone, Debug)]
pub struct Manifest {
    /// `features.<id>` switches it; also the tie-break in chain order.
    pub id: &'static str,
    pub title: &'static str,
    /// On unless switched off.
    pub default_on: bool,
    pub doc: &'static str,
    pub(crate) presentation_only: bool,
    /// How the game works, not an enhancement: it has no switch (set by
    /// the builder method of the same name).
    pub(crate) always_on: bool,
}

impl Manifest {
    pub fn new(id: &'static str, title: &'static str) -> Self {
        Manifest {
            id,
            title,
            default_on: true,
            doc: "",
            presentation_only: false,
            always_on: false,
        }
    }
    /// The feature is how the game works and has no switch: `-<id>` (or
    /// `<id>=off`) is refused by name at [`Registry::add`] rather than
    /// leaving it out.
    pub fn always_on(mut self) -> Self {
        self.always_on = true;
        self.default_on = true;
        self
    }
    pub fn off_by_default(mut self) -> Self {
        self.default_on = false;
        self
    }
    /// Private render state may be installed on a film player alone. Give
    /// it arena addresses that leave the recording's simulation plan intact.
    pub fn presentation_only(mut self) -> Self {
        self.presentation_only = true;
        self
    }

    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }
}

/// An opt-in enhancement.
pub trait Feature: Send + Sync {
    fn manifest(&self) -> Manifest;
    fn build(&self, b: &mut Builder) -> Result<(), BuildError>;
}

/// A feature refused to build; the registry leaves it out with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError(pub String);

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BuildError {}

/// Where a hook sits relative to the others of its kind at one point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Order {
    First,
    Default,
    Last,
}

/// A `before` hook's verdict.
pub enum Flow {
    /// Run the rest of the chain.
    Continue,
    /// Return this transfer to the caller; nothing further in the chain runs
    /// (no original, no `after`, no observers after).
    Return(TransferAbi),
}

/// What a read-only observer sees: the registers at that moment and the
/// runtime, for guest memory and the clock. Observers must not write guest
/// memory (by convention: the guard is mutable).
pub struct Obs<'a> {
    pub thread_id: u32,
    pub cpu: &'a CpuAbi,
    pub runtime: &'a Arc<Runtime>,
    /// The address the chain is installed at.
    pub addr: u32,
    pub point: &'static Point,
}

impl Obs<'_> {
    /// The guest's memory. Do not hold it across anything that takes it.
    pub fn guest(&self) -> runtime::ffi::MemoryGuard<'_> {
        self.runtime.memory()
    }
    /// The logical clock, when the runtime has one.
    pub fn clock(&self) -> Option<u64> {
        self.runtime.guest_time()
    }
    /// A `u32` argument by name, from the point's signature (at entry: for
    /// stack arguments only an observer before is meaningful).
    pub fn arg_u32(&self, name: &str) -> Option<u32> {
        match arg(self.point, self.cpu, name)? {
            Arg::Value(v) => Some(v),
            Arg::Stack(at) => self.guest().u32(at).ok(),
        }
    }
}

/// What a mutating hook gets: the CPU and the execution context.
pub struct Call<'a> {
    pub cpu: &'a mut CpuAbi,
    pub ctx: &'a mut ExecCtx,
    pub addr: u32,
    pub point: &'static Point,
}

impl Call<'_> {
    /// Return to the caller now, popping `cleanup` argument bytes (for a
    /// `before` that answers in place of the original).
    pub fn ret(&mut self, cleanup: u32) -> Result<TransferAbi, GuestFault> {
        let rt = Arc::clone(self.ctx.runtime());
        rt.memory().ret(self.cpu, cleanup)
    }
    /// Answer in place of the rest of the chain with an async body (see
    /// [`entry`]): it may await guest calls, and its [`Ret`] returns to the
    /// caller.
    pub fn answer_async(
        &mut self,
        make: impl FnOnce(Cx) -> EntryFuture,
    ) -> Result<Flow, GuestFault> {
        entry::start_with(self.cpu, self.ctx, self.addr, make).map(Flow::Return)
    }
    /// Answer with an owned render operation. The body reads guest RAM
    /// through its Cx on each poll. It may carry immutable prepared
    /// resources and the shared rendering device across guest calls.
    /// It must not capture a runtime, memory guard, thread-local state
    /// or resources tied to the executor on which it was started.
    pub fn answer_render_async(
        &mut self,
        make: impl FnOnce(Cx) -> EntryFuture,
    ) -> Result<Flow, GuestFault> {
        entry::start_render(self.cpu, self.ctx, self.addr, make).map(Flow::Return)
    }
    /// As `answer_render_async`, with an in-process register setter for
    /// the renderer's ordinary no-callback case.
    pub fn answer_render_async_with(
        &mut self,
        setter: entry::RegisterSetter,
        make: impl FnOnce(Cx) -> EntryFuture,
    ) -> Result<Flow, GuestFault> {
        entry::start_render_with(self.cpu, self.ctx, self.addr, Some(setter), make).map(Flow::Return)
    }
    pub fn arg_u32(&mut self, name: &str) -> Option<u32> {
        match arg(self.point, self.cpu, name)? {
            Arg::Value(v) => Some(v),
            Arg::Stack(at) => self.ctx.memory().u32(at).ok(),
        }
    }
}

/// Where a named argument is: its value, for one in a register, or the
/// address of its stack slot. Only a stack argument takes the guest memory
/// lock to read (docs/hooking/hooks/feature-engine.md, "Kinds").
enum Arg {
    Value(u32),
    Stack(u32),
}

fn arg(point: &Point, cpu: &CpuAbi, name: &str) -> Option<Arg> {
    use guest_layout::points::Loc;
    Some(Arg::Value(match point.sig.arg(name)? {
        Loc::Eax => cpu.eax,
        Loc::Al => cpu.eax & 0xff,
        Loc::Ecx => cpu.ecx,
        Loc::Edx => cpu.edx,
        Loc::Ebx => cpu.ebx,
        Loc::Esi => cpu.esi,
        Loc::Edi => cpu.edi,
        Loc::Xmm0 => u32::from_le_bytes(cpu.xmm[0][..4].try_into().ok()?),
        Loc::Ax => cpu.eax & 0xffff,
        Loc::Xmm5 => u32::from_le_bytes(cpu.xmm[5][..4].try_into().ok()?),
        Loc::Stack(n) => return Some(Arg::Stack(cpu.esp.wrapping_add(4 + 4 * n as u32))),
    }))
}

pub type ObserveFn = dyn Fn(&Obs) + Send + Sync;
pub type BeforeFn = dyn Fn(&mut Call) -> Result<Flow, GuestFault> + Send + Sync;
pub type AfterFn = dyn Fn(&mut Call) -> Result<(), GuestFault> + Send + Sync;
/// A whole implementation, as a dispatch override is: it owns the ABI.
pub type ImplFn =
    dyn Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault> + Send + Sync;

/// The body of one hook.
#[derive(Clone)]
pub enum Run {
    ObserveBefore(Arc<ObserveFn>),
    Before(Arc<BeforeFn>),
    Implement(Arc<ImplFn>),
    After(Arc<AfterFn>),
    ObserveAfter(Arc<ObserveFn>),
    /// A row the tick driver runs ([`tick`]); never part of a chain.
    Tick(tick::At, tick::RowRun),
    Render(render_rows::At, Kind, render_rows::RowRun),
}

/// The kind of a hook (docs/hooking/hooks/feature-engine.md, "Kinds").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    ObserveBefore,
    Before,
    Implement,
    After,
    ObserveAfter,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::ObserveBefore => "observe_before",
            Kind::Before => "before",
            Kind::Implement => "implement",
            Kind::After => "after",
            Kind::ObserveAfter => "observe_after",
        }
    }
    /// May write guest state or change control flow.
    pub fn mutates(self) -> bool {
        matches!(self, Kind::Before | Kind::After)
    }
}

impl Run {
    pub fn kind(&self) -> Kind {
        match self {
            Run::ObserveBefore(_) => Kind::ObserveBefore,
            Run::Before(_) => Kind::Before,
            Run::Implement(_) => Kind::Implement,
            Run::After(_) => Kind::After,
            Run::ObserveAfter(_) => Kind::ObserveAfter,
            Run::Tick(_, run) => run.kind(),
            Run::Render(_, kind, _) => *kind,
        }
    }
}

/// One declared hook.
#[derive(Clone)]
pub struct Hook {
    pub feature: &'static str,
    pub point: &'static Point,
    pub run: Run,
    pub order: Order,
    /// Features whose hooks at this point sit outside this one: their
    /// `before` runs first and their `after` last.
    pub after_features: Vec<&'static str>,
    /// Dropped with a note when the point is missing, rather than turning
    /// the feature off.
    pub optional: bool,
    /// What the hook is for, in the plan text and the "active" line.
    pub label: &'static str,
    /// The hook acts only on the context it runs on: the registers, the
    /// guest stack and the memory that context sees, plus host state it
    /// only reads. A chain made only of such hooks, with nothing after the
    /// body, may run on the pipelined render thread
    /// ([`HookRef::context_only`], [`Chain::render_thread`](crate::plan::Chain::render_thread)).
    pub context_only: bool,
    pub(crate) resume_sites: &'static [u32],
    pub(crate) generated_sites: &'static [u32],
    /// An implementation that never transfers to its own guest body: the
    /// lift may leave that body out ([`HookRef::replaces_guest`],
    /// [`Plan::replaced`], docs/recompiler/emit/lift-pruning.md).
    pub(crate) replaces_guest: bool,
    /// Told the point's address when the installed chain holds other
    /// hooks besides this implementation ([`HookRef::when_shared`]).
    pub(crate) when_shared: Option<SharedFn>,
    /// Where the feature's builder declared the hook (the `file:line` the
    /// builder's call site records; `h2 zword export`).
    pub source: &'static std::panic::Location<'static>,
}

/// What an implementation runs when other hooks share its point
/// ([`HookRef::when_shared`]).
pub type SharedFn = Arc<dyn Fn(u32) + Send + Sync>;

impl Hook {
    pub fn kind(&self) -> Kind {
        self.run.kind()
    }

    /// Base-image PCs that resume this implementation and PCs at which it
    /// hands control back to the generated image, respectively.
    pub fn continuation_sites(&self) -> (&[u32], &[u32]) {
        (self.resume_sites, self.generated_sites)
    }

    /// Whether the hook is marked [`HookRef::replaces_guest`].
    pub fn replaces_guest(&self) -> bool {
        self.replaces_guest
    }
}

/// A declared hook, for setting its order. Returned by [`Raw`]'s methods.
pub struct HookRef<'a>(&'a mut Hook);

impl HookRef<'_> {
    /// Re-enter this implementation at these base-image return PCs. All
    /// state across guest calls must be in guest registers and memory.
    pub fn resumes(self, sites: &'static [u32]) -> Self {
        self.0.resume_sites = sites;
        self
    }
    /// Interior selectors at which this implementation hands back to the image.
    pub fn generated_resumes(self, sites: &'static [u32]) -> Self {
        self.0.generated_sites = sites;
        self
    }
    /// For a tick row: run after the `SYSTEMS` row `name` rather than at
    /// the tick's start or end.
    pub fn after_row(self, name: &'static str) -> Self {
        if let Run::Tick(at, _) = &mut self.0.run {
            *at = At::After(name);
        }
        self
    }
    pub fn first(self) -> Self {
        self.0.order = Order::First;
        self
    }
    pub fn last(self) -> Self {
        self.0.order = Order::Last;
        self
    }
    /// Sit inside `feature`'s hooks of the same kind at this point.
    pub fn after_feature(self, feature: &'static str) -> Self {
        self.0.after_features.push(feature);
        self
    }
    pub fn optional(self) -> Self {
        self.0.optional = true;
        self
    }
    /// Says the hook acts only on the context it runs on: it reads and
    /// writes the registers, the guest stack and memory through its
    /// `Call`/`Obs` (or `ExecCtx`), never live RAM through the runtime,
    /// never host state it shares with the game thread except to read it,
    /// and either returns synchronously or uses [`Call::answer_render_async`]
    /// for an owned render operation. A second executor runs such a chain on its own thread
    /// against its view instead of falling back
    /// (docs/engine/render-bridge/notes/pipelined-render.md).
    pub fn context_only(self) -> Self {
        self.0.context_only = true;
        self
    }
    /// For an implementation: `f` is told the point's address when the plan
    /// is installed with other hooks in the same chain, so a body that is
    /// otherwise entered past the chain (a fused call) can send its calls
    /// through it ([`install::guard_shared_bodies`]).
    pub fn when_shared(self, f: impl Fn(u32) + Send + Sync + 'static) -> Self {
        self.0.when_shared = Some(Arc::new(f));
        self
    }
    /// For an implementation: the author's statement that it never
    /// transfers to its own guest body (no refusing arm, no compare arm,
    /// no fallback), so the lift may leave that body out
    /// (docs/recompiler/emit/lift-pruning.md, "The replaced list"). The feature is
    /// refused at build when any other kind carries it.
    pub fn replaces_guest(self) -> Self {
        self.0.replaces_guest = true;
        self
    }
}

/// A guest function a feature's Rust calls ([`Builder::calls_guest`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestCallDecl {
    pub feature: &'static str,
    pub point: &'static Point,
    /// A guest function Rust replaces outright with no hook at its entry
    /// ([`Builder::replaces_guest_at`]): left out of the lift, not kept.
    pub replaced: bool,
}

/// A guest allocation the plan maps at install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alloc {
    pub feature: &'static str,
    pub addr: u32,
    pub len: u32,
    pub perms: Permissions,
    pub presentation_only: bool,
}

/// Guest pages the plan maps, zeroed, at install: an allocation's own
/// pages, or a page its allocation shares with others ([`arena::mapping`],
/// [`Plan::mappings`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestMapping {
    pub addr: u32,
    pub len: u32,
    pub perms: Permissions,
    pub presentation_only: bool,
}

/// Collects every feature's declarations. See the crate docs.
pub struct Registry {
    switches: Switches,
    features: Vec<plan::FeatureState>,
    hooks: Vec<Hook>,
    arena: Arena,
    allocs: Vec<Alloc>,
    entries: Vec<Entry>,
    sources: Vec<locale::Source>,
    locale: locale::Sources,
    /// The feature whose `LOCALE_FIND` implementation serves the sources.
    locale_server: Option<&'static str>,
    /// Each built feature's snapshot policy ([`Builder::snapshot`]).
    snapshot: Vec<snapshot::FeatureSnapshot>,
    /// Guest functions built features' Rust calls ([`Builder::calls_guest`]).
    calls: Vec<GuestCallDecl>,
}

impl Registry {
    pub fn new(switches: Switches) -> Self {
        Registry {
            switches,
            features: Vec::new(),
            hooks: Vec::new(),
            arena: Arena::default(),
            allocs: Vec::new(),
            entries: Vec::new(),
            sources: Vec::new(),
            locale: locale::Sources::default(),
            locale_server: None,
            snapshot: Vec::new(),
            calls: Vec::new(),
        }
    }

    /// Builds `feature` when its switch is on. `Ok(false)`: switched off.
    /// A feature that is [`Manifest::always_on`] and switched off is an
    /// error naming it.
    /// A build error leaves the feature out (nothing it declared is kept)
    /// and is returned. A second feature with the same id is a conflict at
    /// [`build`](Self::build).
    pub fn add(&mut self, feature: &dyn Feature) -> Result<bool, BuildError> {
        let m = feature.manifest();
        if m.always_on && !self.switches.feature(m.id, true) {
            return Err(BuildError(format!(
                "{} has no switch: it is how the game works ({})",
                m.id, m.doc
            )));
        }
        let on = self.switches.feature(m.id, m.default_on);
        if !on {
            self.features
                .push(plan::FeatureState::new(&m, Some("switched off".into())));
            return Ok(false);
        }
        let mut b = Builder {
            feature: m.id,
            presentation_only: m.presentation_only,
            hooks: Vec::new(),
            arena: self.arena.clone(),
            allocs: Vec::new(),
            entries: Vec::new(),
            switches: &self.switches,
            sources: Vec::new(),
            locale: self.locale.clone(),
            serves_locale: false,
            snapshot: None,
            calls: Vec::new(),
        };
        let built = feature.build(&mut b).and_then(|()| {
            match b.hooks.iter().find(|h| h.replaces_guest && h.kind() != Kind::Implement) {
                Some(h) => Err(BuildError(format!(
                    "{}: {} {} on {} is marked replaces_guest; only an implement can be",
                    m.id,
                    h.kind().as_str(),
                    h.label,
                    h.point.name
                ))),
                None => Ok(()),
            }
        });
        match built {
            Ok(()) => {
                let Builder {
                    hooks,
                    arena,
                    allocs,
                    entries,
                    sources,
                    serves_locale,
                    snapshot,
                    calls,
                    ..
                } = b;
                self.calls.extend(calls.into_iter().map(|(point, replaced)| GuestCallDecl {
                    feature: m.id,
                    point,
                    replaced,
                }));
                self.snapshot.push(snapshot::FeatureSnapshot {
                    id: m.id,
                    policy: snapshot.unwrap_or(SnapshotPolicy::Unaudited),
                });
                self.entries.extend(entries);
                self.sources.extend(sources);
                if serves_locale {
                    self.locale_server = Some(m.id);
                }
                self.hooks.extend(hooks);
                self.arena = arena;
                self.allocs.extend(allocs);
                self.features.push(plan::FeatureState::new(&m, None));
                Ok(true)
            }
            Err(e) => {
                self.features
                    .push(plan::FeatureState::new(&m, Some(format!("build: {e}"))));
                Err(e)
            }
        }
    }

    pub fn switches(&self) -> &Switches {
        &self.switches
    }

    /// Pins the guest arena to a recorded layout ([`arena::Pin`]s, from
    /// [`Plan::alloc_table`]): every allocation takes the recorded address of
    /// its feature's next one. Call before any feature is added; check the
    /// built plan with [`arena::pin_differences`].
    pub fn pin_layout(&mut self, pins: Vec<arena::Pin>) {
        assert!(self.allocs.is_empty(), "pin_layout comes before any feature is added");
        self.arena = Arena::pinned(pins);
    }

    /// The plan, or every conflict found. Pure.
    pub fn build(self, addrs: &dyn ImageAddrs) -> Result<Plan, Vec<Conflict>> {
        let locale = plan::LocaleInput {
            sources: self.sources,
            shared: self.locale,
            server: self.locale_server,
        };
        let snapshot = self.snapshot;
        plan::build(
            self.features,
            self.hooks,
            self.calls,
            self.allocs,
            self.entries,
            self.arena,
            locale,
            addrs,
        )
        .map(|mut plan| {
            plan.snapshot = snapshot;
            plan
        })
    }
}

/// What a feature declares through. See [`Feature::build`].
pub struct Builder<'r> {
    feature: &'static str,
    presentation_only: bool,
    hooks: Vec<Hook>,
    arena: Arena,
    allocs: Vec<Alloc>,
    entries: Vec<Entry>,
    switches: &'r Switches,
    sources: Vec<locale::Source>,
    locale: locale::Sources,
    serves_locale: bool,
    snapshot: Option<SnapshotPolicy>,
    calls: Vec<(&'static Point, bool)>,
}

impl<'r> Builder<'r> {
    /// Declares a guest function this feature's Rust calls. It stays in
    /// the lift whatever replaced code alone reaches it
    /// (docs/recompiler/emit/lift-pruning.md, "Reachability"); a point missing from
    /// the image turns the feature off, as a hook's does.
    pub fn calls_guest(&mut self, point: &'static Point) {
        if !self.calls.iter().any(|(p, _)| p.base == point.base && p.name == point.name) {
            self.calls.push((point, false));
        }
    }
    /// [`Self::calls_guest`] for a function the points table does not name:
    /// a body that calls guest code at an address it holds (a table row, an
    /// address constant). The address names its own point, made once per
    /// address.
    pub fn calls_guest_at(&mut self, addr: u32, name: &'static str) {
        let point = self.made_point(addr, || name);
        self.calls_guest(point);
    }

    /// Declares the targets in a module's guest-call list. Targets without
    /// a named point use their address as the name.
    pub fn calls_guest_slice(&mut self, addresses: &[u32]) {
        for &addr in addresses {
            let point = self.made_point(addr, || {
                Box::leak(format!("guest_{addr:08x}").into_boxed_str())
            });
            self.calls_guest(point);
        }
    }

    /// Says the function at `addr` is replaced outright by this feature's
    /// Rust though no hook sits at its entry (a phase table row whose Rust
    /// body the driver runs): the lift may leave it, and what only it
    /// reaches, out (docs/recompiler/emit/lift-pruning.md, "The replaced list"). A
    /// call into it stops by name. Only when nothing runs the body: no
    /// fallback, no comparison against it.
    pub fn replaces_guest_at(&mut self, addr: u32, name: &'static str) {
        let point = self.made_point(addr, || name);
        // Script overloads share a display name but have distinct evaluators.
        if !self.calls.iter().any(|(p, _)| p.base == point.base && p.name == point.name) {
            self.calls.push((point, true));
        }
    }

    fn made_point(&self, addr: u32, name: impl FnOnce() -> &'static str) -> &'static Point {
        use std::collections::HashMap;
        use std::sync::Mutex;
        static MADE: Mutex<Option<HashMap<u32, &'static Point>>> = Mutex::new(None);
        match points::by_base(addr) {
            Some(p) => p,
            None => {
                let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
                made.get_or_insert_with(HashMap::new).entry(addr).or_insert_with(|| {
                    Box::leak(Box::new(Point::new(name(), addr, points::Sig::Opaque, "docs/recompiler/emit/lift-pruning.md")))
                })
            }
        }
    }
    /// What this feature holds outside guest RAM, for machine snapshots
    /// (docs/runtime/snapshot/snapshots.md). A feature that never says is
    /// [`SnapshotPolicy::Unaudited`] and blocks every snapshot.
    pub fn snapshot(&mut self, policy: SnapshotPolicy) {
        self.snapshot = Some(policy);
    }
    /// The feature being built.
    pub fn id(&self) -> &'static str {
        self.feature
    }
    /// The run's switches (`impl.*` for a feature that backs a subsystem).
    pub fn switches(&self) -> &Switches {
        self.switches
    }
    /// A callback in the native frame, ordered with the other features at this place.
    #[track_caller]
    pub fn render_row(
        &mut self, at: render_rows::At, kind: Kind, label: &'static str,
        run: impl Fn(&Runtime, &mut render_rows::Records) + Send + Sync + 'static,
    ) -> HookRef<'_> {
        assert_ne!(at, render_rows::At::Poses, "use render_poses for the frame object copy");
        let row = render_rows::RowRun::Records(Arc::new(run));
        self.push(&points::RENDER_GAME_VIEWS, Run::Render(at, kind, row), label)
    }

    /// Pose objects once in the native frame's copy, before any view reads it.
    #[track_caller]
    pub fn render_poses(
        &mut self, label: &'static str,
        run: impl Fn(&dyn guest_layout::GuestMemory, &mut dyn guest_layout::GuestMemory) + Send + Sync + 'static,
    ) -> HookRef<'_> {
        let row = render_rows::RowRun::Poses(Arc::new(run));
        self.push(&points::RENDER_GAME_VIEWS, Run::Render(render_rows::At::Poses, Kind::Before, row), label)
    }

    pub fn frame(&mut self) -> Frame<'_, 'r> {
        Frame(self)
    }
    /// Rows around the game tick, run by the tick driver ([`tick`]).
    pub fn tick(&mut self) -> Tick<'_, 'r> {
        Tick(self)
    }
    pub fn game(&mut self) -> Game<'_, 'r> {
        Game(self)
    }
    /// Our strings (see [`locale`]).
    pub fn locale(&mut self) -> locale::Locale<'_, 'r> {
        locale::Locale(self)
    }
    /// The escape hatch: hooks on points. A feature that needs it is a sign
    /// of a missing extension point.
    pub fn raw(&mut self) -> Raw<'_, 'r> {
        Raw(self)
    }
    /// Guest memory for this feature, from the one reserved range, mapped
    /// (zeroed) at install. A request smaller than a page is packed,
    /// [`arena::ALIGN`]-aligned, into a page shared with other features'
    /// requests of the same `perms`: use only the `len` bytes asked for. A
    /// page or more gets whole pages of its own ([`arena`]).
    pub fn guest_alloc(&mut self, len: u32, perms: Permissions) -> Result<u32, BuildError> {
        let pinned = self.arena.pinned_addr(self.feature, self.presentation_only, len, perms);
        let addr = if let Some(at) = pinned {
            Some(at)
        } else if self.presentation_only {
            self.arena.alloc_high(len, perms)
        } else {
            self.arena.alloc(len, perms)
        }
        .ok_or_else(|| {
            BuildError(format!(
                "guest arena full: {} asked for {len:#x} bytes with {:#x} of the arena's {:#x} left (hooks::arena)",
                self.feature,
                self.arena.free(),
                arena::ARENA_SIZE,
            ))
        })?;
        self.allocs.push(Alloc {
            feature: self.feature,
            addr,
            len,
            perms,
            presentation_only: self.presentation_only,
        });
        Ok(addr)
    }

    /// A function of ours at a fresh guest address: `f` runs (as an async
    /// entry, see [`entry`]) whenever the guest calls that address. For
    /// loaders, vtable slots and callbacks the guest is handed. Each entry
    /// takes [`ENTRY_STRIDE`] bytes of an executable arena page shared with
    /// other entries.
    pub fn entry(
        &mut self,
        label: &'static str,
        f: impl Fn(Cx) -> EntryFuture + Send + Sync + 'static,
    ) -> Result<u32, BuildError> {
        let addr = self.guest_alloc(ENTRY_STRIDE, Permissions::RX)?;
        self.entries.push(Entry {
            feature: self.feature,
            label,
            addr,
            run: Arc::new(f),
        });
        Ok(addr)
    }

    #[track_caller]
    fn push(&mut self, point: &'static Point, run: Run, label: &'static str) -> HookRef<'_> {
        self.hooks.push(Hook {
            feature: self.feature,
            point,
            run,
            order: Order::Default,
            after_features: Vec::new(),
            optional: false,
            label,
            context_only: false,
            resume_sites: &[],
            generated_sites: &[],
            replaces_guest: false,
            when_shared: None,
            source: std::panic::Location::caller(),
        });
        HookRef(self.hooks.last_mut().expect("just pushed"))
    }
}


/// Tick rows. See [`Builder::tick`] and [`tick`].
pub struct Tick<'b, 'r>(&'b mut Builder<'r>);

impl<'b> Tick<'b, '_> {
    #[track_caller]
    fn push(self, at: At, run: tick::RowRun, label: &'static str) -> HookRef<'b> {
        self.0.push(&points::GAME_TICK, Run::Tick(at, run), label)
    }
    /// A read-only row at the tick's start.
    #[track_caller]
    pub fn observe_before(
        self,
        label: &'static str,
        f: impl Fn(&Obs) + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.push(At::Start, tick::RowRun::ObserveBefore(Arc::new(f)), label)
    }
    /// A mutating row at the tick's start; it may answer the tick.
    #[track_caller]
    pub fn before(
        self,
        label: &'static str,
        f: impl Fn(&mut TickCall) -> Result<TickFlow, GuestFault> + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.push(At::Start, tick::RowRun::Before(Arc::new(f)), label)
    }
    /// A mutating row at the tick's end.
    #[track_caller]
    pub fn after(
        self,
        label: &'static str,
        f: impl Fn(&mut TickCall) -> Result<(), GuestFault> + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.push(At::End, tick::RowRun::After(Arc::new(f)), label)
    }
    /// A read-only row at the tick's end.
    #[track_caller]
    pub fn observe_after(
        self,
        label: &'static str,
        f: impl Fn(&Obs) + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.push(At::End, tick::RowRun::ObserveAfter(Arc::new(f)), label)
    }
}

/// Bytes between two entries on a feature's entry page.
pub const ENTRY_STRIDE: u32 = 0x10;

/// Raw hooks. See [`Builder::raw`].
pub struct Raw<'b, 'r>(&'b mut Builder<'r>);

impl<'b> Raw<'b, '_> {
    #[track_caller]
    pub fn observe_before(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(&Obs) + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.0.push(point, Run::ObserveBefore(Arc::new(f)), label)
    }
    #[track_caller]
    pub fn observe_after(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(&Obs) + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.0.push(point, Run::ObserveAfter(Arc::new(f)), label)
    }
    #[track_caller]
    pub fn before(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(&mut Call) -> Result<Flow, GuestFault> + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.0.push(point, Run::Before(Arc::new(f)), label)
    }
    #[track_caller]
    pub fn after(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(&mut Call) -> Result<(), GuestFault> + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.0.push(point, Run::After(Arc::new(f)), label)
    }
    #[track_caller]
    pub fn implement(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, GuestFault>
        + Send
        + Sync
        + 'static,
    ) -> HookRef<'b> {
        self.0.push(point, Run::Implement(Arc::new(f)), label)
    }
    /// The tick driver: an async entry over the tick's rows. `f` gets the
    /// entry's `Cx` and a [`TickHost`] to run the rows at their places.
    #[track_caller]
    pub fn implement_tick(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(Cx, TickHost) -> EntryFuture + Send + Sync + 'static,
    ) -> HookRef<'b> {
        self.0.push(
            point,
            Run::Implement(Arc::new(move |cpu, ctx, at| {
                let host = TickHost::new(Arc::clone(ctx.runtime()), ctx.thread_id, *cpu, at, point);
                entry::start_with(cpu, ctx, at, |cx| f(cx, host.clone()))
            })),
            label,
        )
    }
    /// An implementation as an async entry ([`entry`]): the body may await
    /// guest calls.
    #[track_caller]
    pub fn implement_async(
        self,
        point: &'static Point,
        label: &'static str,
        f: impl Fn(Cx) -> EntryFuture + Send + Sync + 'static,
    ) -> HookRef<'b> {
        let f: Arc<guest_layout::entry::EntryFn> = Arc::new(f);
        self.0.push(
            point,
            Run::Implement(Arc::new(move |cpu, ctx, at| {
                entry::start(&*f, cpu, ctx, at)
            })),
            label,
        )
    }
}

/// A feature from a closure, for features with no state of their own and
/// for tests.
pub struct FnFeature<F> {
    pub manifest: Manifest,
    pub build: F,
}

impl<F> Feature for FnFeature<F>
where
    F: Fn(&mut Builder) -> Result<(), BuildError> + Send + Sync,
{
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        (self.build)(b)
    }
}

/// `FnFeature` with a default manifest for `id`.
pub fn from_fn<F>(id: &'static str, build: F) -> FnFeature<F>
where
    F: Fn(&mut Builder) -> Result<(), BuildError> + Send + Sync,
{
    FnFeature {
        manifest: Manifest::new(id, id),
        build,
    }
}
