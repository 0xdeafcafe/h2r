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
//! | 4 | `{dt, [0x45dbc0] / dt}` on the stack (the `divss` raises its sticky flags in MXCSR); `0x146bf0` | [`Callee::Pressure`], the flags as that call's MXCSR edit |
//! | 5 | `_controlfp(0x9001f, 0x8001f)` | [`Callee::Control`] |
//! | 6 | MXCSR `\|= 0x1f80`; `0x311100(world, &{dt, 1/dt})`, which is the collide phase `0x30fcb0` then the integrate phase `0x30fef0` | the two frames below, inline; [`Want::mxcsr`] on the first call after |
//! | 7 | MXCSR `&= !0x3f`; `0x3212c5` (`_clearfp`) | [`Callee::Clear`], the MXCSR edit on that call |
//! | 8 | `_controlfp(0x9001f, 0xfffff)`; `0x278f00`; `0x1c4260`; `0x146bf0` | [`Callee::Control`], [`Callee::Overflow`], [`Callee::Bodies`], [`Callee::Pressure`] |
//! | 9 | timer object set: `0x2d8ab0` | the same named panic |
//! | 10 | walk depth `[0x51ecb0]` += 1; record byte `+0x18` = 0 | the same stores |
//! | 11 | the world's body iterator `0x2797a0`; per hit `0x1c4a20(entity)` | [`Callee::Next`], [`Callee::Sync`] |
//! | 12 | walk depth -= 1 | the same store |
//! | 13 | the pending list `[rec + 8]`, cursor `+0x14`, count `+0xc`: each entry's count `[e + 6]` falls; at 0 `0x279740(e)` keeps it at 1 or its virtual `[[e]](1)` destroys it; then `0x30bc40(e, &byte)` and, when the byte is 0, `0x1c4a20(e)` | [`Callee::Special`], [`Callee::Destroy`], [`Callee::Flag`], [`Callee::Sync`] |
//! | 14 | `0x278300` (edi = record): the list's tail, which resets cursor and count | [`Callee::Tail`] |
//!
//! The step wrapper `0x311100` and the collide phase `0x30fcb0` are Rust
//! here too (slice HV3), over the registers retail uses: the collide
//! phase's four step terms run on [`sim_havok::fp::X87`] under the control
//! word `_controlfp` just set. The pending pass `0x30f6b0` and the two
//! removal passes `0x30fc30` and `0x30cda0` are stages of the shell too
//! (slice HV3); what they call (the overflow lock and unlock, the island
//! merge, the removals, `0x279740` and the destructor) is a callout
//! ([`Callee::Lock`] to [`Callee::Integrate`]). Their frame replays
//! (`sim_physics::world_passes`) stay installed only for the lifted
//! integrate phase `0x30fef0`, the one lifted caller left (slice HV4).
//! `0x311100` and `0x30fcb0` have no hook and no
//! lifted caller: the save and revert bracket `0x1c2b10` is Rust too
//! ([`crate::havok_bracket`]) and steps through [`Shell::step_only`].
//!
//! The float environment is the one thing no callout carries today:
//! the shell's `stmxcsr`, `or`, `ldmxcsr` and the `and` after the step
//! change the CPU's MXCSR, so the call that follows each carries the edit
//! ([`guest_layout::entry::GuestCall::mxcsr`]). The x87 control word is set
//! by the lifted `_controlfp` the shell calls, as retail does.
//!
//! The sequencer [`Shell`] is plain Rust over guest memory and returns what
//! to call next; the row ([`ROW`]) makes each call, so
//! `tests/sim_havok_differential.rs::havok_shell_matches_lifted` drives it
//! beside the lifted body with every callee stubbed and logged.
//!
//! Stores. The step record, the walk depth, the timer object and the world
//! pointer are Halo's physics globals, not a store; the Havok heap is the
//! `Physics` store and is imported once when the row leaves. A callee that
//! writes the object table declares `Objects`: its seam imports the table
//! after it.

use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::{Access, StoreId, StoreSet, Tick};

