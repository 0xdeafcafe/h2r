//! What bounds a script run, sized by the map (docs/formats/hs/hs_vm.md,
//! "Limits").
//!
//! Retail sizes every store once, at `0x00208ff0` and `0x0020a700`, whatever
//! the map: 320 threads, 3,072 global cells (the first `0x41d` the
//! engine's), a syntax bitmap for `0x9000` nodes. Here each is a field of
//! [`VmLimits`]. [`VmLimits::for_scenario`] sizes them from the level's
//! script data at load: [`VmLimits::RETAIL`] where retail's numbers hold the
//! scripts (every retail map), the scripts' own need where they do not. A
//! scenario past a limit is refused by name ([`LimitError`]) before
//! anything runs. [`VmLimits::CEILING`] is what a handle can address.
use super::EXTERNAL_GLOBALS;
use crate::{MAX_DEFINITIONS, MAX_NODES, RETAIL_NODES, Scenario};
use std::fmt;

/// Retail's thread pool (`0x00208ff0`: 320 records of `0x418` bytes).
pub const RETAIL_THREADS: usize = 0x140;
/// Retail's global cells (`0x00208ff0`), the [`EXTERNAL_GLOBALS`] first.
pub const RETAIL_GLOBAL_CELLS: usize = 3072;
/// Inline frame stack per thread (retail's `0x400` bytes from `+0x18`).
pub const STACK_BYTES: usize = 0x400;
/// Host bound on evaluator dispatches in one thread execution. Retail
/// evaluation cannot loop without sleeping, so hitting this is a fault.
pub const STEP_LIMIT: usize = 1 << 20;

/// What bounds a script run. Retail's numbers are [`Self::RETAIL`]; a
/// larger value is a parameter of the VM ([`super::Vm::with_limits`]), not
/// new code (docs/engine/sim-rewrite.md, "Headroom").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmLimits {
    /// Thread pool slots (retail `0x140`).
    pub thread_slots: usize,
    /// Global cells, the [`EXTERNAL_GLOBALS`] engine cells first (retail
    /// 3,072).
    pub global_cells: usize,
    /// Syntax node slots the scenario may hold (retail `0x9000`).
    pub syntax_nodes: usize,
    /// Bytes of frames one thread may stack (retail `0x400`).
    pub stack_bytes: usize,
    /// Evaluator dispatches in one thread execution before a fault.
    pub step_limit: usize,
}

impl VmLimits {
    pub const RETAIL: Self = Self {
        thread_slots: RETAIL_THREADS,
        global_cells: RETAIL_GLOBAL_CELLS,
        syntax_nodes: RETAIL_NODES,
        stack_bytes: STACK_BYTES,
        step_limit: STEP_LIMIT,
    };

    /// The most a handle can address, whatever the limits say. A thread
    /// handle and the slot an engine call names are 16 bits
    /// ([`super::EngineCall::thread`]); a scenario global is the low 15
    /// bits of a global word ([`crate::MAX_DEFINITIONS`] of them); a node
    /// is the low 16 bits of its datum, and slot `0xffff` is left out
    /// because its datum would be none ([`crate::MAX_NODES`]). The datum is
    /// the tag's own encoding (`scnr+0x238`'s `next` and child words, the
    /// definitions' roots), so the node ceiling is the tag format's.
    pub const CEILING: Self = Self {
        thread_slots: 1 << 16,
        global_cells: EXTERNAL_GLOBALS + MAX_DEFINITIONS,
        syntax_nodes: MAX_NODES,
        stack_bytes: usize::MAX,
        step_limit: usize::MAX,
    };

    /// The limits a scenario's scripts take: retail's, each raised to what
    /// the scripts need ([`Need::of`]). A retail map gets [`Self::RETAIL`].
    /// A decoded scenario is always within [`Self::CEILING`], so these
    /// limits admit it.
    pub fn for_scenario(scenario: &Scenario) -> Self {
        Self::RETAIL.raised_to(Need::of(scenario))
    }

