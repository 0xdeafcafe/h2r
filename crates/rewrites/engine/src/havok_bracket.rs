//! The physics checkpoint bracket `0x001c2b10`, in Rust
//! (docs/engine/havok-world-design.md, slice HV11's bracket; the save,
//! revert and rebuild bracket of docs/engine/havok-step.md). Halo's save
//! (`0x001c3540`) calls it to take every object's physics body out of the
//! world, then steps the world once with the image's fixed step, so the
//! world holds no live body when the arena is copied.
//!
//! The bracket is an async entry (`hooks::Builder::implement_async`), not a
//! tick row: it runs from the save and revert lists, outside the tick, with
//! no seam. What it calls stays lifted until its own slice and is a guest
//! call of the entry ([`Callee`]); the step it makes is the shell's
//! ([`crate::havok_shell::Shell::step_only`]), so `0x311100` and `0x30fcb0`
//! have no caller left and are pruned.
//!
//! The bracket, in retail's order (`h2 disasm 0x1c2b10 150`):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 0 | `edi` = record `[0x51eca8]`; `0x278300`; `0x146bf0` | [`Callee::Tail`], [`crate::havok_pressure::Check`] inline |
//! | 1 | world `[0x51e9a4]`; a pending count `[w + 0x24]` above 0 is cleared | the same store |
//! | 2 | up to three passes, while the component pool `[0x51e9b8]` exists and its count `[pool + 0x3c]` is not 0 | [`Stage::Pass`], [`Stage::PassEnd`] |
//! | 3 | a pass walks every object (`0x0baeb0`, a mask of -1, the class byte 0, the position word 0, the handle written at `+8`) | [`Callee::Next`] |
//! | 4 | an object whose byte `+0xc0` has bit 6 runs `0x146bf0` first | [`crate::havok_pressure::Check`] inline |
//! | 5 | a body handle `[obj + 0xb4]` other than -1: the component record (`0xa0` bytes at `pool + 0x44`, handle word index), its owner `[rec + 8]`; `0x1cf9f0` (`esi` = record, `edi` = owner); `0x16ba40` (`eax` = handle, `edx` = pool); the owner object's bit 0 of `+0xc0` cleared with the counter `[[0x51e9a0]]` down one; the handle set to -1 | [`Callee::Release`], [`Callee::Free`] |
//! | 6 | the object's own bit 0 of `+0xc0` cleared the same way | the same stores |
//! | 7 | bit 6 was set: `0x278f00`, `0x146bf0` | [`Callee::Overflow`], [`crate::havok_pressure::Check`] inline |
//! | 8 | `_controlfp(0x9001f, 0x8001f)`; MXCSR `\|= 0x1f80`; `0x311100(world, &{[0x45dc7c], [0x445420]})`; MXCSR `&= !0x3f`; `0x3212c5`; `_controlfp(0x9001f, 0xfffff)` | [`Shell::step_only`] |
//!
//! The pass word the iterator carries (`bx` at `+6`) is 0 on every pass, as
//! retail's `ebx` is (the loop clears it before each pass).
//!
//! The differential test is
//! `tests/sim_havok_differential.rs::havok_bracket_matches_lifted`: the
//! lifted bracket runs beside the model with every callee below the step
//! stubbed and logged, the lifted `0x311100` and `0x30fcb0` running for real.