use crate::sim_tick::{Callee as Declared, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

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
pub const FRAME: u32 = 0x30;
/// Where the step's `{dt, 1 / dt}` sits in the shell's block.
pub const STEP_ARGS: u32 = 0;
const ITERATOR: u32 = 0x10;
const FLAG_SLOT: u32 = 0x28;

/// Every guest function the shell calls, in the order [`CALLEES`] declares
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// `0x146bf0`: the memory pressure check.
    Pressure,
    /// `0x3212d6`: `_controlfp(new, mask)`.
    Control,
    /// `0x278eb0`: locks an island's overflow use (cdecl `(island)`).
    Lock,
    /// `0x278ed0`: unlocks it (cdecl `(island)`).
    Unlock,
    /// `0x30f030`: merges two islands (thiscall world, `(a, b)`, `ret 8`).
    Merge,
    /// `0x278e60`: opens the overflow mark of an island (cdecl `(island)`).
    MarkOpen,
    /// `0x3175e0`: an island's broadphase pass (thiscall island, `(broadphase, input)`, `ret 8`).
    Broadphase,
    /// `0x317950`: an island's adaptive pair pass (thiscall island, `(input)`, `ret 4`).
    PairAdaptive,
    /// `0x317c00`: an island's plain pair pass (thiscall island, `(input)`, `ret 4`).
    PairPlain,
    /// `0x278e80`: closes the overflow mark of an island (cdecl `(island)`).
    MarkClose,
    /// A listener's virtual `[[l] + 4]` (thiscall, `ecx` = the listener,
    /// `(first, step)`, `ret 8`): the island listeners' `(island, step)` and
    /// the step listeners' `(world, step)`.
    Listener,
    /// `0x30f800`: removes an entity from its island (thiscall world,
    /// `(scratch byte, entity)`, `ret 8`).
    EntityRemove,
    /// `0x30ca30`: removes a constraint from its island (thiscall world,
    /// `(scratch byte, constraint)`, `ret 8`).
    ConstraintRemove,
    /// `0x30fef0`: the integrate phase (thiscall world, `ret 4`).
    Integrate,
    /// `0x3212c5`: `_clearfp`.
    Clear,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0x1c4260`: bodies to objects.
    Bodies,
    /// `0x2797a0`: the body iterator's next (`ecx` = iterator, `al` = more).
    Next,
    /// `0x1c4a20`: one entity's body to its object (`ecx` = entity).
    Sync,
    /// `0x279740`: whether a pending entry is kept (cdecl, `al`).
    Special,
    /// `0x30bc40`: an entry's flag byte (thiscall, `ret 4`, `eax` = the byte's address).
    Flag,
    /// A pending entry's virtual destructor, `[[e]]` (thiscall, `ret 4`).
    Destroy,
    /// `0x278300`: the list's tail (`edi` = record).
    Tail,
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
pub const CALLEES: [Declared; 23] = [
    declared(0x0014_6bf0, "physics_pressure_check", PHYSICS, PHYSICS),
    declared(0x0032_12d6, "controlfp", StoreSet::EMPTY, StoreSet::EMPTY),
    declared(0x0027_8eb0, "havok_overflow_lock", BOTH, BOTH),
    declared(0x0027_8ed0, "havok_overflow_unlock", BOTH, BOTH),
    declared(0x0030_f030, "havok_island_merge", BOTH, BOTH),
    declared(0x0027_8e60, "havok_overflow_mark_open", BOTH, BOTH),
    declared(0x0031_75e0, "havok_island_broadphase", BOTH, BOTH),
    declared(0x0031_7950, "havok_pair_pass_adaptive", BOTH, BOTH),
    declared(0x0031_7c00, "havok_pair_pass", BOTH, BOTH),
    declared(0x0027_8e80, "havok_overflow_mark_close", BOTH, BOTH),
    // Not a function: the target is the listener's table's, read at the call.
    declared(0, "havok_listener", BOTH, BOTH),
    declared(0x0030_f800, "havok_entity_remove", BOTH, BOTH),
    declared(0x0030_ca30, "havok_constraint_remove", BOTH, BOTH),
    declared(0x0030_fef0, "havok_integrate_phase", BOTH, BOTH),
    declared(0x0032_12c5, "clearfp", StoreSet::EMPTY, StoreSet::EMPTY),
    declared(0x0027_8f00, "physics_overflow", BOTH, BOTH),
    declared(0x001c_4260, "bodies_to_objects", PHYSICS, BOTH),
    declared(0x0027_97a0, "body_iterator_next", PHYSICS, StoreSet::EMPTY),
    declared(0x001c_4a20, "entity_sync", PHYSICS, OBJECTS),
    declared(0x0027_9740, "pending_kept", StoreSet::EMPTY, StoreSet::EMPTY),
    declared(0x0030_bc40, "pending_flag", PHYSICS, StoreSet::EMPTY),
    // Not a function: the target is the entry's table's, read at the call.
    declared(0, "pending_destroy", BOTH, BOTH),
    declared(0x0027_8300, "pending_tail", PHYSICS, PHYSICS),
];

/// Every fixed function the row calls, for the lift (`calls_guest_slice`).
pub const GUEST_CALLS: &[u32] = &[
    0x0014_6bf0,
    0x0032_12d6,
    0x0027_8eb0,
    0x0027_8ed0,
    0x0030_f030,
    0x0027_8e60,
    0x0031_75e0,
    0x0031_7950,
    0x0031_7c00,
    0x0027_8e80,
    0x0030_f800,
    0x0030_ca30,
    0x0030_fef0,
    0x0032_12c5,
    0x0027_8f00,
    0x001c_4260,
    0x0027_97a0,
    0x001c_4a20,
    0x0027_9740,
    0x0030_bc40,
    0x0027_8300,
];

/// One guest call the shell makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub callee: Callee,
    /// The address to call: the callee's entry, or the destructor read from
    /// the entry's table.
    pub target: u32,
    pub ecx: Option<u32>,
    pub edi: Option<u32>,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
    /// MXCSR becomes `(mxcsr & and) | or` before the call.
    pub mxcsr: Option<(u32, u32)>,
}

impl Want {
    fn new(callee: Callee) -> Self {
        Want { callee, target: CALLEES[callee as usize].entry, ecx: None, edi: None, args: Vec::new(), mxcsr: None }
    }

    fn ecx(mut self, v: u32) -> Self {
        self.ecx = Some(v);
        self
    }

    fn args(mut self, v: &[u32]) -> Self {
        self.args = v.to_vec();
        self
    }

    /// The call with the shell's frame and the tick record kept clear.
    pub fn guest_call(&self) -> GuestCall {
        self.guest_call_reserving(GUEST_RESERVE.wrapping_add(FRAME))
    }

    /// The call with `reserve` bytes below the entry's `ESP` kept clear: the
    /// checkpoint bracket's entry has no tick record
    /// ([`crate::havok_bracket`]).
    pub fn guest_call_reserving(&self, reserve: u32) -> GuestCall {
        let mut call = GuestCall::new(self.target).reserve(reserve).args(self.args.iter().copied());
        if let Some(v) = self.ecx {
            call = call.ecx(v);
        }
        if let Some(v) = self.edi {
            call = call.edi(v);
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
    Control,
    Step,
    /// The first pending pass returned.
    CollideIslands,
    /// Island `i`'s collide (`0x317d30`, inline) is next.
    IslandCall { i: u32 },
    /// Island `i`'s overflow mark is open: its broadphase pass is next.
    IslandOpened { i: u32, island: u32, broadphase: u32 },
    /// The broadphase pass returned: the pair pass the world's flag picks.
    IslandBroadphased { i: u32, island: u32 },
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
    Integrate,
    Clear,
    ControlAfter,
    Overflow,
    Bodies,
    PressureAfter,
    Walk,
    /// The iterator's next returned.
    Visit,
    /// An entity's sync returned: ask for the next.
    Again,
    WalkDone,
    /// The top of the pending loop, the cursor not yet advanced.
    Entry,
    /// `0x279740` returned for an entry whose count reached 0.
    Special { entry: u32 },
    /// The entry's count and destruction are settled: ask its flag.
    Flag { entry: u32 },
    /// `0x30bc40` returned the address of the flag byte.
    Judge { entry: u32 },
    /// The loop's test, with the record loaded again.
    Test,
    Tail { record: u32 },
    Finished,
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
    walk_island: bool,
    walk_arg: u32,
    after_walk: Stage,
    /// Where a pending or removal pass in progress returns to, and whether
    /// the removal pass is the constraints'.
    after_pass: Stage,
    constraints: bool,
    /// Only the step: the checkpoint bracket's (`0x1c2b10`) tail, which
    /// sets the float environment, steps and restores it, and returns.
    step_only: bool,
}

impl Shell {
    /// A shell whose locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Shell { block, stage: Stage::Start, world: 0, record: 0, step_world: 0, edit: None, walk_island: false, walk_arg: 0, after_walk: Stage::Finished, after_pass: Stage::Finished, constraints: false, step_only: false }
    }

    /// The step alone, from `_controlfp(0x9001f, 0x8001f)` to the
    /// `_controlfp` that restores it, with the step's `{dt, 1 / dt}` already
    /// at `block` ([`STEP_ARGS`] bytes in). The checkpoint bracket's tail
    /// (`0x1c2cb5..0x1c2d36`, [`crate::havok_bracket`]).
    pub fn step_only(block: u32) -> Self {
        Shell { block, stage: Stage::Control, world: 0, record: 0, step_world: 0, edit: None, walk_island: false, walk_arg: 0, after_walk: Stage::Finished, after_pass: Stage::Finished, constraints: false, step_only: true }
    }

    /// The next call, or [`Next::Done`]. `eax` is the last call's return
    /// value. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<Next, MemFault> {
        loop {
            match self.stage {
                Stage::Start => {
                    let world = m.u32(WORLD)?;
                    if world == 0 {
                        self.stage = Stage::Finished;
                        return Ok(Next::Done);
                    }
                    let time = m.u32(TIME)?;
                    let dt = m.u32(time.wrapping_add(4))?;
                    // `0x2e90a0(0)` is this store.
                    m.set_u8(MONITOR_BYTE, 0)?;
                    let record = m.u32(STEP_RECORD)?;
                    m.set_u8(record.wrapping_add(0x18), 1)?;
                    monitor_off(m, "before the step")?;
                    // `divss`: the quotient and the sticky flags it raises in the
                    // guest's MXCSR (masked, round to nearest, as the game runs).
                    let mut mxcsr = MXCSR_MASKS;
                    let one = u128::from(m.u32(ONE)?);
                    let inverse = simd::divss(&mut mxcsr, one, dt).expect("masked SSE") as u32;
                    m.set_u32(self.block.wrapping_add(STEP_ARGS), dt)?;
                    m.set_u32(self.block.wrapping_add(STEP_ARGS + 4), inverse)?;
                    self.stage = Stage::Control;
                    let mut want = Want::new(Callee::Pressure);
                    // The flags are the call's, the first the guest makes after the divide.
                    if mxcsr & MXCSR_FLAGS != 0 {
                        want.mxcsr = Some((u32::MAX, mxcsr & MXCSR_FLAGS));
                    }
                    return Ok(Next::Call(want));
                }
                Stage::Control => {
                    self.stage = Stage::Step;
                    return Ok(Next::Call(Want::new(Callee::Control).args(&CONTROL_BEFORE)));
                }
                Stage::Step => {
                    // `0x311100`, then `0x30fcb0`'s entry.
                    let world = m.u32(WORLD)?;
                    self.step_world = world;
                    self.edit = Some((u32::MAX, MXCSR_MASKS));
                    stream_off(m, "at the collide phase's entry")?;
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
                    self.stage = Stage::IslandOpened { i, island, broadphase };
                    return Ok(self.call(Want::new(Callee::MarkOpen).args(&[island])));
                }
                Stage::IslandOpened { i, island, broadphase } => {
                    let input = self.step_world.wrapping_add(W_INPUT);
                    self.stage = Stage::IslandBroadphased { i, island };
                    return Ok(self.call(Want::new(Callee::Broadphase).ecx(island).args(&[broadphase, input])));
                }
                Stage::IslandBroadphased { i, island } => {
                    // `0x317d4e`: the island's world says which pair pass runs.
                    let world = m.u32(island.wrapping_add(W_ISLAND_WORLD))?;
                    let adaptive = m.u8(world.wrapping_add(W_ADAPTIVE))? != 0;
                    let input = self.step_world.wrapping_add(W_INPUT);
                    self.stage = Stage::IslandPaired { i, island };
                    let pass = if adaptive { Callee::PairAdaptive } else { Callee::PairPlain };
                    return Ok(self.call(Want::new(pass).ecx(island).args(&[input])));
                }
                Stage::IslandPaired { i, island } => {
                    self.stage = Stage::IslandReturned { i };
                    return Ok(self.call(Want::new(Callee::MarkClose).args(&[island])));
                }
                Stage::IslandReturned { i } => {
                    let w = self.step_world;
                    if m.u32(w.wrapping_add(W_ISLAND_LISTENERS))? == 0 {
                        self.stage = self.next_island(m, i)?;
                        continue;
                    }
                    stream_off(m, "before the island listeners")?;
                    let islands = m.u32(w.wrapping_add(W_ISLANDS))?;
                    m.set_u8(w.wrapping_add(W_COLLIDING), 0)?;
                    let island = m.u32(islands.wrapping_add(i.wrapping_mul(4)))?;
                    // `0x3188c0(world, island, step)`, inline.
                    self.walk_island = true;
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
                        // The listener's virtual at slot 1: `(island or world, step)`.
                        let table = m.u32(listener)?;
                        let first = if self.walk_island { self.walk_arg } else { w };
                        let step = self.block.wrapping_add(STEP_ARGS);
                        let mut want = Want::new(Callee::Listener).ecx(listener).args(&[first, step]);
                        want.target = m.u32(table.wrapping_add(4))?;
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
                    stream_off(m, "after the island listeners")?;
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
                        self.stage = Stage::PendingLocked { i, a, b };
                        return Ok(self.call(Want::new(Callee::Lock).args(&[a])));
                    }
                }
                Stage::PendingLocked { i, a, b } => {
                    self.stage = Stage::PendingMerged { i, a };
                    return Ok(self.call(Want::new(Callee::Merge).ecx(self.step_world).args(&[a, b])));
                }
                Stage::PendingMerged { i, a } => {
                    self.stage = Stage::PendingNext { i };
                    return Ok(self.call(Want::new(Callee::Unlock).args(&[a])));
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
                        let scratch = self.block.wrapping_add(FLAG_SLOT);
                        let remove = if self.constraints { Callee::ConstraintRemove } else { Callee::EntityRemove };
                        return Ok(self.call(Want::new(remove).ecx(w).args(&[scratch, object])));
                    }
                }
                Stage::ReleaseCount { i } => {
                    let w = self.step_world;
                    let (list, _) = self.release_words();
                    let o = m.u32(m.u32(w.wrapping_add(list))?.wrapping_add(i.wrapping_mul(4)))?;
                    let refs = m.u16(o.wrapping_add(6))?.wrapping_sub(1);
                    m.set_u16(o.wrapping_add(6), refs)?;
                    if refs == 0 {
                        self.stage = Stage::ReleaseKept { i, o };
                        return Ok(self.call(Want::new(Callee::Special).args(&[o])));
                    }
                    self.stage = Stage::ReleaseNext { i };
                }
                Stage::ReleaseKept { i, o } => {
                    self.stage = Stage::ReleaseNext { i };
                    if eax & 0xff != 0 {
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
                    stream_off(m, "before the step listeners")?;
                    self.walk_island = false;
                    self.after_walk = Stage::Integrate;
                    self.stage = Stage::ListenStart;
                }
                Stage::Integrate => {
                    let w = self.step_world;
                    // `0x30feba`: the collide phase returns into the wrapper.
                    stream_off(m, "at the collide phase's exit")?;
                    self.stage = Stage::Clear;
                    let step = self.block.wrapping_add(STEP_ARGS);
                    return Ok(self.call(Want::new(Callee::Integrate).ecx(w).args(&[step])));
                }
                Stage::Clear => {
                    self.stage = Stage::ControlAfter;
                    let mut want = Want::new(Callee::Clear);
                    want.mxcsr = Some((!MXCSR_FLAGS, 0));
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
                    self.stage = Stage::Walk;
                    return Ok(Next::Call(Want::new(Callee::Pressure)));
                }
                Stage::Walk => {
                    monitor_off(m, "after the step")?;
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
                    return Ok(Next::Call(Want::new(Callee::Next).ecx(it)));
                }
                Stage::Visit => {
                    if eax & 0xff == 0 {
                        self.stage = Stage::WalkDone;
                        continue;
                    }
                    let it = self.block.wrapping_add(ITERATOR);
                    let second = m.u8(it.wrapping_add(1))? != 0;
                    let index = m.u32(it.wrapping_add(4))?;
                    let slot = m.u32(it.wrapping_add(8))?;
                    let world = m.u32(it.wrapping_add(0xc))?;
                    let bodies = m.u32(world.wrapping_add(if second { 0x14 } else { 8 }))?;
                    let body = m.u32(bodies.wrapping_add(index.wrapping_mul(4)))?;
                    let entities = m.u32(body.wrapping_add(0x3c))?;
                    let entity = m.u32(entities.wrapping_add(slot.wrapping_mul(4)))?;
                    self.stage = Stage::Again;
                    return Ok(Next::Call(Want::new(Callee::Sync).ecx(entity)));
                }
                Stage::Again => {
                    self.stage = Stage::Visit;
                    let it = self.block.wrapping_add(ITERATOR);
                    return Ok(Next::Call(Want::new(Callee::Next).ecx(it)));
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
                        return Ok(Next::Call(Want::new(Callee::Special).args(&[entry])));
                    }
                    self.stage = Stage::Flag { entry };
                }
                Stage::Special { entry } => {
                    self.stage = Stage::Flag { entry };
                    if eax & 0xff != 0 {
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
                    self.stage = Stage::Judge { entry };
                    let slot = self.block.wrapping_add(FLAG_SLOT);
                    return Ok(Next::Call(Want::new(Callee::Flag).ecx(entry).args(&[slot])));
                }
                Stage::Judge { entry } => {
                    self.stage = Stage::Test;
                    if m.u8(eax)? == 0 {
                        return Ok(Next::Call(Want::new(Callee::Sync).ecx(entry)));
                    }
                }
                Stage::Test => {
                    self.record = m.u32(STEP_RECORD)?;
                    self.stage = self.pending(m)?;
                }
                Stage::Tail { record } => {
                    self.stage = Stage::Finished;
                    let mut want = Want::new(Callee::Tail);
                    want.edi = Some(record);
                    return Ok(Next::Call(want));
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
        if self.walk_island { (W_ISLAND_LISTENER_LIST, W_ISLAND_LISTENERS) } else { (W_STEP_LISTENER_LIST, W_STEP_LISTENER_COUNT) }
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
/// (docs/engine/havok-collide.md).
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
/// The step functions' timer stream: on while `head < end`, and each step
/// function would then append a record.
pub const STREAM_HEAD: u32 = 0x0048_0154;
pub const STREAM_END: u32 = 0x0048_0158;
/// The x87 control word `_controlfp(0x9001f, 0x8001f)` leaves: 53-bit
/// precision, round to nearest, every exception masked.
pub const X87_CONTROL: u16 = 0x027f;

/// `cmp [head], [end]; jb`: a live stream is a gap, named.
fn stream_off(m: &dyn GuestMemory, when: &str) -> Result<(), MemFault> {
    let (head, end) = (m.u32(STREAM_HEAD)?, m.u32(STREAM_END)?);
    assert!(head >= end, "physics.step: the timer stream is on ({head:#x} < {end:#x}) {when}; its records have no port");
    Ok(())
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

    let mut x = sim_havok::fp::X87::new(X87_CONTROL);
    let wide = |bits: u32| f64::from(f32::from_bits(bits)).to_bits();
    let mut mul = |a: u64, b: u64| -> u32 {
        let r = x.mul(a, b).unwrap_or_else(|| panic!("physics.step: an x87 fault in a collide term ({a:#x} * {b:#x})"));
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
fn monitor_off(m: &dyn GuestMemory, when: &str) -> Result<(), MemFault> {
    let timer = m.u32(MONITOR_TIMER)?;
    assert!(
        timer == 0,
        "physics.shell: the monitor timer {timer:#x} at [{MONITOR_TIMER:#x}] is live {when}; the monitor stream (0x2d8910, 0x2d8890, 0x2d8ab0) has no port"
    );
    Ok(())
}

/// The `World` row: the [`Shell`] over the row's callouts.
pub const ROW: WorldRow = WorldRow { body: row_body, callees: &CALLEES };

fn row_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let mut shell = Shell::new(c.scratch(FRAME));
        let mut eax = 0;
        loop {
            match c.write(|m| shell.advance(m, eax))? {
                Next::Done => return Ok(()),
                Next::Call(want) => {
                    let callee = CALLEES[want.callee as usize];
                    let regs = c.call(a, &callee, want.guest_call()).await?;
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

    fn guest(world: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0051_e000, 0x0051_0000, 0x0047_f000, 0x0046_1000, 0x0045_d000, 0x0048_0000, BLOCK, REC, TIME_RECORD, WORLD_OBJECT] {
            g.map(page, 0x1000);
        }
        g.put_u32(WORLD, world).put_u32(TIME, TIME_RECORD).put_f32(TIME_RECORD + 4, 0.25).put_f32(ONE, 1.0);
        g.put_u32(STEP_RECORD, REC).put_u32(REC + 0xc, 0).put_u32(REC + 0x14, u32::MAX);
        g.put_u8(MONITOR_BYTE, 0x55).put_u16(WALK_DEPTH, 7);
        // The timer stream is off; the world's input record is its own page's tail.
        g.put_u32(STREAM_HEAD, 0x10).put_u32(STREAM_END, 0x10).put_u32(WORLD_OBJECT + W_INPUT_SOURCE, WORLD_OBJECT + 0x800);
        g
    }

    /// Run the shell, answering each call with `answer(call, memory)` as `eax`.
    fn run(g: &mut FakeGuest, mut answer: impl FnMut(&Want, &mut FakeGuest) -> u32) -> Vec<Want> {
        let mut shell = Shell::new(BLOCK);
        let (mut calls, mut eax) = (Vec::new(), 0);
        loop {
            match shell.advance(g, eax).unwrap() {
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
        assert_eq!(order, [C::Pressure, C::Control, C::Integrate, C::Clear, C::Control, C::Overflow, C::Bodies, C::Pressure, C::Next, C::Tail]);
        assert_eq!(calls[1].args, CONTROL_BEFORE);
        assert_eq!(calls[4].args, CONTROL_AFTER);
        assert_eq!((calls[2].ecx, calls[2].target, calls[2].mxcsr), (Some(WORLD_OBJECT), 0x0030_fef0, Some((u32::MAX, 0x1f80))));
        assert_eq!(calls[3].mxcsr, Some((!0x3f, 0)));
        assert_eq!(calls.iter().filter(|w| w.mxcsr.is_some()).count(), 2, "only the step and the clear edit MXCSR");
        assert_eq!(calls[9].edi, Some(REC));
        // The step's argument: dt and 1 / dt, in the shell's block.
        assert_eq!(calls[2].args, [BLOCK + STEP_ARGS]);
        assert_eq!((g.f32(BLOCK).unwrap(), g.f32(BLOCK + 4).unwrap()), (0.25, 4.0));
        assert_eq!((g.u8(MONITOR_BYTE).unwrap(), g.u8(REC + 0x18).unwrap(), g.u16(WALK_DEPTH).unwrap()), (0, 0, 7));
    }

    #[test]
    fn the_collide_phase_calls_its_passes_in_retails_order() {
        let mut g = guest(WORLD_OBJECT);
        let w = WORLD_OBJECT;
        let (islands, a, b) = (w + 0x400, 0x0060_3500, 0x0060_3600);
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
        g.put_u32(w + W_ISLAND_COUNT, 2).put_u32(w + W_PENDING, 3).put_u32(w + W_ISLAND_LISTENERS, 1);
        g.put_u32(w + W_BROADPHASE, 0xb0b0);
        // Three pending pairs (only the first has two islands), one entity in an
        // island to remove, and one constraint whose count falls to 0 and is destroyed.
        let (pairs, e1, e2, removals, object, constraints, con, ent3, table) =
            (0x0060_3900, 0x0060_3a00, 0x0060_3a40, 0x0060_3a80, 0x0060_3ac0, 0x0060_3b00, 0x0060_3b40, 0x0060_3b80, 0x0060_3bc0);
        g.put_u32(w + W_PAIRS, pairs).put_u32(pairs, e1).put_u32(pairs + 4, e2).put_u32(pairs + 8, e1).put_u32(pairs + 12, e1);
        g.put_u32(pairs + 16, e2).put_u32(pairs + 20, e2).put_u32(e1 + 0x44, 0xaa).put_u32(e2 + 0x44, 0xbb);
        g.put_u32(w + W_REMOVALS, removals).put_u32(w + W_REMOVALS_COUNT, 1).put_u32(removals, object);
        g.put_u32(object + 0x44, 1).put_u16(object + 6, 2);
        g.put_u32(w + W_CONSTRAINTS, constraints).put_u32(w + W_CONSTRAINTS_COUNT, 1).put_u32(constraints, con);
        g.put_u32(con + 0xc, ent3).put_u16(con + 6, 1).put_u32(con, table).put_u32(table, 0x0070_0020);
        g.put_u32(w + W_ITERATIONS, 4).put_f32(w + W_SCALE, 0.5);
        g.put_u32(input, 1).put_u32(input + 4, 2).put_u32(input + 8, 3).put_u32(input + 0xc, 4);
        // A close of the island marks leaves one more pending pair for the second pass.
        let calls = run(&mut g, |call, g| {
            if call.callee == C::MarkClose {
                g.put_u32(w + W_PENDING, 2);
            }
            0
        });
        let order: Vec<_> = calls.iter().map(|c| c.callee).take_while(|c| *c != C::Clear).skip(2).collect();
        assert_eq!(
            order,
            [
                C::Lock, C::Merge, C::Unlock,
                C::MarkOpen, C::Broadphase, C::PairPlain, C::MarkClose, C::Listener,
                C::MarkOpen, C::Broadphase, C::PairAdaptive, C::MarkClose, C::Listener,
                C::Lock, C::Merge, C::Unlock,
                C::EntityRemove, C::Special, C::Destroy, C::Listener, C::Integrate,
            ]
        );
        let at = |n: usize| &calls[2 + n];
        assert_eq!(at(0).mxcsr, Some((u32::MAX, 0x1f80)), "the first call after the control word carries the edit");
        assert_eq!(calls.iter().filter(|c| c.mxcsr.is_some()).count(), 2);
        assert_eq!(at(0).args, [0xaa]);
        assert_eq!((at(1).ecx, at(1).args.clone()), (Some(w), vec![0xaa, 0xbb]));
        assert_eq!(at(2).args, [0xaa]);
        assert_eq!(at(3).args, [a]);
        assert_eq!((at(4).ecx, at(4).args.clone()), (Some(a), vec![0xb0b0, w + W_INPUT]));
        assert_eq!((at(5).ecx, at(5).args.clone()), (Some(a), vec![w + W_INPUT]));
        assert_eq!(at(7).args, [a, BLOCK + STEP_ARGS]);
        assert_eq!((at(10).ecx, at(10).args.clone()), (Some(b), vec![w + W_INPUT]));
        assert_eq!(at(12).args, [b, BLOCK + STEP_ARGS]);
        assert_eq!((at(16).ecx, at(16).args.clone()), (Some(w), vec![BLOCK + FLAG_SLOT, object]));
        assert_eq!((at(18).target, at(18).ecx, at(18).args.clone()), (0x0070_0020, Some(con), vec![1]));
        assert_eq!(at(19).args, [w, BLOCK + STEP_ARGS]);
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

    #[test]
    #[should_panic(expected = "physics.step: the timer stream is on")]
    fn a_live_timer_stream_stops_the_step_by_name() {
        let mut g = guest(WORLD_OBJECT);
        g.put_u32(STREAM_HEAD, 0).put_u32(STREAM_END, 0x10);
        run(&mut g, |_, _| 0);
    }

    #[test]
    fn the_walk_syncs_each_entity_the_iterator_names() {
        let mut g = guest(WORLD_OBJECT);
        let (first, second, body_a, body_b, ents_a, ents_b) = (0x0060_3100, 0x0060_3200, 0x0060_3300, 0x0060_3400, 0x0060_3500, 0x0060_3600);
        g.put_u32(WORLD_OBJECT + 8, first).put_u32(WORLD_OBJECT + 0x14, second);
        g.put_u32(first + 4, body_a).put_u32(second + 8, body_b);
        g.put_u32(body_a + 0x3c, ents_a).put_u32(body_b + 0x3c, ents_b);
        g.put_u32(ents_a + 12, 0xaaaa).put_u32(ents_b + 4, 0xbbbb);
        // Two hits: the first array's body 1, slot 3; the second array's body 2, slot 1.
        let it = BLOCK + ITERATOR;
        let mut nexts = 0;
        let calls = run(&mut g, |w, g| match w.callee {
            C::Next => {
                nexts += 1;
                match nexts {
                    1 => {
                        g.put_u8(it + 1, 0).put_u32(it + 4, 1).put_u32(it + 8, 3);
                    }
                    2 => {
                        g.put_u8(it + 1, 1).put_u32(it + 4, 2).put_u32(it + 8, 1);
                    }
                    _ => {}
                }
                // Only `al` is the answer.
                u32::from(nexts <= 2) | 0x1234_5600
            }
            _ => 0,
        });
        let synced: Vec<_> = calls.iter().filter(|w| w.callee == C::Sync).map(|w| w.ecx.unwrap()).collect();
        assert_eq!(synced, [0xaaaa, 0xbbbb]);
        assert_eq!(nexts, 3);
    }

    #[test]
    fn a_pending_entry_is_kept_destroyed_or_synced_by_its_count_and_flag() {
        let mut g = guest(WORLD_OBJECT);
        let (list, table) = (0x0060_4000, 0x0060_5000);
        g.map(list, 0x1000).map(table, 0x1000);
        // Three entries over one table whose slot 0 is the destructor; the
        // cursor starts at -1 over a count of 3.
        let entries = [0x0060_4100, 0x0060_4200, 0x0060_4300];
        for (i, &e) in entries.iter().enumerate() {
            g.put_u32(list + 4 * i as u32, e).put_u32(e, table);
        }
        g.put_u32(table, 0x0070_0020);
        g.put_u32(REC + 8, list).put_u32(REC + 0xc, 3).put_u32(REC + 0x14, u32::MAX);
        // Counts 2, 1, 1: the first only falls; the second reaches 0 and is
        // kept; the third reaches 0 and is destroyed.
        g.put_u16(entries[0] + 6, 2).put_u16(entries[1] + 6, 1).put_u16(entries[2] + 6, 1);
        let mut specials = 0;
        let calls = run(&mut g, |w, g| match w.callee {
            C::Special => {
                specials += 1;
                u32::from(specials == 1)
            }
            // The flag byte is set for the first entry only.
            C::Flag => {
                let at = w.args[0];
                g.put_u8(at, u8::from(w.ecx == Some(entries[0])));
                at
            }
            _ => 0,
        });
        let pending: Vec<_> = calls
            .iter()
            .filter(|w| matches!(w.callee, C::Special | C::Destroy | C::Flag | C::Sync | C::Tail))
            .collect();
        assert_eq!(
            pending.iter().map(|w| w.callee).collect::<Vec<_>>(),
            // Entry 0: count 2 to 1, flag set, no sync. Entry 1: count 0, kept
            // (count 1), flag clear, sync. Entry 2: count 0, destroyed, flag
            // clear, sync. Then the tail.
            [C::Flag, C::Special, C::Flag, C::Sync, C::Special, C::Destroy, C::Flag, C::Sync, C::Tail]
        );
        let destroy = pending.iter().find(|w| w.callee == C::Destroy).unwrap();
        assert_eq!((destroy.target, destroy.ecx, destroy.args.clone()), (0x0070_0020, Some(entries[2]), vec![1]));
        assert_eq!((g.u16(entries[0] + 6).unwrap(), g.u16(entries[1] + 6).unwrap(), g.u16(entries[2] + 6).unwrap()), (1, 1, 0));
        assert_eq!(g.u32(REC + 0x14).unwrap(), 2, "the cursor stands on the last entry");
    }

    #[test]
    #[should_panic(expected = "physics.shell: the monitor timer")]
    fn a_live_monitor_timer_stops_the_row_by_name() {
        let mut g = guest(WORLD_OBJECT);
        g.put_u32(MONITOR_TIMER, 0x1234);
        run(&mut g, |_, _| 0);
    }

    #[test]
    fn every_callee_is_declared_once_with_its_stores_inside_the_rows() {
        let mut seen = std::collections::BTreeSet::new();
        for (i, c) in CALLEES.iter().enumerate() {
            if c.entry != 0 {
                assert!(seen.insert(c.entry), "{} is declared twice", c.name);
            }
            let virtual_call = i == C::Destroy as usize || i == C::Listener as usize;
            assert_eq!(virtual_call, c.entry == 0, "only the two virtuals have no fixed entry");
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
