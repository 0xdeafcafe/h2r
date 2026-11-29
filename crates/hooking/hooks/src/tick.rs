//! The tick-row registry: the features that run around the game tick
//! (`GAME_TICK`, `0x00137fe0`), run by the tick driver at named places
//! rather than as hooks on the guest function (docs/engine/engine-design.md,
//! "S-3"; docs/engine/sim-rewrite.md, "The tick driver").
//!
//! A feature declares a row with [`Builder::tick`](crate::Builder::tick):
//!
//! | place | kinds, in run order |
//! |---|---|
//! | [`At::Start`] (default for `observe_before`, `before`) | observe_before, before |
//! | [`At::After`]`(row)`: after the named `SYSTEMS` row | observe_before, before, after, observe_after |
//! | [`At::End`] (default for `after`, `observe_after`) | after, observe_after |
//!
//! Inside a place, rows are ordered as hooks at one point were: by
//! `first`/`last`, then feature id, with `after_feature` edges honoured
//! and two unrelated mutating rows of one class refused
//! ([`crate::Conflict::Unordered`]). A `before` row's [`TickFlow::Answer`]
//! answers the tick in place of the rest of it, as a `before` hook's
//! answer did; `After` rows run in reverse order of their `before`s.
//!
//! The plan resolves the rows ([`crate::Plan::tick_rows`]); installing it
//! hands them to the runtime's table ([`table`]); the driver reads that
//! table through a [`TickHost`] ([`crate::Raw::implement_tick`]). A late
//! plan ([`crate::Plan::attach_observers`]) adds its rows to the same table.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use guest_layout::entry::{Cx, EntryFuture};
use guest_layout::points::Point;
use runtime::{CpuAbi, GuestFault, Runtime};

use crate::{Hook, Kind, Obs, ObserveFn};

/// Where in the tick a row runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    /// Before the tick's first step.
    Start,
    /// After the `SYSTEMS` row of this name (`engine::sim_tick::SYSTEMS`).
    After(&'static str),
    /// After the tick count has moved and the tick's work is done.
    End,
}

/// A `before` row's verdict.
pub enum TickFlow {
    /// Run the rest of the tick.
    Continue,
    /// Answer the tick with this body instead of the rest of it. It may
    /// await guest calls (including one to the tick); its return is the
    /// tick's.
    Answer(Answer),
    /// Return from the tick now with nothing in `EAX`.
    Skip,
}

/// The body of an [`TickFlow::Answer`], made once.
pub type Answer = Box<dyn FnOnce(Cx) -> EntryFuture + Send>;

/// What a mutating row gets: the registers the tick was entered with (a
/// copy: a row's writes to it are not seen by the guest), and the runtime.
pub struct TickCall<'a> {
    pub cpu: &'a mut CpuAbi,
    pub ctx: TickCtx,
    pub addr: u32,
    pub point: &'static Point,
}

/// The execution context of a tick row: the runtime and the thread the tick
/// runs on.
#[derive(Clone)]
pub struct TickCtx {
    runtime: Arc<Runtime>,
    pub thread_id: u32,
}

impl TickCtx {
    pub fn runtime(&self) -> &Arc<Runtime> {
        &self.runtime
    }
    /// The guest's memory. Do not hold it across anything that takes it.
    pub fn memory(&self) -> runtime::ffi::MemoryGuard<'_> {
        self.runtime.memory()
    }
}

impl TickCall<'_> {
    /// Answer the tick with an async body.
    pub fn answer_async(
        &mut self,
        make: impl FnOnce(Cx) -> EntryFuture + Send + 'static,
    ) -> Result<TickFlow, GuestFault> {
        Ok(TickFlow::Answer(Box::new(make)))
    }
}

pub type TickBeforeFn = dyn Fn(&mut TickCall) -> Result<TickFlow, GuestFault> + Send + Sync;
pub type TickAfterFn = dyn Fn(&mut TickCall) -> Result<(), GuestFault> + Send + Sync;

/// The body of one row, by kind.
#[derive(Clone)]
pub enum RowRun {
    ObserveBefore(Arc<ObserveFn>),
    Before(Arc<TickBeforeFn>),
    After(Arc<TickAfterFn>),
    ObserveAfter(Arc<ObserveFn>),
}

impl RowRun {
    pub fn kind(&self) -> Kind {
        match self {
            RowRun::ObserveBefore(_) => Kind::ObserveBefore,
            RowRun::Before(_) => Kind::Before,
            RowRun::After(_) => Kind::After,
            RowRun::ObserveAfter(_) => Kind::ObserveAfter,
        }
    }
}

/// One resolved row.
#[derive(Clone)]
pub struct Row {
    pub feature: &'static str,
    pub label: &'static str,
    pub at: At,
    pub run: RowRun,
    /// Where the builder declared the row.
    pub source: &'static std::panic::Location<'static>,
}

