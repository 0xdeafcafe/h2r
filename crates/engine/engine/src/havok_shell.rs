//! Tick row 11, `0x001c3d30`, the Havok step's shell, as a `World` row
//! (docs/engine/havok-world-design.md, slice HV2). The shell is 512 bytes of
//! lifted code that sets the float environment, calls the step `0x311100`
//! with the tick's `{dt, 1 / dt}`, then runs Halo's post-step glue and walks
//! the world's bodies and the pending list. This module is the whole shell in
//! Rust; what it calls stays lifted until its own slice and is a counted
//! callout of the row ([`CALLEES`]).
//!
//! The shell, in retail's order. Registers are those the callee reads.
//!
//! | # | Shell | Here |
//! |---|---|---|
//! | 0 | no world at `[0x51e9a4]`: return | [`Next::Done`] |
//! | 1 | `0x2e90a0(0)`: stores the byte `0` at `0x461f08` | the same store, no call |
//! | 2 | step record `[0x51eca8]`: byte `+0x18` = 1 | the same store |
//! | 3 | timer object `[0x47f044]` set: the monitor stream's three calls | a named panic (the monitor is off, havok-world-design.md, "Rules and limits") |
//! | 4 | `{dt, [0x45dbc0] / dt}` on the stack (the `divss` raises its sticky flags in MXCSR); `0x146bf0` | [`crate::havok_pressure::Check`] inline over [`Callee::Evict`], [`Callee::Teardown`], [`Callee::Rebuild`]; the flags ride the first call after the divide |
//! | 5 | `_controlfp(0x9001f, 0x8001f)` | [`Callee::Control`] |
//! | 6 | MXCSR `\|= 0x1f80`; `0x311100(world, &{dt, 1/dt})`, which is the collide phase `0x30fcb0` then the integrate phase `0x30fef0` | the two frames below, inline; [`Want::mxcsr`] on the first call after |
//! | 7 | MXCSR `&= !0x3f`; `0x3212c5` (`_clearfp`) | [`Callee::Clear`], the MXCSR edit on that call |
//! | 8 | `_controlfp(0x9001f, 0xfffff)`; `0x278f00`; `0x1c4260`; `0x146bf0` | [`Callee::Control`], [`Callee::Overflow`], [`Callee::Bodies`], [`crate::havok_pressure::Check`] inline |
//! | 9 | timer object set: `0x2d8ab0` | the same named panic |
//! | 10 | walk depth `[0x51ecb0]` += 1; record byte `+0x18` = 0 | the same stores |
//! | 11 | the world's body iterator `0x2797a0`; per hit `0x1c4a20(entity)` | [`sim_havok::entity_iterator::advance`], [`Callee::Sync`] |
//! | 12 | walk depth -= 1 | the same store |
//! | 13 | the pending list `[rec + 8]`, cursor `+0x14`, count `+0xc`: each entry's count `[e + 6]` falls; at 0 `0x279740(e)` keeps it at 1 or its virtual `[[e]](1)` destroys it; (inline) then `0x30bc40(e, &byte)` (inline: the byte is `[[e + 0x44] + 0x29]`, 0 with no component) and, when the byte is 0, `0x1c4a20(e)` | [`Callee::Destroy`], [`Callee::Sync`] |
//! | 14 | `0x278300` (edi = record): the list's tail, which resets cursor and count (inline, the entries' counts fall as in 13) | [`Callee::Destroy`] |
//!
//! The step wrapper `0x311100` and the collide phase `0x30fcb0` are Rust
//! here too (slice HV3), over the registers retail uses: the collide
//! phase's four step terms run on [`sim_havok::fp::X87`] under the control
//! word `_controlfp` just set. The pending pass `0x30f6b0` and the two
//! removal passes `0x30fc30` and `0x30cda0` are stages of the shell too
//! (slice HV3), with the overflow marks `0x278e60`, `0x278e80`, `0x278eb0` and
//! `0x278ed0` inline over the use sum `0x147090`; what they call (the island
//! merge `0x30ed40` (a merge of two sorted record lists, inline), the removals, `0x279740`
//! and the destructor) is inline or a callout; the island's `vt[+4]` `0x316060` is inline too. The island collide's
//! passes, the integrate phase `0x30fef0` and all four listener walks are
//! Rust too, the integrate phase's step terms and island loop included: the
//! deactivation test `0x316b30` is [`sim_havok::deactivation::test`] over the
//! deactivators' virtuals, and the island integrate `0x316a20` runs each
//! motion's two virtuals as [`sim_havok::motion_solve::forces`] and
//! [`sim_havok::motion_solve::pose`] by its class (slice HV4); a class or
//! state those kernels do not cover is a named gap (`integrate_motion`,
//! `deactivation_test`), never a call of the lifted virtual; an action at
//! `I+0x4c` is one too, since the image builds none. Its island
//! bookkeeping is inline: the islands to deactivate first `0x30ce20`, the
//! island deactivation `0x30cc60` with its listener walk `0x318620`, and
//! the release `0x30d400` with `0x30d320` and `0x30d390`
//! (`sim_havok::island_ops` is their model), and so is the split pass
//! `0x30e720` ([`crate::havok_split`]), whose callouts are
//! [`Callee::LifoBlock`] to [`Callee::LifoFree`] (the pair collector `0x317d90` and the union-find `0x372200`, `0x372390`, `0x372300` are inline). Halo's own call of
//! `0x30cc60`, `0x1c50c0`, runs the same stage ([`Shell::deactivation`],
//! [`crate::havok_rebuild`]). `0x311100`
//! and `0x30fcb0` have no hook and no
//! lifted caller: the save and revert bracket `0x1c2b10` is Rust too
//! ([`crate::havok_bracket`]) and steps through [`Shell::step_only`].
//!
//! The float environment is the one thing no callout carries today:
//! the shell's `stmxcsr`, `or`, `ldmxcsr` and the `and` after the step
//! change the CPU's MXCSR, so the call that follows each carries the edit
//! ([`guest_layout::entry::GuestCall::mxcsr`]). The x87 control word is set
//! by the lifted `_controlfp` the shell calls, as retail does. The step's
//! kernels (the solve, the motions, the deactivators) raise their SSE flags
//! in their own MXCSR copy, so the guest's sticky flags after them are only
//! those the shell's own edits set; the `and` after the step clears them all.
//!
//! The sequencer [`Shell`] is plain Rust over guest memory and returns what
//! to call next; the row ([`ROW`]) makes each call, so
//! `tests/sim_havok_differential.rs::havok_shell_matches_lifted` drives it
//! beside the lifted body with every callee stubbed and logged, the
//! motions' and deactivators' virtuals run lifted.
//!
//! Stores. The step record, the walk depth, the timer object and the world
//! pointer are Halo's physics globals, not a store; the Havok heap is the
//! `Physics` store and is imported once when the row leaves. A callee that
//! writes the object table declares `Objects`: its seam imports the table
//! after it.

use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::{Access, StoreId, StoreSet, Tick};

use sim_havok::deactivation;
use sim_havok::entity_iterator::{self, Bounds, Cursor, Islands, Selection};
use sim_havok::island_integrate;
use sim_havok::island_solve;
use sim_havok::layout as l;
use sim_havok::motion_solve::{self, FreeClass};

use std::collections::VecDeque;

use crate::havok_agent::{Destroy, Item};
use crate::havok_array::{ArrayOp, ISLAND_CONSTRAINT_LEAVE, entity_bytes, island_constraint_leave, merge_records};
use crate::havok_passes::{Agents, Broadphase, LIFO, PairStep, Pairs, Step, frame};
use crate::havok_split::Split;
use crate::havok_timer;
use crate::sim_tick::{Callee as Declared, Callouts, RowFuture, WorldRow};

mod memory;

/// The tick's physics world, `[0x51e9a4]`.
pub const WORLD: u32 = 0x0051_e9a4;
/// The game-time record's pointer; `dt` is the float at `+4`.
pub const TIME: u32 = 0x0051_0c54;
/// Halo's step record: pending list (`+8` entries, `+0xc` count, `+0x14`
/// cursor) and a busy byte at `+0x18`.
pub const STEP_RECORD: u32 = 0x0051_eca8;
/// The walk depth, a `u16`.
pub const WALK_DEPTH: u32 = 0x0051_ecb0;
/// The monitor stream's timer object; null while the monitor is off.
pub const MONITOR_TIMER: u32 = 0x0047_f044;
/// The byte `0x2e90a0` stores.
pub const MONITOR_BYTE: u32 = 0x0046_1f08;
/// The float `1.0`.
pub const ONE: u32 = 0x0045_dbc0;
/// The shell's row entry.
pub const ENTRY: u32 = 0x001c_3d30;

/// The island class's `vt[+0x10]`, which the removal calls inline: the amount `+0x14` rises by its argument.
const ISLAND_ADJUST: u32 = 0x0031_5fe0;

/// `_controlfp`'s arguments, `(new, mask)`, before and after the step.
pub const CONTROL_BEFORE: [u32; 2] = [0x0009_001f, 0x0008_001f];
pub const CONTROL_AFTER: [u32; 2] = [0x0009_001f, 0x000f_ffff];
/// MXCSR's exception masks, ORed in for the step.
pub const MXCSR_MASKS: u32 = 0x1f80;
/// MXCSR's sticky flags (low six bits), cleared after it.
pub const MXCSR_FLAGS: u32 = 0x3f;

/// The bytes of guest stack the shell's locals take ([`Shell::new`]'s
/// block): the step's `{dt, 1 / dt}` at `+0`, the iterator at `+0x10`
/// (`0x14` bytes) and the byte `0x30bc40` fills at `+0x28`.
pub const FRAME: u32 = 0x30 + crate::havok_passes::BYTES;
/// Where the step's `{dt, 1 / dt}` sits in the shell's block.
pub const STEP_ARGS: u32 = 0;
const ITERATOR: u32 = 0x10;
const FLAG_SLOT: u32 = 0x28;