use guest_layout::entry::{Cx, EntryFuture, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_shell::{Next, STEP_ARGS, Shell, Want};

/// The bracket's entry.
pub const ENTRY: u32 = 0x001c_2b10;

/// Halo's step record, as the shell's.
const STEP_RECORD: u32 = crate::havok_shell::STEP_RECORD;
/// The tick's physics world.
const WORLD: u32 = crate::havok_shell::WORLD;
/// The object pool header pointer; the data pointer is `+0x44`, an entry
/// 12 bytes with the object's address at `+8`.
pub const OBJECTS: u32 = 0x004e_0300;
/// The component pool header pointer; the data pointer is `+0x44`, an entry
/// `0xa0` bytes with its owner object's handle at `+8`, the live count `+0x3c`.
pub const COMPONENTS: u32 = 0x0051_e9b8;
/// The pointer to the live physics-object counter.
pub const COUNTER: u32 = 0x0051_e9a0;
/// The step's two words: `dt` and `1 / dt`, floats in the image.
pub const STEP_DT: u32 = 0x0045_dc7c;
pub const STEP_RATE: u32 = 0x0044_5420;

/// The object's flag byte: bit 0 is the physics mark the counter counts, bit 6
/// asks for the pressure check around the removal.
const FLAGS: u32 = 0xc0;
/// The object's body handle, -1 for none.
const BODY: u32 = 0xb4;
/// The world's pending operation count.
const W_PENDING: u32 = 0x24;
/// The component pool's live count.
const POOL_COUNT: u32 = 0x3c;

/// The bytes of guest stack the bracket's locals take: the step's words at
/// [`STEP_ARGS`] and the iterator at [`ITERATOR`] (`0x10` bytes), clear of
/// the shell's own frame inside it.
pub const FRAME: u32 = crate::havok_shell::FRAME;
const ITERATOR: u32 = 0x10;
/// The iterator's guard word.
const GUARD: u32 = 0x8686_8686;
/// The most passes over the objects.
const PASSES: u32 = 3;

/// Every guest function the bracket calls itself, in [`CALLEES`]' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// `0x278300`: the pending list's tail (`edi` = record).
    Tail,
    /// `0x0baeb0`: the object iterator's next (one stack argument, `ret 4`;
    /// `eax` = the object, 0 at the end).
    Next,
    /// `0x1cf9f0`: a component's release (`esi` = record, `edi` = owner).
    Release,
    /// `0x16ba40`: a datum's free (`eax` = handle, `edx` = pool).
    Free,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0x1c4040`: one pressure eviction (thiscall, `ecx` = the round, `al` = the last tier, `(step, recent, -1)`, `ret 0xc`).
    Evict,
    /// `0x1c27a0`: the pressure loop's teardown.
    Teardown,
    /// `0x1c2690`: the pressure loop's rebuild.
    Rebuild,
    /// `0x1c4590`: the level 3 report (`(1)`, `ret 4`).
    Report,
}

/// `(entry, name)` of [`Callee`], in its order.
pub const CALLEES: [(u32, &str); 9] = [
    (0x0027_8300, "physics_pending_tail"),
    (0x000b_aeb0, "object_iterator_next"),
    (0x001c_f9f0, "physics_component_release"),
    (0x0016_ba40, "datum_free"),
    (0x0027_8f00, "physics_overflow"),
    (0x001c_4040, "pressure_evict"),
    (0x001c_27a0, "pressure_teardown"),
    (0x001c_2690, "pressure_rebuild"),
    (0x001c_4590, "pressure_report"),
];

/// Every fixed function the bracket calls, for the lift: its own, then the
/// step's ([`crate::havok_shell::GUEST_CALLS`] names the step's leaves).
pub const GUEST_CALLS: &[u32] = &[0x0027_8300, 0x000b_aeb0, 0x001c_f9f0, 0x0016_ba40, 0x0027_8f00, 0x001c_4040, 0x001c_27a0, 0x001c_2690, 0x001c_4590];

/// One call the bracket makes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub callee: Callee,
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub edx: Option<u32>,
    pub esi: Option<u32>,
    pub edi: Option<u32>,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
}

impl Call {
    fn new(callee: Callee) -> Self {
        Call { callee, target: CALLEES[callee as usize].0, eax: None, ecx: None, edx: None, esi: None, edi: None, args: Vec::new() }
    }

    /// The call with `reserve` bytes below the entry's `ESP` kept clear.
    pub fn guest_call(&self, reserve: u32) -> GuestCall {
        let mut call = GuestCall::new(self.target).reserve(reserve).args(self.args.iter().copied());
        if let Some(v) = self.eax {
            call = call.eax(v);
        }
        if let Some(v) = self.ecx {
            call = call.ecx(v);
        }
        if let Some(v) = self.edx {
            call = call.edx(v);
        }
        if let Some(v) = self.esi {
            call = call.esi(v);
        }
        if let Some(v) = self.edi {
            call = call.edi(v);
        }
        call
    }
}

/// What the bracket does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BracketNext {
    /// A call of the bracket's own.
    Call(Call),
    /// A call of the step ([`Shell::step_only`]).
    Step(Want),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The tail returned: the pressure check.
    Pressure,
    /// A pressure check ([`crate::havok_pressure::Check`]) is running; `after_check` follows it.
    Checking,
    /// The first pressure check returned.
    Prepare,
    /// A pass over the objects is next.
    Pass,
    /// The iterator's next returned: the object (or 0).
    Item,
    /// The pressure check before an object's removal returned.
    Removal,
    /// The component release returned.
    Released { body: u32, owner: u32 },
    /// The datum free returned.
    Freed { owner: u32 },
    /// The object's marks are cleared: the overflow handling when asked.
    Marks,
    /// The overflow handling returned: the pressure check.
    Overflowed,
    /// The pressure check after the overflow handling returned.
    Settled,
    PassEnd,
    /// The step's own sequence.
    Stepping,
    Finished,
}

/// The bracket as a sequence of guest calls over guest memory. [`advance`]
/// takes the `eax` of the call it last asked for (the first is asked for
/// with 0) and returns the next; every memory access is retail's.
///
/// [`advance`]: Bracket::advance
#[derive(Clone, Debug)]
pub struct Bracket {
    block: u32,
    stage: Stage,
    pass: u32,
    /// `esi` and `edi` as retail holds them: the object pool header and the
    /// counter pointer, loaded at the same places.
    objects: u32,
    counter: u32,
    /// The current object's pool offset (`ebx`), its address and whether
    /// bit 6 of its flag byte was set.
    offset: u32,
    object: u32,
    pressure: bool,
    step: Option<Shell>,
    /// The pressure check in progress, and where it returns to.
    check: Option<crate::havok_pressure::Check>,
    after_check: Stage,
}

impl Bracket {
    /// A bracket whose locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Bracket { block, stage: Stage::Start, pass: 0, objects: 0, counter: 0, offset: 0, object: 0, pressure: false, step: None, check: None, after_check: Stage::Finished }
    }

    /// The next call, or [`BracketNext::Done`]. `eax` is the last call's
    /// return value. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<BracketNext, MemFault> {
        loop {
            match self.stage {
                Stage::Start => {
                    let record = m.u32(STEP_RECORD)?;
                    self.stage = Stage::Pressure;
                    let mut call = Call::new(Callee::Tail);
                    call.edi = Some(record);
                    return Ok(BracketNext::Call(call));
                }
                Stage::Pressure => self.begin_check(Stage::Prepare),
                Stage::Checking => {
                    let Some(check) = self.check.as_mut() else { unreachable!("the pressure check is made before it runs") };
                    match check.advance(m, eax)? {
                        crate::havok_pressure::Step::Call(out) => return Ok(BracketNext::Call(pressure_call(out))),
                        crate::havok_pressure::Step::Done => {
                            self.check = None;
                            self.stage = self.after_check;
                        }
                    }
                }
                Stage::Prepare => {
                    let world = m.u32(WORLD)?;
                    if m.u32(world.wrapping_add(W_PENDING))? as i32 > 0 {
                        m.set_u32(world.wrapping_add(W_PENDING), 0)?;
                    }
                    self.objects = m.u32(OBJECTS)?;
                    self.counter = m.u32(COUNTER)?;
                    self.pass = 0;
                    self.stage = Stage::Pass;
                }
                Stage::Pass => {
                    if self.pass >= PASSES {
                        self.start_step(m)?;
                        continue;
                    }
                    // The iterator: every object, no class, from the first.
                    let it = self.block.wrapping_add(ITERATOR);
                    m.set_u32(it, u32::MAX)?;
                    m.set_u32(it.wrapping_add(8), u32::MAX)?;
                    m.set_u32(it.wrapping_add(0xc), GUARD)?;
                    m.set_u8(it.wrapping_add(4), 0)?;
                    m.set_u16(it.wrapping_add(6), 0)?;
                    self.stage = Stage::Item;
                    return Ok(BracketNext::Call(self.next_call()));
                }
                Stage::Item => {
                    if eax == 0 {
                        self.stage = Stage::PassEnd;
                        continue;
                    }
                    let it = self.block.wrapping_add(ITERATOR);
                    let handle = m.u32(it.wrapping_add(8))?;
                    self.offset = (handle & 0xffff).wrapping_mul(12);
                    let data = m.u32(self.objects.wrapping_add(0x44))?;
                    let object = m.u32(data.wrapping_add(self.offset).wrapping_add(8))?;
                    self.pressure = (m.u8(object.wrapping_add(FLAGS))? >> 6) & 1 != 0;
                    if self.pressure {
                        self.begin_check(Stage::Removal);
                    } else {
                        self.stage = Stage::Removal;
                    }
                }
                Stage::Removal => {
                    if self.pressure {
                        self.objects = m.u32(OBJECTS)?;
                        self.counter = m.u32(COUNTER)?;
                    }
                    let data = m.u32(self.objects.wrapping_add(0x44))?;
                    self.object = m.u32(data.wrapping_add(self.offset).wrapping_add(8))?;
                    let body = m.u32(self.object.wrapping_add(BODY))?;
                    if body == u32::MAX {
                        self.stage = Stage::Marks;
                        continue;
                    }
                    let pool = m.u32(COMPONENTS)?;
                    let components = m.u32(pool.wrapping_add(0x44))?;
                    let record = components.wrapping_add((body & 0xffff).wrapping_mul(0xa0));
                    let owner = m.u32(record.wrapping_add(8))?;
                    self.stage = Stage::Released { body, owner };
                    let mut call = Call::new(Callee::Release);
                    call.esi = Some(record);
                    call.edi = Some(owner);
                    return Ok(BracketNext::Call(call));
                }
                Stage::Released { body, owner } => {
                    let pool = m.u32(COMPONENTS)?;
                    self.stage = Stage::Freed { owner };
                    let mut call = Call::new(Callee::Free);
                    call.eax = Some(body);
                    call.edx = Some(pool);
                    return Ok(BracketNext::Call(call));
                }
                Stage::Freed { owner } => {
                    self.objects = m.u32(OBJECTS)?;
                    let data = m.u32(self.objects.wrapping_add(0x44))?;
                    let other = m.u32(data.wrapping_add((owner & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
                    self.counter = m.u32(COUNTER)?;
                    self.clear_mark(m, other)?;
                    m.set_u32(self.object.wrapping_add(BODY), u32::MAX)?;
                    self.stage = Stage::Marks;
                }
                Stage::Marks => {
                    let data = m.u32(self.objects.wrapping_add(0x44))?;
                    let object = m.u32(data.wrapping_add(self.offset).wrapping_add(8))?;
                    self.clear_mark(m, object)?;
                    if self.pressure {
                        self.stage = Stage::Overflowed;
                        return Ok(BracketNext::Call(Call::new(Callee::Overflow)));
                    }
                    self.stage = Stage::Settled;
                    continue;
                }
                // `call 0x146bf0` (inline), then `esi` and `edi` are loaded again.
                Stage::Overflowed => self.begin_check(Stage::Settled),
                Stage::Settled => {
                    if self.pressure {
                        self.objects = m.u32(OBJECTS)?;
                        self.counter = m.u32(COUNTER)?;
                    }
                    self.stage = Stage::Item;
                    return Ok(BracketNext::Call(self.next_call()));
                }
                Stage::PassEnd => {
                    self.pass += 1;
                    let pool = m.u32(COMPONENTS)?;
                    self.stage = if pool != 0 && m.u32(pool.wrapping_add(POOL_COUNT))? != 0 { Stage::Pass } else { Stage::Finished };
                    if self.stage == Stage::Finished {
                        self.start_step(m)?;
                    }
                }
                Stage::Stepping => {
                    let Some(step) = self.step.as_mut() else { unreachable!("the step is made before it is stepped") };
                    match step.advance(m, eax)? {
                        Next::Call(want) => return Ok(BracketNext::Step(want)),
                        Next::Done => {
                            self.stage = Stage::Finished;
                        }
                    }
                }
                Stage::Finished => return Ok(BracketNext::Done),
            }
        }
    }

    /// `call 0x146bf0`, inline: the check runs, then `after`.
    fn begin_check(&mut self, after: Stage) {
        self.check = Some(crate::havok_pressure::Check::new());
        self.after_check = after;
        self.stage = Stage::Checking;
    }

    /// `lea edx, [iterator]; push edx; call 0x0baeb0`.
    fn next_call(&self) -> Call {
        let mut call = Call::new(Callee::Next);
        call.args = vec![self.block.wrapping_add(ITERATOR)];
        call
    }

    /// `test byte [obj + 0xc0], 1; and byte [obj + 0xc0], 0xfe; dec [counter]`.
    fn clear_mark(&self, m: &mut dyn GuestMemory, object: u32) -> Result<(), MemFault> {
        let flags = m.u8(object.wrapping_add(FLAGS))?;
        if flags & 1 != 0 {
            m.set_u8(object.wrapping_add(FLAGS), flags & 0xfe)?;
            let count = m.u32(self.counter)?;
            m.set_u32(self.counter, count.wrapping_sub(1))?;
        }
        Ok(())
    }

    /// The tail: the step's words are the image's fixed step, then the
    /// shell's step runs between its float environment.
    fn start_step(&mut self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let dt = m.u32(STEP_DT)?;
        let rate = m.u32(STEP_RATE)?;
        m.set_u32(self.block.wrapping_add(STEP_ARGS), dt)?;
        m.set_u32(self.block.wrapping_add(STEP_ARGS + 4), rate)?;
        self.step = Some(Shell::step_only(self.block));
        self.stage = Stage::Stepping;
        Ok(())
    }
}

/// The call a pressure check's callout is ([`crate::havok_pressure::Out`]).
fn pressure_call(out: crate::havok_pressure::Out) -> Call {
    use crate::havok_pressure::Out;
    match out {
        Out::Report => {
            let mut call = Call::new(Callee::Report);
            call.args = vec![1];
            call
        }
        Out::Evict { round, last, step, recent } => {
            let mut call = Call::new(Callee::Evict);
            (call.eax, call.ecx, call.args) = (Some(u32::from(last)), Some(round), vec![u32::from(step), u32::from(recent), u32::MAX]);
            call
        }
        Out::Teardown => Call::new(Callee::Teardown),
        Out::Rebuild => Call::new(Callee::Rebuild),
    }
}

/// The bracket as an async entry: a thiscall-free `void f()`, run from the
/// save and revert lists. `block` is the frame below the entry's `ESP`, and
/// every guest call keeps it clear.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let block = cx.entry().esp.wrapping_sub(FRAME);
        let mut bracket = Bracket::new(block);
        let mut eax = 0;
        loop {
            match cx.write(|m| bracket.advance(m, eax))? {
                BracketNext::Done => return Ok(Ret::new(0, 0)),
                BracketNext::Call(call) => eax = cx.call(call.guest_call(FRAME)).await?.eax,
                BracketNext::Step(want) => {
                    let regs = cx.call(want.guest_call_reserving(FRAME)).await?;
                    eax = regs.eax;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;
    const REC: u32 = 0x0060_1000;
    const WORLD_OBJECT: u32 = 0x0060_3000;
    const POOL: u32 = 0x0060_4000;
    const DATA: u32 = 0x0060_5000;
    const COMPONENT_POOL: u32 = 0x0060_6000;
    const COMPONENT_DATA: u32 = 0x0060_7000;
    const COUNT: u32 = 0x0060_8000;
    const OBJECT: u32 = 0x0060_9000;

    fn guest(components: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [
            0x0051_e000, 0x0051_0000, 0x0048_0000, 0x0047_f000, 0x0047_9000, 0x0045_d000, 0x0044_5000, 0x004e_0000, BLOCK, REC, WORLD_OBJECT, POOL, DATA, COMPONENT_POOL, COMPONENT_DATA, COUNT,
            OBJECT,
        ] {
            g.map(page, 0x1000);
        }
        g.put_u32(STEP_RECORD, REC).put_u32(WORLD, WORLD_OBJECT).put_u32(WORLD_OBJECT + W_PENDING, 5);
        g.put_u32(OBJECTS, POOL).put_u32(POOL + 0x44, DATA).put_u32(COMPONENTS, COMPONENT_POOL).put_u32(COUNTER, COUNT);
        g.put_u32(COMPONENT_POOL + 0x44, COMPONENT_DATA).put_u32(COMPONENT_POOL + POOL_COUNT, components);
        g.put_u32(crate::havok_shell::STREAM_HEAD, 0x10).put_u32(crate::havok_shell::STREAM_END, 0x10);
        g.put_u32(WORLD_OBJECT + 0xcc, WORLD_OBJECT + 0x800).put_u32(COUNT, 3);
        g
    }

    /// Run the bracket, answering each call with `answer(target, memory)` as `eax`.
    fn run(g: &mut FakeGuest, mut answer: impl FnMut(&BracketNext, &mut FakeGuest) -> u32) -> Vec<BracketNext> {
        let mut bracket = Bracket::new(BLOCK);
        let (mut calls, mut eax) = (Vec::new(), 0);
        loop {
            match bracket.advance(g, eax).unwrap() {
                BracketNext::Done => return calls,
                next => {
                    eax = answer(&next, g);
                    calls.push(next);
                }
            }
        }
    }

    #[test]
    fn no_objects_and_no_components_is_one_empty_pass_then_the_step() {
        let mut g = guest(0);
        let calls = run(&mut g, |_, _| 0);
        let own: Vec<_> = calls.iter().filter_map(|c| if let BracketNext::Call(c) = c { Some(c.callee) } else { None }).collect();
        assert_eq!(own, [Callee::Tail, Callee::Next]);
        assert!(matches!(&calls[0], BracketNext::Call(c) if c.edi == Some(REC)));
        assert!(matches!(calls.last(), Some(BracketNext::Step(_))));
        assert_eq!(g.u32(WORLD_OBJECT + W_PENDING).unwrap(), 0, "a pending count above 0 is cleared");
        assert_eq!((g.f32(BLOCK).unwrap(), g.f32(BLOCK + 4).unwrap()), (g.f32(STEP_DT).unwrap(), g.f32(STEP_RATE).unwrap()));
    }

    #[test]
    fn a_body_is_released_freed_and_unmarked() {
        let mut g = guest(1);
        // One object, handle index 1, with a body; another object, the body's owner.
        let (object, owner_object, record) = (OBJECT, OBJECT + 0x400, COMPONENT_DATA + 2 * 0xa0);
        g.put_u32(DATA + 12 + 8, object).put_u32(DATA + 12 * 3 + 8, owner_object);
        g.put_u8(object + FLAGS, 0x41).put_u32(object + BODY, 0x0001_0002);
        g.put_u8(owner_object + FLAGS, 0x01).put_u32(record + 8, 3);
        let it = BLOCK + ITERATOR;
        let mut nexts = 0;
        let calls = run(&mut g, |next, g| match next {
            BracketNext::Call(c) if c.callee == Callee::Next => {
                nexts += 1;
                // The first pass: one object. Later passes: none.
                if nexts == 1 {
                    g.put_u32(it + 8, 1);
                    return OBJECT;
                }
                0
            }
            _ => 0,
        });
        let own: Vec<_> = calls.iter().filter_map(|c| if let BracketNext::Call(c) = c { Some(c) } else { None }).collect();
        assert_eq!(
            own.iter().map(|c| c.callee).collect::<Vec<_>>(),
            [
                Callee::Tail,
                Callee::Next,
                Callee::Release,
                Callee::Free,
                Callee::Overflow,
                Callee::Next,
                // The component pool still counts one: two more passes.
                Callee::Next,
                Callee::Next
            ]
        );
        let release = own.iter().find(|c| c.callee == Callee::Release).unwrap();
        assert_eq!((release.esi, release.edi), (Some(record), Some(3)));
        let free = own.iter().find(|c| c.callee == Callee::Free).unwrap();
        assert_eq!((free.eax, free.edx), (Some(0x0001_0002), Some(COMPONENT_POOL)));
        assert_eq!((g.u8(object + FLAGS).unwrap(), g.u8(owner_object + FLAGS).unwrap()), (0x40, 0));
        assert_eq!((g.u32(object + BODY).unwrap(), g.u32(COUNT).unwrap()), (u32::MAX, 1));
    }

    #[test]
    fn the_step_is_the_shells_between_the_float_environment() {
        let mut g = guest(0);
        let calls = run(&mut g, |_, _| 0);
        let steps: Vec<_> = calls.iter().filter_map(|c| if let BracketNext::Step(w) = c { Some(w) } else { None }).collect();
        let first = steps.first().unwrap();
        assert_eq!((first.callee, first.args.clone()), (crate::havok_shell::Callee::Control, crate::havok_shell::CONTROL_BEFORE.to_vec()));
        let last = steps.last().unwrap();
        assert_eq!((last.callee, last.args.clone()), (crate::havok_shell::Callee::Control, crate::havok_shell::CONTROL_AFTER.to_vec()));
        assert!(steps.iter().any(|w| w.callee == crate::havok_shell::Callee::Clear));
    }

    #[test]
    fn every_callee_is_listed_once() {
        let mut seen = std::collections::BTreeSet::new();
        for (entry, name) in CALLEES {
            assert!(seen.insert(entry), "{name} is listed twice");
        }
        let fixed: Vec<u32> = CALLEES.iter().map(|c| c.0).collect();
        assert_eq!(fixed, GUEST_CALLS);
    }
}
