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
//! | 6 | MXCSR `\|= 0x1f80`; `0x311100(world, &{dt, 1/dt})` | [`Callee::Step`], [`Want::mxcsr`] |
//! | 7 | MXCSR `&= !0x3f`; `0x3212c5` (`_clearfp`) | [`Callee::Clear`], the MXCSR edit on that call |
//! | 8 | `_controlfp(0x9001f, 0xfffff)`; `0x278f00`; `0x1c4260`; `0x146bf0` | [`Callee::Control`], [`Callee::Overflow`], [`Callee::Bodies`], [`Callee::Pressure`] |
//! | 9 | timer object set: `0x2d8ab0` | the same named panic |
//! | 10 | walk depth `[0x51ecb0]` += 1; record byte `+0x18` = 0 | the same stores |
//! | 11 | the world's body iterator `0x2797a0`; per hit `0x1c4a20(entity)` | [`Callee::Next`], [`Callee::Sync`] |
//! | 12 | walk depth -= 1 | the same store |
//! | 13 | the pending list `[rec + 8]`, cursor `+0x14`, count `+0xc`: each entry's count `[e + 6]` falls; at 0 `0x279740(e)` keeps it at 1 or its virtual `[[e]](1)` destroys it; then `0x30bc40(e, &byte)` and, when the byte is 0, `0x1c4a20(e)` | [`Callee::Special`], [`Callee::Destroy`], [`Callee::Flag`], [`Callee::Sync`] |
//! | 14 | `0x278300` (edi = record): the list's tail, which resets cursor and count | [`Callee::Tail`] |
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
const STEP_ARGS: u32 = 0;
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
    /// `0x311100`: the world step (thiscall, `ret 4`).
    Step,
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
pub const CALLEES: [Declared; 12] = [
    declared(0x0014_6bf0, "physics_pressure_check", PHYSICS, PHYSICS),
    declared(0x0032_12d6, "controlfp", StoreSet::EMPTY, StoreSet::EMPTY),
    declared(0x0031_1100, "havok_world_step", BOTH, BOTH),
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
    0x0031_1100,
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
        let mut call = GuestCall::new(self.target).reserve(GUEST_RESERVE.wrapping_add(FRAME)).args(self.args.iter().copied());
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
}

impl Shell {
    /// A shell whose locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Shell { block, stage: Stage::Start, world: 0, record: 0 }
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
                    let world = m.u32(WORLD)?;
                    self.stage = Stage::Clear;
                    let mut want = Want::new(Callee::Step).ecx(world).args(&[self.block.wrapping_add(STEP_ARGS)]);
                    want.mxcsr = Some((u32::MAX, MXCSR_MASKS));
                    return Ok(Next::Call(want));
                }
                Stage::Clear => {
                    self.stage = Stage::ControlAfter;
                    let mut want = Want::new(Callee::Clear);
                    want.mxcsr = Some((!MXCSR_FLAGS, 0));
                    return Ok(Next::Call(want));
                }
                Stage::ControlAfter => {
                    self.stage = Stage::Overflow;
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

    /// The loop's test: another entry while the cursor, advanced, is below
    /// the count (both signed), else the tail.
    fn pending(&self, m: &dyn GuestMemory) -> Result<Stage, MemFault> {
        let cursor = m.u32(self.record.wrapping_add(0x14))?;
        let count = m.u32(self.record.wrapping_add(0xc))?;
        Ok(if (cursor.wrapping_add(1) as i32) < count as i32 { Stage::Entry } else { Stage::Tail { record: self.record } })
    }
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
        for page in [0x0051_e000, 0x0051_0000, 0x0047_f000, 0x0046_1000, 0x0045_d000, BLOCK, REC, TIME_RECORD, WORLD_OBJECT] {
            g.map(page, 0x1000);
        }
        g.put_u32(WORLD, world).put_u32(TIME, TIME_RECORD).put_f32(TIME_RECORD + 4, 0.25).put_f32(ONE, 1.0);
        g.put_u32(STEP_RECORD, REC).put_u32(REC + 0xc, 0).put_u32(REC + 0x14, u32::MAX);
        g.put_u8(MONITOR_BYTE, 0x55).put_u16(WALK_DEPTH, 7);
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
        assert_eq!(order, [C::Pressure, C::Control, C::Step, C::Clear, C::Control, C::Overflow, C::Bodies, C::Pressure, C::Next, C::Tail]);
        assert_eq!(calls[1].args, CONTROL_BEFORE);
        assert_eq!(calls[4].args, CONTROL_AFTER);
        assert_eq!((calls[2].ecx, calls[2].target, calls[2].mxcsr), (Some(WORLD_OBJECT), 0x0031_1100, Some((u32::MAX, 0x1f80))));
        assert_eq!(calls[3].mxcsr, Some((!0x3f, 0)));
        assert_eq!(calls.iter().filter(|w| w.mxcsr.is_some()).count(), 2, "only the step and the clear edit MXCSR");
        assert_eq!(calls[9].edi, Some(REC));
        // The step's argument: dt and 1 / dt, in the shell's block.
        assert_eq!(calls[2].args, [BLOCK + STEP_ARGS]);
        assert_eq!((g.f32(BLOCK).unwrap(), g.f32(BLOCK + 4).unwrap()), (0.25, 4.0));
        assert_eq!((g.u8(MONITOR_BYTE).unwrap(), g.u8(REC + 0x18).unwrap(), g.u16(WALK_DEPTH).unwrap()), (0, 0, 7));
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
            assert!(seen.insert(c.entry), "{} is declared twice", c.name);
            assert_eq!(i == C::Destroy as usize, c.entry == 0, "only the destructor has no fixed entry");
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