impl Row {
    pub(crate) fn of(h: &Hook) -> Option<Row> {
        match &h.run {
            crate::Run::Tick(at, run) => Some(Row { feature: h.feature, label: h.label, at: *at, run: run.clone(), source: h.source }),
            _ => None,
        }
    }
}

/// A runtime's rows, in run order.
#[derive(Default)]
pub struct Table {
    rows: Mutex<Arc<Vec<Row>>>,
}

impl Table {
    /// Replaces the rows (the boot plan's install).
    pub fn set(&self, rows: Vec<Row>) {
        *self.rows.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(rows);
    }
    /// Adds a late plan's rows after the boot rows, in the order given.
    pub fn extend(&self, rows: Vec<Row>) {
        let mut g = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = g.as_ref().clone();
        all.extend(rows);
        *g = Arc::new(all);
    }
    fn snapshot(&self) -> Arc<Vec<Row>> {
        Arc::clone(&self.rows.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// Whether any row runs at `at`.
    pub fn any_at(&self, at: At) -> bool {
        self.snapshot().iter().any(|r| r.at == at)
    }
}

/// The table of `rt`, made on first use. One table per runtime; installing
/// a plan on the runtime replaces its rows.
pub fn table(rt: &Runtime) -> Arc<Table> {
    static TABLES: OnceLock<Mutex<HashMap<usize, Arc<Table>>>> = OnceLock::new();
    let mut g = TABLES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(g.entry(rt as *const Runtime as usize).or_default())
}

/// The tick's view for the driver: its runtime, its entry registers and the
/// table. Made at the entry of each tick ([`crate::Raw::implement_tick`]).
#[derive(Clone)]
pub struct TickHost {
    table: Arc<Table>,
    ctx: TickCtx,
    cpu: CpuAbi,
    addr: u32,
    point: &'static Point,
}

impl TickHost {
    /// The driver's view of one tick: the runtime and thread it runs on, the
    /// registers it was entered with and the point's address. The tick
    /// driver ([`crate::Raw::implement_tick`]) is given one; a harness whose
    /// tick is not the driver makes its own.
    pub fn new(
        runtime: Arc<Runtime>,
        thread_id: u32,
        cpu: CpuAbi,
        addr: u32,
        point: &'static Point,
    ) -> Self {
        let table = table(&runtime);
        TickHost { table, ctx: TickCtx { runtime, thread_id }, cpu, addr, point }
    }

    /// Whether any row sits after the `SYSTEMS` row `name`.
    pub fn has_after(&self, name: &str) -> bool {
        self.table.snapshot().iter().any(|r| matches!(r.at, At::After(n) if n == name))
    }

    /// Runs the rows at `at` in order. A `before` row's answer ends the
    /// run and is returned (rows after it do not run).
    pub fn run(&self, at: At) -> Result<Option<TickFlow>, GuestFault> {
        let rows = self.table.snapshot();
        let mut cpu = self.cpu;
        fn obs<'a>(host: &'a TickHost, cpu: &'a CpuAbi) -> Obs<'a> {
            Obs {
                thread_id: host.ctx.thread_id,
                cpu,
                runtime: &host.ctx.runtime,
                addr: host.addr,
                point: host.point,
            }
        }
        // `after` rows run innermost-last: the plan's order is the
        // `before` order, so reverse it for them, as a chain does.
        let here: Vec<&Row> = rows.iter().filter(|r| r.at == at).collect();
        for r in &here {
            match &r.run {
                RowRun::ObserveBefore(f) => f(&obs(self, &cpu)),
                RowRun::Before(f) => {
                    let mut call =
                        TickCall { cpu: &mut cpu, ctx: self.ctx.clone(), addr: self.addr, point: self.point };
                    match f(&mut call)? {
                        TickFlow::Continue => {}
                        other => return Ok(Some(other)),
                    }
                }
                _ => {}
            }
        }
        for r in here.iter().rev() {
            if let RowRun::After(f) = &r.run {
                let mut call = TickCall { cpu: &mut cpu, ctx: self.ctx.clone(), addr: self.addr, point: self.point };
                f(&mut call)?;
            }
        }
        for r in &here {
            if let RowRun::ObserveAfter(f) = &r.run {
                f(&obs(self, &cpu));
            }
        }
        Ok(None)
    }
}

/// Orders the rows of a plan: by place, then kind, each group by the
/// hook-ordering rules (`plan::order`).
pub(crate) fn place_order(at: &At) -> (u8, &'static str) {
    match at {
        At::Start => (0, ""),
        At::After(n) => (1, n),
        At::End => (2, ""),
    }
}