    /// These limits, each raised to `need` where it is short.
    pub fn raised_to(self, need: Need) -> Self {
        Self {
            thread_slots: self.thread_slots.max(need.thread_slots()),
            global_cells: self.global_cells.max(need.global_cells()),
            syntax_nodes: self.syntax_nodes.max(need.syntax_nodes),
            ..self
        }
    }

    /// These limits with at least `slots` thread slots: how a setting gives
    /// a run more threads than its map needs.
    pub fn with_thread_slots(self, slots: usize) -> Self {
        Self { thread_slots: self.thread_slots.max(slots), ..self }
    }

    /// Whether these limits hold `scenario`'s scripts; the refusal names
    /// the first store they do not fit.
    pub fn admit(&self, scenario: &Scenario) -> Result<(), LimitError> {
        self.admit_need(Need::of(scenario))
    }

    /// [`Self::admit`] for counts (a converter's tables before they are a
    /// [`Scenario`]).
    pub fn admit_need(&self, need: Need) -> Result<(), LimitError> {
        for (store, limit, ceiling) in [
            (Store::Threads, self.thread_slots, Self::CEILING.thread_slots),
            (Store::GlobalCells, self.global_cells, Self::CEILING.global_cells),
            (Store::SyntaxNodes, self.syntax_nodes, Self::CEILING.syntax_nodes),
        ] {
            if limit > ceiling {
                return Err(LimitError::PastCeiling { store, limit, ceiling });
            }
        }
        for (store, needed, limit) in [
            (Store::SyntaxNodes, need.syntax_nodes, self.syntax_nodes),
            (Store::GlobalCells, need.global_cells(), self.global_cells),
            (Store::Threads, need.thread_slots(), self.thread_slots),
        ] {
            if needed > limit {
                return Err(LimitError::Exceeds { store, needed, limit });
            }
        }
        Ok(())
    }
}

impl Default for VmLimits {
    fn default() -> Self {
        Self::RETAIL
    }
}

/// What a scenario's scripts need of each store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Need {
    /// Node slots, free ones included (`scnr+0x238`'s count).
    pub syntax_nodes: usize,
    /// Scenario global definitions (`scnr+0x1c0`'s count).
    pub globals: usize,
    /// Startup, dormant and continuous scripts: map initialisation gives
    /// each a thread (`0x002090a0`).
    pub scheduled: usize,
}

impl Need {
    pub fn of(scenario: &Scenario) -> Self {
        Self {
            syntax_nodes: scenario.nodes().len(),
            globals: scenario.globals().len(),
            scheduled: scenario.scripts().iter().filter(|s| s.kind() <= 2).count(),
        }
    }
    /// The engine's cells, then one per scenario global.
    pub fn global_cells(&self) -> usize {
        EXTERNAL_GLOBALS + self.globals
    }
    /// A thread per scheduled script and one free: map initialisation's
    /// global-initialiser thread, then the console, value and command
    /// threads the scripts start.
    pub fn thread_slots(&self) -> usize {
        self.scheduled + 1
    }
}

/// A store a limit bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Threads,
    GlobalCells,
    SyntaxNodes,
}

impl Store {
    pub fn name(self) -> &'static str {
        match self {
            Self::Threads => "thread slots",
            Self::GlobalCells => "global cells",
            Self::SyntaxNodes => "syntax nodes",
        }
    }
}

/// Why a scenario's scripts are refused at load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitError {
    /// The scripts need more of `store` than the limit gives.
    Exceeds { store: Store, needed: usize, limit: usize },
    /// The limit is past what a handle into `store` can address.
    PastCeiling { store: Store, limit: usize, ceiling: usize },
}

impl LimitError {
    pub fn store(&self) -> Store {
        match *self {
            Self::Exceeds { store, .. } | Self::PastCeiling { store, .. } => store,
        }
    }
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Exceeds { store, needed, limit } => {
                write!(f, "the scripts need {needed} {}; the limit is {limit}", store.name())
            }
            Self::PastCeiling { store, limit, ceiling } => {
                write!(f, "a limit of {limit} {} is past the {ceiling} a handle can address", store.name())
            }
        }
    }
}

impl std::error::Error for LimitError {}
