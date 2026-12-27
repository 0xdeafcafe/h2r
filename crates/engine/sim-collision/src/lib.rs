//! The collision world for the simulation rewrite, phase 2
//! (docs/engine/sim-collision/sim-rewrite-collision.md; the guest contract is
//! docs/engine/sim-collision/collision-queries.md).
//!
//! Each collision BSP the guest names is decoded once, from the bytes the
//! guest itself would read, into flat arrays ([`Bsp`]), and each MOPP
//! program into a flat tree ([`mopp::Tree`]). A query is then one
//! Rust call over those arrays and a few live guest words read through
//! [`GuestRead`]. The structure's portal graph is decoded the same way
//! ([`Topology`]) for the cluster flood and the object visit. Nothing in
//! the kernels writes guest memory: a kernel returns plain result structs,
//! and `sim-collision-bridge` writes back the completed result.
//!
//! The bar is bit-exact with retail. Arithmetic keeps the retail operation
//! order through `sim_core::det`. A query the kernel cannot reproduce
//! exactly (an operand off the fast path, data outside what the decoder
//! models, recursion past [`bsp::MAX_DEPTH`]) returns a [`Bail`] before any
//! guest write. The installer reports that decline as a named gap.
#![deny(clippy::disallowed_methods)]

pub mod bsp_physics;
pub mod collision_permutations;
pub mod instance_child;
pub mod model_bsps;
pub mod portal_activation;
pub mod surface_polygon;
pub mod bsp;
pub mod clusters;
pub mod hulls;
pub mod layout;
pub mod live_faces;
pub mod live_floor;
pub mod mem;
pub mod mopp;
pub mod patches;
pub mod pill;
pub mod queries;
mod store;
pub mod wide_level;
mod world;

#[cfg(any(test, feature = "synth"))]
pub mod synth;

pub use bsp::segment::{Hit, Outcome, Segment};
pub use bsp::{Bsp, Consts, Origin};
pub use clusters::{Flood, FloodQuery, Topology, TopologyKey, Visit, VisitQuery};
pub use mem::{Fault, GuestRead};
pub use world::{
    CONVEX_CASTS, CollisionWorld, EPOCH, Entry, EntryStats, LiveEvent, LiveStats, RayParity, SourceFingerprint, Stats,
    VectorParity, WORLD, invalidate, stats, take_bail,
};

thread_local! {
    static LAST_FAULT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static DATA_CAUSE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `Bail::Data` with its cause: the site and the values that failed its
/// check. [`take_data_cause`] returns the last one on this thread, for the
/// panic message of a call no Rust body answers.
pub fn data_bail(site: &str, detail: std::fmt::Arguments) -> Bail {
    DATA_CAUSE.with(|c| *c.borrow_mut() = Some(format!("{site}: {detail}")));
    Bail::Data
}

/// Replaces the cause with `detail` and, for a fault, the guest address
/// that failed to read: the panic message of a call no Rust body answers
/// names the query's inputs.
pub fn note_cause(detail: std::fmt::Arguments) {
    let fault = LAST_FAULT.with(std::cell::Cell::take);
    DATA_CAUSE.with(|c| {
        *c.borrow_mut() = Some(match fault {
            Some(addr) => format!("{detail}; last unreadable guest address {addr:#x}"),
            None => detail.to_string(),
        });
    });
}

/// The cause the last [`data_bail`] on this thread recorded, once.
pub fn take_data_cause() -> Option<String> {
    DATA_CAUSE.with(|c| c.borrow_mut().take())
}

/// The float flags a kernel raised: the guest's MXCSR after its SSE
/// operations (outside a guest region only PE, bit 5) and the x87
/// exception flags (`0x3f` of the status word) of its x87 sequences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Raised {
    pub mxcsr: u32,
    pub x87: u16,
}

impl Raised {
    pub fn of(r: &sim_core::det::Checked) -> Self {
        Self {
            mxcsr: r.mxcsr().unwrap_or(if r.sse_inexact() { 0x20 } else { 0 }),
            x87: r.x87_flags(),
        }
    }
}

/// Why a query was left to the lifted code. Nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Bail {
    /// MXCSR or the x87 control and stack outside what the kernels
    /// reproduce: MXCSR not masked and round-to-nearest
    /// (`sim_core::det::guest_env`; PE need not be sticky), or the x87
    /// outside `x87_env`.
    Env = 0,
    /// An operand off the fast path (`sim_core::det::Fp`).
    Float,
    /// A guest read faulted.
    Fault,
    /// Data the decoder does not model: an index out of range, a plane
    /// that is not ordinary, a ring that does not close.
    Data,
    /// Recursion deeper than [`bsp::MAX_DEPTH`].
    Depth,
    /// An output or context record overlaps an input, the BSP or the
    /// stack the original would write.
    Alias,
    /// The debugger needs the original guest memory access sequence.
    Trap,
    /// The resident budget or bounded address index cannot admit this BSP
    /// or MOPP program.
    Budget,
    /// Entry F's `hkArray` is full and its growth (`0x002d91d0`) would take
    /// a memory-system route the allocator model does not cover.
    Grow,
    /// An id does not fit the guest field a query writes it to
    /// (`level_geo::Narrow`, `bsp::boundary`).
    Narrow,
}

/// The number of [`Bail`] reasons.
pub const BAILS: usize = 10;

impl Bail {
    pub const ALL: [Bail; BAILS] = [
        Bail::Env,
        Bail::Float,
        Bail::Fault,
        Bail::Data,
        Bail::Depth,
        Bail::Alias,
        Bail::Trap,
        Bail::Budget,
        Bail::Grow,
        Bail::Narrow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Bail::Env => "env",
            Bail::Float => "float",
            Bail::Fault => "fault",
            Bail::Data => "data",
            Bail::Depth => "depth",
            Bail::Alias => "alias",
            Bail::Trap => "trap",
            Bail::Budget => "budget",
            Bail::Grow => "grow",
            Bail::Narrow => "narrow",
        }
    }
}

impl From<Fault> for Bail {
    fn from(f: Fault) -> Self {
        LAST_FAULT.with(|l| l.set(Some(f.addr)));
        Bail::Fault
    }
}

#[cfg(test)]
mod tests;