/// Every guest function the shell calls, in the order [`CALLEES`] declares
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// `0x3212d6`: `_controlfp(new, mask)`.
    Control,
    /// A listener's virtual `[[l] + 4]` (thiscall, `ecx` = the listener,
    /// `(first, step)`, `ret 8`): the island listeners' `(island, step)` and
    /// the step listeners' `(world, step)`. Contact listeners take one
    /// event pointer through slot 2, `ret 4`.
    Listener,
    /// The broadphase's `vt[+0x0c]`: the proxies of an entity's body (thiscall broadphase, `(key, array)`, `ret 8`).
    BroadphaseQuery,
    /// `0x3212c5`: `_clearfp`.
    Clear,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0x1c4260`: bodies to objects.
    Bodies,
    /// `0x1c4a20`: one entity's body to its object (`ecx` = entity).
    Sync,
    /// A pending entry's virtual destructor, `[[e]]` (thiscall, `ret 4`).
    Destroy,
    /// The thread LIFO's `vt[+0x24]`: a block past the current one (`(bytes)`).
    LifoBlock,
    /// The LIFO's `vt[+0x28]`: a block back (`(block, bytes)`).
    LifoRelease,
    /// The LIFO's `vt[+0x14]`: storage regrown or freed (`(storage, bytes, class)`).
    LifoGrow,
    /// The LIFO's `vt[+0x10]`: storage of a class (`(bytes, class)`).
    LifoTake,
    /// A shape's AABB, `vt[+0x18]` (thiscall shape, `(transform, tolerance, out)`), or a BV tree's
    /// container's child shape, `vt[+0x34]` (thiscall container, `(key, buffer)`, eax the shape;
    /// `havok_passes::collide`, `Work::TreeChild`).
    Aabb,
    /// The broadphase's batch update, `vt[+0x14]` (thiscall broadphase,
    /// `(handles, aabbs, n, &added, &removed)`).
    BroadphaseUpdate,
    /// `0x3728c0`: the pair manager's update, which makes and frees agents
    /// (thiscall manager, `(added, n, removed, m, filter)`).
    PairUpdate,
    /// An agent's collide, `vt[+0x10]` (thiscall agent, `(a, b, input, &points)`).
    AgentCollide,
    /// A sphere pair's new point, manager slot 1 (a, b, input, point).
    ContactAdd,
    /// A deactivation listener's virtual (thiscall, `ecx` = the listener,
    /// one argument, `ret 4`): slot 2 with the island for the world's listeners,
    /// slot 1 with the entity for an entity's.
    Listener1,
    /// The thread LIFO's `vt[0]`: storage of a size (thiscall LIFO, `(bytes, 1)`, `ret 8`, `eax` = the block).
    LifoAlloc,
    /// The LIFO's `vt[+4]`: storage freed (thiscall LIFO, `(block)`, `ret 4`).
    LifoFree,
    /// `0x1c4040`: one pressure eviction (thiscall, `ecx` = the round, `al` = the last tier, `(step, recent, -1)`, `ret 0xc`, `al` = evicted).
    Evict,
    /// `0x1c27a0`: the world's teardown of the pressure loop.
    Teardown,
    /// `0x1c2690`: the world's rebuild of the pressure loop.
    Rebuild,
    /// `0x31c7d0`: Havok's product key check (cdecl, no arguments), which sets the solver's ready
    /// byte `[0x480c60]` to 1 when the key matches. The solver `0x31c940` calls it while the byte
    /// is 0; the island solve is Rust, so the shell calls it before the first solve.
    SolverKey,
    /// `0x2d8910(bytes)` (cdecl), while the monitor timer `[0x47f044]` is live: the
    /// timer stream's buffer `[0x480150]` reallocated to `bytes` from the memory system
    /// when its size differs, and its head `[0x480154]` and end `[0x480158]` set.
    MonitorReserve,
    /// `0x2d8890`: the stream's head back to its start.
    MonitorRewind,
    /// `0x2d8ab0` (thiscall, `ecx` = the timer object): the step's records read into the timer.
    MonitorFlush,
}

const PHYSICS: StoreSet = StoreSet::of(&[StoreId::Physics]);
const BOTH: StoreSet = StoreSet::of(&[StoreId::Physics, StoreId::Objects]);
const OBJECTS: StoreSet = StoreSet::of(&[StoreId::Objects]);

const fn declared(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet) -> Declared {
    Declared { entry, name, reads, writes }
}

/// The callees the row declares, indexed by [`Callee`]. The step, the
/// overflow handling and the destructor may run any Halo callback, so they
/// read and write both stores; the sync writes the object it names.
pub const CALLEES: [Declared; 27] = [
    declared(0x0032_12d6, "controlfp", StoreSet::EMPTY, StoreSet::EMPTY),
    // Not a function: the target is the listener's table's, read at the call.
    declared(0, "havok_listener", BOTH, BOTH),
    declared(0, "havok_broadphase_query", BOTH, BOTH),
    declared(0x0032_12c5, "clearfp", StoreSet::EMPTY, StoreSet::EMPTY),
    declared(0x0027_8f00, "physics_overflow", BOTH, BOTH),
    declared(0x001c_4260, "bodies_to_objects", PHYSICS, BOTH),
    declared(0x001c_4a20, "entity_sync", PHYSICS, OBJECTS),
    // Not a function: the target is the entry's table's, read at the call.
    declared(0, "pending_destroy", BOTH, BOTH),
    // Not functions: the targets are the LIFO's, the shape's, the broadphase's
    // and the agents' tables', read at the call.
    declared(0, "havok_lifo_block", PHYSICS, PHYSICS),
    declared(0, "havok_lifo_release", PHYSICS, PHYSICS),
    declared(0, "havok_lifo_grow", PHYSICS, PHYSICS),
    declared(0, "havok_lifo_take", PHYSICS, PHYSICS),
    declared(0, "havok_shape_aabb", BOTH, BOTH),
    declared(0, "havok_broadphase_update", BOTH, BOTH),
    declared(0x0037_28c0, "havok_pair_update", BOTH, BOTH),
    declared(0, "havok_agent_collide", BOTH, BOTH),
    declared(0, "havok_contact_add", BOTH, BOTH),
    // Not a function: the target is the listener's table's, read at the call.
    declared(0, "havok_deactivation_listener", BOTH, BOTH),
    // Not functions: the targets are the LIFO's table's, read at the call.
    declared(0, "havok_lifo_alloc", PHYSICS, PHYSICS),
    declared(0, "havok_lifo_free", PHYSICS, PHYSICS),
    // The pressure loop's callouts (`engine::havok_pressure`): the eviction frees objects and
    // tears the world down, the teardown and rebuild run Halo's own physics and object lists.
    declared(0x001c_4040, "pressure_evict", BOTH, BOTH),
    declared(0x001c_27a0, "pressure_teardown", BOTH, BOTH),
    declared(0x001c_2690, "pressure_rebuild", BOTH, BOTH),
    declared(SOLVER_KEY, "havok_solver_key", StoreSet::EMPTY, StoreSet::EMPTY),
    // The monitor stream: its buffer comes from and goes back to the memory system.
    declared(MONITOR_RESERVE, "havok_monitor_reserve", PHYSICS, PHYSICS),
    declared(MONITOR_REWIND, "havok_monitor_rewind", PHYSICS, PHYSICS),
    declared(MONITOR_FLUSH, "havok_monitor_flush", PHYSICS, PHYSICS),
];

/// Havok's product key check, `0x31c7d0` ([`Callee::SolverKey`]).
pub const SOLVER_KEY: u32 = 0x0031_c7d0;
/// The solver's ready byte, which the key check sets (`sim_havok::island_solve`'s `Tables`).
const SOLVER_READY: u32 = 0x0048_0c60;
/// The monitor stream's calls ([`Callee::MonitorReserve`], [`Callee::MonitorRewind`],
/// [`Callee::MonitorFlush`]) and the buffer size the step asks for.
pub const MONITOR_RESERVE: u32 = 0x002d_8910;
pub const MONITOR_REWIND: u32 = 0x002d_8890;
pub const MONITOR_FLUSH: u32 = 0x002d_8ab0;
pub const MONITOR_BYTES: u32 = 0x001e_8480;

/// Every fixed function the row calls, for the lift (`calls_guest_slice`).
pub const GUEST_CALLS: &[u32] = &[
    0x0032_12d6,
    0x0032_12c5,
    0x0027_8f00,
    0x001c_4260,
    0x001c_4a20,
    0x0037_28c0,
    0x001c_4040,
    0x001c_27a0,
    0x001c_2690,
    SOLVER_KEY,
    MONITOR_RESERVE,
    MONITOR_REWIND,
    MONITOR_FLUSH,
];

/// One guest call the shell makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub callee: Callee,
    /// The address to call: the callee's entry, or the destructor read from
    /// the entry's table.
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub edi: Option<u32>,
    pub esi: Option<u32>,
    /// Live child collidables below the shell's block during list traversal.
    pub(crate) below_block: u32,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
    /// MXCSR becomes `(mxcsr & and) | or` before the call.
    pub mxcsr: Option<(u32, u32)>,
}

impl Want {
    pub(crate) fn new(callee: Callee) -> Self {
        Want { callee, target: CALLEES[callee as usize].entry, eax: None, ecx: None, edi: None, esi: None, below_block: 0, args: Vec::new(), mxcsr: None }
    }

    pub(crate) fn eax(mut self, v: u32) -> Self {
        self.eax = Some(v);
        self
    }

    pub(crate) fn ecx(mut self, v: u32) -> Self {
        self.ecx = Some(v);
        self
    }

    /// The call's target, read from a table at the call.
    pub(crate) fn at(mut self, target: u32) -> Self {
        self.target = target;
        self
    }

    pub(crate) fn args(mut self, v: &[u32]) -> Self {
        self.args = v.to_vec();
        self
    }

    /// The call with the shell's frame and the tick record kept clear.
    pub fn guest_call(&self) -> GuestCall {
        self.guest_call_reserving(crate::sim_tick::below(FRAME))
    }

    /// The call with `reserve` bytes below the entry's `ESP` kept clear: the
    /// checkpoint bracket's entry has no tick record
    /// ([`crate::havok_bracket`]).
    pub fn guest_call_reserving(&self, reserve: u32) -> GuestCall {
        let mut call = GuestCall::new(self.target).reserve(reserve + self.below_block).args(self.args.iter().copied());
        if let Some(v) = self.eax {
            call = call.eax(v);
        }
        if let Some(v) = self.ecx {
            call = call.ecx(v);
        }
        if let Some(v) = self.edi {
            call = call.edi(v);
        }
        if let Some(v) = self.esi {
            call = call.esi(v);
        }
        if let Some((and, or)) = self.mxcsr {
            call = call.mxcsr(and, or);
        }
        call
    }
}

/// What the shell does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Call(Want),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The monitor stream's buffer is reserved: its rewind is next.
    MonitorRewind,
    /// The step's `1 / dt` and the pressure check.
    Divide,
    /// After the step: the monitor stream's records go to the timer when it is live.
    Flush,
    /// The pressure check ([`crate::havok_pressure::Check`]) is running; `after_check` follows it.
    Pressure,
    Control,
    Step,
    /// The first pending pass returned.
    CollideIslands,
    /// Island `i`'s collide (`0x317d30`, inline) is next.
    IslandCall { i: u32 },
    /// Island `i`'s overflow mark is open: its broadphase pass is next.
    IslandOpened { i: u32, island: u32, broadphase: u32 },
    /// The island's broadphase pass (`0x3175e0`, [`Broadphase`]) is running.
    IslandBroadphasing { i: u32, island: u32 },
    /// The broadphase pass returned: the pair pass the world's flag picks.
    IslandBroadphased { i: u32, island: u32 },
    /// The island's pair pass ([`Pairs`]) is running.
    IslandPairing { i: u32, island: u32 },
    /// The pair pass returned: the mark closes.
    IslandPaired { i: u32, island: u32 },
    /// Island `i`'s collide returned.
    IslandReturned { i: u32 },
    /// Island `i`'s listeners returned.
    ListenersReturned { i: u32 },
    /// A listener walk starts: the index of the last listener.
    ListenStart,
    /// The listener at index `i` is next.
    Listen { i: i32 },
    /// The walk is over: the null listeners are squeezed out of the array.
    Compact,
    /// The islands are done: the lock bytes and the second pending pass.
    AfterIslands,
    /// The entity removals `0x30fc30`, when the world has any.
    Removals,
    /// The constraint removals `0x30cda0`, when the world has any.
    ConstraintRemovals,
    LastPending,
    /// The pending operations pass `0x30f6b0`, entered with `after_pass`
    /// set: its count test.
    Pending,
    /// Pair `i`: its islands are read and, when they differ, locked.
    PendingPair { i: u32 },
    /// The first island is locked: the merge is next.
    PendingLocked { i: u32, a: u32, b: u32 },
    /// The merge returned: the first island unlocks.
    PendingMerged { i: u32, a: u32 },
    /// Pair `i` is done: the count is read again.
    PendingNext { i: u32 },
    /// A removal pass `0x30fc30` / `0x30cda0` (`constraints`): its count test.
    Release,
    /// Object `i` leaves its island when it is in one.
    ReleaseObject { i: u32 },
    /// Object `i`'s reference count falls.
    ReleaseCount { i: u32 },
    /// `0x279740` returned for object `o`, whose count reached 0.
    ReleaseKept { i: u32, o: u32 },
    /// Object `i` is settled: the count is read again.
    ReleaseNext { i: u32 },
    StepListeners,
    /// The integrate phase `0x30fef0`, inline: its step terms and the first pending pass.
    Integrate,
    /// The pending pass returned: the islands to deactivate first.
    IntPending,
    /// The first island loop test: islands last to first.
    IntLoop,
    /// Island `i` (index from the last): the deactivation test, if the world has one.
    IntIsland { i: u32 },
    /// `0x316b30`: the island's deactivation test ([`deactivation_test`]).
    IntTest { i: u32, island: u32 },
    /// Island `island` integrates.
    IntIntegrate { i: u32, island: u32 },
    /// `0x316a20`: the island integrates; its actions first.
    IslandIntegrate { island: u32, input: u32 },
    /// The solve for an island with pairs, else its entities from the last.
    IntegratePairs { island: u32, input: u32 },
    /// Entity `b`'s two virtuals ([`integrate_motion`]).
    IntegrateEntity { island: u32, input: u32, b: u32 },
    IntegrateNext { island: u32, input: u32, b: u32 },
    /// The island integrate (or the deactivation) returned: the per-island listeners.
    IntListeners { i: u32, island: u32 },
    /// The per-island listeners returned.
    IntListened { i: u32 },
    /// The next island, or the split pass.
    IntNext { i: u32 },
    IntSplit,
    /// The split pass is running.
    IntSplitting,
    /// The lock byte is clear: the entity removals `0x30fc30`, when the world has any.
    IntLocked,
    /// The constraint removals `0x30cda0`, when the world has any.
    IntRemovals,
    IntReleaseList,
    /// Entity `k` of the release list is next.
    IntRelease { k: u32 },
    IntReleaseCount { k: u32 },
    IntSpecial { k: u32, entity: u32 },
    IntReleaseNext { k: u32 },
    IntReleased,
    /// A released entity's three arrays are packed (`0x30d400`, `0x30d320`,
    /// `0x30d390`): array `which` is next.
    PackArray { k: u32, entity: u32, which: u32 },
    /// The array's regrowth `0x2d9160` returned: its count is stored.
    PackGrown { k: u32, entity: u32, which: u32, kept: u32 },
    /// The islands to deactivate first (`0x30ce20`): the count test.
    DeactFirst,
    /// Item `i`: its island deactivates when it is active.
    DeactItem { i: u32 },
    /// The item's island is settled: its reference count falls.
    DeactRef { i: u32 },
    /// `0x279740` returned for item `item`, whose count reached 0.
    DeactSpecial { i: u32, item: u32 },
    /// Item `i` is settled: the count is read again.
    DeactNext { i: u32 },
    /// The island deactivation (`0x30cc60`) of `deact_island`: the inactive
    /// array grows when it is full.
    Deactivate,
    /// The island joins the inactive array and the active array closes
    /// over its slot.
    DeactLink,
    /// `0x318620`: the world's deactivation listeners from index `i`, last first.
    DeactWorld { i: i32 },
    /// The world's null listeners are squeezed out.
    DeactWorldCompact,
    /// The island's entity `b`: its own listeners.
    DeactEntity { b: u32 },
    /// The entity's listener `i`, last first.
    DeactEntityListen { b: u32, i: i32 },
    /// The entity's null listeners are squeezed out.
    DeactEntityCompact { b: u32 },
    /// The step listeners walked: the post-step listener.
    IntPostStep,
    IntDone,
    Clear,
    ControlAfter,
    Overflow,
    Bodies,
    PressureAfter,
    Walk,
    /// Find and sync the next entity in the live world.
    Visit,
    WalkDone,
    /// The top of the pending loop, the cursor not yet advanced.
    Entry,
    /// `0x279740` returned for an entry whose count reached 0.
    Special { entry: u32 },
    /// The entry's count and destruction are settled: ask its flag.
    Flag { entry: u32 },
    /// The flag byte at `FLAG_SLOT` is set; the judge reads it.
    Judge { entry: u32 },
    /// The loop's test, with the record loaded again.
    Test,
    Tail { record: u32 },
    /// `0x278300`: the next entry's count falls.
    TailEntry { record: u32 },
    TailNext { record: u32 },
    TailEnd { record: u32 },
    Finished,
    /// `0x30f800` or `0x30ca30` for `object`.
    Remove { object: u32 },
    /// `0x30e140`: the entity's proxies, the array of what the broadphase says.
    RemoveProxies { object: u32 },
    RemoveQueried { object: u32 },
    RemoveCollected { object: u32 },
    RemoveCollect { object: u32, i: u32 },
    RemoveCollectNext { object: u32, i: u32, other: u32 },
    RemoveCollector { object: u32 },
    RemoveCollectorFree { object: u32 },
    RemoveProxiesEnd { object: u32 },
    /// The agent pass for a removal is running.
    RemoveAgents,
    /// `0x30ccd0`: the island wakes, in steps between its listeners.
    Wake { island: u32 },
    WakeLink { island: u32 },
    WakeWorld { island: u32, i: u32 },
    WakeWorldCompact { island: u32 },
    WakeEntity { island: u32, b: u32 },
    WakeEntityListen { island: u32, b: u32, entity: u32, i: u32 },
    WakeEntityCompact { island: u32, b: u32, entity: u32 },
    WakeDone { island: u32 },
    /// `0x30f030`: island `b` folds into `a`, in steps between its callouts.
    Merge { a: u32, b: u32, step: u8 },
    /// The world is locked: the object joins the deferred list.
    RemoveQueue { object: u32 },
    /// The pending merges have run; the entity's broadphase proxies go.
    RemoveEntity { object: u32 },
    /// `0x30e140` returned: `0x3180f0`'s walk over the world's listeners.
    RemoveWalk { object: u32 },
    /// The walk returned: `0x315c90`'s three listener lists on the entity.
    EntLists { object: u32 },
    EntList1 { object: u32, i: u32 },
    EntList2 { object: u32 },
    EntList2At { object: u32, i: u32 },
    EntList2Next { object: u32, i: u32 },
    EntList3 { object: u32 },
    EntList3At { object: u32, i: u32 },
    EntList3Next { object: u32, i: u32 },
    /// `0x315c90` is done: `0x30e2c0` takes the entity out of its island (`0x316000`).
    RemoveLeft { object: u32 },
    /// The entity's body answered with its bytes: the island's amount falls by them.
    RemoveBytes { object: u32, island: u32, table: u32, bytes: u32 },
    /// The island's amount changed: it may now be empty and go.
    RemoveAdjusted { object: u32, island: u32 },
    /// `0x30e2c0`'s last loop: the world's releases.
    RemoveReleases { object: u32 },
    /// `0x30e2c0` returned: the reference count falls.
    RemoveCount { object: u32 },
    /// A constraint's walk returned: the island's virtual.
    RemoveConstraint { island: u32, object: u32 },
    /// A removal is done: its byte is set and control returns.
    RemoveDone,
}

/// The shell as a sequence of guest calls over guest memory. [`advance`]
/// takes the `eax` of the call it last asked for (the first call is asked
/// for with 0) and returns the next one; every memory access is retail's.
///
/// [`advance`]: Shell::advance
#[derive(Clone, Debug)]
pub struct Shell {
    block: u32,
    stage: Stage,
    world: u32,
    record: u32,
    /// The physics world the step runs, `[0x51e9a4]`.
    step_world: u32,
    /// The MXCSR edit the step's first call carries.
    edit: Option<(u32, u32)>,
    /// The listener walk in progress (`0x3188c0` or `0x3187a0`): whether it
    /// is the island's, the island it is for, and where it goes next.
    walk: Walk,
    walk_arg: u32,
    /// Where a removal returns to, and the pass it interrupted (`0x30f6b0` runs inside it).
    after_remove: Stage,
    /// Where a merge returns to.
    after_merge: Stage,
    /// Where a wake returns to.
    after_wake: Stage,
    /// Where an island integrate returns to.
    after_int: Stage,
    /// Where an agent pass run for a removal returns to.
    agents_next: Stage,
    /// Where the releases loop returns to, when a removal ran it (else the integrate phase's walk).
    rel_after: Option<Stage>,
    saved_pass: Option<Stage>,
    /// The key check ran this step: a solve after it does not call it again (a key that fails
    /// leaves the byte 0, and the solve declines by name).
    key_checked: bool,
    /// `0x279740`'s answer for the object whose count just fell to 0.
    kept: bool,
    after_walk: Stage,
    /// Where a pending or removal pass in progress returns to, and whether
    /// the removal pass is the constraints'.
    after_pass: Stage,
    constraints: bool,
    /// Only the step: the checkpoint bracket's (`0x1c2b10`) tail, which
    /// sets the float environment, steps and restores it, and returns.
    step_only: bool,
    /// The divide's sticky flags, owed to the first call after `0x146bf0`.
    divide_flags: u32,
    /// The pressure check in progress, and where it returns to.
    check: Option<crate::havok_pressure::Check>,
    after_check: Stage,
    /// The island pass in progress.
    pass: Option<Pass>,
    /// The island the integrate phase just integrated, whose `+0x30` byte clears.
    integrated: Option<u32>,
    /// The island deactivating (`0x30cc60`), the entity whose listeners
    /// are walking (`esi` in `0x318620`), and where the deactivation returns to.
    deact_island: u32,
    deact_entity: u32,
    after_deact: Stage,
    /// The array operation in progress (`0x2d9160`, `0x2d91d0`, `0x30d870`, `0x30d900`): its LIFO
    /// calls come first, the stage already set is what runs after.
    op: Option<ArrayOp>,
    /// The calls a destroy owes ([`crate::havok_agent`]), in retail's order, before `op` and the stage go on.
    chain: VecDeque<Item>,
    /// A deferred append whose array regrows: the regrowth, the array and the entity to store.
    defer: Option<(ArrayOp, u32, u32)>,
}

/// The four listener walks: the collide phase's (`0x3188c0` over `W+0xa8`,
/// `0x3187a0` over `W+0x90`) and the integrate phase's (`0x318830` over
/// `W+0x9c`, `0x318700` over `W+0x84`). Each calls slot 1 of the listener's
/// table, `(island or world, step)`, last listener first, then drops the null
/// slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walk {
    CollideIsland,
    CollideStep,
    PhaseIsland,
    PhaseStep,
    /// `0x3180f0(world, entity)`: `W+0x48`, count `W+0x4c`, slot 2, `(entity)`.
    EntityOut,
    /// `0x3182b0(world, constraint)`: `W+0x60`, count `W+0x64`, slot 3, `(constraint)`.
    ConstraintOut,
}

impl Walk {
    /// Whether the first argument is an island (else the world).
    fn island(self) -> bool {
        matches!(self, Walk::CollideIsland | Walk::PhaseIsland)
    }
}

/// One of the island collide's passes ([`crate::havok_passes`]).
#[derive(Clone, Debug)]
enum Pass {
    Broadphase(Broadphase),
    Pairs(Pairs),
    Split(Split),
    /// The agent pass `0x3173f0` run for a removal.
    Agents(Agents),
}

/// The step's iterator lives in its frame across entity syncs.
struct BodyCursor<'a> {
    m: &'a mut dyn GuestMemory,
    it: u32,
}

impl BodyCursor<'_> {
    fn reset(&mut self, island: i32) -> Result<(), MemFault> {
        self.m.set_u32(self.it.wrapping_add(4), island as u32)?;
        self.set_slot(0)
    }

    fn array(&self, list: Islands) -> Result<u32, MemFault> {
        let world = self.m.u32(self.it.wrapping_add(0xc))?;
        Ok(world.wrapping_add(match list {
            Islands::Active => W_ISLANDS,
            Islands::Inactive => W_INACTIVE,
        }))
    }
}

impl Cursor for BodyCursor<'_> {
    type Error = MemFault;

    fn rewind(&mut self) -> Result<Selection, MemFault> {
        let mode = self.selection()?;
        self.reset(0)?;
        Ok(mode)
    }

    fn select_inactive(&mut self) -> Result<(), MemFault> {
        self.m.set_u8(self.it.wrapping_add(1), 1)
    }

    fn slot(&mut self) -> Result<i32, MemFault> {
        Ok(self.m.u32(self.it.wrapping_add(8))? as i32)
    }

    fn set_slot(&mut self, slot: i32) -> Result<(), MemFault> {
        self.m.set_u32(self.it.wrapping_add(8), slot as u32)
    }

    fn inactive(&mut self) -> Result<bool, MemFault> {
        Ok(self.m.u8(self.it.wrapping_add(1))? != 0)
    }

    fn switch_and_rewind(&mut self) -> Result<(), MemFault> {
        self.select_inactive()?;
        self.reset(0)
    }

    fn inactive_after_scan(&mut self, _found: bool) -> Result<bool, MemFault> {
        self.inactive()
    }

    fn selection(&mut self) -> Result<Selection, MemFault> {
        Ok(Selection(self.m.u32(self.it.wrapping_add(0x10))?))
    }

    fn islands(&mut self, list: Islands) -> Result<Bounds, MemFault> {
        let array = self.array(list)?;
        let index = self.m.u32(self.it.wrapping_add(4))? as i32;
        let count = self.m.u32(array.wrapping_add(l::ARRAY_COUNT))? as i32;
        Ok(Bounds { index, count })
    }

    fn entities(&mut self, list: Islands) -> Result<(i32, Bounds), MemFault> {
        let island = self.m.u32(self.it.wrapping_add(4))?;
        let array = self.array(list)?;
        let data = self.m.u32(array)?;
        let body = self.m.u32(data.wrapping_add(island.wrapping_mul(4)))?;
        let index = self.slot()?;
        let count = self.m.u32(body.wrapping_add(ISLAND_ENTITY_COUNT))? as i32;
        Ok((island as i32, Bounds { index, count }))
    }

    fn move_to_island(&mut self, list: Islands, index: i32) -> Result<Bounds, MemFault> {
        self.reset(index)?;
        self.islands(list)
    }
}

impl Shell {
    /// A shell whose locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Shell { block, stage: Stage::Start, world: 0, record: 0, step_world: 0, edit: None, walk: Walk::CollideStep, walk_arg: 0, kept: false, after_remove: Stage::Finished, after_merge: Stage::Finished, after_wake: Stage::Finished, after_int: Stage::Finished, agents_next: Stage::Finished, saved_pass: None, key_checked: false, rel_after: None, after_walk: Stage::Finished, after_pass: Stage::Finished, constraints: false, step_only: false, divide_flags: 0, check: None, after_check: Stage::Finished, pass: None, integrated: None, deact_island: 0, deact_entity: 0, after_deact: Stage::Finished, op: None, chain: VecDeque::new(), defer: None }
    }

    /// The step alone, from `_controlfp(0x9001f, 0x8001f)` to the
    /// `_controlfp` that restores it, with the step's `{dt, 1 / dt}` already
    /// at `block` ([`STEP_ARGS`] bytes in). The checkpoint bracket's tail
    /// (`0x1c2cb5..0x1c2d36`, [`crate::havok_bracket`]).
    pub fn step_only(block: u32) -> Self {
        Shell { stage: Stage::Control, step_only: true, ..Shell::new(block) }
    }

    /// The island deactivation `0x0030cc60(world, island)` alone: the inactive
    /// array takes the island, the active array closes over its slot, the
    /// world's listeners and the island's entities' listeners hear of it.
    /// Halo's own call of it ([`crate::havok_rebuild`]) runs outside the step.
    pub fn deactivation(block: u32, world: u32, island: u32) -> Self {
        Shell { stage: Stage::Deactivate, step_world: world, deact_island: island, ..Shell::new(block) }
    }

    /// The next guest call, or [`Next::Done`]. `eax` is the last call's
    /// return value. A fault is the guest's own.
    ///
    /// A call of the memory system whose target is an entry its model
    /// covers is answered here and never returned ([`memory`]): the step's
    /// storage of a class, its frees and its LIFO blocks are Rust while
    /// the LIFO's table holds retail's functions. An MXCSR edit such a call
    /// carried stays owed to the next guest call: the model has no float
    /// state.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, mut eax: u32) -> Result<Next, MemFault> {
        loop {
            let want = match self.sequence(m, eax)? {
                Next::Call(want) => want,
                Next::Done => return Ok(Next::Done),
            };
            match memory::answer(m, &want)? {
                Some(answer) => {
                    if want.mxcsr.is_some() {
                        self.edit = want.mxcsr;
                    }
                    eax = answer;
                }
                None => return Ok(Next::Call(want)),
            }
        }
    }

    /// The sequencer: the next call of any kind, the memory system's included.
    fn sequence(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<Next, MemFault> {
        loop {
            if let Some((mut op, array, entity)) = self.defer.take() {
                match op.advance(m, eax)? {
                    Some(want) => {
                        self.defer = Some((op, array, entity));
                        return Ok(self.call(want));
                    }
                    None => append_deferred(m, array, entity)?,
                }
            }
            if let Some(item) = self.chain.pop_front() {
                match item {
                    // The heap's `vt[+0x14](storage, bytes, class)`.
                    Item::Free { storage, bytes, class } => {
                        let lifo = m.u32(LIFO)?;
                        let table = m.u32(lifo)?;
                        let target = m.u32(table.wrapping_add(0x14))?;
                        return Ok(self.call(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, bytes, class]).at(target)));
                    }
                    // `0x30cd50`: the world's deferred array takes the entity, regrown by `0x2d91d0` when full.
                    Item::Defer { world, entity } => {
                        let array = world.wrapping_add(0x114);
                        let capacity = m.u32(array.wrapping_add(8))? & 0x7fff_ffff;
                        if m.u32(array.wrapping_add(4))? == capacity {
                            self.defer = Some((ArrayOp::grow(array, 4), array, entity));
                        } else {
                            append_deferred(m, array, entity)?;
                        }
                        continue;
                    }
                }
            }
            if let Some(op) = self.op.as_mut() {
                match op.advance(m, eax)? {
                    Some(want) => return Ok(self.call(want)),
                    None => self.op = None,
                }
            }
            match self.stage {
                Stage::Start => {
                    let world = m.u32(WORLD)?;
                    if world == 0 {
                        self.stage = Stage::Finished;
                        return Ok(Next::Done);
                    }
                    // `0x2e90a0(0)` is this store.
                    m.set_u8(MONITOR_BYTE, 0)?;
                    let record = m.u32(STEP_RECORD)?;
                    m.set_u8(record.wrapping_add(0x18), 1)?;
                    // A live monitor: its buffer reserved and rewound (`0x1c3d67`).
                    self.stage = Stage::Divide;
                    if m.u32(MONITOR_TIMER)? != 0 {
                        self.stage = Stage::MonitorRewind;
                        return Ok(self.call(Want::new(Callee::MonitorReserve).args(&[MONITOR_BYTES])));
                    }
                }
                Stage::MonitorRewind => {
                    self.stage = Stage::Divide;
                    return Ok(self.call(Want::new(Callee::MonitorRewind)));
                }
                Stage::Divide => {
                    let time = m.u32(TIME)?;
                    let dt = m.u32(time.wrapping_add(4))?;
                    // `divss`: the quotient and the sticky flags it raises in the
                    // guest's MXCSR (masked, round to nearest, as the game runs).
                    let mut mxcsr = MXCSR_MASKS;
                    let one = u128::from(m.u32(ONE)?);
                    let inverse = simd::divss(&mut mxcsr, one, dt).expect("masked SSE") as u32;
                    m.set_u32(self.block.wrapping_add(STEP_ARGS), dt)?;
                    m.set_u32(self.block.wrapping_add(STEP_ARGS + 4), inverse)?;
                    // The divide's flags ride the first call the guest makes after it.
                    self.divide_flags = mxcsr & MXCSR_FLAGS;
                    // `0x146bf0`, inline.
                    self.check = Some(crate::havok_pressure::Check::new());
                    self.after_check = Stage::Control;
                    self.stage = Stage::Pressure;
                }
                Stage::Pressure => {
                    let Some(check) = self.check.as_mut() else { unreachable!("the pressure check is made before it runs") };
                    match check.advance(m, eax)? {
                        crate::havok_pressure::Step::Call(out) => {
                            let mut want = pressure_want(out);
                            let flags = std::mem::take(&mut self.divide_flags);
                            if flags != 0 {
                                want.mxcsr = Some((u32::MAX, flags));
                            }
                            return Ok(self.call(want));
                        }
                        crate::havok_pressure::Step::Done => {
                            self.check = None;
                            self.stage = self.after_check;
                        }
                    }
                }
                Stage::Control => {
                    self.stage = Stage::Step;
                    let mut want = Want::new(Callee::Control).args(&CONTROL_BEFORE);
                    let flags = std::mem::take(&mut self.divide_flags);
                    if flags != 0 {
                        want.mxcsr = Some((u32::MAX, flags));
                    }
                    return Ok(Next::Call(want));
                }
                Stage::Step => {
                    // `0x311100`, then `0x30fcb0`'s entry.
                    let world = m.u32(WORLD)?;
                    self.step_world = world;
                    self.edit = Some((u32::MAX, MXCSR_MASKS));
                    havok_timer::record(m, TAG_COLLIDE)?;
                    collide_terms(m, world, self.block.wrapping_add(STEP_ARGS))?;
                    let pending = m.u32(world.wrapping_add(W_PENDING))?;
                    m.set_u8(world.wrapping_add(W_LOCK), 1)?;
                    self.stage = Stage::CollideIslands;
                    if pending as i32 > 0 {
                        self.after_pass = Stage::CollideIslands;
                        self.stage = Stage::Pending;
                    }
                }
                Stage::CollideIslands => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_ISLAND_COUNT))?;
                    m.set_u8(w.wrapping_add(W_COLLIDING), 1)?;
                    self.stage = if count as i32 <= 0 { Stage::AfterIslands } else { Stage::IslandCall { i: 0 } };
                }
                Stage::IslandCall { i } => {
                    let w = self.step_world;
                    let broadphase = m.u32(w.wrapping_add(W_BROADPHASE))?;
                    let islands = m.u32(w.wrapping_add(W_ISLANDS))?;
                    let island = m.u32(islands.wrapping_add(i.wrapping_mul(4)))?;
                    // `0x278e60(island)`, inline.
                    overflow_open(m, ISLAND_MARK, island)?;
                    self.stage = Stage::IslandOpened { i, island, broadphase };
                }
                Stage::IslandOpened { i, island, broadphase } => {
                    // `0x3175e0(broadphase, input)`; the input is the pass's
                    // second argument and it never reads it.
                    self.pass = Some(Pass::Broadphase(Broadphase::new(self.block, island, broadphase)));
                    self.stage = Stage::IslandBroadphasing { i, island };
                }
                Stage::IslandBroadphasing { i, island } => {
                    let Some(Pass::Broadphase(pass)) = self.pass.as_mut() else { unreachable!("the broadphase pass is made before it runs") };
                    match pass.advance(m, eax)? {
                        Step::Call(want) => return Ok(self.call(want)),
                        Step::Done => {
                            self.pass = None;
                            self.stage = Stage::IslandBroadphased { i, island };
                        }
                    }
                }
                Stage::IslandBroadphased { i, island } => {
                    // `0x317d4e`: the island's world says which pair pass runs.
                    let world = m.u32(island.wrapping_add(W_ISLAND_WORLD))?;
                    let adaptive = m.u8(world.wrapping_add(W_ADAPTIVE))? != 0;
                    let input = self.step_world.wrapping_add(W_INPUT);
                    self.pass = Some(Pass::Pairs(Pairs::new(self.block, island, input, adaptive)));
                    self.stage = Stage::IslandPairing { i, island };
                }
                Stage::IslandPairing { i, island } => {
                    let Some(Pass::Pairs(pass)) = self.pass.as_mut() else { unreachable!("the pair pass is made before it runs") };
                    match pass.advance(m, eax)? {
                        PairStep::Call(want) => return Ok(self.call(want)),
                        PairStep::Activate { world, island } => {
                            assert_eq!(world, self.step_world, "physics.process: impulse crossed worlds");
                            self.after_wake = self.stage;
                            self.stage = Stage::Wake { island };
                        }
                        PairStep::Done => {
                            self.pass = None;
                            self.stage = Stage::IslandPaired { i, island };
                        }
                    }
                }
                Stage::IslandPaired { i, island } => {
                    // `0x278e80(island)`, inline.
                    overflow_close(m, ISLAND_MARK, island)?;
                    self.stage = Stage::IslandReturned { i };
                }
                Stage::IslandReturned { i } => {
                    let w = self.step_world;
                    if m.u32(w.wrapping_add(W_ISLAND_LISTENERS))? == 0 {
                        self.stage = self.next_island(m, i)?;
                        continue;
                    }
                    havok_timer::record(m, TAG_COLLIDE_ISLAND)?;
                    let islands = m.u32(w.wrapping_add(W_ISLANDS))?;
                    m.set_u8(w.wrapping_add(W_COLLIDING), 0)?;
                    let island = m.u32(islands.wrapping_add(i.wrapping_mul(4)))?;
                    // `0x3188c0(world, island, step)`, inline.
                    self.walk = Walk::CollideIsland;
                    self.walk_arg = island;
                    self.after_walk = Stage::ListenersReturned { i };
                    self.stage = Stage::ListenStart;
                }
                Stage::ListenStart => {
                    let (_, count) = self.walk_words();
                    let last = m.u32(self.step_world.wrapping_add(count))?.wrapping_sub(1) as i32;
                    self.stage = if last < 0 { Stage::Compact } else { Stage::Listen { i: last } };
                }
                Stage::Listen { i } => {
                    let (list, _) = self.walk_words();
                    let w = self.step_world;
                    let array = m.u32(w.wrapping_add(list))?;
                    let listener = m.u32(array.wrapping_add((i as u32).wrapping_mul(4)))?;
                    self.stage = if i > 0 { Stage::Listen { i: i - 1 } } else { Stage::Compact };
                    if listener != 0 {
                        let table = m.u32(listener)?;
                        let want = match self.walk {
                            // The removals' walks: slot 2 or 3, `(object)`.
                            Walk::EntityOut | Walk::ConstraintOut => {
                                let slot = if self.walk == Walk::EntityOut { 8 } else { 0xc };
                                let target = m.u32(table.wrapping_add(slot))?;
                                Want::new(Callee::Listener1).ecx(listener).args(&[self.walk_arg]).at(target)
                            }
                            _ => {
                                // The listener's virtual at slot 1: `(island or world, step)`.
                                let first = if self.walk.island() { self.walk_arg } else { w };
                                let step = self.block.wrapping_add(STEP_ARGS);
                                let mut want = Want::new(Callee::Listener).ecx(listener).args(&[first, step]);
                                want.target = m.u32(table.wrapping_add(4))?;
                                want
                            }
                        };
                        return Ok(self.call(want));
                    }
                }
                Stage::Compact => {
                    let (list, count) = self.walk_words();
                    compact_listeners(m, self.step_world, list, count)?;
                    self.stage = self.after_walk;
                }
                Stage::ListenersReturned { i } => {
                    let w = self.step_world;
                    m.set_u8(w.wrapping_add(W_COLLIDING), 1)?;
                    havok_timer::record(m, TAG_END)?;
                    self.stage = self.next_island(m, i)?;
                }
                Stage::AfterIslands => {
                    let w = self.step_world;
                    let pending = m.u32(w.wrapping_add(W_PENDING))?;
                    m.set_u8(w.wrapping_add(W_COLLIDING), 0)?;
                    m.set_u8(w.wrapping_add(W_LOCK), 0)?;
                    self.stage = Stage::Removals;
                    if pending as i32 > 0 {
                        self.after_pass = Stage::Removals;
                        self.stage = Stage::Pending;
                    }
                }
                Stage::Removals => {
                    let w = self.step_world;
                    self.stage = Stage::ConstraintRemovals;
                    if m.u32(w.wrapping_add(W_REMOVALS_COUNT))? != 0 {
                        self.after_pass = Stage::ConstraintRemovals;
                        self.constraints = false;
                        self.stage = Stage::Release;
                    }
                }
                Stage::ConstraintRemovals => {
                    let w = self.step_world;
                    self.stage = Stage::LastPending;
                    if m.u32(w.wrapping_add(W_CONSTRAINTS_COUNT))? != 0 {
                        self.after_pass = Stage::LastPending;
                        self.constraints = true;
                        self.stage = Stage::Release;
                    }
                }
                Stage::LastPending => {
                    let w = self.step_world;
                    self.stage = Stage::StepListeners;
                    if m.u32(w.wrapping_add(W_PENDING))? as i32 > 0 {
                        self.after_pass = Stage::StepListeners;
                        self.stage = Stage::Pending;
                    }
                }
                // `0x30f6b0`, thiscall on the world: the pending pairs of
                // entities at `+0x20` (8 bytes each, count `+0x24`, read again
                // after every pair). A pair whose islands (`entity+0x44`)
                // differ merges them under the first island's lock.
                Stage::Pending => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_PENDING))?;
                    self.stage = if (count as i32) <= 0 {
                        m.set_u32(w.wrapping_add(W_PENDING), 0)?;
                        self.after_pass
                    } else {
                        Stage::PendingPair { i: 0 }
                    };
                }
                Stage::PendingPair { i } => {
                    let w = self.step_world;
                    let pair = m.u32(w.wrapping_add(W_PAIRS))?.wrapping_add(i.wrapping_mul(8));
                    let (first, second) = (m.u32(pair)?, m.u32(pair.wrapping_add(4))?);
                    let a = m.u32(first.wrapping_add(0x44))?;
                    let b = m.u32(second.wrapping_add(0x44))?;
                    if a == b {
                        self.stage = Stage::PendingNext { i };
                    } else {
                        // `0x278eb0(a)`, inline.
                        overflow_open(m, PENDING_MARK, a)?;
                        self.stage = Stage::PendingLocked { i, a, b };
                    }
                }
                Stage::PendingLocked { i, a, b } => {
                    self.after_merge = Stage::PendingMerged { i, a };
                    self.stage = Stage::Merge { a, b, step: 0 };
                }
                Stage::PendingMerged { i, a } => {
                    // `0x278ed0(a)`, inline.
                    overflow_close(m, PENDING_MARK, a)?;
                    self.stage = Stage::PendingNext { i };
                }
                Stage::PendingNext { i } => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_PENDING))?;
                    let i = i.wrapping_add(1);
                    self.stage = if (i as i32) < count as i32 {
                        Stage::PendingPair { i }
                    } else {
                        m.set_u32(w.wrapping_add(W_PENDING), 0)?;
                        self.after_pass
                    };
                }
                // `0x30fc30` (entities, list `+0xf0`, count `+0xf4`) and
                // `0x30cda0` (constraints, `+0xfc`, `+0x100`): each object
                // still in an island leaves it, its reference count falls, and
                // at 0 `0x279740` keeps it (count 1) or its virtual destructor
                // runs. The count is read again after every object.
                Stage::Release => {
                    let w = self.step_world;
                    let (_, count) = self.release_words();
                    let n = m.u32(w.wrapping_add(count))?;
                    self.stage = if (n as i32) <= 0 {
                        m.set_u32(w.wrapping_add(count), 0)?;
                        self.after_pass
                    } else {
                        Stage::ReleaseObject { i: 0 }
                    };
                }
                Stage::ReleaseObject { i } => {
                    let w = self.step_world;
                    let (list, _) = self.release_words();
                    let object = m.u32(m.u32(w.wrapping_add(list))?.wrapping_add(i.wrapping_mul(4)))?;
                    // A constraint's island is its first entity's.
                    let entity = if self.constraints { m.u32(object.wrapping_add(0xc))? } else { object };
                    self.stage = Stage::ReleaseCount { i };
                    if m.u32(entity.wrapping_add(0x44))? != 0 {
                        self.after_remove = Stage::ReleaseCount { i };
                        self.stage = Stage::Remove { object };
                    }
                }


                // `0x30ccd0(world; island)`: an inactive island joins the active array and its
                // listeners hear of it (`0x318540`, inline).
                Stage::Wake { island } => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_ISLAND_COUNT))?;
                    let capacity = m.u32(w.wrapping_add(W_ISLAND_COUNT + 4))? & 0x7fff_ffff;
                    self.stage = Stage::WakeLink { island };
                    if count == capacity {
                        self.op = Some(ArrayOp::grow(w.wrapping_add(W_ISLANDS), 4));
                    }
                }
                Stage::WakeLink { island } => {
                    let w = self.step_world;
                    let at = |off: u32| w.wrapping_add(off);
                    let data = m.u32(at(W_ISLANDS))?;
                    let n = m.u32(at(W_ISLAND_COUNT))?;
                    m.set_u32(data.wrapping_add(n.wrapping_mul(4)), island)?;
                    let n = m.u32(at(W_ISLAND_COUNT))?;
                    m.set_u32(at(W_ISLAND_COUNT), n.wrapping_add(1))?;
                    // The last inactive island takes the slot the island leaves.
                    let inactive = m.u32(at(W_INACTIVE))?;
                    let live = m.u32(at(W_INACTIVE + 4))?;
                    let last = m.u32(inactive.wrapping_add(live.wrapping_mul(4)).wrapping_sub(4))?;
                    let slot = m.u32(island.wrapping_add(ISLAND_INDEX))?;
                    m.set_u32(inactive.wrapping_add(slot.wrapping_mul(4)), last)?;
                    let slot = m.u32(island.wrapping_add(ISLAND_INDEX))?;
                    let inactive = m.u32(at(W_INACTIVE))?;
                    let moved = m.u32(inactive.wrapping_add(slot.wrapping_mul(4)))?;
                    m.set_u32(moved.wrapping_add(ISLAND_INDEX), slot)?;
                    let live = m.u32(at(W_INACTIVE + 4))?;
                    m.set_u32(at(W_INACTIVE + 4), live.wrapping_sub(1))?;
                    let active = m.u32(at(W_ISLAND_COUNT))?;
                    m.set_u32(island.wrapping_add(ISLAND_INDEX), active.wrapping_sub(1))?;
                    m.set_u8(island.wrapping_add(ISLAND_ACTIVE), 1)?;
                    m.set_u32(island.wrapping_add(0x34), 0)?;
                    m.set_u32(island.wrapping_add(0x38), 0)?;
                    // `0x318540(world, island)`: the world's listeners, slot 1, last first.
                    let count = m.u32(at(W_DEACT_LISTENERS + 4))?.wrapping_sub(1) as i32;
                    self.stage = if count < 0 { Stage::WakeWorldCompact { island } } else { Stage::WakeWorld { island, i: count as u32 } };
                }
                Stage::WakeWorld { island, i } => {
                    let w = self.step_world;
                    let array = m.u32(w.wrapping_add(W_DEACT_LISTENERS))?;
                    let listener = m.u32(array.wrapping_add(i.wrapping_mul(4)))?;
                    self.stage = if (i as i32) > 0 { Stage::WakeWorld { island, i: i - 1 } } else { Stage::WakeWorldCompact { island } };
                    if listener != 0 {
                        let table = m.u32(listener)?;
                        let target = m.u32(table.wrapping_add(4))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(listener).args(&[island]).at(target)));
                    }
                }
                Stage::WakeWorldCompact { island } => {
                    compact_listeners(m, self.step_world, W_DEACT_LISTENERS, W_DEACT_LISTENERS + 4)?;
                    let entities = m.u32(island.wrapping_add(ISLAND_ENTITY_COUNT))? as i32;
                    self.stage = if entities <= 0 { Stage::WakeDone { island } } else { Stage::WakeEntity { island, b: 0 } };
                }
                Stage::WakeEntity { island, b } => {
                    let array = m.u32(island.wrapping_add(ISLAND_ENTITIES))?;
                    let entity = m.u32(array.wrapping_add(b.wrapping_mul(4)))?;
                    let count = m.u32(entity.wrapping_add(ENTITY_LISTENERS + 4))?.wrapping_sub(1) as i32;
                    self.stage = if count < 0 { Stage::WakeEntityCompact { island, b, entity } } else { Stage::WakeEntityListen { island, b, entity, i: count as u32 } };
                }
                Stage::WakeEntityListen { island, b, entity, i } => {
                    let array = m.u32(entity.wrapping_add(ENTITY_LISTENERS))?;
                    let listener = m.u32(array.wrapping_add(i.wrapping_mul(4)))?;
                    self.stage = if (i as i32) > 0 { Stage::WakeEntityListen { island, b, entity, i: i - 1 } } else { Stage::WakeEntityCompact { island, b, entity } };
                    if listener != 0 {
                        // Slot 2, with the island's entity read again.
                        let entities = m.u32(island.wrapping_add(ISLAND_ENTITIES))?;
                        let arg = m.u32(entities.wrapping_add(b.wrapping_mul(4)))?;
                        let table = m.u32(listener)?;
                        let target = m.u32(table.wrapping_add(8))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(listener).args(&[arg]).at(target)));
                    }
                }
                Stage::WakeEntityCompact { island, b, entity } => {
                    compact_listeners(m, entity, ENTITY_LISTENERS, ENTITY_LISTENERS + 4)?;
                    let b = b.wrapping_add(1);
                    let entities = m.u32(island.wrapping_add(ISLAND_ENTITY_COUNT))?;
                    self.stage = if (b as i32) < entities as i32 { Stage::WakeEntity { island, b } } else { Stage::WakeDone { island } };
                }
                Stage::WakeDone { island } => {
                    m.set_u8(island.wrapping_add(0x30), 0)?;
                    self.stage = self.after_wake;
                }
                // `0x30f030(world; a, b)`: island `b` folds into island `a`.
                Stage::Merge { a, b, step } => {
                    let w = self.step_world;
                    match step {
                        0 => {
                            if a == b {
                                self.stage = self.after_merge;
                                continue;
                            }
                            self.stage = Stage::Merge { a, b, step: 1 };
                            if m.u8(a.wrapping_add(0x29))? == 0 {
                                self.after_wake = self.stage;
                                self.stage = Stage::Wake { island: a };
                            }
                        }
                        1 => {
                            self.stage = Stage::Merge { a, b, step: 2 };
                            if m.u8(b.wrapping_add(0x29))? == 0 {
                                self.after_wake = self.stage;
                                self.stage = Stage::Wake { island: b };
                            }
                        }
                        2 => {
                            // `0x30ed40(a+0x68; b+0x68)`, inline: `a`'s records are copied into a stack
                            // array of sixteen-byte records (`0x30d9a0`, made for `a`'s count), `a` is
                            // reserved for both lists, the lists merge into it, the stack array goes back.
                            let tmp = frame(self.block).wrapping_add(REMOVE_ARRAY);
                            let count = m.u32(a.wrapping_add(0x6c))?;
                            self.stage = Stage::Merge { a, b, step: 20 };
                            self.op = Some(ArrayOp::init(tmp, count, 16));
                        }
                        20 => {
                            let tmp = frame(self.block).wrapping_add(REMOVE_ARRAY);
                            let held = m.u32(a.wrapping_add(0x6c))?;
                            // The stack array's capacity is the count it was made for: no reserve.
                            m.set_u32(tmp.wrapping_add(4), held)?;
                            let (from, to) = (m.u32(a.wrapping_add(0x68))?, m.u32(tmp)?);
                            for i in 0..held as i32 {
                                let (at, into) = (from.wrapping_add((i as u32).wrapping_shl(4)), to.wrapping_add((i as u32).wrapping_shl(4)));
                                for word in 0..4u32 {
                                    let v = m.u32(at.wrapping_add(4 * word))?;
                                    m.set_u32(into.wrapping_add(4 * word), v)?;
                                }
                            }
                            let total = m.u32(b.wrapping_add(0x6c))?.wrapping_add(held);
                            self.stage = Stage::Merge { a, b, step: 21 };
                            if let Some(op) = merge_reserve(m, a.wrapping_add(0x68), a.wrapping_add(0x70), total, 16)? {
                                self.op = Some(op);
                            }
                        }
                        21 => {
                            let tmp = frame(self.block).wrapping_add(REMOVE_ARRAY);
                            let total = m.u32(b.wrapping_add(0x6c))?.wrapping_add(m.u32(tmp.wrapping_add(4))?);
                            m.set_u32(a.wrapping_add(0x6c), total)?;
                            // A record of `b` that `a` holds too is dropped through its agent's destroy: its
                            // calls (the heap's frees, the deferred appends) run before the stack array goes back.
                            let mut destroy = Destroy::new(frame(self.block).wrapping_add(DESTROY_ESP));
                            merge_records(m, a.wrapping_add(0x68), tmp, b.wrapping_add(0x68), &mut destroy)?;
                            self.chain.extend(destroy.items);
                            self.stage = Stage::Merge { a, b, step: 3 };
                            self.op = Some(ArrayOp::free(tmp, 16));
                        }
                        3 => {
                            // The entities (`+0x3c`, count `+0x40`, capacity `+0x44`).
                            let base = m.u32(a.wrapping_add(0x40))?;
                            let total = m.u32(b.wrapping_add(0x40))?.wrapping_add(base);
                            self.stage = Stage::Merge { a, b, step: 4 };
                            if let Some(op) = merge_reserve(m, a.wrapping_add(0x3c), a.wrapping_add(0x44), total, 4)? {
                                self.op = Some(op);
                            }
                        }
                        4 => {
                            let mut at = m.u32(a.wrapping_add(0x40))?;
                            let total = m.u32(b.wrapping_add(0x40))?.wrapping_add(at);
                            m.set_u32(a.wrapping_add(0x40), total)?;
                            if (m.u32(b.wrapping_add(0x40))? as i32) > 0 {
                                let mut i = 0u32;
                                loop {
                                    let from = m.u32(m.u32(b.wrapping_add(0x3c))?.wrapping_add(i.wrapping_mul(4)))?;
                                    let to = m.u32(a.wrapping_add(0x3c))?;
                                    m.set_u32(to.wrapping_add(at.wrapping_mul(4)), from)?;
                                    let entity = m.u32(m.u32(b.wrapping_add(0x3c))?.wrapping_add(i.wrapping_mul(4)))?;
                                    m.set_u32(entity.wrapping_add(0x44), a)?;
                                    let entity = m.u32(m.u32(b.wrapping_add(0x3c))?.wrapping_add(i.wrapping_mul(4)))?;
                                    m.set_u32(entity.wrapping_add(0x58), at)?;
                                    i = i.wrapping_add(1);
                                    at = at.wrapping_add(1);
                                    if (i as i32) >= m.u32(b.wrapping_add(0x40))? as i32 {
                                        break;
                                    }
                                }
                            }
                            // The constraints (`+0x4c`, `+0x50`, `+0x54`).
                            let base = m.u32(a.wrapping_add(0x50))?;
                            let total = m.u32(b.wrapping_add(0x50))?.wrapping_add(base);
                            self.stage = Stage::Merge { a, b, step: 5 };
                            if let Some(op) = merge_reserve(m, a.wrapping_add(0x4c), a.wrapping_add(0x54), total, 4)? {
                                self.op = Some(op);
                            }
                        }
                        5 => {
                            let base = m.u32(a.wrapping_add(0x50))?;
                            let total = m.u32(b.wrapping_add(0x50))?.wrapping_add(base);
                            m.set_u32(a.wrapping_add(0x50), total)?;
                            if (m.u32(b.wrapping_add(0x50))? as i32) > 0 {
                                let mut i = 0u32;
                                loop {
                                    let from = m.u32(m.u32(b.wrapping_add(0x4c))?.wrapping_add(i.wrapping_mul(4)))?;
                                    let to = m.u32(a.wrapping_add(0x4c))?;
                                    m.set_u32(to.wrapping_add(base.wrapping_add(i).wrapping_mul(4)), from)?;
                                    let constraint = m.u32(m.u32(b.wrapping_add(0x4c))?.wrapping_add(i.wrapping_mul(4)))?;
                                    m.set_u32(constraint.wrapping_add(0x10), a)?;
                                    i = i.wrapping_add(1);
                                    if (i as i32) >= m.u32(b.wrapping_add(0x50))? as i32 {
                                        break;
                                    }
                                }
                            }
                            // The pairs (`+0x58`, `+0x5c`, `+0x60`).
                            let base = m.u32(a.wrapping_add(0x5c))?;
                            let total = m.u32(b.wrapping_add(0x5c))?.wrapping_add(base);
                            self.stage = Stage::Merge { a, b, step: 6 };
                            if let Some(op) = merge_reserve(m, a.wrapping_add(0x58), a.wrapping_add(0x60), total, 4)? {
                                self.op = Some(op);
                            }
                        }
                        6 => {
                            let base = m.u32(a.wrapping_add(0x5c))?;
                            let total = m.u32(b.wrapping_add(0x5c))?.wrapping_add(base);
                            m.set_u32(a.wrapping_add(0x5c), total)?;
                            if (m.u32(b.wrapping_add(0x5c))? as i32) > 0 {
                                let mut i = 0u32;
                                loop {
                                    let from = m.u32(m.u32(b.wrapping_add(0x58))?.wrapping_add(i.wrapping_mul(4)))?;
                                    let to = m.u32(a.wrapping_add(0x58))?;
                                    m.set_u32(to.wrapping_add(base.wrapping_add(i).wrapping_mul(4)), from)?;
                                    m.set_u32(from.wrapping_add(0x14), a)?;
                                    i = i.wrapping_add(1);
                                    if (i as i32) >= m.u32(b.wrapping_add(0x5c))? as i32 {
                                        break;
                                    }
                                }
                            }
                            // The amounts: the larger depth, the sums of the rest.
                            let (depth_a, depth_b) = (m.u32(a.wrapping_add(8))? as i32, m.u32(b.wrapping_add(8))? as i32);
                            m.set_u32(a.wrapping_add(8), depth_a.max(depth_b) as u32)?;
                            for offset in [0xc, 0x10, 0x18, 0x14] {
                                let sum = m.u32(a.wrapping_add(offset))?.wrapping_add(m.u32(b.wrapping_add(offset))?);
                                m.set_u32(a.wrapping_add(offset), sum)?;
                            }
                            // The eight-byte records (`+0x74`, `+0x78`, `+0x7c`).
                            let base = m.u32(a.wrapping_add(0x78))?;
                            let total = m.u32(b.wrapping_add(0x78))?.wrapping_add(base);
                            self.stage = Stage::Merge { a, b, step: 7 };
                            if let Some(op) = merge_reserve(m, a.wrapping_add(0x74), a.wrapping_add(0x7c), total, 8)? {
                                self.op = Some(op);
                            }
                        }
                        7 => {
                            let base = m.u32(a.wrapping_add(0x78))?;
                            let total = m.u32(b.wrapping_add(0x78))?.wrapping_add(base);
                            m.set_u32(a.wrapping_add(0x78), total)?;
                            if (m.u32(b.wrapping_add(0x78))? as i32) > 0 {
                                let mut i = 0u32;
                                loop {
                                    let from = m.u32(b.wrapping_add(0x74))?.wrapping_add(i.wrapping_mul(8));
                                    let (lo, hi) = (m.u32(from)?, m.u32(from.wrapping_add(4))?);
                                    let to = m.u32(a.wrapping_add(0x74))?.wrapping_add(base.wrapping_add(i).wrapping_mul(8));
                                    m.set_u32(to, lo)?;
                                    m.set_u32(to.wrapping_add(4), hi)?;
                                    i = i.wrapping_add(1);
                                    if (i as i32) >= m.u32(b.wrapping_add(0x78))? as i32 {
                                        break;
                                    }
                                }
                            }
                            // Island `b` leaves the world's array: the last takes its slot.
                            let array = m.u32(w.wrapping_add(8))?;
                            let n = m.u32(w.wrapping_add(0xc))?;
                            let last = m.u32(array.wrapping_add(n.wrapping_mul(4)).wrapping_sub(4))?;
                            let slot = m.u32(b.wrapping_add(0x24))?;
                            m.set_u32(array.wrapping_add(slot.wrapping_mul(4)), last)?;
                            let slot = m.u32(b.wrapping_add(0x24))?;
                            let array = m.u32(w.wrapping_add(8))?;
                            let moved = m.u32(array.wrapping_add(slot.wrapping_mul(4)))?;
                            m.set_u32(moved.wrapping_add(0x24), slot)?;
                            m.set_u32(w.wrapping_add(0xc), n.wrapping_sub(1))?;
                            // The collided byte and the overflow flag carry over.
                            let flag = m.u8(a.wrapping_add(0x28))? != 0 || m.u8(b.wrapping_add(0x28))? != 0;
                            m.set_u8(a.wrapping_add(0x28), u8::from(flag))?;
                            if m.u8(b.wrapping_add(0xae))? != 0 {
                                m.set_u8(a.wrapping_add(0xae), 1)?;
                            }
                            // `b` is destroyed through its table's first slot.
                            let table = m.u32(b)?;
                            let target = m.u32(table)?;
                            self.stage = self.after_merge;
                            return Ok(self.call(Want::new(Callee::Destroy).ecx(b).args(&[1]).at(target)));
                        }
                        _ => unreachable!("the merge has eight steps"),
                    }
                }
                // `0x30f800(world; scratch, entity)` and `0x30ca30(world; scratch, constraint)`.
                Stage::Remove { object } => {
                    let w = self.step_world;
                    let (list, count, cap) = if self.constraints { (0xfc, 0x100, 0x104) } else { (0xf0, 0xf4, 0xf8) };
                    if m.u8(w.wrapping_add(W_LOCK))? == 1 {
                        // Locked: the object joins the deferred list, grown by 4 first when full.
                        let full = m.u32(w.wrapping_add(cap))? & 0x7fff_ffff;
                        self.stage = Stage::RemoveQueue { object };
                        if m.u32(w.wrapping_add(count))? == full {
                            self.op = Some(ArrayOp::grow(w.wrapping_add(list), 4));
                        }
                    } else if self.constraints {
                        let first = m.u32(object.wrapping_add(0xc))?;
                        let mut island = m.u32(first.wrapping_add(0x44))?;
                        if m.u32(island.wrapping_add(0x24))? == u32::MAX {
                            let second = m.u32(object.wrapping_add(0x10))?;
                            island = m.u32(second.wrapping_add(0x44))?;
                        }
                        // `0x3182b0(world, constraint)`: the world's constraint listeners.
                        self.walk = Walk::ConstraintOut;
                        self.walk_arg = object;
                        self.after_walk = Stage::RemoveConstraint { island, object };
                        self.stage = Stage::ListenStart;
                    } else if (m.u32(w.wrapping_add(W_PENDING))? as i32) > 0 {
                        // The pending merges first (`0x30f6b0`), the pass this one interrupts kept.
                        self.saved_pass = Some(self.after_pass);
                        self.after_pass = Stage::RemoveEntity { object };
                        self.stage = Stage::Pending;
                    } else {
                        self.stage = Stage::RemoveEntity { object };
                    }
                }
                Stage::RemoveQueue { object } => {
                    let w = self.step_world;
                    let (list, count) = if self.constraints { (0xfc, 0x100) } else { (0xf0, 0xf4) };
                    let n = m.u32(w.wrapping_add(count))?;
                    let data = m.u32(w.wrapping_add(list))?;
                    m.set_u32(data.wrapping_add(n.wrapping_mul(4)), object)?;
                    m.set_u32(w.wrapping_add(count), n.wrapping_add(1))?;
                    let refs = m.u16(object.wrapping_add(6))?.wrapping_add(1);
                    m.set_u16(object.wrapping_add(6), refs)?;
                    m.set_u8(self.block.wrapping_add(FLAG_SLOT), 0)?;
                    self.stage = self.after_remove;
                }
                Stage::RemoveEntity { object } => {
                    if let Some(pass) = self.saved_pass.take() {
                        self.after_pass = pass;
                    }
                    self.stage = Stage::RemoveProxies { object };
                }
                // `0x30e140(world; entity)`: the proxies the broadphase has for the entity's body
                // (`+0x0c`, key `+0x1c`) go to the agent pass of its island, or, when the entity's
                // byte `+0x40` is set, through the pair manager's collector, whose islands each
                // run the agent pass for their own.
                Stage::RemoveProxies { object } => {
                    let w = self.step_world;
                    let array = frame(self.block).wrapping_add(REMOVE_ARRAY);
                    let allocator = m.u32(w.wrapping_add(0x234))?;
                    self.stage = Stage::RemoveQueried { object };
                    self.op = Some(ArrayOp::init(array, allocator, 8));
                }
                Stage::RemoveQueried { object } => {
                    let w = self.step_world;
                    let array = frame(self.block).wrapping_add(REMOVE_ARRAY);
                    self.stage = Stage::RemoveProxiesEnd { object };
                    if m.u32(object.wrapping_add(0xc))? != 0 {
                        let broadphase = m.u32(w.wrapping_add(W_BROADPHASE))?;
                        let table = m.u32(broadphase)?;
                        let target = m.u32(table.wrapping_add(0xc))?;
                        self.stage = Stage::RemoveCollected { object };
                        return Ok(self.call(Want::new(Callee::BroadphaseQuery).ecx(broadphase).args(&[object.wrapping_add(0x1c), array]).at(target)));
                    }
                }
                Stage::RemoveCollected { object } => {
                    let w = self.step_world;
                    let array = frame(self.block).wrapping_add(REMOVE_ARRAY);
                    let count = m.u32(array.wrapping_add(4))?;
                    self.stage = Stage::RemoveProxiesEnd { object };
                    if (count as i32) > 0 {
                        if m.u8(object.wrapping_add(0x40))? == 0 {
                            // The entity's own island hears of the proxies as removed.
                            let island = m.u32(object.wrapping_add(0x44))?;
                            let data = m.u32(array)?;
                            self.pass = Some(Pass::Agents(Agents::new(frame(self.block), island, 0, 0, data, count)));
                            self.agents_next = Stage::RemoveProxiesEnd { object };
                            self.stage = Stage::RemoveAgents;
                        } else {
                            // A collector on the stack takes what the manager finds.
                            let collector = frame(self.block).wrapping_add(REMOVE_COLLECTOR);
                            m.set_u32(collector, 0x0041_38f0)?;
                            m.set_u32(collector.wrapping_add(8), collector.wrapping_add(0x14))?;
                            m.set_u32(collector.wrapping_add(0xc), 0)?;
                            m.set_u32(collector.wrapping_add(0x10), 0x8000_0004)?;
                            m.set_u32(collector.wrapping_add(4), object.wrapping_add(0xc))?;
                            let manager = m.u32(w.wrapping_add(W_MANAGER))?;
                            m.set_u32(manager.wrapping_add(0x24), collector)?;
                            let filter = m.u32(w.wrapping_add(W_FILTER))?;
                            let filter = if filter == 0 { 0 } else { filter.wrapping_add(8) };
                            let data = m.u32(array)?;
                            let count = m.u32(array.wrapping_add(4))?;
                            self.stage = Stage::RemoveCollector { object };
                            return Ok(self.call(Want::new(Callee::PairUpdate).ecx(manager).args(&[0, 0, data, count, filter])));
                        }
                    }
                }
                Stage::RemoveCollector { object } => {
                    let w = self.step_world;
                    let collector = frame(self.block).wrapping_add(REMOVE_COLLECTOR);
                    let manager = m.u32(w.wrapping_add(W_MANAGER))?;
                    m.set_u32(manager.wrapping_add(0x24), manager.wrapping_add(0x100))?;
                    let n = m.u32(collector.wrapping_add(0xc))?;
                    self.stage = if (n as i32) > 0 { Stage::RemoveCollect { object, i: 0 } } else { Stage::RemoveCollectorFree { object } };
                }
                Stage::RemoveCollect { object, i } => {
                    let collector = frame(self.block).wrapping_add(REMOVE_COLLECTOR);
                    let data = m.u32(collector.wrapping_add(8))?;
                    let other = m.u32(data.wrapping_add(i.wrapping_mul(4)))?;
                    let removed = m.u32(other.wrapping_add(0x8c))?;
                    let removed_n = m.u32(other.wrapping_add(0x90))?;
                    self.pass = Some(Pass::Agents(Agents::new(frame(self.block), other, 0, 0, removed, removed_n)));
                    self.agents_next = Stage::RemoveCollectNext { object, i, other };
                    self.stage = Stage::RemoveAgents;
                }
                Stage::RemoveCollectNext { object, i, other } => {
                    let collector = frame(self.block).wrapping_add(REMOVE_COLLECTOR);
                    // The island's proxy list is empty again (the capacity word is read, unused).
                    m.u32(other.wrapping_add(0x94))?;
                    m.set_u32(other.wrapping_add(0x90), 0)?;
                    let n = m.u32(collector.wrapping_add(0xc))?;
                    let i = i.wrapping_add(1);
                    self.stage = if (i as i32) < n as i32 { Stage::RemoveCollect { object, i } } else { Stage::RemoveCollectorFree { object } };
                }
                // `0x30dc80` on the collector: its storage back to the LIFO unless it is the inline
                // buffer (the capacity's top bit), and the table word restored.
                Stage::RemoveCollectorFree { object } => {
                    let collector = frame(self.block).wrapping_add(REMOVE_COLLECTOR);
                    let capacity = m.u32(collector.wrapping_add(0x10))?;
                    self.stage = Stage::RemoveProxiesEnd { object };
                    if (capacity as i32) >= 0 {
                        let lifo = m.u32(crate::havok_passes::LIFO)?;
                        let vt = m.u32(lifo)?;
                        let target = m.u32(vt.wrapping_add(0x14))?;
                        let storage = m.u32(collector.wrapping_add(8))?;
                        m.set_u32(collector, 0x0041_387c)?;
                        return Ok(self.call(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, (capacity & 0x7fff_ffff).wrapping_shl(2), 0x12]).at(target)));
                    }
                    m.set_u32(collector, 0x0041_387c)?;
                }
                Stage::RemoveAgents => {
                    let Some(Pass::Agents(pass)) = self.pass.as_mut() else { unreachable!("the agent pass is made before it runs") };
                    match pass.advance(m, eax)? {
                        Step::Call(want) => return Ok(self.call(want)),
                        Step::Done => {
                            self.pass = None;
                            self.stage = self.agents_next;
                        }
                    }
                }
                Stage::RemoveProxiesEnd { object } => {
                    let array = frame(self.block).wrapping_add(REMOVE_ARRAY);
                    self.stage = Stage::RemoveWalk { object };
                    self.op = Some(ArrayOp::free(array, 8));
                }
                Stage::RemoveWalk { object } => {
                    // `0x3180f0(world, entity)`.
                    self.walk = Walk::EntityOut;
                    self.walk_arg = object;
                    self.after_walk = Stage::EntLists { object };
                    self.stage = Stage::ListenStart;
                }
                // `0x315c90(entity)`: the entity's own listeners, three lists (`+0x7c`, `+0x88`,
                // `+0x94`), the second and third through their embedded subobject.
                Stage::EntLists { object } => {
                    let last = m.u32(object.wrapping_add(0x80))?.wrapping_sub(1) as i32;
                    self.stage = if last < 0 { Stage::EntList2 { object } } else { Stage::EntList1 { object, i: last as u32 } };
                }
                Stage::EntList1 { object, i } => {
                    let list = m.u32(object.wrapping_add(0x7c))?;
                    let listener = m.u32(list.wrapping_add(i.wrapping_mul(4)))?;
                    self.stage = if (i as i32) > 0 { Stage::EntList1 { object, i: i - 1 } } else { Stage::EntList2 { object } };
                    if listener != 0 {
                        let table = m.u32(listener)?;
                        let target = m.u32(table.wrapping_add(8))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(listener).args(&[object]).at(target)));
                    }
                }
                Stage::EntList2 { object } => {
                    let count = m.u32(object.wrapping_add(0x8c))?;
                    self.stage = if (count as i32) <= 0 { Stage::EntList3 { object } } else { Stage::EntList2At { object, i: 0 } };
                }
                Stage::EntList2At { object, i } => {
                    let list = m.u32(object.wrapping_add(0x88))?;
                    let listener = m.u32(list.wrapping_add(i.wrapping_mul(4)))?;
                    self.stage = Stage::EntList2Next { object, i };
                    if listener != 0 {
                        let sub = listener.wrapping_add(8);
                        let table = m.u32(sub)?;
                        let target = m.u32(table.wrapping_add(8))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(sub).args(&[object]).at(target)));
                    }
                }
                Stage::EntList2Next { object, i } => {
                    let count = m.u32(object.wrapping_add(0x8c))?;
                    let i = i.wrapping_add(1);
                    self.stage = if (i as i32) < count as i32 { Stage::EntList2At { object, i } } else { Stage::EntList3 { object } };
                }
                Stage::EntList3 { object } => {
                    let count = m.u32(object.wrapping_add(0x98))?;
                    self.stage = if (count as i32) <= 0 { Stage::RemoveLeft { object } } else { Stage::EntList3At { object, i: 0 } };
                }
                Stage::EntList3At { object, i } => {
                    let list = m.u32(object.wrapping_add(0x94))?;
                    let listener = m.u32(list.wrapping_add(i.wrapping_mul(4)))?;
                    self.stage = Stage::EntList3Next { object, i };
                    if listener != 0 {
                        let sub = listener.wrapping_add(8);
                        let table = m.u32(sub)?;
                        let target = m.u32(table.wrapping_add(8))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(sub).args(&[object]).at(target)));
                    }
                }
                Stage::EntList3Next { object, i } => {
                    let count = m.u32(object.wrapping_add(0x98))?;
                    let i = i.wrapping_add(1);
                    self.stage = if (i as i32) < count as i32 { Stage::EntList3At { object, i } } else { Stage::RemoveLeft { object } };
                }
                Stage::RemoveLeft { object } => {
                    // `0x30e2c0(world; entity)`, then `0x316000(island; entity)` inline: the last
                    // entity of the island's array takes the entity's slot, and the entity is out.
                    let island = m.u32(object.wrapping_add(0x44))?;
                    m.set_u32(object.wrapping_add(8), 0)?;
                    let array = m.u32(island.wrapping_add(0x3c))?;
                    let n = m.u32(island.wrapping_add(0x40))?;
                    let last = m.u32(array.wrapping_add(n.wrapping_mul(4)).wrapping_sub(4))?;
                    let slot = m.u32(object.wrapping_add(0x58))?;
                    m.set_u32(array.wrapping_add(slot.wrapping_mul(4)), last)?;
                    let slot = m.u32(object.wrapping_add(0x58))?;
                    let array = m.u32(island.wrapping_add(0x3c))?;
                    let moved = m.u32(array.wrapping_add(slot.wrapping_mul(4)))?;
                    m.set_u32(moved.wrapping_add(0x58), slot)?;
                    m.set_u32(island.wrapping_add(0x40), n.wrapping_sub(1))?;
                    m.set_u32(object.wrapping_add(0x44), 0)?;
                    m.set_u32(object.wrapping_add(0x58), u32::MAX)?;
                    let body = m.u32(object.wrapping_add(0x3c))?;
                    let table = m.u32(island)?;
                    // The body's `vt[+0x14]` (`0x31aac0`, inline): the bytes the island gives up.
                    let bytes = entity_bytes(m, body)?;
                    self.stage = Stage::RemoveBytes { object, island, table, bytes };
                }
                Stage::RemoveBytes { object, island, table, bytes } => {
                    // The island's `vt[+0x10]` (`0x315fe0`, inline): its amount `+0x14` takes the bytes off.
                    let target = m.u32(table.wrapping_add(0x10))?;
                    assert_eq!(target, ISLAND_ADJUST, "physics.shell: an island's adjust virtual is {target:#x}, not {ISLAND_ADJUST:#x}");
                    let amount = m.u32(island.wrapping_add(0x14))?;
                    m.set_u32(island.wrapping_add(0x14), amount.wrapping_add(0u32.wrapping_sub(bytes)))?;
                    self.stage = Stage::RemoveAdjusted { object, island };
                }
                Stage::RemoveAdjusted { object, island } => {
                    m.set_u8(island.wrapping_add(0x28), 1)?;
                    self.stage = Stage::RemoveReleases { object };
                    // An island with no entity left that has a slot goes: the last of its array
                    // (active or inactive by its byte `+0x29`) takes the slot, and it is destroyed.
                    if m.u32(island.wrapping_add(0x24))? != u32::MAX && m.u32(island.wrapping_add(0x40))? == 0 {
                        let w = self.step_world;
                        let (list, count) = if m.u8(island.wrapping_add(0x29))? == 0 { (0x14, 0x18) } else { (0x08, 0x0c) };
                        let array = m.u32(w.wrapping_add(list))?;
                        let n = m.u32(w.wrapping_add(count))?;
                        let last = m.u32(array.wrapping_add(n.wrapping_mul(4)).wrapping_sub(4))?;
                        let slot = m.u32(island.wrapping_add(0x24))?;
                        m.set_u32(array.wrapping_add(slot.wrapping_mul(4)), last)?;
                        let slot = m.u32(island.wrapping_add(0x24))?;
                        let array = m.u32(w.wrapping_add(list))?;
                        let moved = m.u32(array.wrapping_add(slot.wrapping_mul(4)))?;
                        m.set_u32(moved.wrapping_add(0x24), slot)?;
                        m.set_u32(w.wrapping_add(count), n.wrapping_sub(1))?;
                        let table = m.u32(island)?;
                        let target = m.u32(table)?;
                        return Ok(self.call(Want::new(Callee::Destroy).ecx(island).args(&[1]).at(target)));
                    }
                }
                Stage::RemoveReleases { object } => {
                    // The world's releases (`+0x114`, count `+0x118`), the integrate phase's loop.
                    self.rel_after = Some(Stage::RemoveCount { object });
                    self.stage = Stage::IntReleaseList;
                }
                Stage::RemoveCount { object } => {
                    let refs = m.u16(object.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(object.wrapping_add(6), refs)?;
                    self.stage = Stage::RemoveDone;
                    if refs == 0 {
                        if pending_kept(m, object)? {
                            m.set_u16(object.wrapping_add(6), 1)?;
                        } else {
                            // The destructor is slot 0 of the object's table.
                            let table = m.u32(object)?;
                            let target = m.u32(table)?;
                            return Ok(self.call(Want::new(Callee::Destroy).ecx(object).args(&[1]).at(target)));
                        }
                    }
                }
                Stage::RemoveConstraint { island, object } => {
                    // The island's `vt[+4]` (`0x316060`), inline: the one island class's; another
                    // function in the slot is a named stop.
                    let table = m.u32(island)?;
                    let target = m.u32(table.wrapping_add(4))?;
                    assert_eq!(
                        target, ISLAND_CONSTRAINT_LEAVE,
                        "physics.shell: an island's constraint-leave virtual is {target:#x}, not {ISLAND_CONSTRAINT_LEAVE:#x}: no lifted fallback"
                    );
                    self.stage = Stage::RemoveDone;
                    let refs = island_constraint_leave(m, island, object)?;
                    if refs == 0 {
                        if pending_kept(m, object)? {
                            m.set_u16(object.wrapping_add(6), 1)?;
                        } else {
                            // The destructor is slot 0 of the object's table.
                            let table = m.u32(object)?;
                            let target = m.u32(table)?;
                            return Ok(self.call(Want::new(Callee::Destroy).ecx(object).args(&[1]).at(target)));
                        }
                    }
                }
                Stage::RemoveDone => {
                    m.set_u8(self.block.wrapping_add(FLAG_SLOT), 1)?;
                    self.stage = self.after_remove;
                }
                Stage::ReleaseCount { i } => {
                    let w = self.step_world;
                    let (list, _) = self.release_words();
                    let o = m.u32(m.u32(w.wrapping_add(list))?.wrapping_add(i.wrapping_mul(4)))?;
                    let refs = m.u16(o.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(o.wrapping_add(6), refs)?;
                    if refs == 0 {
                        self.stage = Stage::ReleaseKept { i, o };
                        // `0x279740(o)`, inline.
                        self.kept = pending_kept(m, o)?;
                    } else {
                        self.stage = Stage::ReleaseNext { i };
                    }
                }
                Stage::ReleaseKept { i, o } => {
                    self.stage = Stage::ReleaseNext { i };
                    if self.kept {
                        m.set_u16(o.wrapping_add(6), 1)?;
                        continue;
                    }
                    // The destructor is slot 0 of the object's table.
                    let table = m.u32(o)?;
                    let mut want = Want::new(Callee::Destroy).ecx(o).args(&[1]);
                    want.target = m.u32(table)?;
                    return Ok(self.call(want));
                }
                Stage::ReleaseNext { i } => {
                    let w = self.step_world;
                    let (_, count) = self.release_words();
                    let n = m.u32(w.wrapping_add(count))?;
                    let i = i.wrapping_add(1);
                    self.stage = if (i as i32) < n as i32 {
                        Stage::ReleaseObject { i }
                    } else {
                        m.set_u32(w.wrapping_add(count), 0)?;
                        self.after_pass
                    };
                }
                Stage::StepListeners => {
                    // `0x3187a0(world, step)`, inline.
                    havok_timer::record(m, TAG_COLLIDE_STEP)?;
                    self.walk = Walk::CollideStep;
                    self.after_walk = Stage::Integrate;
                    self.stage = Stage::ListenStart;
                }
                Stage::Integrate => {
                    // `0x30feba`: the collide phase returns into the wrapper,
                    // which enters the integrate phase `0x30fef0`.
                    let w = self.step_world;
                    havok_timer::record(m, TAG_EXIT)?;
                    havok_timer::record(m, TAG_INTEGRATE)?;
                    let step = self.block.wrapping_add(STEP_ARGS);
                    let (dt, rate) = (m.u32(step)?, m.u32(step.wrapping_add(4))?);
                    m.set_u32(w.wrapping_add(W_STEP), dt)?;
                    m.set_u32(w.wrapping_add(W_STEP + 4), rate)?;
                    step_terms(m, w, dt, rate, "integrate")?;
                    // `0x00175f40` is a bare `ret`.
                    self.stage = Stage::IntPending;
                    if m.u32(w.wrapping_add(W_PENDING))? as i32 > 0 {
                        self.after_pass = Stage::IntPending;
                        self.stage = Stage::Pending;
                    }
                }
                Stage::IntPending => {
                    let w = self.step_world;
                    self.stage = Stage::IntLoop;
                    if m.u32(w.wrapping_add(W_DEACTIVATE_FIRST))? != 0 {
                        self.stage = Stage::DeactFirst;
                    }
                }
                Stage::DeactFirst => {
                    // `0x30ce20`: the count, signed; the loop is skipped at 0 or below.
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_DEACTIVATE_FIRST))? as i32;
                    self.stage = if count <= 0 { Stage::IntLoop } else { Stage::DeactItem { i: 0 } };
                    if count <= 0 {
                        m.set_u32(w.wrapping_add(W_DEACTIVATE_FIRST), 0)?;
                    }
                }
                Stage::DeactItem { i } => {
                    let w = self.step_world;
                    let list = m.u32(w.wrapping_add(W_DEACTIVATE_LIST))?;
                    let item = m.u32(list.wrapping_add(i.wrapping_mul(4)))?;
                    let island = m.u32(item.wrapping_add(ENTITY_ISLAND))?;
                    self.stage = Stage::DeactRef { i };
                    if island != 0 && m.u8(island.wrapping_add(ISLAND_ACTIVE))? != 0 {
                        self.deact_island = island;
                        self.after_deact = Stage::DeactRef { i };
                        self.stage = Stage::Deactivate;
                    }
                }
                Stage::DeactRef { i } => {
                    // The list is read again: a deactivation's listener may have changed it.
                    let w = self.step_world;
                    let list = m.u32(w.wrapping_add(W_DEACTIVATE_LIST))?;
                    let item = m.u32(list.wrapping_add(i.wrapping_mul(4)))?;
                    let refs = m.u16(item.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(item.wrapping_add(6), refs)?;
                    self.stage = Stage::DeactNext { i };
                    if refs == 0 {
                        self.stage = Stage::DeactSpecial { i, item };
                        // `0x279740(item)`, inline.
                        self.kept = pending_kept(m, item)?;
                    }
                }
                Stage::DeactSpecial { i, item } => {
                    self.stage = Stage::DeactNext { i };
                    if self.kept {
                        m.set_u16(item.wrapping_add(6), 1)?;
                        continue;
                    }
                    // The destructor is slot 0 of the item's table.
                    let table = m.u32(item)?;
                    let target = m.u32(table)?;
                    return Ok(self.call(Want::new(Callee::Destroy).ecx(item).args(&[1]).at(target)));
                }
                Stage::DeactNext { i } => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_DEACTIVATE_FIRST))?;
                    let i = i.wrapping_add(1);
                    if (i as i32) < count as i32 {
                        self.stage = Stage::DeactItem { i };
                    } else {
                        m.set_u32(w.wrapping_add(W_DEACTIVATE_FIRST), 0)?;
                        self.stage = Stage::IntLoop;
                    }
                }
                Stage::Deactivate => {
                    // `0x30cc60(world, island)`: the inactive array `W+0x14` takes the island.
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_INACTIVE + 4))?;
                    let capacity = m.u32(w.wrapping_add(W_INACTIVE + 8))? & 0x7fff_ffff;
                    self.stage = Stage::DeactLink;
                    if count == capacity {
                        let array = w.wrapping_add(W_INACTIVE);
                        self.op = Some(ArrayOp::grow(array, 4));
                    }
                }
                Stage::DeactLink => {
                    let (w, island) = (self.step_world, self.deact_island);
                    let at = |off: u32| w.wrapping_add(off);
                    let data = m.u32(at(W_INACTIVE))?;
                    let n = m.u32(at(W_INACTIVE + 4))?;
                    m.set_u32(data.wrapping_add(n.wrapping_mul(4)), island)?;
                    let n = m.u32(at(W_INACTIVE + 4))?;
                    m.set_u32(at(W_INACTIVE + 4), n.wrapping_add(1))?;
                    // The last active island takes the slot the island leaves.
                    let active = m.u32(at(W_ISLANDS))?;
                    let live = m.u32(at(W_ISLAND_COUNT))?;
                    let last = m.u32(active.wrapping_add(live.wrapping_mul(4)).wrapping_sub(4))?;
                    let slot = m.u32(island.wrapping_add(ISLAND_INDEX))?;
                    m.set_u32(active.wrapping_add(slot.wrapping_mul(4)), last)?;
                    let slot = m.u32(island.wrapping_add(ISLAND_INDEX))?;
                    let active = m.u32(at(W_ISLANDS))?;
                    let moved = m.u32(active.wrapping_add(slot.wrapping_mul(4)))?;
                    m.set_u32(moved.wrapping_add(ISLAND_INDEX), slot)?;
                    let live = m.u32(at(W_ISLAND_COUNT))?;
                    m.set_u32(at(W_ISLAND_COUNT), live.wrapping_sub(1))?;
                    let inactive = m.u32(at(W_INACTIVE + 4))?;
                    m.set_u32(island.wrapping_add(ISLAND_INDEX), inactive.wrapping_sub(1))?;
                    m.set_u8(island.wrapping_add(ISLAND_ACTIVE), 0)?;
                    // `0x318620(world, island)`, inline.
                    let count = m.u32(at(W_DEACT_LISTENERS + 4))?.wrapping_sub(1) as i32;
                    self.stage = if count < 0 { Stage::DeactWorldCompact } else { Stage::DeactWorld { i: count } };
                }
                Stage::DeactWorld { i } => {
                    let (w, island) = (self.step_world, self.deact_island);
                    let array = m.u32(w.wrapping_add(W_DEACT_LISTENERS))?;
                    let listener = m.u32(array.wrapping_add((i as u32).wrapping_mul(4)))?;
                    self.stage = if i > 0 { Stage::DeactWorld { i: i - 1 } } else { Stage::DeactWorldCompact };
                    if listener != 0 {
                        // The listener's virtual at slot 2, with the island.
                        let table = m.u32(listener)?;
                        let target = m.u32(table.wrapping_add(8))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(listener).args(&[island]).at(target)));
                    }
                }
                Stage::DeactWorldCompact => {
                    let (w, island) = (self.step_world, self.deact_island);
                    compact_listeners(m, w, W_DEACT_LISTENERS, W_DEACT_LISTENERS + 4)?;
                    let entities = m.u32(island.wrapping_add(ISLAND_ENTITY_COUNT))? as i32;
                    self.stage = if entities <= 0 { self.after_deact } else { Stage::DeactEntity { b: 0 } };
                }
                Stage::DeactEntity { b } => {
                    let island = self.deact_island;
                    let array = m.u32(island.wrapping_add(ISLAND_ENTITIES))?;
                    let entity = m.u32(array.wrapping_add(b.wrapping_mul(4)))?;
                    self.deact_entity = entity;
                    let count = m.u32(entity.wrapping_add(ENTITY_LISTENERS + 4))?.wrapping_sub(1) as i32;
                    self.stage = if count < 0 { Stage::DeactEntityCompact { b } } else { Stage::DeactEntityListen { b, i: count } };
                }
                Stage::DeactEntityListen { b, i } => {
                    let (island, entity) = (self.deact_island, self.deact_entity);
                    let array = m.u32(entity.wrapping_add(ENTITY_LISTENERS))?;
                    let listener = m.u32(array.wrapping_add((i as u32).wrapping_mul(4)))?;
                    self.stage = if i > 0 { Stage::DeactEntityListen { b, i: i - 1 } } else { Stage::DeactEntityCompact { b } };
                    if listener != 0 {
                        // Slot 1, with the island's entity read again.
                        let entities = m.u32(island.wrapping_add(ISLAND_ENTITIES))?;
                        let arg = m.u32(entities.wrapping_add(b.wrapping_mul(4)))?;
                        let table = m.u32(listener)?;
                        let target = m.u32(table.wrapping_add(4))?;
                        return Ok(self.call(Want::new(Callee::Listener1).ecx(listener).args(&[arg]).at(target)));
                    }
                }
                Stage::DeactEntityCompact { b } => {
                    let (island, entity) = (self.deact_island, self.deact_entity);
                    compact_listeners(m, entity, ENTITY_LISTENERS, ENTITY_LISTENERS + 4)?;
                    let b = b.wrapping_add(1);
                    let entities = m.u32(island.wrapping_add(ISLAND_ENTITY_COUNT))?;
                    self.stage = if (b as i32) < entities as i32 { Stage::DeactEntity { b } } else { self.after_deact };
                }
                Stage::IntLoop => {
                    // The count is read once; the lock byte is held over the loop.
                    let w = self.step_world;
                    let last = m.u32(w.wrapping_add(W_ISLAND_COUNT))?.wrapping_sub(1) as i32;
                    m.set_u32(w.wrapping_add(W_DEACTIVATE_FIRST), 0)?;
                    m.set_u8(w.wrapping_add(W_LOCK), 1)?;
                    self.stage = if last < 0 { Stage::IntSplit } else { Stage::IntIsland { i: last as u32 } };
                }
                Stage::IntIsland { i } => {
                    // The flag and the array are read again for each island.
                    let w = self.step_world;
                    let test = m.u8(w.wrapping_add(W_DEACTIVATION))? != 0;
                    let islands = m.u32(w.wrapping_add(W_ISLANDS))?;
                    let island = m.u32(islands.wrapping_add(i.wrapping_mul(4)))?;
                    if !test {
                        self.stage = Stage::IntIntegrate { i, island };
                        continue;
                    }
                    self.stage = Stage::IntTest { i, island };
                }
                // `0x316b30(island; out, step)`: [`deactivation_test`]. Its out byte, a slot of the
                // phase's frame, is not stored; 1 deactivates the island instead of integrating it.
                Stage::IntTest { i, island } => {
                    let step = self.block.wrapping_add(STEP_ARGS);
                    if deactivation_test(m, island, step)? {
                        self.deact_island = island;
                        self.after_deact = Stage::IntListeners { i, island };
                        self.stage = Stage::Deactivate;
                    } else {
                        self.stage = Stage::IntIntegrate { i, island };
                    }
                }
                Stage::IntIntegrate { i, island } => {
                    let input = self.step_world.wrapping_add(W_INPUT);
                    self.stage = Stage::IntListeners { i, island };
                    // The island integrate, then `[island + 0x30] = 0` (not after a deactivation).
                    self.integrated = Some(island);
                    self.after_int = self.stage;
                    self.stage = Stage::IslandIntegrate { island, input };
                }
                // `0x316a20(island; input)`: each action at `I+0x4c` steps (`vt[+0x14]`), then an
                // island with no pairs steps its entities' motions from the last (`vt[+8]`, `vt[+4]`,
                // [`integrate_motion`]) and one with pairs runs the solver `0x31c100`. The timer
                // records of the first have no port.
                Stage::IslandIntegrate { island, input } => {
                    // The loop runs while its cursor differs from the end `count * 4` bytes on.
                    // The image builds no action class (havok-step.md, "Actions"): a held action is
                    // a named gap, and the island integrates without it.
                    let actions = m.u32(island.wrapping_add(island_integrate::ISLAND_ACTION_COUNT))?;
                    if actions.wrapping_mul(4) != 0 {
                        island_integrate::count(island_integrate::Fallback::Action);
                        logging::gap!(
                            (),
                            "physics.integrate: the island {:#x} holds {} actions, of which no class is ported: their vt[+0x14] is left out",
                            island,
                            actions
                        );
                    }
                    self.stage = Stage::IntegratePairs { island, input };
                }
                Stage::IntegratePairs { island, input } => {
                    let pairs = m.u32(island.wrapping_add(0x5c))?;
                    if pairs != 0 && !self.key_checked && m.u8(SOLVER_READY)? == 0 {
                        // `0x31c940`'s first test: the key check while the ready byte is clear,
                        // then the same stage again.
                        self.key_checked = true;
                        return Ok(self.call(Want::new(Callee::SolverKey)));
                    }
                    if pairs != 0 {
                        // `0x31c100(step, info, pairs, gravity, island, entities, n, constraints, m)`.
                        let w = m.u32(island.wrapping_add(0x20))?.wrapping_add(0xe0);
                        let args = island_solve::Args {
                            step: input.wrapping_add(0x10),
                            info: input.wrapping_add(0x20),
                            pairs: input.wrapping_add(0x50),
                            gravity: w,
                            island,
                            entities: m.u32(island.wrapping_add(0x3c))?,
                            entity_count: m.u32(island.wrapping_add(0x40))?,
                            constraints: m.u32(island.wrapping_add(0x58))?,
                            constraint_count: pairs,
                        };
                        solve_island(m, &args)?;
                        self.stage = self.after_int;
                        continue;
                    }
                    havok_timer::record(m, TAG_ISLAND_INTEGRATE)?;
                    let b = m.u32(island.wrapping_add(0x40))?.wrapping_sub(1);
                    if (b as i32) < 0 {
                        havok_timer::record(m, TAG_END)?;
                        self.stage = self.after_int;
                    } else {
                        self.stage = Stage::IntegrateEntity { island, input, b };
                    }
                }
                Stage::IntegrateEntity { island, input, b } => {
                    // The array, the motion and the world are read again for each entity.
                    let entities = m.u32(island.wrapping_add(0x3c))?;
                    let entity = m.u32(entities.wrapping_add(b.wrapping_mul(4)))?;
                    let gravity = m.u32(island.wrapping_add(0x20))?.wrapping_add(0xe0);
                    let motion = m.u32(entity.wrapping_add(0x3c))?;
                    integrate_motion(m, motion, input.wrapping_add(0x10), gravity)?;
                    self.stage = Stage::IntegrateNext { island, input, b };
                }
                Stage::IntegrateNext { island, input, b } => {
                    let b = b.wrapping_sub(1);
                    if (b as i32) < 0 {
                        havok_timer::record(m, TAG_END)?;
                        self.stage = self.after_int;
                    } else {
                        self.stage = Stage::IntegrateEntity { island, input, b };
                    }
                }
                Stage::IntListeners { i, island } => {
                    if let Some(integrated) = self.integrated.take() {
                        m.set_u8(integrated.wrapping_add(0x30), 0)?;
                    }
                    let w = self.step_world;
                    if m.u32(w.wrapping_add(W_ISLAND_LISTENER_WALK))? == 0 {
                        self.stage = Stage::IntNext { i };
                        continue;
                    }
                    // `0x318830(world, island, step)`, inline.
                    havok_timer::record(m, TAG_INTEGRATE_ISLAND)?;
                    self.walk = Walk::PhaseIsland;
                    self.walk_arg = island;
                    self.after_walk = Stage::IntListened { i };
                    self.stage = Stage::ListenStart;
                }
                Stage::IntListened { i } => {
                    havok_timer::record(m, TAG_END)?;
                    self.stage = Stage::IntNext { i };
                }
                Stage::IntNext { i } => {
                    self.stage = if i > 0 { Stage::IntIsland { i: i - 1 } } else { Stage::IntSplit };
                }
                Stage::IntSplit => {
                    let w = self.step_world;
                    self.stage = Stage::IntLocked;
                    if m.u8(w.wrapping_add(W_SPLIT))? != 0 {
                        // `0x30e720(world)`, inline ([`crate::havok_split`]).
                        self.pass = Some(Pass::Split(Split::new(self.block, w)));
                        self.stage = Stage::IntSplitting;
                    }
                }
                Stage::IntSplitting => {
                    let Some(Pass::Split(pass)) = self.pass.as_mut() else { unreachable!("the split pass is made before it runs") };
                    match pass.advance(m, eax)? {
                        Step::Call(want) => return Ok(self.call(want)),
                        Step::Done => {
                            self.pass = None;
                            self.stage = Stage::IntLocked;
                        }
                    }
                }
                Stage::IntLocked => {
                    // The lock byte clears before the removals run.
                    let w = self.step_world;
                    let removals = m.u32(w.wrapping_add(W_REMOVALS_COUNT))?;
                    m.set_u8(w.wrapping_add(W_LOCK), 0)?;
                    self.stage = Stage::IntRemovals;
                    if removals != 0 {
                        self.after_pass = Stage::IntRemovals;
                        self.constraints = false;
                        self.stage = Stage::Release;
                    }
                }
                Stage::IntRemovals => {
                    let w = self.step_world;
                    self.stage = Stage::IntReleaseList;
                    if m.u32(w.wrapping_add(W_CONSTRAINTS_COUNT))? != 0 {
                        self.after_pass = Stage::IntReleaseList;
                        self.constraints = true;
                        self.stage = Stage::Release;
                    }
                }
                Stage::IntReleaseList => {
                    // The entities to release, in list order.
                    let w = self.step_world;
                    self.stage = if m.u32(w.wrapping_add(W_RELEASES))? as i32 > 0 { Stage::IntRelease { k: 0 } } else { Stage::IntReleased };
                }
                Stage::IntRelease { k } => {
                    let w = self.step_world;
                    let list = m.u32(w.wrapping_add(W_RELEASE_LIST))?;
                    let entity = m.u32(list.wrapping_add(k.wrapping_mul(4)))?;
                    // `0x30d400(entity)`: the three arrays packed, the entity kept in a register.
                    self.stage = Stage::PackArray { k, entity, which: 0 };
                }
                Stage::PackArray { k, entity, which } => {
                    let Some(&offset) = PACKED_ARRAYS.get(which as usize) else {
                        self.stage = Stage::IntReleaseCount { k };
                        continue;
                    };
                    // The non-null words move to the front, from the first null.
                    let array = entity.wrapping_add(offset);
                    let n = m.u32(array.wrapping_add(4))? as i32;
                    let mut at = 0i32;
                    while at < n && m.u32(m.u32(array)?.wrapping_add((at as u32).wrapping_mul(4)))? != 0 {
                        at += 1;
                    }
                    let mut kept = at;
                    at = at.wrapping_add(1);
                    while at < n {
                        let data = m.u32(array)?;
                        let v = m.u32(data.wrapping_add((at as u32).wrapping_mul(4)))?;
                        if v != 0 {
                            m.set_u32(data.wrapping_add((kept as u32).wrapping_mul(4)), v)?;
                            kept = kept.wrapping_add(1);
                        }
                        at = at.wrapping_add(1);
                    }
                    let capacity = (m.u32(array.wrapping_add(8))? & 0x7fff_ffff) as i32;
                    if capacity >= kept {
                        m.set_u32(array.wrapping_add(4), kept as u32)?;
                        self.stage = Stage::PackArray { k, entity, which: which + 1 };
                        continue;
                    }
                    // The kept count passes the capacity: `0x2d9160(array, max(2 * capacity, kept), 4)`.
                    let twice = capacity.wrapping_add(capacity);
                    let wanted = if kept < twice { twice } else { kept };
                    self.stage = Stage::PackGrown { k, entity, which, kept: kept as u32 };
                    self.op = Some(ArrayOp::reserve(array, wanted as u32, 4));
                }
                Stage::PackGrown { k, entity, which, kept } => {
                    let array = entity.wrapping_add(PACKED_ARRAYS[which as usize]);
                    m.set_u32(array.wrapping_add(4), kept)?;
                    self.stage = Stage::PackArray { k, entity, which: which + 1 };
                }
                Stage::IntReleaseCount { k } => {
                    let w = self.step_world;
                    let list = m.u32(w.wrapping_add(W_RELEASE_LIST))?;
                    let entity = m.u32(list.wrapping_add(k.wrapping_mul(4)))?;
                    let refs = m.u16(entity.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(entity.wrapping_add(6), refs)?;
                    self.stage = Stage::IntReleaseNext { k };
                    if refs == 0 {
                        self.stage = Stage::IntSpecial { k, entity };
                        // `0x279740(entity)`, inline.
                        self.kept = pending_kept(m, entity)?;
                    }
                }
                Stage::IntSpecial { k, entity } => {
                    self.stage = Stage::IntReleaseNext { k };
                    if self.kept {
                        m.set_u16(entity.wrapping_add(6), 1)?;
                        continue;
                    }
                    // The destructor is slot 0 of the entity's table.
                    let table = m.u32(entity)?;
                    let target = m.u32(table)?;
                    return Ok(self.call(Want::new(Callee::Destroy).ecx(entity).args(&[1]).at(target)));
                }
                Stage::IntReleaseNext { k } => {
                    let w = self.step_world;
                    let count = m.u32(w.wrapping_add(W_RELEASES))?;
                    let k = k.wrapping_add(1);
                    self.stage = if (k as i32) < count as i32 { Stage::IntRelease { k } } else { Stage::IntReleased };
                }
                Stage::IntReleased => {
                    let w = self.step_world;
                    m.set_u32(w.wrapping_add(W_RELEASES), 0)?;
                    if let Some(next) = self.rel_after.take() {
                        self.stage = next;
                        continue;
                    }
                    // `0x318700(world, step)`, inline: the walk, then the post-step listener.
                    // Two records, the second only while the first left room.
                    havok_timer::record(m, TAG_EXIT)?;
                    havok_timer::record(m, TAG_INTEGRATE_STEP)?;
                    self.walk = Walk::PhaseStep;
                    self.after_walk = Stage::IntPostStep;
                    self.stage = Stage::ListenStart;
                }
                Stage::IntPostStep => {
                    // `0x30c180` returns `[world + 0xc0]`; a listener there gets `(world, step)`.
                    let w = self.step_world;
                    let post = m.u32(w.wrapping_add(W_POST_STEP))?;
                    self.stage = Stage::IntDone;
                    if post != 0 {
                        let table = m.u32(post)?;
                        let step = self.block.wrapping_add(STEP_ARGS);
                        let target = m.u32(table.wrapping_add(4))?;
                        return Ok(self.call(Want::new(Callee::Listener).ecx(post).args(&[w, step]).at(target)));
                    }
                }
                Stage::IntDone => {
                    havok_timer::record(m, TAG_END)?;
                    self.stage = Stage::Clear;
                }
                Stage::Clear => {
                    self.stage = Stage::ControlAfter;
                    let mut want = Want::new(Callee::Clear);
                    // The step's `|= 0x1f80` rides this call when no call came between.
                    want.mxcsr = Some(match self.edit.take() {
                        Some((and, or)) => (and & !MXCSR_FLAGS, or & !MXCSR_FLAGS),
                        None => (!MXCSR_FLAGS, 0),
                    });
                    return Ok(Next::Call(want));
                }
                Stage::ControlAfter => {
                    self.stage = if self.step_only { Stage::Finished } else { Stage::Overflow };
                    return Ok(Next::Call(Want::new(Callee::Control).args(&CONTROL_AFTER)));
                }
                Stage::Overflow => {
                    self.stage = Stage::Bodies;
                    return Ok(Next::Call(Want::new(Callee::Overflow)));
                }
                Stage::Bodies => {
                    self.stage = Stage::PressureAfter;
                    return Ok(Next::Call(Want::new(Callee::Bodies)));
                }
                Stage::PressureAfter => {
                    // `0x146bf0`, inline.
                    self.check = Some(crate::havok_pressure::Check::new());
                    self.after_check = Stage::Flush;
                    self.stage = Stage::Pressure;
                }
                Stage::Flush => {
                    // `0x1c3e1d`: a live monitor reads the step's records.
                    self.stage = Stage::Walk;
                    let timer = m.u32(MONITOR_TIMER)?;
                    if timer != 0 {
                        return Ok(self.call(Want::new(Callee::MonitorFlush).ecx(timer)));
                    }
                }
                Stage::Walk => {
                    self.world = m.u32(WORLD)?;
                    self.record = m.u32(STEP_RECORD)?;
                    let depth = m.u16(WALK_DEPTH)?;
                    m.set_u16(WALK_DEPTH, depth.wrapping_add(1))?;
                    m.set_u8(self.record.wrapping_add(0x18), 0)?;
                    let it = self.block.wrapping_add(ITERATOR);
                    m.write(it, &[0u8; 0x14])?;
                    m.set_u8(it, 1)?;
                    m.set_u32(it.wrapping_add(4), u32::MAX)?;
                    m.set_u32(it.wrapping_add(8), u32::MAX)?;
                    m.set_u32(it.wrapping_add(0xc), self.world)?;
                    self.stage = Stage::Visit;
                }
                Stage::Visit => {
                    let it = self.block.wrapping_add(ITERATOR);
                    let island = m.u32(it.wrapping_add(4))? as i32;
                    if entity_iterator::advance(&mut BodyCursor { m, it }, island)?.is_none() {
                        self.stage = Stage::WalkDone;
                        continue;
                    }
                    let second = m.u8(it.wrapping_add(1))? != 0;
                    let index = m.u32(it.wrapping_add(4))?;
                    let slot = m.u32(it.wrapping_add(8))?;
                    let world = m.u32(it.wrapping_add(0xc))?;
                    let bodies = m.u32(world.wrapping_add(if second { 0x14 } else { 8 }))?;
                    let body = m.u32(bodies.wrapping_add(index.wrapping_mul(4)))?;
                    let entities = m.u32(body.wrapping_add(0x3c))?;
                    let entity = m.u32(entities.wrapping_add(slot.wrapping_mul(4)))?;
                    return Ok(Next::Call(Want::new(Callee::Sync).ecx(entity)));
                }
                Stage::WalkDone => {
                    let depth = m.u16(WALK_DEPTH)?;
                    m.set_u16(WALK_DEPTH, depth.wrapping_sub(1))?;
                    // The first test uses the record loaded before the walk.
                    self.stage = self.pending(m)?;
                }
                Stage::Entry => {
                    let record = self.record;
                    let cursor = m.u32(record.wrapping_add(0x14))?.wrapping_add(1);
                    let list = m.u32(record.wrapping_add(8))?;
                    m.set_u32(record.wrapping_add(0x14), cursor)?;
                    let entry = m.u32(list.wrapping_add(cursor.wrapping_mul(4)))?;
                    let refs = m.u16(entry.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(entry.wrapping_add(6), refs)?;
                    if refs == 0 {
                        self.stage = Stage::Special { entry };
                        // `0x279740(entry)`, inline.
                        self.kept = pending_kept(m, entry)?;
                    } else {
                        self.stage = Stage::Flag { entry };
                    }
                }
                Stage::Special { entry } => {
                    self.stage = Stage::Flag { entry };
                    if self.kept {
                        m.set_u16(entry.wrapping_add(6), 1)?;
                        continue;
                    }
                    // The destructor is slot 0 of the entry's table.
                    let table = m.u32(entry)?;
                    let mut want = Want::new(Callee::Destroy).ecx(entry).args(&[1]);
                    want.target = m.u32(table)?;
                    return Ok(Next::Call(want));
                }
                Stage::Flag { entry } => {
                    // `0x30bc40(entry, &byte)`, inline: the byte is the entry's component's
                    // `+0x29`, or 0 when the entry has none (`+0x44`).
                    let slot = self.block.wrapping_add(FLAG_SLOT);
                    let component = m.u32(entry.wrapping_add(0x44))?;
                    let byte = if component == 0 { 0 } else { m.u8(component.wrapping_add(0x29))? };
                    m.set_u8(slot, byte)?;
                    self.stage = Stage::Judge { entry };
                }
                Stage::Judge { entry } => {
                    self.stage = Stage::Test;
                    if m.u8(self.block.wrapping_add(FLAG_SLOT))? == 0 {
                        return Ok(Next::Call(Want::new(Callee::Sync).ecx(entry)));
                    }
                }
                Stage::Test => {
                    self.record = m.u32(STEP_RECORD)?;
                    self.stage = self.pending(m)?;
                }
                // `0x278300` (`edi` = the record): the entries the loop left have their counts fall as
                // in the loop, then the cursor and count reset.
                Stage::Tail { record } => {
                    let cursor = m.u32(record.wrapping_add(0x14))?;
                    let count = m.u32(record.wrapping_add(0xc))?;
                    self.stage = if (cursor.wrapping_add(1) as i32) < count as i32 { Stage::TailEntry { record } } else { Stage::TailEnd { record } };
                }
                Stage::TailEntry { record } => {
                    let cursor = m.u32(record.wrapping_add(0x14))?.wrapping_add(1);
                    let list = m.u32(record.wrapping_add(8))?;
                    m.set_u32(record.wrapping_add(0x14), cursor)?;
                    let entry = m.u32(list.wrapping_add(cursor.wrapping_mul(4)))?;
                    let refs = m.u16(entry.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(entry.wrapping_add(6), refs)?;
                    self.stage = Stage::TailNext { record };
                    if refs == 0 {
                        if pending_kept(m, entry)? {
                            m.set_u16(entry.wrapping_add(6), 1)?;
                        } else {
                            // The destructor is slot 0 of the entry's table.
                            let table = m.u32(entry)?;
                            let target = m.u32(table)?;
                            return Ok(self.call(Want::new(Callee::Destroy).ecx(entry).args(&[1]).at(target)));
                        }
                    }
                }
                Stage::TailNext { record } => {
                    let cursor = m.u32(record.wrapping_add(0x14))?;
                    let count = m.u32(record.wrapping_add(0xc))?;
                    self.stage = if (cursor.wrapping_add(1) as i32) < count as i32 { Stage::TailEntry { record } } else { Stage::TailEnd { record } };
                }
                Stage::TailEnd { record } => {
                    m.set_u32(record.wrapping_add(0x14), u32::MAX)?;
                    m.set_u32(record.wrapping_add(0xc), 0)?;
                    self.stage = Stage::Finished;
                }
                Stage::Finished => return Ok(Next::Done),
            }
        }
    }

    /// A call, carrying the MXCSR edit the step owes its first one.
    fn call(&mut self, mut want: Want) -> Next {
        if want.mxcsr.is_none() {
            want.mxcsr = self.edit.take();
        }
        Next::Call(want)
    }

    /// The removal pass in progress's list and count offsets in the world.
    fn release_words(&self) -> (u32, u32) {
        if self.constraints { (W_CONSTRAINTS, W_CONSTRAINTS_COUNT) } else { (W_REMOVALS, W_REMOVALS_COUNT) }
    }

    /// The listener array's and count's offsets in the world for the walk
    /// in progress.
    fn walk_words(&self) -> (u32, u32) {
        match self.walk {
            Walk::CollideIsland => (W_ISLAND_LISTENER_LIST, W_ISLAND_LISTENERS),
            Walk::CollideStep => (W_STEP_LISTENER_LIST, W_STEP_LISTENER_COUNT),
            Walk::PhaseIsland => (W_PHASE_ISLAND_LIST, W_ISLAND_LISTENER_WALK),
            Walk::PhaseStep => (W_PHASE_STEP_LIST, W_PHASE_STEP_COUNT),
            Walk::EntityOut => (0x48, 0x4c),
            Walk::ConstraintOut => (0x60, 0x64),
        }
    }

    /// `0x30fe31`: the island count is read again after every island.
    fn next_island(&self, m: &dyn GuestMemory, i: u32) -> Result<Stage, MemFault> {
        let i = i.wrapping_add(1);
        let count = m.u32(self.step_world.wrapping_add(W_ISLAND_COUNT))?;
        Ok(if (i as i32) < count as i32 { Stage::IslandCall { i } } else { Stage::AfterIslands })
    }

    /// The loop's test: another entry while the cursor, advanced, is below
    /// the count (both signed), else the tail.
    fn pending(&self, m: &dyn GuestMemory) -> Result<Stage, MemFault> {
        let cursor = m.u32(self.record.wrapping_add(0x14))?;
        let count = m.u32(self.record.wrapping_add(0xc))?;
        Ok(if (cursor.wrapping_add(1) as i32) < count as i32 { Stage::Entry } else { Stage::Tail { record: self.record } })
    }
}

/// The world words the collide phase reads and writes
/// (docs/engine/sim-havok/havok-collide.md).
/// The island's world pointer, and the world's adaptive-step byte.
const W_ISLAND_WORLD: u32 = 0x20;
const W_ADAPTIVE: u32 = 0x23e;
const W_ISLANDS: u32 = 0x08;
const W_ISLAND_COUNT: u32 = 0x0c;
const W_PENDING: u32 = 0x24;
const W_ISLAND_LISTENERS: u32 = 0xac;
const W_ISLAND_LISTENER_LIST: u32 = 0xa8;
const W_STEP_LISTENER_LIST: u32 = 0x90;
const W_STEP_LISTENER_COUNT: u32 = 0x94;
const W_BROADPHASE: u32 = 0xc4;
const W_INPUT_SOURCE: u32 = 0xcc;
const W_PAIRS: u32 = 0x20;
const W_REMOVALS: u32 = 0xf0;
const W_REMOVALS_COUNT: u32 = 0xf4;
const W_CONSTRAINTS: u32 = 0xfc;
const W_CONSTRAINTS_COUNT: u32 = 0x100;
const W_LOCK: u32 = 0x12c;
/// The pair manager and the filter, and where a removal's locals sit in the passes' frame: the
/// array the broadphase fills and the collector (`0x24` bytes with its inline buffer).
const W_MANAGER: u32 = 0x138;
const W_FILTER: u32 = 0xd0;
const REMOVE_ARRAY: u32 = 0x80;
/// Where a destroy's removals keep their event: the `esp` of those calls, in the frame past the record array.
const DESTROY_ESP: u32 = 0xc0;
const REMOVE_COLLECTOR: u32 = 0xa0;
const W_COLLIDING: u32 = 0x12d;
const W_INPUT: u32 = 0x140;
const W_STEP: u32 = 0x150;
const W_SCALED_DT: u32 = 0x170;
const W_SCALED_RATE: u32 = 0x174;
const W_ITERATIONS: u32 = 0x17c;
const W_SCALE: u32 = 0x180;
const W_SCALED_DT_COPY: u32 = 0x198;
const W_SCALED_RATE_COPY: u32 = 0x19c;
const W_ITERATION_DT: u32 = 0x1a0;
const W_RATE_TERM: u32 = 0x1a4;
/// The integrate phase's words: the islands to deactivate first, the
/// per-island listener count, the deactivation and split flags, the
/// entities to release and their list.
const W_DEACTIVATE_FIRST: u32 = 0x10c;
/// The islands to deactivate first: their list, the inactive islands'
/// array (data, count, capacity) and the deactivation listeners (data,
/// count). An item's island, an island's index, active byte, entity array
/// and entity count, and an entity's listeners (data, count) and the three
/// arrays a release packs.
const W_DEACTIVATE_LIST: u32 = 0x108;
const W_INACTIVE: u32 = 0x14;
const W_DEACT_LISTENERS: u32 = 0x78;
const ENTITY_ISLAND: u32 = 0x44;
const ISLAND_INDEX: u32 = 0x24;
const ISLAND_ACTIVE: u32 = 0x29;
const ISLAND_ENTITIES: u32 = 0x3c;
const ISLAND_ENTITY_COUNT: u32 = 0x40;
const ENTITY_LISTENERS: u32 = 0x70;
const PACKED_ARRAYS: [u32; 3] = [0x7c, 0x88, 0x94];
const W_ISLAND_LISTENER_WALK: u32 = 0xa0;
const W_PHASE_ISLAND_LIST: u32 = 0x9c;
const W_PHASE_STEP_LIST: u32 = 0x84;
const W_PHASE_STEP_COUNT: u32 = 0x88;
/// The post-step listener, which `0x30c180` returns.
const W_POST_STEP: u32 = 0xc0;
const W_DEACTIVATION: u32 = 0x23d;
const W_SPLIT: u32 = 0x23c;
const W_RELEASES: u32 = 0x118;
const W_RELEASE_LIST: u32 = 0x114;
/// The step functions' timer stream ([`havok_timer`]): open while `head < end`.
pub const STREAM_HEAD: u32 = havok_timer::HEAD;
pub const STREAM_END: u32 = havok_timer::END;
// The timer records' tags (names in the image): the collide phase `0x30fcb0`, the integrate
// phase `0x30fef0`, the island integrate `0x316a20` and the island solve `0x31c100`.
const TAG_COLLIDE: u32 = 0x0041_3924;
const TAG_COLLIDE_ISLAND: u32 = 0x0041_390c;
const TAG_COLLIDE_STEP: u32 = 0x0041_38fc;
const TAG_INTEGRATE: u32 = 0x0041_3960;
const TAG_INTEGRATE_ISLAND: u32 = 0x0041_394c;
const TAG_INTEGRATE_STEP: u32 = 0x0041_3938;
const TAG_ISLAND_INTEGRATE: u32 = 0x0041_4fb8;
const TAG_SOLVE: u32 = 0x0041_53f4;
/// A timed section's end, and a phase's exit.
const TAG_END: u32 = 0x0041_22b4;
const TAG_EXIT: u32 = 0x0041_29fc;
/// The x87 control word `_controlfp(0x9001f, 0x8001f)` leaves: 53-bit
/// precision, round to nearest, every exception masked.
pub const X87_CONTROL: u16 = 0x027f;

/// An overflow mark's words: the subject, the use at its open, and the use's pools.
#[derive(Clone, Copy)]
struct Mark {
    subject: u32,
    used: u32,
}

/// `0x278e60` and `0x278e80`'s words, around an island's collide.
const ISLAND_MARK: Mark = Mark { subject: 0x0055_e508, used: 0x0055_e504 };
/// `0x278eb0` and `0x278ed0`'s words, around a pending merge.
const PENDING_MARK: Mark = Mark { subject: 0x0055_e50c, used: 0x0055_e500 };
/// The flag a changed use sets, with the subject's byte `+0xae`.
const OVERFLOW_FLAG: u32 = 0x0055_e4fc;
/// The two pools `0x147090` (`havok_get_overflow_memory_usage`) sums: the borrowed block's and the overflow object's.
const OVERFLOW_POOLS: [u32; 2] = [l::BORROWED_POOL, l::OVERFLOW_POOL];

/// `0x147090`: the sum, over both pools, of the words at `base + bytes - 4 - 8 * k` for `k` below
/// the pool's count (a missing pool, or a count that is not positive, adds 0).
fn overflow_used(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let mut sum = 0u32;
    for pool in OVERFLOW_POOLS {
        let pool = m.u32(pool)?;
        if pool == 0 {
            continue;
        }
        let count = m.u32(pool.wrapping_add(l::DIR_COUNT))? as i32;
        if count <= 0 {
            continue;
        }
        let base = m.u32(pool.wrapping_add(l::DIR_BASE))?;
        let bytes = m.u32(pool.wrapping_add(l::DIR_BYTES))?;
        let mut at = bytes.wrapping_add(base).wrapping_sub(4);
        for _ in 0..count {
            sum = sum.wrapping_add(m.u32(at)?);
            at = at.wrapping_sub(8);
        }
    }
    Ok(sum)
}

/// `0x278e60` and `0x278eb0`: the subject and the use now are stored.
fn overflow_open(m: &mut dyn GuestMemory, mark: Mark, subject: u32) -> Result<(), MemFault> {
    m.set_u32(mark.subject, subject)?;
    let used = overflow_used(m)?;
    m.set_u32(mark.used, used)
}

/// `0x278e80` and `0x278ed0`: the subject word clears; when the use is not what the open stored,
/// the subject's byte `+0xae` and the flag are set.
fn overflow_close(m: &mut dyn GuestMemory, mark: Mark, subject: u32) -> Result<(), MemFault> {
    m.set_u32(mark.subject, 0)?;
    if overflow_used(m)? != m.u32(mark.used)? {
        m.set_u8(subject.wrapping_add(0xae), 1)?;
        m.set_u8(OVERFLOW_FLAG, 1)?;
    }
    Ok(())
}

/// The guest's words, for the journals of the step's kernels (the solve, the motions, the
/// deactivators) and the memory system ([`memory`]).
struct GuestWords<'a>(&'a dyn GuestMemory);

impl sim_havok::mem::Words for GuestWords<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// `0x31c100`, the island solve, is `sim_havok::island_solve`: run on a journal over the guest's
/// words, then its words stored. The float state is the step's (every exception masked, round to
/// nearest, [`X87_CONTROL`]). The model answers the classes and shapes retail's solve meets in the
/// game; one it declines (an unported motion or constraint class, an island past its buffer, a
/// non-finite operand) has no lifted entry to go to, and is a named stop with the reason. With
/// the timer stream open the solve's one record `{0x4153f4, (f32) [island + 0x18]}`
/// (`0x31c3e7`; the solve does not change the count before it) is written first.
fn solve_island(m: &mut dyn GuestMemory, args: &island_solve::Args) -> Result<(), MemFault> {
    let impulses = m.u32(args.island.wrapping_add(island_solve::ISLAND_IMPULSES))?;
    havok_timer::value(m, TAG_SOLVE, ((impulses as i32) as f32).to_bits())?;
    let writes = {
        let words = GuestWords(&*m);
        let mut journal = sim_havok::mem::Journal::new(&words);
        let fpu = STEP_FPU;
        // The shell is the solve's only caller, so it counts each island for `havok.islands`
        // (`solved`, `fallbacks`); without the counts every island reads 0 there.
        match island_solve::solve(&mut journal, args, fpu) {
            Ok(_) => {
                island_solve::count_solved();
                journal.finish()
            }
            // A named gap: the journal holds the solve's writes until `finish`, so a decline
            // leaves the guest's words untouched and the island is left unsolved this step.
            Err(reason) => {
                island_solve::count(reason);
                // Taken once, here: `gap!` formats its arguments twice (the dedupe key, then the
                // log line), and `take_detail` clears the text it hands out.
                let detail = island_solve::take_detail();
                logging::gap!(
                    std::collections::BTreeMap::new(),
                    "physics.solve: the island solve declined ({}: {}): 0x31c100 has no lifted fallback, the island {:#x} is left unsolved",
                    reason.name(),
                    detail,
                    args.island
                )
            }
        }
    };
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(())
}

/// The float state the step's kernels run under: every exception masked, round to nearest, the
/// x87 at [`X87_CONTROL`] (`_controlfp(0x9001f, 0x8001f)` before the step).
const STEP_FPU: sim_havok::jacobian::Fpu = sim_havok::jacobian::Fpu { mxcsr: MXCSR_MASKS, control: X87_CONTROL };

/// One entity's unconstrained virtuals in the island integrate `0x316a20`: the motion's `vt[+8]`
/// (the pending forces, `(step, gravity)`, `ret 8`) then its `vt[+4]` (the pose, `(step)`,
/// `ret 4`), as `sim_havok::motion_solve::forces` and `pose` for the [`FreeClass`] the two slots
/// name: the sphere types' `0x319cd0` and `0x319f70`, the box types' `0x31b1c0` and `0x31b060`,
/// the keyframed `0x24dc50` (a bare return) and `0x3195d0`, the fixed `0x24dc50` and `0x72c70`
/// (both bare returns). The kernels make the virtuals' float operations in their order
/// (`the_unconstrained_motion_virtuals_match_the_lifted_virtuals`); they run on a journal over the
/// guest's words, then the words are stored. A pair of slots no class has, or a motion the kernels
/// decline (a word they cannot read, a non-finite float the x87 code would load), is a named gap:
/// the journal is dropped, so that entity's step is left out, and no lifted virtual runs in its
/// place. The kernels raise their SSE flags in their own MXCSR copy, not the guest's.
fn integrate_motion(m: &mut dyn GuestMemory, motion: u32, step: u32, gravity: u32) -> Result<(), MemFault> {
    use island_integrate::Fallback as Decline;
    // `mov eax, [ecx]; call [eax + 8]`: the table and its slots are read as the guest reads them.
    let table = m.u32(motion)?;
    let forces_at = m.u32(table.wrapping_add(island_integrate::MOTION_FORCES_SLOT))?;
    let pose_at = m.u32(table.wrapping_add(island_integrate::MOTION_POSE_SLOT))?;
    let writes = {
        let words = GuestWords(&*m);
        let mut journal = sim_havok::mem::Journal::new(&words);
        let stepped = match FreeClass::of(forces_at, pose_at) {
            None => Err(("an unported class", Decline::Motion)),
            Some(class) => motion_solve::forces(&mut journal, class, motion, step, gravity, STEP_FPU)
                .and_then(|()| motion_solve::pose(&mut journal, class, motion, step, STEP_FPU))
                .map_err(|f| (f.name(), if f == island_solve::Fallback::Float { Decline::Float } else { Decline::Memory })),
        };
        match stepped {
            Ok(()) => journal.finish(),
            Err((reason, counted)) => {
                island_integrate::count(counted);
                logging::gap!(
                    std::collections::BTreeMap::new(),
                    "physics.integrate: the motion {:#x} (vt[+8] {:#x}, vt[+4] {:#x}) declined ({}): its forces and pose are left out",
                    motion,
                    forces_at,
                    pose_at,
                    reason
                )
            }
        }
    };
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(())
}

/// The deactivation test `0x316b30(island; out, step)`: `sim_havok::deactivation::test`, the
/// island's two times advanced by `dt`, the two period compares and, on the period that fired,
/// each entity's deactivator at `entity+0x54` through its slot `+0x14` or `+0x18` (the
/// never-resting `0x3192a0`, Havok's `0x3144b0` and `0x314580`, Halo's `0x1d1870` and `0x1d18c0`
/// over its object check `0x1d1910`), in the guest's float operations
/// (`the_deactivation_test_matches_the_lifted_test`). Whether the island deactivates; the out byte
/// is the phase's dead stack slot and is not stored. Infinities and NaNs compute as on the machine
/// (every exception masked): a fresh deactivator's `FLT_MAX` reference squares to an infinite
/// distance, so its first check is awake and moves the references. A deactivator no class covers
/// or a word the kernel cannot read is a named gap, logged once per reason: nothing is written,
/// the island stays awake and integrates this step, and no lifted virtual runs in its place.
fn deactivation_test(m: &mut dyn GuestMemory, island: u32, step: u32) -> Result<bool, MemFault> {
    let (deactivates, writes) = {
        let words = GuestWords(&*m);
        let mut journal = sim_havok::mem::Journal::new(&words);
        match deactivation::test(&mut journal, island, None, step, STEP_FPU) {
            Ok(out) => (out, journal.finish()),
            // Logged once per reason, not per island (the rest are counted in
            // `deactivation::fallbacks`, the agent API's `havok.islands`).
            Err(reason) => {
                deactivation::count(reason);
                logging::gap!(
                    (false, std::collections::BTreeMap::new()),
                    key: format_args!("physics.deactivation {}", reason.name()),
                    "physics.deactivation: the deactivation test declined ({}): the island {:#x} is left awake",
                    reason.name(),
                    island
                )
            }
        }
    };
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(deactivates)
}

/// `0x279740(object)`: whether an object whose count fell to 0 is kept: its address, signed, is
/// from `0x80061000` up to that plus `[0x54771c]` when `[0x5476f8]` is set (else to `0x80061000`).
pub(crate) fn pending_kept(m: &dyn GuestMemory, object: u32) -> Result<bool, MemFault> {
    const LOW: u32 = 0x8006_1000;
    if (object as i32) < LOW as i32 {
        return Ok(false);
    }
    let span = if m.u8(0x0054_76f8)? != 0 { m.u32(0x0054_771c)? } else { 0 };
    Ok(object as i32 <= LOW.wrapping_add(span) as i32)
}

/// `0x30cd50`'s store: `entity` at the array's count, the count up one.
fn append_deferred(m: &mut dyn GuestMemory, array: u32, entity: u32) -> Result<(), MemFault> {
    let count = m.u32(array.wrapping_add(4))?;
    let data = m.u32(array)?;
    m.set_u32(data.wrapping_add(count.wrapping_mul(4)), entity)?;
    let count = m.u32(array.wrapping_add(4))?;
    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))
}

/// The array `array` (`+0` data, `+4` count) with its capacity word at `capacity` grows to hold
/// `total`: `0x2d9160(array, max(2 * capacity, total), size)` when the capacity (signed, top bit
/// off) is short.
fn merge_reserve(m: &dyn GuestMemory, array: u32, capacity: u32, total: u32, size: u32) -> Result<Option<ArrayOp>, MemFault> {
    let cap = (m.u32(capacity)? & 0x7fff_ffff) as i32;
    if cap >= total as i32 {
        return Ok(None);
    }
    let twice = cap.wrapping_add(cap);
    let wanted = if (total as i32) < twice { twice } else { total as i32 };
    Ok(Some(ArrayOp::reserve(array, wanted as u32, size)))
}

/// `0x0030fce2..0x0030fd76`: the step copy, the input copy and the four
/// step terms, in retail's order of loads and stores. The x87 runs at
/// [`X87_CONTROL`]: each operand is a binary32 widened to binary64 (or an
/// integer), each product is rounded to 53 bits, and each term is stored
/// as binary32, as retail's `fld`, `fmul`, `fild` and `fstp m32` do.
/// `step` holds `{dt, 1 / dt}`.
fn collide_terms(m: &mut dyn GuestMemory, w: u32, step: u32) -> Result<(), MemFault> {
    let at = |off: u32| w.wrapping_add(off);
    let source = m.u32(at(W_INPUT_SOURCE))?;
    let dt = m.u32(step)?;
    let rate = m.u32(step.wrapping_add(4))?;
    m.set_u32(at(W_STEP), dt)?;
    m.set_u32(at(W_STEP + 4), rate)?;
    for i in 0..3 {
        let v = m.u32(source.wrapping_add(4 * i))?;
        m.set_u32(at(W_INPUT + 4 * i), v)?;
    }
    let v = m.u32(source.wrapping_add(0xc))?;
    m.set_u32(at(W_INPUT + 0xc), v)?;
    step_terms(m, w, dt, rate, "collide")
}

/// The four step terms, `0x0030fd2c..` in the collide phase and
/// `0x0030ff37..` in the integrate phase: the same x87 chain on the
/// world's scale and iteration count.
fn step_terms(m: &mut dyn GuestMemory, w: u32, dt: u32, rate: u32, phase: &str) -> Result<(), MemFault> {
    let at = |off: u32| w.wrapping_add(off);
    let mut x = sim_havok::fp::X87::new(X87_CONTROL);
    let wide = |bits: u32| f64::from(f32::from_bits(bits)).to_bits();
    let mut mul = |a: u64, b: u64| -> u32 {
        let r = x.mul(a, b).unwrap_or_else(|| panic!("physics.step: an x87 fault in a {phase} term ({a:#x} * {b:#x})"));
        (f64::from_bits(r) as f32).to_bits()
    };
    let scale = m.u32(at(W_SCALE))?;
    let iterations = f64::from(m.u32(at(W_ITERATIONS))? as i32).to_bits();
    let scaled_dt = mul(wide(dt), wide(scale));
    m.set_u32(at(W_SCALED_DT), scaled_dt)?;
    let scaled_rate = mul(iterations, wide(rate));
    m.set_u32(at(W_SCALED_RATE), scaled_rate)?;
    m.set_u32(at(W_SCALED_DT_COPY), scaled_dt)?;
    m.set_u32(at(W_SCALED_RATE_COPY), scaled_rate)?;
    let iteration_dt = mul(iterations, wide(scaled_dt));
    m.set_u32(at(W_ITERATION_DT), iteration_dt)?;
    let rate_term = mul(wide(scale), wide(scaled_rate));
    m.set_u32(at(W_RATE_TERM), rate_term)?;
    Ok(())
}

/// The listener walks' tail (`0x3188fe`, `0x3187cb`): from the last index
/// down, each null entry leaves the array and the entries after it shift
/// down one, the count read again after every shift.
fn compact_listeners(m: &mut dyn GuestMemory, w: u32, list: u32, count: u32) -> Result<(), MemFault> {
    let mut at = m.u32(w.wrapping_add(count))?.wrapping_sub(1) as i32;
    while at >= 0 {
        let array = m.u32(w.wrapping_add(list))?;
        if m.u32(array.wrapping_add((at as u32).wrapping_mul(4)))? == 0 {
            let last = m.u32(w.wrapping_add(count))?.wrapping_sub(1);
            m.set_u32(w.wrapping_add(count), last)?;
            if at < last as i32 {
                let mut i = at as u32;
                loop {
                    let array = m.u32(w.wrapping_add(list))?;
                    let next = m.u32(array.wrapping_add(i.wrapping_mul(4)).wrapping_add(4))?;
                    m.set_u32(array.wrapping_add(i.wrapping_mul(4)), next)?;
                    let now = m.u32(w.wrapping_add(count))?;
                    i = i.wrapping_add(1);
                    if (i as i32) >= now as i32 {
                        break;
                    }
                }
            }
        }
        at -= 1;
    }
    Ok(())
}

/// The monitor stream is off: a live timer object is a gap, named.
/// The call a pressure check's callout is ([`crate::havok_pressure::Out`]).
fn pressure_want(out: crate::havok_pressure::Out) -> Want {
    use crate::havok_pressure::Out;
    match out {
        Out::Evict { round, last, step, recent } => Want::new(Callee::Evict).eax(u32::from(last)).ecx(round).args(&[u32::from(step), u32::from(recent), u32::MAX]),
        Out::Eviction(_) => unreachable!("the shell's check is not staged: the eviction is its callout (lane T4 stages it)"),
        Out::Teardown => Want::new(Callee::Teardown),
        Out::Rebuild => Want::new(Callee::Rebuild),
    }
}

/// The `World` row: the [`Shell`] over the row's callouts.
pub const ROW: WorldRow = WorldRow { body: row_body, callees: &CALLEES };

fn row_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let mut shell = Shell::new(c.scratch(FRAME));
        let mut eax = 0;
        loop {
            let next = c.write(|m| shell.advance(m, eax));
            if havok_timer::pending() {
                havok_timer::stamp(&c.memory())?;
            }
            match next? {
                Next::Done => return Ok(()),
                Next::Call(want) => {
                    let callee = CALLEES[want.callee as usize];
                    let regs = if want.callee == Callee::AgentCollide {
                        let Some(Pass::Pairs(pairs)) = shell.pass.as_mut() else { unreachable!("agent outside a pair pass") };
                        // Keep one store seam around the entire list. All
                        // child frames and the shared collector are guest
                        // memory. The World sees the completed pair.
                        c.call_sequence(a, &callee, want.guest_call(), || {
                            if !pairs.has_sibling_work() {
                                return Ok(None);
                            }
                            let next = c.write(|m| pairs.next_sibling(m));
                            if havok_timer::pending() {
                havok_timer::stamp(&c.memory())?;
            }
                            Ok(next?.map(|leaf| leaf.guest_call()))
                        }).await?
                    } else {
                        c.call(a, &callee, want.guest_call()).await?
                    };
                    eax = regs.eax;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Callee as C;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;
    const REC: u32 = 0x0060_1000;
    const TIME_RECORD: u32 = 0x0060_2000;
    const WORLD_OBJECT: u32 = 0x0060_3000;
    /// The thread LIFO's object and table, and the page its `vt[+0x10]` hands storage from.
    const LIFO_OBJECT: u32 = 0x0048_0200;
    const SPARE: u32 = 0x0062_0000;

    fn guest(world: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0055_e000, 0x0054_7000, 0x0051_e000, 0x0051_0000, 0x0047_f000, 0x0047_9000, 0x0046_1000, 0x0045_d000, 0x0048_0000, BLOCK, REC, TIME_RECORD, WORLD_OBJECT, SPARE] {
            g.map(page, 0x1000);
        }
        g.put_u32(WORLD, world).put_u32(TIME, TIME_RECORD).put_f32(TIME_RECORD + 4, 0.25).put_f32(ONE, 1.0);
        g.put_u32(STEP_RECORD, REC).put_u32(REC + 0xc, 0).put_u32(REC + 0x14, u32::MAX);
        g.put_u8(MONITOR_BYTE, 0x55).put_u16(WALK_DEPTH, 7);
        // The timer stream is off; the world's input record is its own page's tail.
        g.put_u32(STREAM_HEAD, 0x10).put_u32(STREAM_END, 0x10).put_u32(WORLD_OBJECT + W_INPUT_SOURCE, WORLD_OBJECT + 0x800);
        // The LIFO: room inline, a top block no array's is, and the table's slots 4, 5, 9 and 10
        // (`+0x10`, `+0x14`, `+0x24`, `+0x28`).
        let table = LIFO_OBJECT + 0x100;
        g.put_u32(crate::havok_passes::LIFO, LIFO_OBJECT).put_u32(LIFO_OBJECT, table).put_u32(LIFO_OBJECT + 8, 0x0049_0000);
        g.put_u32(LIFO_OBJECT + 0xc, 0x1000).put_u32(LIFO_OBJECT + 0x14, 0x1234);
        g.put_u32(table + 0x10, 0x0070_0100).put_u32(table + 0x14, 0x0070_0104).put_u32(table + 0x24, 0x0070_0108).put_u32(table + 0x28, 0x0070_010c);
        g
    }

    /// The LIFO's `vt[+0x10]` hands out the next 0x100 bytes of [`SPARE`]; the rest answer 0.
    fn lifo_answers() -> impl FnMut(&Want, &mut FakeGuest) -> u32 {
        let mut next = SPARE;
        move |w, _| match w.callee {
            C::LifoTake | C::LifoBlock => {
                next += 0x100;
                next - 0x100
            }
            _ => 0,
        }
    }

    /// Run the shell, answering each call with `answer(call, memory)` as `eax`.
    fn run(g: &mut FakeGuest, mut answer: impl FnMut(&Want, &mut FakeGuest) -> u32) -> Vec<Want> {
        let mut shell = Shell::new(BLOCK);
        let (mut calls, mut eax): (Vec<Want>, u32) = (Vec::new(), 0);
        loop {
            match shell.advance(g, eax).unwrap_or_else(|e| panic!("{e:?} after {:?} stage {:?}", calls.iter().map(|c| c.callee).collect::<Vec<_>>(), shell.stage)) {
                Next::Done => return calls,
                Next::Call(w) => {
                    eax = answer(&w, g);
                    calls.push(w);
                }
            }
        }
    }

    #[test]
    fn no_world_is_no_work() {
        let mut g = guest(0);
        assert!(run(&mut g, |_, _| 0).is_empty());
        assert_eq!((g.u8(MONITOR_BYTE).unwrap(), g.u8(REC + 0x18).unwrap()), (0x55, 0));
    }

    #[test]
    fn an_empty_walk_calls_the_step_between_the_float_environment() {
        let mut g = guest(WORLD_OBJECT);
        let calls = run(&mut g, |_, _| 0);
        let order: Vec<_> = calls.iter().map(|w| w.callee).collect();
        assert_eq!(order, [C::Control, C::Clear, C::Control, C::Overflow, C::Bodies]);
        assert_eq!(calls[0].args, CONTROL_BEFORE);
        assert_eq!(calls[2].args, CONTROL_AFTER);
        // With no call between them, the step's `|= 0x1f80` and the clear's `&= !0x3f` ride one call.
        assert_eq!(calls[1].mxcsr, Some((!0x3f, 0x1f80 & !0x3f)));
        assert_eq!(calls.iter().filter(|w| w.mxcsr.is_some()).count(), 1, "only the clear carries an MXCSR edit");
        // The list tail 0x278300 is inline: no call carries the record in edi.
        assert!(calls.iter().all(|w| w.edi.is_none()));
        // The step's argument: dt and 1 / dt, in the shell's block.
        assert_eq!((g.f32(BLOCK).unwrap(), g.f32(BLOCK + 4).unwrap()), (0.25, 4.0));
        assert_eq!((g.u8(MONITOR_BYTE).unwrap(), g.u8(REC + 0x18).unwrap(), g.u16(WALK_DEPTH).unwrap()), (0, 0, 7));
    }

    /// A walk with no island and no pending pair reaches no overflow mark: the words and the flag
    /// keep what they held.
    #[test]
    fn a_walk_without_islands_or_pending_pairs_touches_no_overflow_mark() {
        let mut g = guest(WORLD_OBJECT);
        let words = [0x0055_e4fc, 0x0055_e500, 0x0055_e504, 0x0055_e508, 0x0055_e50c];
        for (k, at) in words.into_iter().enumerate() {
            g.put_u32(at, 0x5a5a_0000 + k as u32);
        }
        run(&mut g, |_, _| 0);
        for (k, at) in words.into_iter().enumerate() {
            assert_eq!(g.u32(at).unwrap(), 0x5a5a_0000 + k as u32, "word {at:#x}");
        }
    }

    /// The marks' bytes: a use that moved between open and close sets the subject's `+0xae` and the
    /// flag; one that did not leaves them; the subject word clears either way.
    #[test]
    fn an_overflow_mark_flags_its_subject_only_when_the_use_changed() {
        let mut g = guest(WORLD_OBJECT);
        let (pool, subject) = (0x0060_1000, 0x0060_2000);
        // Pool 0: base 0x601100, 0x40 bytes, two entries (the words at +0x3c and +0x34), 3 and 4.
        g.put_u32(l::BORROWED_POOL, pool).put_u32(pool + 0x18, pool + 0x100).put_u32(pool + 0x1c, 0x40).put_u32(pool + 0x20, 2);
        g.put_u32(pool + 0x100 + 0x3c, 3).put_u32(pool + 0x100 + 0x34, 4).put_u32(pool + 0x100 + 0x2c, 100);
        assert_eq!(overflow_used(&g).unwrap(), 7);
        overflow_open(&mut g, PENDING_MARK, subject).unwrap();
        assert_eq!((g.u32(0x0055_e50c).unwrap(), g.u32(0x0055_e500).unwrap()), (subject, 7));
        overflow_close(&mut g, PENDING_MARK, subject).unwrap();
        assert_eq!((g.u32(0x0055_e50c).unwrap(), g.u8(subject + 0xae).unwrap(), g.u8(0x0055_e4fc).unwrap()), (0, 0, 0));
        overflow_open(&mut g, ISLAND_MARK, subject).unwrap();
        g.put_u32(pool + 0x100 + 0x3c, 5);
        overflow_close(&mut g, ISLAND_MARK, subject).unwrap();
        assert_eq!((g.u32(0x0055_e508).unwrap(), g.u8(subject + 0xae).unwrap(), g.u8(0x0055_e4fc).unwrap()), (0, 1, 1));
        // A negative count adds nothing.
        g.put_u32(pool + 0x20, u32::MAX);
        assert_eq!(overflow_used(&g).unwrap(), 0);
    }

    #[test]
    fn the_collide_phase_calls_its_passes_in_retails_order() {
        let mut g = guest(WORLD_OBJECT);
        let w = WORLD_OBJECT;
        g.map(0x0060_6000, 0x1000);
        let (islands, a, b) = (w + 0x400, 0x0060_3e00, 0x0060_3f00);
        let input = w + 0x800;
        g.put_u32(w + W_ISLANDS, islands).put_u32(islands, a).put_u32(islands + 4, b);
        // One island listener and one step listener, over one table whose slot 1 is the virtual.
        let (island_list, step_list, listener, table) = (w + 0x600, w + 0x640, w + 0x680, w + 0x6c0);
        g.put_u32(w + W_ISLAND_LISTENER_LIST, island_list).put_u32(island_list, listener);
        g.put_u32(w + W_STEP_LISTENER_LIST, step_list).put_u32(w + W_STEP_LISTENER_COUNT, 1).put_u32(step_list, listener);
        g.put_u32(listener, table).put_u32(table + 4, 0x0070_0040);
        // The first island's world has the plain pair pass, the second's the adaptive one.
        let other = 0x0060_3700;
        g.put_u32(a + W_ISLAND_WORLD, w).put_u32(b + W_ISLAND_WORLD, other).put_u8(other + W_ADAPTIVE, 1);
        // Empty islands: the passes still read the world's input source, the LIFO
        // object (plenty of room) and the broadphase's table, slot 5 (`+0x14`).
        let (lifo, broadphase, bp_table) = (0x0048_0200, 0x0060_6800, 0x0060_6840);
        g.put_u32(l::MEMORY_SYSTEM, lifo).put_u32(lifo + 0xc, 0x1000).put_u32(lifo + 8, 0x0049_0000);
        g.put_u32(other + 0xcc, input).put_u32(broadphase, bp_table).put_u32(bp_table + 0x14, 0x0070_0050);
        g.put_u32(w + W_ISLAND_COUNT, 2).put_u32(w + W_PENDING, 3).put_u32(w + W_ISLAND_LISTENERS, 1);
        g.put_u32(w + W_BROADPHASE, broadphase);
        // Three pending pairs (only the first has two islands), one entity in an
        // island to remove, and one constraint whose count falls to 0 and is destroyed.
        let island = WORLD_OBJECT + 0xd00;
        let (pairs, e1, e2, removals, object, constraints, con, ent3, table) =
            (0x0060_3900, 0x0060_3a00, 0x0060_3a40, 0x0060_3a80, 0x0060_6000, 0x0060_3b00, 0x0060_3b40, 0x0060_3b80, 0x0060_3bc0);
        g.put_u32(w + W_PAIRS, pairs).put_u32(pairs, e1).put_u32(pairs + 4, e2).put_u32(pairs + 8, e1).put_u32(pairs + 12, e1);
        g.put_u32(pairs + 16, e2).put_u32(pairs + 20, e2).put_u32(e1 + 0x44, 0xaa).put_u32(e2 + 0x44, 0xbb);
        // The pairs' islands: every pair is of one island, so no merge runs here (see the merge test).
        g.put_u32(e2 + 0x44, 0xaa);
        g.put_u32(w + W_REMOVALS, removals).put_u32(w + W_REMOVALS_COUNT, 1).put_u32(removals, object);
        g.put_u32(object + 0x44, island).put_u16(object + 6, 3);
        // The entity's island (two entities, slot -1: it stays) and body, over one table.
        let (array, vt, body) = (WORLD_OBJECT + 0x500, WORLD_OBJECT + 0x600, WORLD_OBJECT + 0x700);
        g.put_u32(island + 0x3c, array).put_u32(island + 0x40, 2).put_u32(island + 0x24, u32::MAX).put_u32(island, vt);
        g.put_u32(array, WORLD_OBJECT + 0xc00).put_u32(array + 4, WORLD_OBJECT + 0xc00);
        g.put_u32(vt + 0x10, ISLAND_ADJUST).put_u32(vt + 0x14, crate::havok_array::BODY_BYTES_ENTRY).put_u32(object + 0x3c, body).put_u32(body, vt);
        g.put_u32(w + W_CONSTRAINTS, constraints).put_u32(w + W_CONSTRAINTS_COUNT, 1).put_u32(constraints, con);
        g.put_u32(con + 0xc, ent3).put_u16(con + 6, 1).put_u32(con, table).put_u32(table, 0x0070_0020);
        g.put_u32(w + W_ITERATIONS, 4).put_f32(w + W_SCALE, 0.5);
        g.put_u32(input, 1).put_u32(input + 4, 2).put_u32(input + 8, 3).put_u32(input + 0xc, 4);
        // A close of the island marks leaves one more pending pair for the second pass.
        let mut take = lifo_answers();
        let calls = run(&mut g, |call, g| {
            if call.callee == C::Listener && call.args[0] == a {
                g.put_u32(w + W_PENDING, 2);
            }
            // The collide phase's step listener returned: the integrate phase finds
            // pending pairs and removals again.
            if call.callee == C::Listener && call.args[0] == w {
                g.put_u32(w + W_PENDING, 2).put_u32(w + W_REMOVALS_COUNT, 1).put_u32(w + W_CONSTRAINTS_COUNT, 1);
                g.put_u16(object + 6, 3).put_u16(con + 6, 1).put_u32(object + 0x44, island).put_u32(island + 0x40, 2).put_u32(object + 0x58, 0);
            }
            take(call, g)
        });
        let order: Vec<_> = calls.iter().map(|c| c.callee).take_while(|c| *c != C::Clear).skip(1).collect();
        assert_eq!(
            order,
            [
                C::BroadphaseUpdate, C::Listener,
                C::BroadphaseUpdate, C::Listener,
                C::Destroy, C::Listener,
                // The integrate phase: the pending pass, the two islands from the last, the removals.
                C::Destroy,
            ]
        );
        assert_eq!(calls[1].mxcsr, Some((u32::MAX, 0x1f80)), "the first call after the control word carries the edit");
        assert_eq!(calls.iter().filter(|c| c.mxcsr.is_some()).count(), 2);
        let of = |c: C| calls.iter().filter(move |w| w.callee == c).collect::<Vec<_>>();
        let updates = of(C::BroadphaseUpdate);
        assert_eq!((updates[0].ecx, updates[0].target, updates[0].args.len()), (Some(broadphase), 0x0070_0050, 5));
        let listeners = of(C::Listener);
        assert_eq!(listeners.iter().map(|l| l.args.clone()).collect::<Vec<_>>(), [vec![a, BLOCK + STEP_ARGS], vec![b, BLOCK + STEP_ARGS], vec![w, BLOCK + STEP_ARGS]]);
        assert_eq!(g.u32(island + 0x14).unwrap(), 0u32.wrapping_sub(2 * crate::havok_array::BODY_BYTES), "the island's amount took off the body's bytes, once per removal pass");
        assert!(of(C::Destroy).iter().all(|d| (d.target, d.ecx, d.args.clone()) == (0x0070_0020, Some(con), vec![1])));
        assert_eq!((g.u32(w + W_PENDING).unwrap(), g.u32(w + W_REMOVALS_COUNT).unwrap(), g.u32(w + W_CONSTRAINTS_COUNT).unwrap()), (0, 0, 0));
        assert_eq!((g.u16(object + 6).unwrap(), g.u16(con + 6).unwrap()), (1, 0));
        // The step and input copies and the four terms: dt 0.25, 4 iterations, scale 0.5.
        let f = |off: u32| g.f32(w + off).unwrap();
        assert_eq!((f(W_STEP), f(W_STEP + 4)), (0.25, 4.0));
        assert_eq!((g.u32(w + W_INPUT).unwrap(), g.u32(w + W_INPUT + 0xc).unwrap()), (1, 4));
        assert_eq!((f(W_SCALED_DT), f(W_SCALED_RATE), f(W_ITERATION_DT), f(W_RATE_TERM)), (0.125, 16.0, 0.5, 8.0));
        assert_eq!((f(W_SCALED_DT_COPY), f(W_SCALED_RATE_COPY)), (0.125, 16.0));
        // The lock bytes are released and the collide byte is clear.
        assert_eq!((g.u8(w + W_LOCK).unwrap(), g.u8(w + W_COLLIDING).unwrap()), (0, 0));
    }

    /// The island bookkeeping the integrate phase calls is inline
    /// (`0x30ce20`, `0x30cc60` with `0x318620`, `0x30d400`): the island
    /// to deactivate first joins the full inactive array through the
    /// growth callout, its two listeners hear of it, and the released
    /// entity's arrays are packed, the third through the regrowth callout.
    #[test]
    fn the_integrate_phase_deactivates_and_releases_inline() {
        let mut g = guest(WORLD_OBJECT);
        let w = WORLD_OBJECT;
        let (islands, a, input) = (w + 0x400, 0x0060_3500, w + 0x800);
        g.put_u32(w + W_ISLANDS, islands).put_u32(islands, a).put_u32(w + W_ISLAND_COUNT, 1);
        // One empty island whose collide runs its passes over the plain pair pass.
        let (lifo, broadphase, bp_table) = (0x0048_0200, w + 0x900, w + 0x940);
        g.put_u32(a + W_ISLAND_WORLD, w);
        g.put_u32(l::MEMORY_SYSTEM, lifo).put_u32(lifo + 0xc, 0x1000).put_u32(lifo + 8, 0x0049_0000);
        g.put_u32(broadphase, bp_table).put_u32(bp_table + 0x14, 0x0070_0050).put_u32(w + W_BROADPHASE, broadphase);
        g.put_u32(w + W_ITERATIONS, 4).put_f32(w + W_SCALE, 0.5);
        // The island to deactivate first: item `it`, island `d` (active, index 0, one entity `e`).
        let (it, d, ents, e, earr, l, m_, table) = (0x0060_3600, 0x0060_3c00, 0x0060_3c80, 0x0060_3d00, 0x0060_3d40, 0x0060_3e00, 0x0060_3e80, 0x0060_3e40);
        let list = w + 0xa00;
        g.put_u32(w + W_DEACTIVATE_LIST, list).put_u32(list, it).put_u32(w + W_DEACTIVATE_FIRST, 1);
        g.put_u32(it + ENTITY_ISLAND, d).put_u16(it + 6, 2);
        g.put_u32(d + ISLAND_INDEX, 0).put_u8(d + ISLAND_ACTIVE, 1).put_u32(d + ISLAND_ENTITIES, ents).put_u32(d + ISLAND_ENTITY_COUNT, 1);
        g.put_u32(ents, e).put_u32(e + ENTITY_LISTENERS, earr).put_u32(e + ENTITY_LISTENERS + 4, 2).put_u32(earr + 4, m_);
        // The world's one deactivation listener; slot 2 hears the island, slot 1 the entity.
        let larr = w + 0xa40;
        g.put_u32(w + W_DEACT_LISTENERS, larr).put_u32(w + W_DEACT_LISTENERS + 4, 1).put_u32(larr, l);
        g.put_u32(l, table).put_u32(m_, table).put_u32(table + 4, 0x0070_0070).put_u32(table + 8, 0x0070_0060);
        // The inactive array is full (count and capacity 0).
        g.put_u32(w + W_INACTIVE, w + 0xa80);
        // One entity to release: three arrays, the last with a count past its capacity.
        let (rl, r) = (w + 0xac0, 0x0060_3f00);
        g.put_u32(w + W_RELEASE_LIST, rl).put_u32(rl, r).put_u32(w + W_RELEASES, 1).put_u16(r + 6, 2);
        let data = [w + 0xb00, w + 0xb40, w + 0xb80];
        for (n, (words, capacity)) in [(vec![5u32, 0, 6, 0], 4u32), (vec![0, 0], 2), (vec![7, 8, 0], 1)].into_iter().enumerate() {
            let array = r + PACKED_ARRAYS[n];
            g.put_u32(array, data[n]).put_u32(array + 4, words.len() as u32).put_u32(array + 8, capacity);
            for (k, word) in words.into_iter().enumerate() {
                g.put_u32(data[n] + 4 * k as u32, word);
            }
        }
        g.put_u32(input, 1);
        let calls = run(&mut g, lifo_answers());
        let seen: Vec<_> = calls.iter().filter(|c| matches!(c.callee, C::LifoTake | C::LifoGrow | C::Listener1 | C::Destroy)).collect();
        assert_eq!(seen.iter().map(|c| c.callee).collect::<Vec<_>>(), [C::LifoTake, C::LifoGrow, C::Listener1, C::Listener1, C::LifoTake, C::LifoGrow]);
        // The full inactive array grows to one slot (its empty storage returned); the island's
        // listeners hear; the third packed array is regrown to two.
        assert_eq!((seen[0].target, seen[0].args.clone()), (0x0070_0100, vec![4, 0x12]));
        assert_eq!((seen[1].target, seen[1].args.clone()), (0x0070_0104, vec![w + 0xa80, 0, 0x12]));
        assert_eq!((seen[2].ecx, seen[2].target, seen[2].args.clone()), (Some(l), 0x0070_0060, vec![d]));
        assert_eq!((seen[3].ecx, seen[3].target, seen[3].args.clone()), (Some(m_), 0x0070_0070, vec![e]));
        assert_eq!(seen[4].args, [8, 0x12]);
        assert_eq!(seen[5].args, [data[2], 4, 0x12]);
        // The inactive array took the island, the active array closed over its slot.
        assert_eq!((g.u32(w + W_INACTIVE + 4).unwrap(), g.u32(g.u32(w + W_INACTIVE).unwrap()).unwrap()), (1, d));
        assert_eq!((g.u32(w + W_ISLAND_COUNT).unwrap(), g.u32(a + ISLAND_INDEX).unwrap()), (0, 0));
        assert_eq!((g.u32(d + ISLAND_INDEX).unwrap(), g.u8(d + ISLAND_ACTIVE).unwrap()), (0, 0));
        // The entity's null listener left its array; the references fell.
        assert_eq!((g.u32(e + ENTITY_LISTENERS + 4).unwrap(), g.u32(earr).unwrap()), (1, m_));
        assert_eq!((g.u16(it + 6).unwrap(), g.u16(r + 6).unwrap(), g.u32(w + W_DEACTIVATE_FIRST).unwrap(), g.u32(w + W_RELEASES).unwrap()), (1, 1, 0, 0));
        // The released entity's arrays are packed.
        let counts = PACKED_ARRAYS.map(|offset| g.u32(r + offset + 4).unwrap());
        assert_eq!(counts, [2, 0, 2]);
        assert_eq!((g.u32(data[0]).unwrap(), g.u32(data[0] + 4).unwrap()), (5, 6));
    }

    /// An open stream takes retail's records, the collide phase's entry first,
    /// until it is full; the times wait for the driver's stamp.
    #[test]
    fn an_open_timer_stream_takes_the_records_until_full() {
        let mut g = guest(WORLD_OBJECT);
        g.put_u32(STREAM_HEAD, 0x0048_0200).put_u32(STREAM_END, 0x0048_0200 + 2 * havok_timer::RECORD);
        run(&mut g, |_, _| 0);
        assert_eq!(g.u32(STREAM_HEAD).unwrap(), 0x0048_0200 + 2 * havok_timer::RECORD);
        assert_eq!(g.u32(0x0048_0200).unwrap(), TAG_COLLIDE);
        assert!(havok_timer::pending());
    }

    #[test]
    fn the_walk_syncs_each_entity_the_iterator_names() {
        let mut g = guest(WORLD_OBJECT);
        let (active, empty, body, entities) = (0x0060_3100, 0x0060_3200, 0x0060_3300, 0x0060_3500);
        let calls = run(&mut g, |w, g| {
            if w.callee == C::Bodies {
                // Set up the post-step world. Skip an empty island, then visit both slots.
                g.put_u32(WORLD_OBJECT + W_ISLANDS, active).put_u32(WORLD_OBJECT + W_ISLAND_COUNT, 2);
                g.put_u32(active, empty).put_u32(active + 4, body);
                g.put_u32(body + ISLAND_ENTITIES, entities).put_u32(body + ISLAND_ENTITY_COUNT, 2);
                g.put_u32(entities, 0xaaaa).put_u32(entities + 4, 0xbbbb);
            }
            0x1234_5600
        });
        let synced: Vec<_> = calls.iter().filter(|w| w.callee == C::Sync).map(|w| w.ecx.unwrap()).collect();
        assert_eq!(synced, [0xaaaa, 0xbbbb]);
        let it = BLOCK + ITERATOR;
        assert_eq!((g.u8(it + 1).unwrap(), g.u32(it + 4).unwrap(), g.u32(it + 8).unwrap()), (1, 0, 0));
    }

    /// Two awake islands of [`WORLD_OBJECT`] for a merge of `b` into `a`, and their words.
    struct MergeIslands {
        a: u32,
        b: u32,
        c: u32,
        islands: u32,
        objects: u32,
        a_ents: u32,
        a_cons: u32,
        a_recs: u32,
    }

    /// The islands `a`, `b` and `c` in the world's array (`b` at slot 1). `a`'s entity,
    /// constraint and record arrays are short of `b`'s, so each grows through the reserve
    /// callout; the pairs have room.
    fn merge_islands(g: &mut FakeGuest) -> MergeIslands {
        g.map(0x0061_0000, 0x4000);
        let w = WORLD_OBJECT;
        let (a, b, c) = (0x0061_0000, 0x0061_0200, 0x0061_0400);
        let (islands, table) = (0x0061_0800, 0x0061_0900);
        // The world's island array: a, b, c (b at slot 1).
        g.put_u32(w + W_ISLANDS, islands).put_u32(w + W_ISLAND_COUNT, 3);
        g.put_u32(islands, a).put_u32(islands + 4, b).put_u32(islands + 8, c);
        g.put_u32(a + 0x24, 0).put_u32(b + 0x24, 1).put_u32(c + 0x24, 2);
        g.put_u8(a + 0x29, 1).put_u8(b + 0x29, 1).put_u32(b, table).put_u32(table, 0x0070_0020);
        // Entities: a has 2 (capacity 2), b has 3.
        let objects = 0x0061_2000;
        for k in 0..5 {
            g.put_u32(objects + 0x100 * k + 0x44, if k < 2 { a } else { b });
        }
        let (a_ents, b_ents) = (0x0061_1000, 0x0061_1100);
        g.put_u32(a + 0x3c, a_ents).put_u32(a + 0x40, 2).put_u32(a + 0x44, 2);
        g.put_u32(a_ents, objects).put_u32(a_ents + 4, objects + 0x100);
        g.put_u32(b + 0x3c, b_ents).put_u32(b + 0x40, 3).put_u32(b + 0x44, 3);
        for k in 0..3 {
            g.put_u32(b_ents + 4 * k, objects + 0x100 * (2 + k));
        }
        // Constraints: a has 1 (capacity 1), b has 2; pairs: a 0, b 1 (capacity 4 each); records: 1 and 1.
        let (a_cons, b_cons, a_pairs, b_pairs, a_recs, b_recs) = (0x0061_1200, 0x0061_1240, 0x0061_1280, 0x0061_12c0, 0x0061_1300, 0x0061_1340);
        g.put_u32(a + 0x4c, a_cons).put_u32(a + 0x50, 1).put_u32(a + 0x54, 1).put_u32(a_cons, objects + 0x600);
        g.put_u32(b + 0x4c, b_cons).put_u32(b + 0x50, 2).put_u32(b + 0x54, 2).put_u32(b_cons, objects + 0x640).put_u32(b_cons + 4, objects + 0x680);
        g.put_u32(a + 0x58, a_pairs).put_u32(a + 0x5c, 0).put_u32(a + 0x60, 4);
        g.put_u32(b + 0x58, b_pairs).put_u32(b + 0x5c, 1).put_u32(b + 0x60, 4).put_u32(b_pairs, objects + 0x6c0);
        g.put_u32(a + 0x74, a_recs).put_u32(a + 0x78, 1).put_u32(a + 0x7c, 1).put_u32(a_recs, 0x11).put_u32(a_recs + 4, 0x22);
        g.put_u32(b + 0x74, b_recs).put_u32(b + 0x78, 1).put_u32(b + 0x7c, 1).put_u32(b_recs, 0x33).put_u32(b_recs + 4, 0x44);
        // The amounts and flags.
        g.put_u32(a + 8, 3).put_u32(b + 8, 5).put_u32(a + 0xc, 1).put_u32(b + 0xc, 2).put_u32(a + 0x10, 10).put_u32(b + 0x10, 20);
        g.put_u32(a + 0x14, 100).put_u32(b + 0x14, 200).put_u32(a + 0x18, 7).put_u32(b + 0x18, 8);
        g.put_u8(b + 0x28, 1).put_u8(b + 0xae, 1);
        MergeIslands { a, b, c, islands, objects, a_ents, a_cons, a_recs }
    }

    /// The shell at the merge `0x30f030` of `b` into `a`.
    fn merge(a: u32, b: u32) -> Shell {
        let mut shell = Shell::new(BLOCK);
        (shell.step_world, shell.stage, shell.after_merge) = (WORLD_OBJECT, Stage::Merge { a, b, step: 0 }, Stage::Finished);
        shell
    }

    /// `0x30f030`: island `b` folds into `a`. Both are awake. The entity, constraint and record
    /// arrays of `a` are short, so each grows through the reserve callout (answered here: new
    /// storage, the old words copied, the capacity set); the objects point at `a`, the amounts add,
    /// `b` leaves the world's array and is destroyed.
    #[test]
    fn a_merge_moves_the_entities_constraints_pairs_and_records_of_one_island_into_the_other() {
        let mut g = guest(WORLD_OBJECT);
        let MergeIslands { a, b, c, islands, objects, a_ents, a_cons, a_recs } = merge_islands(&mut g);
        let (w, spare) = (WORLD_OBJECT, 0x0061_3000);
        let mut shell = merge(a, b);
        let (mut calls, mut eax, mut next_spare) = (Vec::new(), 0, spare);
        loop {
            match shell.advance(&mut g, eax).unwrap() {
                Next::Done => break,
                Next::Call(want) => {
                    eax = 0;
                    if want.callee == C::LifoTake {
                        // New storage; the regrowth copies the old words and sets the capacity itself.
                        eax = next_spare;
                        next_spare += 0x100;
                    }
                    calls.push(want);
                }
            }
        }
        // The pair arrays' merge is inline (both lists are empty: no call), then the three reserves
        // (entities 2 + 3 = 5 over a capacity of 2, constraints 1 + 2, records 1 + 1; the pairs had
        // room), the destroy last. Each reserve takes the new storage and returns the old by its capacity.
        let kinds: Vec<_> = calls.iter().map(|c| c.callee).collect();
        assert_eq!(kinds, [C::LifoTake, C::LifoGrow, C::LifoTake, C::LifoGrow, C::LifoTake, C::LifoGrow, C::Destroy]);
        assert_eq!((calls[0].args.clone(), calls[1].args.clone()), (vec![20, 0x12], vec![a_ents, 8, 0x12]));
        assert_eq!((calls[2].args.clone(), calls[3].args.clone()), (vec![12, 0x12], vec![a_cons, 4, 0x12]));
        assert_eq!((calls[4].args.clone(), calls[5].args.clone()), (vec![16, 0x12], vec![a_recs, 8, 0x12]));
        assert_eq!((calls[6].ecx, calls[6].target, calls[6].args.clone()), (Some(b), 0x0070_0020, vec![1]));
        // The entities: five in a's array, the three from b pointing at a with their slots.
        let ents = g.u32(a + 0x3c).unwrap();
        assert_eq!(g.u32(a + 0x40).unwrap(), 5);
        for k in 0..5u32 {
            assert_eq!(g.u32(ents + 4 * k).unwrap(), objects + 0x100 * k);
        }
        for k in 2..5u32 {
            assert_eq!((g.u32(objects + 0x100 * k + 0x44).unwrap(), g.u32(objects + 0x100 * k + 0x58).unwrap()), (a, k));
        }
        assert_eq!((g.u32(a + 0x50).unwrap(), g.u32(g.u32(a + 0x4c).unwrap() + 4).unwrap(), g.u32(objects + 0x640 + 0x10).unwrap()), (3, objects + 0x640, a));
        assert_eq!((g.u32(a + 0x5c).unwrap(), g.u32(g.u32(a + 0x58).unwrap()).unwrap(), g.u32(objects + 0x6c0 + 0x14).unwrap()), (1, objects + 0x6c0, a));
        let recs = g.u32(a + 0x74).unwrap();
        assert_eq!((g.u32(a + 0x78).unwrap(), g.u32(recs + 8).unwrap(), g.u32(recs + 12).unwrap()), (2, 0x33, 0x44));
        // The amounts: the deeper, the sums.
        assert_eq!((g.u32(a + 8).unwrap(), g.u32(a + 0xc).unwrap(), g.u32(a + 0x10).unwrap(), g.u32(a + 0x14).unwrap(), g.u32(a + 0x18).unwrap()), (5, 3, 30, 300, 15));
        // b left the array (c took its slot), and its flags carried over.
        assert_eq!((g.u32(w + W_ISLAND_COUNT).unwrap(), g.u32(islands + 4).unwrap(), g.u32(c + 0x24).unwrap()), (2, c, 1));
        assert_eq!((g.u8(a + 0x28).unwrap(), g.u8(a + 0xae).unwrap()), (1, 1));
    }

    /// The same merge with the LIFO's table holding retail's dispatcher over a directory pool
    /// (mode 1): each reserve's new storage is the pool's, taken in Rust with no call; the old
    /// storage lies in no pool's range, so its free stays the guest's call (the overflow pool's).
    #[test]
    fn a_merges_storage_comes_from_the_pool_in_rust_and_a_foreign_free_stays_a_call() {
        use sim_havok::mem::{self, DISPATCH_ALLOCATE, DISPATCH_FREE};
        let mut g = guest(WORLD_OBJECT);
        let MergeIslands { a, b, objects, a_ents, a_cons, a_recs, .. } = merge_islands(&mut g);
        let pool = 0x0064_0000;
        let blocks = pool + l::DIRECTORY_AT;
        g.map(pool, l::DIRECTORY_AT + l::DIRECTORY_POOL_BYTES);
        for (i, f) in [0x0022_c0a0, 0x0022_c0c0, 0x0022_c0d0, 0x0022_c280, 0x0022_c300, 0x0022_c320].into_iter().enumerate() {
            g.put_u32(l::DIRECTORY_VTABLE + 4 * i as u32, f);
        }
        g.put_u32(pool, l::DIRECTORY_VTABLE).put_u32(pool + l::DIR_BASE, blocks).put_u32(pool + l::DIR_BYTES, l::DIRECTORY_POOL_BYTES);
        g.put_u32(l::POOL_MODE, 1).put_u32(l::DIRECTORY_POOL, pool);
        let table = LIFO_OBJECT + 0x100;
        g.put_u32(table + mem::ALLOC_SLOT, DISPATCH_ALLOCATE).put_u32(table + mem::FREE_SLOT, DISPATCH_FREE);
        let mut shell = merge(a, b);
        let mut calls = Vec::new();
        while let Next::Call(want) = shell.advance(&mut g, 0).unwrap() {
            calls.push(want);
        }
        let kinds: Vec<_> = calls.iter().map(|c| c.callee).collect();
        assert_eq!(kinds, [C::LifoGrow, C::LifoGrow, C::LifoGrow, C::Destroy]);
        let frees: Vec<_> = calls[..3].iter().map(|c| (c.target, c.args.clone())).collect();
        assert_eq!(frees, [(DISPATCH_FREE, vec![a_ents, 8, 0x12]), (DISPATCH_FREE, vec![a_cons, 4, 0x12]), (DISPATCH_FREE, vec![a_recs, 8, 0x12])]);
        // The pool's first fit at 16-byte offsets: 20, 12 and 16 bytes.
        assert_eq!((g.u32(a + 0x3c).unwrap(), g.u32(a + 0x4c).unwrap(), g.u32(a + 0x74).unwrap()), (blocks, blocks + 0x20, blocks + 0x30));
        assert_eq!(g.u32(pool + l::DIR_COUNT).unwrap(), 3);
        assert_eq!((g.u32(a + 0x40).unwrap(), g.u32(blocks + 4 * 4).unwrap()), (5, objects + 0x400));
    }

    /// Run the shell from the island integrate `0x316a20` of `island` over `input`.
    fn integrate_island(g: &mut dyn GuestMemory, island: u32, input: u32) -> Vec<Want> {
        let mut shell = Shell::new(BLOCK);
        (shell.step_world, shell.stage, shell.after_int) = (WORLD_OBJECT, Stage::IslandIntegrate { island, input }, Stage::Finished);
        let mut calls = Vec::new();
        while let Next::Call(want) = shell.advance(g, 0).unwrap() {
            calls.push(want);
        }
        calls
    }

    /// An island of two entities whose motions are keyframed (`e1`) and a sphere (`e2`), with the
    /// image constants the pose reads: island, input, world, the two motions.
    fn free_island(g: &mut FakeGuest) -> (u32, u32, u32, u32, u32) {
        g.map(0x0061_0000, 0x2000).map(0x0041_5000, 0x1000);
        g.put_u32(STREAM_HEAD, 0x10).put_u32(STREAM_END, 0x10);
        let (island, input, world) = (0x0061_0000, 0x0061_0400, 0x0061_0800);
        let (ents, e1, e2, m1, m2, tables) = (0x0061_0300, 0x0061_0340, 0x0061_0380, 0x0061_0a00, 0x0061_0c00, 0x0061_0e00);
        g.put_u32(island + 0x20, world).put_u32(island + 0x3c, ents).put_u32(island + 0x40, 2).put_u32(ents, e1).put_u32(ents + 4, e2);
        g.put_u32(e1 + 0x3c, m1).put_u32(e2 + 0x3c, m2).put_u32(m1, tables).put_u32(m2, tables + 0x40);
        for (table, class) in [(tables, FreeClass::Keyframed), (tables + 0x40, FreeClass::Sphere)] {
            let (forces, pose) = class.slots();
            g.put_u32(table + 8, forces).put_u32(table + 4, pose);
        }
        for k in 0..3 {
            g.put_u32(motion_solve::constant::VELOCITY_MASK + 4 * k, u32::MAX);
        }
        g.put_f32(motion_solve::constant::NEWTON_BIAS, 3.0).put_f32(motion_solve::constant::NEWTON_SCALE, 0.5);
        g.put_f32(input + 0x10, 0.25).put_f32(input + 0x14, 4.0).put_f32(world + 0xe4, -10.0);
        // A unit orientation, a velocity and a spin, the sweep scale and the inverse mass.
        for m in [m1, m2] {
            g.put_f32(m + 0x3c, 1.0).put_f32(m + 0x40, 1.0).put_f32(m + 0x58, 2.0).put_f32(m + 0x0c, 0.5).put_f32(m + 0x2c, 1.0);
        }
        (island, input, world, m1, m2)
    }

    /// `0x316a20` with no pairs: each entity's motion, the last first, steps by its class through
    /// `sim_havok::motion_solve` (`vt[+8]`, then `vt[+4]`) with no call out, and leaves the
    /// kernels' words. An island with pairs runs the solver (`the_island_solve_is_inline_...`).
    #[test]
    fn an_island_integrate_steps_its_motions_by_class_with_no_call() {
        let mut g = guest(WORLD_OBJECT);
        let (island, input, world, m1, m2) = free_island(&mut g);
        let expected = {
            let words = GuestWords(&g);
            let mut j = sim_havok::mem::Journal::new(&words);
            for (m, class) in [(m2, FreeClass::Sphere), (m1, FreeClass::Keyframed)] {
                motion_solve::forces(&mut j, class, m, input + 0x10, world + 0xe0, STEP_FPU).unwrap();
                motion_solve::pose(&mut j, class, m, input + 0x10, STEP_FPU).unwrap();
            }
            j.finish()
        };
        let calls = integrate_island(&mut g, island, input);
        assert!(calls.is_empty(), "{calls:?}");
        // Both motions moved: the keyframed's pose, the sphere's velocities and pose.
        assert!(expected.keys().any(|&at| (m1..m1 + 0x200).contains(&at)) && expected.keys().any(|&at| (m2..m2 + 0x200).contains(&at)));
        for (at, word) in expected {
            assert_eq!(g.u32(at).unwrap(), word, "{at:#x}");
        }
    }

    /// The image builds no action class (havok-step.md, "Actions"): an island holding actions at
    /// `I+0x4c` is a named gap, with no call of their `vt[+0x14]`.
    #[test]
    #[should_panic(expected = "physics.integrate: the island 0x610000 holds 2 actions")]
    fn a_held_action_is_a_named_gap() {
        let mut g = guest(WORLD_OBJECT);
        let (island, input, ..) = free_island(&mut g);
        g.put_u32(island + 0x4c, island + 0x100).put_u32(island + 0x50, 2);
        integrate_island(&mut g, island, input);
    }

    /// A motion whose two slots name no class the kernels cover is a named gap, never a call of
    /// the lifted virtual.
    #[test]
    #[should_panic(expected = "physics.integrate: the motion 0x610c00 (vt[+8] 0x70208")]
    fn an_unported_motion_class_is_a_named_gap() {
        let mut g = guest(WORLD_OBJECT);
        let (island, input, ..) = free_island(&mut g);
        g.put_u32(0x0061_0e48, 0x0007_0208);
        integrate_island(&mut g, island, input);
    }

    #[test]
    fn cold_hinge_retries_the_same_island_once_after_solver_key() {
        use sim_havok::{island_solve as solve, joint, motion::SolverClass};

        let mut g = guest(WORLD_OBJECT);
        let (island, input, world, a, b) = free_island(&mut g);
        let list = island + 0x1000;
        let hinge = list + 0x100;
        let vt = list + 0x200;
        let buffer = list + 0x300;
        g.put_u32(island + island_integrate::ISLAND_CONSTRAINTS, list)
            .put_u32(island + island_integrate::ISLAND_CONSTRAINT_COUNT, 1)
            .put_u32(list, hinge)
            .put_u32(hinge, vt)
            .put_u32(vt + solve::CONSTRAINT_BUILD_SLOT, joint::HINGE_BUILD);
        let entities = g.u32(island + island_integrate::ISLAND_ENTITIES).unwrap();
        for (i, body, slot, class) in [
            (0, a, solve::CONSTRAINT_ENTITY_A, SolverClass::Keyframed),
            (1, b, solve::CONSTRAINT_ENTITY_B, SolverClass::Sphere),
        ] {
            let entity = g.u32(entities + 4 * i).unwrap();
            let table = g.u32(body).unwrap();
            let (accumulate, export) = class.slots();
            g.put_u32(hinge + slot, entity)
                .put_u32(table + solve::MOTION_ACCUMULATE_SLOT, accumulate)
                .put_u32(table + solve::MOTION_EXPORT_SLOT, export)
                .put_u32(body + solve::MOTION_ACCUMULATOR, 0xfeed_0000 + i);
        }
        // put_u32 maps the otherwise absent page at 0x00484000.
        g.put_u32(solve::SOLVER_BUFFER, buffer)
            .put_u32(buffer + solve::BUFFER_BASE, SPARE)
            .put_u32(buffer + solve::BUFFER_SIZE, 0x1000)
            .put_u8(solve::TABLES_READY, 0);

        let mut shell = Shell::new(BLOCK);
        shell.step_world = world;
        shell.stage = Stage::IslandIntegrate { island, input };
        shell.after_int = Stage::Finished;
        let key = Want::new(C::SolverKey);
        assert_eq!(key.target, 0x0031_c7d0);
        assert_eq!(shell.advance(&mut g, 0).unwrap(), Next::Call(key));
        assert_eq!(shell.stage, Stage::IntegratePairs { island, input });

        // Return without setting the ready byte. A retry of the key call,
        // a memory fault or any unrelated panic must fail this test.
        let tables = || solve::fallbacks().0[solve::Fallback::Tables as usize].1;
        let before = tables();
        let retry = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| shell.advance(&mut g, 0)));
        if logging::gap::panics() {
            let panic = retry.expect_err("expected a cold-table gap on the second advance");
            let message = panic.downcast_ref::<String>().expect("formatted solver gap");
            assert!(message.contains("physics.solve: the island solve declined (tables:"), "{message}");
        } else {
            assert_eq!(retry.unwrap().unwrap(), Next::Done);
        }
        assert!(tables() > before);
        assert_eq!(g.u32(a + solve::MOTION_ACCUMULATOR).unwrap(), 0xfeed_0000);
        assert_eq!(g.u32(b + solve::MOTION_ACCUMULATOR).unwrap(), 0xfeed_0001);
        assert_eq!(g.u8(buffer + solve::BUFFER_BUSY).unwrap(), 0);
        assert_eq!(g.u8(solve::TABLES_READY).unwrap(), 0);
    }

    /// `0x31c100` is `sim_havok::island_solve`, run inline, with no lifted entry behind it: an
    /// island with pairs that the model declines (here, words it cannot read) is a named stop.
    #[test]
    #[should_panic(expected = "physics.solve: the island solve declined (")]
    fn the_island_solve_is_inline_and_a_decline_is_a_named_stop() {
        let mut g = guest(WORLD_OBJECT);
        g.map(0x0061_0000, 0x1000);
        let island = 0x0061_0000;
        g.put_u32(island + 0x20, WORLD_OBJECT).put_u32(island + 0x5c, 3);
        let mut shell = Shell::new(BLOCK);
        (shell.step_world, shell.stage, shell.after_int) = (WORLD_OBJECT, Stage::IntegratePairs { island, input: WORLD_OBJECT + 0x800 }, Stage::Finished);
        while let Next::Call(_) = shell.advance(&mut g, 0).unwrap() {}
    }

    /// The shell is the island solve's only caller, so a decline is counted for `havok.islands`
    /// before its named stop. The counters are process-wide and only grow, so the test asks for
    /// growth, not a value.
    #[test]
    fn the_shell_counts_an_island_solve_decline_for_the_agent_api() {
        let declined = || island_solve::fallbacks().0.iter().map(|(_, n)| n).sum::<u64>();
        let before = declined();
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut g = guest(WORLD_OBJECT);
            g.map(0x0061_0000, 0x1000);
            let island = 0x0061_0000;
            g.put_u32(island + 0x20, WORLD_OBJECT).put_u32(island + 0x5c, 3);
            let mut shell = Shell::new(BLOCK);
            (shell.step_world, shell.stage, shell.after_int) = (WORLD_OBJECT, Stage::IntegratePairs { island, input: WORLD_OBJECT + 0x800 }, Stage::Finished);
            while let Next::Call(_) = shell.advance(&mut g, 0).unwrap() {}
        }));
        // Tests run with gaps as panics; a release build logs the gap and carries on.
        let _ = stopped;
        assert!(declined() > before, "the decline was not counted");
    }

    /// `0x316b30` is `sim_havok::deactivation::test`, inline and with no call out: the island's
    /// times grow by `dt`; past the first limit it falls by it and every entity's deactivator must
    /// find its entity at rest, the count in `+0x2c` running to 5 before the island deactivates;
    /// past the second limit the second time falls and the deactivators' second slot answers.
    #[test]
    fn the_deactivation_test_counts_up_to_five_resting_passes_past_the_first_limit() {
        let mut g = guest(WORLD_OBJECT);
        g.map(0x0061_0000, 0x2000);
        let (island, world, ents, e1, e2, d1, table, motion) = (0x0061_0000, 0x0061_0200, 0x0061_0300, 0x0061_0340, 0x0061_0380, 0x0061_0400, 0x0061_0600, 0x0061_0800);
        g.put_f32(island + 0x34, 0.5).put_f32(island + 0x38, 0.25).put_u32(island + 0x20, world);
        g.put_f32(world + 0x30, 0.75).put_f32(world + 0x34, 1.0);
        g.put_u32(island + 0x3c, ents).put_u32(island + 0x40, 2).put_u32(ents, e1).put_u32(ents + 4, e2);
        // The first entity has Havok's deactivator, whose references are its motion's state (at
        // rest); the second has none.
        g.put_u32(e1 + 0x54, d1).put_u32(e1 + 0x3c, motion).put_u32(d1, table);
        g.put_u32(table + 0x14, deactivation::Deactivator::HAVOK_A).put_u32(table + 0x18, deactivation::Deactivator::HAVOK_B);
        g.put_f32(motion + 0x3c, 1.0).put_f32(d1 + 0x2c, 1.0).put_f32(d1 + 0x4c, 1.0).put_f32(d1 + 8, 1.0);
        for at in [0x50, 0x54, 0x58, 0x5c] {
            g.put_f32(d1 + at, 0.1);
        }
        let step = BLOCK + STEP_ARGS;
        g.put_f32(step, 0.5);
        let times = |g: &FakeGuest| (f32::from_bits(g.u32(island + 0x34).unwrap()), f32::from_bits(g.u32(island + 0x38).unwrap()));
        // 0.5 + 0.5 = 1.0 > 0.75: the first time falls to 0.25; the first entity rests, the second
        // has no deactivator, so the verdict is no and the count stays.
        assert!(!deactivation_test(&mut g, island, step).unwrap());
        assert_eq!((times(&g), g.u8(island + 0x2c).unwrap()), ((0.25, 0.75), 0));
        // With one entity at rest, the count runs 0 to 5 and the sixth pass says yes.
        g.put_u32(island + 0x40, 1);
        let mut outs = Vec::new();
        for _ in 0..6 {
            g.put_f32(island + 0x34, 0.5);
            outs.push(deactivation_test(&mut g, island, step).unwrap());
        }
        assert_eq!((outs, g.u8(island + 0x2c).unwrap()), (vec![false, false, false, false, false, true], 0));
        // Below the first limit but past the second, the second time falls and the second slot answers.
        g.put_f32(island + 0x34, 0.0).put_f32(island + 0x38, 1.0).put_f32(step, 0.125);
        assert!(deactivation_test(&mut g, island, step).unwrap());
        assert_eq!(times(&g), (0.125, 0.125));
        // Neither limit passed: no.
        g.put_f32(island + 0x34, 0.0).put_f32(island + 0x38, 0.0);
        assert!(!deactivation_test(&mut g, island, step).unwrap());
        // A deactivator that never rests keeps the island.
        g.put_u32(table + 0x18, deactivation::Deactivator::NEVER).put_f32(island + 0x38, 1.0);
        assert!(!deactivation_test(&mut g, island, step).unwrap());
    }

    /// A deactivator as its constructor `0x314710` leaves it, both reference centres `FLT_MAX`:
    /// its first check squares to an infinite distance, which is no gap (every float exception is
    /// masked) but an awake entity whose references move to its motion, so the next check finds
    /// it at rest and the island can deactivate.
    #[test]
    fn a_fresh_deactivator_wakes_once_and_then_rests() {
        let mut g = guest(WORLD_OBJECT);
        g.map(0x0061_0000, 0x2000);
        let (island, world, ents, e1, d1, table, motion) = (0x0061_0000, 0x0061_0200, 0x0061_0300, 0x0061_0340, 0x0061_0400, 0x0061_0600, 0x0061_0800);
        g.put_f32(island + 0x34, 0.5).put_u32(island + 0x20, world).put_f32(world + 0x30, 0.75).put_f32(world + 0x34, 1.0);
        g.put_u32(island + 0x3c, ents).put_u32(island + 0x40, 1).put_u32(ents, e1);
        g.put_u32(e1 + 0x54, d1).put_u32(e1 + 0x3c, motion).put_u32(d1, table);
        g.put_u32(table + 0x14, deactivation::Deactivator::HAVOK_A).put_u32(table + 0x18, deactivation::Deactivator::HAVOK_B);
        for lane in 0..4 {
            g.put_f32(d1 + 0x10 + 4 * lane, f32::MAX).put_f32(d1 + 0x30 + 4 * lane, f32::MAX);
        }
        g.put_f32(d1 + 0x2c, 1.0).put_f32(d1 + 0x4c, 1.0).put_f32(d1 + 8, 1.0);
        for (at, v) in [(0x50, 0.01), (0x54, 0.005), (0x58, 0.1), (0x5c, 0.2)] {
            g.put_f32(d1 + at, v);
        }
        g.put_f32(motion + 0xb0, 4.0).put_f32(motion + 0xb4, -2.0).put_f32(motion + 0x3c, 1.0);
        let step = BLOCK + STEP_ARGS;
        g.put_f32(step, 0.5);
        assert!(!deactivation_test(&mut g, island, step).unwrap());
        assert_eq!((g.u32(d1 + 0x10).unwrap(), g.u32(d1 + 0x14).unwrap()), (4.0f32.to_bits(), (-2.0f32).to_bits()), "the reference moved");
        assert_eq!(g.u8(island + 0x2c).unwrap(), 0);
        g.put_f32(island + 0x34, 0.5);
        assert!(!deactivation_test(&mut g, island, step).unwrap());
        assert_eq!(g.u8(island + 0x2c).unwrap(), 1, "the second check is at rest");
    }

    /// A deactivator no kernel class covers is a named gap, never a call of the lifted virtual.
    #[test]
    #[should_panic(expected = "physics.deactivation: the deactivation test declined (deactivator)")]
    fn an_unported_deactivator_is_a_named_gap() {
        let mut g = guest(WORLD_OBJECT);
        g.map(0x0061_0000, 0x2000);
        let (island, world, ents, e1, d1, table) = (0x0061_0000, 0x0061_0200, 0x0061_0300, 0x0061_0340, 0x0061_0400, 0x0061_0600);
        g.put_f32(island + 0x34, 0.5).put_u32(island + 0x20, world).put_f32(world + 0x30, 0.75).put_f32(world + 0x34, 1.0);
        g.put_u32(island + 0x3c, ents).put_u32(island + 0x40, 1).put_u32(ents, e1);
        g.put_u32(e1 + 0x54, d1).put_u32(d1, table).put_u32(table + 0x14, 0x0070_0140);
        g.put_f32(BLOCK + STEP_ARGS, 0.5);
        let _ = deactivation_test(&mut g, island, BLOCK + STEP_ARGS);
    }

    #[test]
    fn a_pending_entry_is_kept_destroyed_or_synced_by_its_count_and_flag() {
        let mut g = guest(WORLD_OBJECT);
        let (list, table) = (0x0060_4000, 0x0060_5000);
        g.map(list, 0x1000).map(table, 0x1000);
        // Three entries over one table whose slot 0 is the destructor; the
        // cursor starts at -1 over a count of 3.
        // The second lies in the range `0x279740` keeps: from `0x80061000` up by `[0x54771c]`.
        let entries = [0x0060_4100, 0x8006_1100, 0x0060_4300];
        g.map(0x8006_1000, 0x1000).put_u8(0x0054_76f8, 1).put_u32(0x0054_771c, 0x1000);
        for (i, &e) in entries.iter().enumerate() {
            g.put_u32(list + 4 * i as u32, e).put_u32(e, table);
        }
        // The first entry's component has the flag byte set; the others have no component.
        g.put_u32(entries[0] + 0x44, entries[0] + 0x80).put_u8(entries[0] + 0x80 + 0x29, 1);
        g.put_u32(table, 0x0070_0020);
        g.put_u32(REC + 8, list).put_u32(REC + 0xc, 3).put_u32(REC + 0x14, u32::MAX);
        // Counts 2, 1, 1: the first only falls; the second reaches 0 and is
        // kept; the third reaches 0 and is destroyed.
        g.put_u16(entries[0] + 6, 2).put_u16(entries[1] + 6, 1).put_u16(entries[2] + 6, 1);
        let calls = run(&mut g, |_, _| 0);
        let pending: Vec<_> = calls
            .iter()
            .filter(|w| matches!(w.callee, C::Destroy | C::Sync))
            .collect();
        assert_eq!(
            pending.iter().map(|w| w.callee).collect::<Vec<_>>(),
            // Entry 0: count 2 to 1, flag set, no sync. Entry 1: count 0, kept
            // (count 1), flag clear, sync. Entry 2: count 0, destroyed, flag
            // clear, sync. Then the tail.
            [C::Sync, C::Destroy, C::Sync]
        );
        let destroy = pending.iter().find(|w| w.callee == C::Destroy).unwrap();
        assert_eq!((destroy.target, destroy.ecx, destroy.args.clone()), (0x0070_0020, Some(entries[2]), vec![1]));
        assert_eq!((g.u16(entries[0] + 6).unwrap(), g.u16(entries[1] + 6).unwrap(), g.u16(entries[2] + 6).unwrap()), (1, 1, 0));
        assert_eq!((g.u32(REC + 0x14).unwrap(), g.u32(REC + 0xc).unwrap()), (u32::MAX, 0), "the tail resets the cursor and count");
    }

    /// A live monitor: its stream reserved and rewound before the step, as
    /// `0x1c3d67` does, and its records read into the timer after it.
    #[test]
    fn a_live_monitor_reserves_rewinds_and_flushes_the_timer_stream() {
        let mut g = guest(WORLD_OBJECT);
        g.put_u32(MONITOR_TIMER, 0x1234);
        let calls = run(&mut g, |_, _| 0);
        let order: Vec<_> = calls.iter().map(|w| w.callee).collect();
        assert_eq!(order, [C::MonitorReserve, C::MonitorRewind, C::Control, C::Clear, C::Control, C::Overflow, C::Bodies, C::MonitorFlush]);
        assert_eq!((calls[0].target, calls[0].args.clone()), (MONITOR_RESERVE, vec![MONITOR_BYTES]));
        assert_eq!(calls[1].target, MONITOR_REWIND);
        assert_eq!((calls[7].target, calls[7].ecx), (MONITOR_FLUSH, Some(0x1234)));
    }

    #[test]
    fn every_callee_is_declared_once_with_its_stores_inside_the_rows() {
        let mut seen = std::collections::BTreeSet::new();
        for (i, c) in CALLEES.iter().enumerate() {
            if c.entry != 0 {
                assert!(seen.insert(c.entry), "{} is declared twice", c.name);
            }
            let virtual_call = [C::Destroy, C::Listener, C::LifoBlock, C::LifoRelease, C::LifoGrow, C::LifoTake, C::Aabb, C::BroadphaseUpdate, C::AgentCollide, C::ContactAdd, C::Listener1, C::LifoAlloc, C::LifoFree, C::BroadphaseQuery]
                .iter()
                .any(|v| *v as usize == i);
            assert_eq!(virtual_call, c.entry == 0, "only the virtuals have no fixed entry");
        }
        let fixed: Vec<u32> = CALLEES.iter().map(|c| c.entry).filter(|&e| e != 0).collect();
        assert_eq!(fixed, GUEST_CALLS);
        let row = crate::sim_tick::SYSTEMS.iter().find(|r| r.entry == ENTRY).expect("row 11");
        for c in CALLEES {
            for store in c.reads.union(c.writes).iter() {
                assert!(row.reads.union(row.writes).contains(store), "{} touches {}", c.name, store.name());
            }
        }
    }
}
