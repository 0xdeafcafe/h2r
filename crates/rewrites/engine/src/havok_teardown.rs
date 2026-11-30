//! Physics' deactivate slot `0x001c27a0`, the world's teardown, in Rust
//! (docs/rewrites/engine/world-teardown.md, "Physics teardown `0x1c27a0`"). Halo's
//! pressure loop (`engine::havok_pressure::Check`) and the BSP switch's
//! column 5 call it to leave Havok with no world, no listener, no component
//! and no allocator.
//!
//! [`Teardown`] is a stage machine in the shape of
//! [`crate::havok_bracket::Bracket`]: [`Teardown::advance`] takes the `eax` of
//! the call it last asked for and returns the next [`Step`]. The checkpoint
//! bracket `0x1c2b10` runs inline ([`Step::Bracket`] carries its calls on);
//! the helpers `0x30bd50`, `0x1c34a0`, `0x1c2890` and `0x1cec80` are inline
//! too. What stays a guest call is a [`Callee`]: the level body's leave, the
//! overflow handling, the world's listener detach, the reference test, the
//! component release, the allocator's free, the destructors, Havok's base
//! system quit and the memory system's quit.
//!
//! The steps, in retail's order (`h2 disasm 0x1c27a0 60`):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | pressure byte `[0x47f05b]` saved; set to 1 if clear | [`Stage::Start`] |
//! | 2 | `0x1c2b10` | [`Bracket`] inline |
//! | 3 | `[0x510c58]` clear: `[0x479890]` = 1 | the same store |
//! | 4 | `0x30bd50(level body, listener)`: the listener's slot in the array `+0x60` zeroed, the word before the array when absent | inline |
//! | 5 | `[0x47f050]` down one; `0x30f800(world, &flag, level body)` | [`Callee::Leave`] |
//! | 6 | `0x278f00` | [`Callee::Overflow`] |
//! | 7 | `0x1c34a0`: the world listener `[0x51e9a8]` (`0x30c3e0`, destructor), then the world `[0x51e9a4]` and the object `[0x51e9ac]` each lose one reference (`+6`), `0x279740` then destructor at zero | [`Callee::Detach`], [`Callee::Release`], [`Callee::Destroy`] |
//! | 8 | `0x1c2890`: the level shape `[0x4f55b0]` and the level body `[0x47f048]`, the same | the same callees |
//! | 9 | `[0x47f058]` = 0; `0x1cec80`: every live component released (`0x1cf9f0`), the pool's valid byte `+0x29` = 0 | [`Callee::Component`] |
//! | 10 | the activity pools `[0x51ebfc]`, `[0x51ec00]`: `+0x29` = 0; `[0x47f04c]` = -1 | the same stores |
//! | 11 | `0x321379([0x51ecac])`; `[0x51ecac]` = 0; the step record `[0x51eca8]`: destructor, then 0 | [`Callee::Free`], [`Callee::Destroy`] |
//! | 12 | `call [0x461df4]`: Havok's base system quits | [`Callee::BaseQuit`] |
//! | 13 | `0x146ac0` | [`Callee::MemoryQuit`] |
//! | 14 | `[0x55e4fc]` = 0; the pressure byte restored | the same stores |
//!
//! A destructor is `vt[0](1)` on the object (thiscall, `ret 4`); its target
//! is the first word of the object's table, read where retail reads it.
//! Retail's reference drops write the stores in an order a later read can
//! see (`[0x51e9a4]` is cleared between the object's decrement and its
//! test); the stage machine keeps it.
//!
//! The differential test is
//! `tests/sim_havok_differential.rs::havok_teardown_matches_lifted`: the
//! lifted `0x1c27a0` runs beside the model with every callee below the
//! bracket's step stubbed and logged.
//!
//! [`Rebuild`] is physics' column 4, `0x1c2690` (docs/rewrites/engine/world-teardown.md,
//! "Physics rebuild `0x1c2690`"), a stage machine of the same shape over
//! [`RebuildStep`]. The memory system's init `0x146a20`
//! ([`sim_havok::mem::init`]), the pools' clears `0x16b7a0`
//! ([`guest_layout::datum::DatumArray::make_valid`]), the heap pool `0x146b80`,
//! the body's entry `0x1c39c0`, the listener append `0x30be40`
//! ([`crate::havok_array::ArrayOp`] for its growth) and the object sweep
//! `0x1c2a10`, with the nested pressure check `0x146bf0`, are inline. The
//! level body, the world builder and the deactivation pass run inline as
//! their own machines ([`Rebuild::new`]) or as calls
//! ([`Rebuild::with_callouts`], which the differential
//! `havok_world_rebuild_matches_lifted` uses, those three having differentials
//! of their own). A nested check's eviction, teardown or rebuild is a
//! [`RebuildCallee`] call.

use guest_layout::datum::DatumArray;
use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_bracket::{Bracket, BracketNext};

type R<T> = Result<T, MemFault>;

/// The entry.
pub const ENTRY: u32 = 0x001c_27a0;

/// The re-entrancy byte, as the pressure check's.
const ACTIVE: u32 = crate::havok_pressure::ACTIVE;
/// The world, its listener, the object it keeps a reference to, and the
/// level shape and body.
const WORLD: u32 = 0x0051_e9a4;
const WORLD_LISTENER: u32 = 0x0051_e9a8;
const WORLD_OBJECT: u32 = 0x0051_e9ac;
const LEVEL_SHAPE: u32 = 0x004f_55b0;
const LEVEL_BODY: u32 = 0x0047_f048;
/// Word: the worlds the level body is in, down one by the leave.
const WORLD_COUNT: u32 = 0x0047_f050;
/// Byte: set while the component pool is live.
const COMPONENTS_LIVE: u32 = 0x0047_f058;
/// Word: the activity pool's rank cursor, -1 for none.
const ACTIVITY_CURSOR: u32 = 0x0047_f04c;
/// Byte: set when the allocator's mode is held; clear lets the teardown set it.
const MODE_HELD: u32 = 0x0051_0c58;
/// Word: the allocator's mode.
const MODE: u32 = 0x0047_9890;
/// The component pool, and the two activity pools.
const COMPONENTS: u32 = 0x0051_e9b8;
const ACTIVITY_A: u32 = 0x0051_ebfc;
const ACTIVITY_B: u32 = 0x0051_ec00;
/// A pool's valid byte, its count, record stride, data and bitmap pointers.
const VALID: u32 = 0x29;
const POOL_COUNT: u32 = 0x38;
const POOL_STRIDE: u32 = 0x24;
const POOL_DATA: u32 = 0x44;
const POOL_BITS: u32 = 0x48;
/// A component record's size.
const RECORD_BYTES: u32 = 0xa0;
/// The step's listener and record.
const LISTENER: u32 = 0x0051_ecac;
const RECORD: u32 = 0x0051_eca8;
/// Havok's base system quit, a function pointer.
const BASE_QUIT: u32 = 0x0046_1df4;
/// The overflow mark.
const OVERFLOW_MARK: u32 = 0x0055_e4fc;
/// The level body's listener array and its count.
const BODY_LISTENERS: u32 = 0x60;
const BODY_LISTENER_COUNT: u32 = 0x64;
/// A counted object's reference count, a half word.
const REFERENCES: u32 = 6;

/// The bytes of guest stack the teardown's locals take: the bracket's, then
/// the flag byte `0x30f800` is given.
pub const FRAME: u32 = crate::havok_bracket::FRAME + 0x10;
const FLAG: u32 = crate::havok_bracket::FRAME;

/// Every guest function the teardown calls itself, in [`CALLEES`]' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// `0x30f800`: the level body leaves the world (thiscall, `ecx` = world, `(&flag, body)`, `ret 8`).
    Leave,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0x30c3e0`: the world drops a listener (thiscall, `ecx` = world, `(listener)`, `ret 4`).
    Detach,
    /// `0x279740`: whether Halo keeps an object alive (cdecl, `(object)`, `al`).
    Release,
    /// `0x1cf9f0`: a component's release (`esi` = record, `edi` = the pool).
    Component,
    /// `0x321379`: the general allocator's free (cdecl, `(block)`).
    Free,
    /// A destructor, `vt[0](1)`: its target is read from the object's table (thiscall, `ecx` = object, `(1)`, `ret 4`).
    Destroy,
    /// Havok's base system quit, through the function pointer at `[0x461df4]`.
    BaseQuit,
    /// `0x146ac0`: the memory system's quit.
    MemoryQuit,
}

/// `(entry, name)` of [`Callee`], in its order. A destructor and the base
/// system's quit have no fixed entry: their target is read from memory (0).
pub const CALLEES: [(u32, &str); 9] = [
    (0x0030_f800, "world_leave"),
    (0x0027_8f00, "physics_overflow"),
    (0x0030_c3e0, "world_detach"),
    (0x0027_9740, "object_release"),
    (0x001c_f9f0, "physics_component_release"),
    (0x0032_1379, "allocator_free"),
    (0, "destructor"),
    (0, "havok_base_quit"),
    (0x0014_6ac0, "memory_quit"),
];

/// The fixed functions the teardown calls, for the lift, and the base
/// system quit `[0x461df4]` holds in a running game.
pub const GUEST_CALLS: &[u32] = &[0x0030_f800, 0x0027_8f00, 0x0030_c3e0, 0x0027_9740, 0x001c_f9f0, 0x0032_1379, 0x0014_6ac0, 0x002d_7f00];

/// One call the teardown makes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub callee: Callee,
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub esi: Option<u32>,
    pub edi: Option<u32>,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
}

impl Call {
    fn new(callee: Callee, target: u32) -> Self {
        Call { callee, target, eax: None, ecx: None, esi: None, edi: None, args: Vec::new() }
    }

    fn fixed(callee: Callee) -> Self {
        Call::new(callee, CALLEES[callee as usize].0)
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
        if let Some(v) = self.esi {
            call = call.esi(v);
        }
        if let Some(v) = self.edi {
            call = call.edi(v);
        }
        call
    }
}

/// What the teardown does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A call of the inline bracket (its own, or its step's).
    Bracket(BracketNext),
    /// A call of the teardown's own.
    Call(Call),
    Done,
}

/// Where a reference drop goes on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// The world: the object `[0x51e9ac]` next.
    World,
    /// The object: the level shape next.
    Object,
    /// The level shape: the level body next.
    Shape,
    /// The level body: the components next.
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The bracket `0x1c2b10` is running.
    Bracketing,
    /// The level body's leave returned: the overflow handling.
    Left,
    /// The overflow handling returned: the world's listener.
    Overflowed,
    /// The world's detach of the listener returned.
    Detached,
    /// The listener's destructor returned (or none was owed).
    ListenerGone,
    /// The world's reference is dropped next.
    WorldRef,
    /// The object's reference is dropped next.
    ObjectRef,
    /// The level shape's reference is dropped next.
    ShapeRef,
    /// The level body's reference is dropped next.
    BodyRef,
    /// An object's `0x279740` returned: it is kept, or destroyed.
    Released { object: u32, after: After },
    /// An object's destructor returned.
    Destroyed { after: After },
    /// The component loop. `pool` is `ebx`, `first` is `edi`, `index` is `ebp`.
    Components { pool: u32, first: u32, index: i32 },
    /// A component's release returned.
    Component { first: u32, index: i32 },
    /// The allocator's free of the listener returned.
    Freed,
    /// The step record's destructor returned.
    RecordGone,
    /// The base system's quit returned.
    Quit,
    /// The memory system's quit returned.
    Memory,
    Finished,
}

/// The teardown as a sequence of guest calls over guest memory.
#[derive(Clone, Debug)]
pub struct Teardown {
    block: u32,
    stage: Stage,
    bracket: Bracket,
    /// The pressure byte as it was at the entry.
    saved: u8,
}

impl Teardown {
    /// A teardown whose locals ([`FRAME`] bytes) are at `block`.
    pub fn new(block: u32) -> Self {
        Teardown { block, stage: Stage::Start, bracket: Bracket::new(block), saved: 0 }
    }

    /// The next call, or [`Step::Done`]. `eax` is the last call's return
    /// value. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        loop {
            match self.stage {
                Stage::Start => {
                    self.saved = m.u8(ACTIVE)?;
                    if self.saved == 0 {
                        m.set_u8(ACTIVE, 1)?;
                    }
                    self.stage = Stage::Bracketing;
                }
                Stage::Bracketing => match self.bracket.advance(m, eax)? {
                    BracketNext::Done => return self.leave(m),
                    next => return Ok(Step::Bracket(next)),
                },
                Stage::Left => {
                    self.stage = Stage::Overflowed;
                    return Ok(Step::Call(Call::fixed(Callee::Overflow)));
                }
                Stage::Overflowed => {
                    // `0x1c34a0`: the world's listener first.
                    let listener = m.u32(WORLD_LISTENER)?;
                    if listener == 0 {
                        self.stage = Stage::WorldRef;
                        continue;
                    }
                    let mut call = Call::fixed(Callee::Detach);
                    call.ecx = Some(m.u32(WORLD)?);
                    call.args = vec![listener];
                    self.stage = Stage::Detached;
                    return Ok(Step::Call(call));
                }
                Stage::Detached => {
                    self.stage = Stage::ListenerGone;
                    let listener = m.u32(WORLD_LISTENER)?;
                    if listener != 0 {
                        return Ok(Step::Call(self.destroy(m, listener)?));
                    }
                }
                Stage::ListenerGone => {
                    m.set_u32(WORLD_LISTENER, 0)?;
                    self.stage = Stage::WorldRef;
                }
                Stage::WorldRef => {
                    let world = m.u32(WORLD)?;
                    if let Some(step) = self.drop_reference(m, world, After::World)? {
                        return Ok(step);
                    }
                }
                Stage::ObjectRef => {
                    let object = m.u32(WORLD_OBJECT)?;
                    let left = self.decrement(m, object)?;
                    // The world pointer is cleared between the decrement and its test.
                    m.set_u32(WORLD, 0)?;
                    if let Some(step) = self.after_decrement(m, object, left, After::Object)? {
                        return Ok(step);
                    }
                }
                Stage::ShapeRef => {
                    let shape = m.u32(LEVEL_SHAPE)?;
                    if shape == 0 {
                        self.stage = Stage::BodyRef;
                        continue;
                    }
                    if let Some(step) = self.drop_reference(m, shape, After::Shape)? {
                        return Ok(step);
                    }
                }
                Stage::BodyRef => {
                    let body = m.u32(LEVEL_BODY)?;
                    if let Some(step) = self.drop_reference(m, body, After::Body)? {
                        return Ok(step);
                    }
                }
                Stage::Released { object, after } => {
                    if eax & 0xff != 0 {
                        m.set_u16(object.wrapping_add(REFERENCES), 1)?;
                        self.go_on(m, after)?;
                        continue;
                    }
                    self.stage = Stage::Destroyed { after };
                    return Ok(Step::Call(self.destroy(m, object)?));
                }
                Stage::Destroyed { after } => self.go_on(m, after)?,
                Stage::Components { pool, first, index } => {
                    if let Some(step) = self.component(m, pool, first, index)? {
                        return Ok(step);
                    }
                }
                Stage::Component { first, index } => {
                    // `ebx` is loaded again; `edi` keeps the first pool.
                    let pool = m.u32(COMPONENTS)?;
                    self.stage = Stage::Components { pool, first, index };
                }
                Stage::Freed => {
                    let record = m.u32(RECORD)?;
                    m.set_u32(LISTENER, 0)?;
                    self.stage = Stage::RecordGone;
                    if record == 0 {
                        continue;
                    }
                    return Ok(Step::Call(self.destroy(m, record)?));
                }
                Stage::RecordGone => {
                    m.set_u32(RECORD, 0)?;
                    self.stage = Stage::Quit;
                    return Ok(Step::Call(Call::new(Callee::BaseQuit, m.u32(BASE_QUIT)?)));
                }
                Stage::Quit => {
                    self.stage = Stage::Memory;
                    return Ok(Step::Call(Call::fixed(Callee::MemoryQuit)));
                }
                Stage::Memory => {
                    m.set_u8(OVERFLOW_MARK, 0)?;
                    if self.saved == 0 {
                        m.set_u8(ACTIVE, 0)?;
                    }
                    self.stage = Stage::Finished;
                }
                Stage::Finished => return Ok(Step::Done),
            }
        }
    }

    /// Steps 3 to 5: the allocator's mode, the listener's slot, the leave.
    fn leave(&mut self, m: &mut dyn GuestMemory) -> R<Step> {
        if m.u8(MODE_HELD)? == 0 {
            m.set_u32(MODE, 1)?;
        }
        // `0x30bd50(level body, listener)`: the first slot holding the listener is zeroed, or the
        // word before the array when none does (retail's index -1).
        let listener = m.u32(LISTENER)?;
        let body = m.u32(LEVEL_BODY)?;
        zero_listener(m, body, listener)?;
        let body = m.u32(LEVEL_BODY)?;
        let counter = m.u32(WORLD_COUNT)?;
        let world = m.u32(WORLD)?;
        m.set_u32(WORLD_COUNT, counter.wrapping_sub(1))?;
        let mut call = Call::fixed(Callee::Leave);
        call.ecx = Some(world);
        call.args = vec![self.block.wrapping_add(FLAG), body];
        self.stage = Stage::Left;
        Ok(Step::Call(call))
    }

    /// The object's reference count down one; what is left.
    fn decrement(&self, m: &mut dyn GuestMemory, object: u32) -> R<u16> {
        let at = object.wrapping_add(REFERENCES);
        let left = m.u16(at)?.wrapping_sub(1);
        m.set_u16(at, left)?;
        Ok(left)
    }

    /// `dec word [object + 6]`, then the test: more references go on to
    /// `after`, none ask whether Halo keeps the object.
    fn drop_reference(&mut self, m: &mut dyn GuestMemory, object: u32, after: After) -> R<Option<Step>> {
        let left = self.decrement(m, object)?;
        self.after_decrement(m, object, left, after)
    }

    fn after_decrement(&mut self, m: &mut dyn GuestMemory, object: u32, left: u16, after: After) -> R<Option<Step>> {
        if left != 0 {
            self.go_on(m, after)?;
            return Ok(None);
        }
        let mut call = Call::fixed(Callee::Release);
        call.args = vec![object];
        self.stage = Stage::Released { object, after };
        Ok(Some(Step::Call(call)))
    }

    /// What follows a reference drop: the store retail ends it with, then the next.
    fn go_on(&mut self, m: &mut dyn GuestMemory, after: After) -> R<()> {
        match after {
            After::World => self.stage = Stage::ObjectRef,
            After::Object => {
                m.set_u32(WORLD_OBJECT, 0)?;
                self.stage = Stage::ShapeRef;
            }
            After::Shape => {
                m.set_u32(LEVEL_SHAPE, 0)?;
                self.stage = Stage::BodyRef;
            }
            After::Body => {
                m.set_u32(LEVEL_BODY, 0)?;
                // `[0x47f058]` = 0, then `0x1cec80` from the first record.
                m.set_u8(COMPONENTS_LIVE, 0)?;
                let pool = m.u32(COMPONENTS)?;
                self.stage = Stage::Components { pool, first: pool, index: -1 };
            }
        }
        Ok(())
    }

    /// `vt[0](1)` on `object`: the target is the first word of its table.
    fn destroy(&self, m: &dyn GuestMemory, object: u32) -> R<Call> {
        let table = m.u32(object)?;
        let mut call = Call::new(Callee::Destroy, m.u32(table)?);
        call.ecx = Some(object);
        call.args = vec![1];
        Ok(call)
    }

    /// `0x1cec80`: the next live record at or after `index + 1` is released; at the end the
    /// pool's valid byte is cleared and the activity pools, the listener and the record follow.
    fn component(&mut self, m: &mut dyn GuestMemory, pool: u32, first: u32, index: i32) -> R<Option<Step>> {
        let next = index.wrapping_add(1);
        let count = m.i32(first.wrapping_add(POOL_COUNT))?;
        let mut found = None;
        if next >= 0 && next < count {
            let bits = m.u32(first.wrapping_add(POOL_BITS))?;
            let mut at = next;
            while at < count {
                let word = m.u32(bits.wrapping_add(((at >> 5) as u32).wrapping_mul(4)))?;
                if word & (1u32 << (at & 31)) != 0 {
                    found = Some(at);
                    break;
                }
                at += 1;
            }
        }
        let Some(at) = found.filter(|at| *at != -1) else {
            m.set_u8(pool.wrapping_add(VALID), 0)?;
            return self.finish_components(m);
        };
        // The record's salt is read (and dropped) through the first pool; the record itself is
        // addressed through the pool as `ebx` holds it now.
        let stride = m.u32(first.wrapping_add(POOL_STRIDE))?;
        let data = m.u32(first.wrapping_add(POOL_DATA))?;
        m.u16(data.wrapping_add(stride.wrapping_mul(at as u32)))?;
        let records = m.u32(pool.wrapping_add(POOL_DATA))?;
        let record = records.wrapping_add((at as u32 & 0xffff).wrapping_mul(RECORD_BYTES));
        let mut call = Call::fixed(Callee::Component);
        (call.esi, call.edi) = (Some(record), Some(first));
        self.stage = Stage::Component { first, index: at };
        Ok(Some(Step::Call(call)))
    }

    /// Steps 10 and 11: the activity pools are invalid, the cursor is -1, the listener is freed.
    fn finish_components(&mut self, m: &mut dyn GuestMemory) -> R<Option<Step>> {
        let (a, b, listener) = (m.u32(ACTIVITY_A)?, m.u32(ACTIVITY_B)?, m.u32(LISTENER)?);
        m.set_u8(a.wrapping_add(VALID), 0)?;
        m.set_u8(b.wrapping_add(VALID), 0)?;
        m.set_u32(ACTIVITY_CURSOR, u32::MAX)?;
        let mut call = Call::fixed(Callee::Free);
        call.args = vec![listener];
        self.stage = Stage::Freed;
        Ok(Some(Step::Call(call)))
    }
}

/// `0x30bd50(this = body, listener)`: the first entry of the listener array that is `listener`
/// is zeroed; with none (or an empty array) the word before the array is.
fn zero_listener(m: &mut dyn GuestMemory, body: u32, listener: u32) -> R<()> {
    let count = m.i32(body.wrapping_add(BODY_LISTENER_COUNT))?;
    let array = m.u32(body.wrapping_add(BODY_LISTENERS))?;
    let mut at = 0i32;
    while at < count {
        if m.u32(array.wrapping_add((at as u32).wrapping_mul(4)))? == listener {
            break;
        }
        at += 1;
    }
    let slot = if at < count { at } else { -1 };
    m.set_u32(array.wrapping_add((slot as u32).wrapping_mul(4)), 0)
}

// ---- the rebuild `0x1c2690` -------------------------------------------------

/// The rebuild's entry, physics' column 4.
pub const REBUILD_ENTRY: u32 = 0x001c_2690;

/// The bytes below the entry's `ESP` the rebuild's machines keep their locals in: the world
/// builder's frame, the level body's block and the deactivation pass's shell frame. A guest call
/// made for a [`RebuildStep`] keeps this clear.
pub const REBUILD_FRAME: u32 = 0x400 + crate::havok_shell::FRAME + 0x10;

/// Havok's base system init, a function pointer.
const BASE_INIT: u32 = 0x0046_1df0;
/// The sizes of the step record and the listener, and the listener's vtable.
const RECORD_NEW: u32 = 0x28;
const LISTENER_NEW: u32 = 4;
const LISTENER_VTABLE: u32 = 0x0045_a72c;
/// The component pool's rank cursor and the three words the rebuild ends with.
const COMPONENT_CURSOR: u32 = 0x0050_2138;
const LAST_POOL: u32 = 0x0050_21c0;
const LAST_A: u32 = 0x0050_21c4;
const LAST_B: u32 = 0x0050_21c8;
/// The borrowed pool's global (`0x146b80` fills it when it is 0).
const BORROWED_POOL: u32 = 0x0047_989c;
/// The object pool header pointer, the game-time record pointer and the tick the rebuild stamps.
const OBJECTS: u32 = 0x004e_0300;
const TIME_RECORD: u32 = 0x0051_0c54;
const BUILT_TICK: u32 = 0x0047_f054;
/// The world count from which `0x1c39c0` first runs `0x1c51c0`.
const ENTER_LIMIT: i32 = 0x352;
/// The level body's property list (data, count) and the key whose value `0x1c51c0` is given.
const BODY_PROPERTIES: u32 = 0x30;
const BODY_PROPERTY_COUNT: u32 = 0x34;
const PROPERTY_KEY: u32 = 0x2001;
/// The level body's listener array capacity word, and its shape pointer with the shape's marker.
const BODY_LISTENER_CAPACITY: u32 = 0x68;
const BODY_SHAPE: u32 = 0x44;
const SHAPE_MARKER: u32 = 0x40;
/// An object's body handle, -1 for none.
const OBJECT_BODY: u32 = 0xb4;
/// The object iterator's guard word.
const ITERATOR_GUARD: u32 = 0x8686_8686;

/// Every guest function the rebuild calls itself, in [`REBUILD_CALLEES`]' order. The last three are
/// the machines that run inline ([`Rebuild::new`]); [`Rebuild::with_callouts`] asks for them as
/// calls instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RebuildCallee {
    /// Havok's base system init, through the function pointer at `[0x461df0]`.
    BaseInit,
    /// `0x3202bb`: the general allocator's `operator new` (cdecl, `(bytes)`, `eax` the block or 0).
    Alloc,
    /// `0x277840`: the step record's constructor (`eax` = the block, which it returns).
    Record,
    /// `0x1c51c0`: the eviction loop run while the world's count is high (`edi` = the carrier's value).
    Shrink,
    /// `0x30f2d0`: the level body enters the world (thiscall, `ecx` = world, `(body)`, `ret 4`).
    Enter,
    /// `0x30bc90`: the body's notification (thiscall, `ecx` = body).
    Notify,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0xbaeb0`: the object iterator's next (one stack argument, `ret 4`).
    Next,
    /// `0x1c35f0`: one object's body rebuilt (`(handle)`, `ret 4`).
    Object,
    /// `0x1c4040`: one pressure eviction (thiscall, `ecx` = the round, `al` = the last tier, `(step, recent, -1)`, `ret 0xc`).
    Evict,
    /// `0x1c27a0`: the pressure loop's teardown.
    Teardown,
    /// `0x1c2690`: the pressure loop's rebuild.
    Rebuild,
    /// `0x1c2910`: the level body ([`crate::havok_level_body::LevelBody`]).
    Level,
    /// `0x1c2d40`: the world builder ([`crate::havok_world_build::Build`]).
    Build,
    /// `0x1c50c0`: the island deactivation pass ([`crate::havok_rebuild::Rebuild`]).
    Deactivate,
}

/// `(entry, name)` of [`RebuildCallee`], in its order; the base system's init has no fixed entry (0).
pub const REBUILD_CALLEES: [(u32, &str); 15] = [
    (0, "havok_base_init"),
    (0x0032_02bb, "allocator_new"),
    (0x0027_7840, "step_record_init"),
    (0x001c_51c0, "pressure_shrink"),
    (0x0030_f2d0, "world_enter"),
    (0x0030_bc90, "body_notify"),
    (0x0027_8f00, "physics_overflow"),
    (0x000b_aeb0, "object_iterator_next"),
    (0x001c_35f0, "object_body_rebuild"),
    (0x001c_4040, "pressure_evict"),
    (0x001c_27a0, "pressure_teardown"),
    (0x001c_2690, "pressure_rebuild"),
    (0x001c_2910, "level_body"),
    (0x001c_2d40, "world_build"),
    (0x001c_50c0, "island_deactivation"),
];

/// The fixed functions the rebuild calls itself, for the lift (the machines it runs inline have
/// their own lists), and the base system init `[0x461df0]` holds in a running game.
pub const REBUILD_GUEST_CALLS: &[u32] = &[
    0x0032_02bb, 0x0027_7840, 0x001c_51c0, 0x0030_f2d0, 0x0030_bc90, 0x0027_8f00, 0x000b_aeb0, 0x001c_35f0, 0x001c_4040, 0x001c_27a0, 0x001c_2690, 0x001c_2910, 0x001c_2d40,
    0x001c_50c0, 0x002d_8780,
];

/// One call the rebuild makes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuildCall {
    pub callee: RebuildCallee,
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub edi: Option<u32>,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
}

impl RebuildCall {
    fn new(callee: RebuildCallee) -> Self {
        RebuildCall { callee, target: REBUILD_CALLEES[callee as usize].0, eax: None, ecx: None, edi: None, args: Vec::new() }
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
        if let Some(v) = self.edi {
            call = call.edi(v);
        }
        call
    }
}

/// What the rebuild does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebuildStep {
    /// A call of the rebuild's own.
    Call(RebuildCall),
    /// A call of the inline level body ([`crate::havok_level_body`]).
    Level(crate::havok_level_body::Call),
    /// A call of the inline world builder ([`crate::havok_world_build`]).
    Build(crate::havok_world_build::Call),
    /// A call of the listener array's regrowth ([`crate::havok_array::ArrayOp`]).
    Array(crate::havok_shell::Want),
    /// A call of the inline island deactivation pass ([`crate::havok_rebuild`]).
    Pass(crate::havok_shell::Want),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RStage {
    Start,
    /// The base system's init returned.
    BaseInit,
    /// The step record's block returned.
    RecordBlock,
    /// The step record's constructor returned.
    RecordBuilt,
    /// The listener's block returned.
    ListenerBlock,
    /// The level body is running (or, as a callout, returned).
    Leveling,
    /// The world builder is running (or, as a callout, returned).
    Building,
    /// The allocator's mode, the pool, the level body's entry.
    Built,
    /// `0x1c51c0` returned (or none was owed): the body enters the world.
    Shrunk,
    /// The world's enter returned: the notification when asked.
    Entered,
    /// The notification returned (or none was owed): the overflow handling.
    Notified,
    /// The overflow handling returned: the listener joins the body's array.
    Overflowed,
    /// The array's regrowth is running.
    Appending,
    /// The first object sweep starts.
    Sweep,
    /// The first sweep's first next returned.
    First,
    /// A next of the first sweep returned.
    ItemA,
    /// A next of the second sweep returned.
    ItemB,
    /// A pressure check is running; `after_check` follows it.
    Checking,
    /// The pressure check before an object's rebuild returned.
    CheckedA,
    /// The object's rebuild returned.
    ObjectBuilt,
    /// The overflow handling returned.
    ObjectOverflowed,
    /// The pressure check after the object's rebuild returned.
    CheckedB,
    /// The deactivation pass is running (or, as a callout, returned).
    Deactivating,
    Finished,
}

/// The rebuild as a sequence of guest calls over guest memory, the shape of [`Teardown`]:
/// [`Rebuild::advance`] takes the `eax` of the call it last asked for (the first is asked for with
/// 0). The memory system's init `0x146a20` ([`sim_havok::mem::init`]), the pools' clears
/// (`0x16b7a0`), the heap pool `0x146b80`, the body's entry `0x1c39c0`, the listener append
/// `0x30be40` (over [`crate::havok_array::ArrayOp`]) and the object sweep `0x1c2a10`, with the
/// pressure check `0x146bf0` ([`crate::havok_pressure::Check`]), are inline. The level body
/// `0x1c2910`, the world builder `0x1c2d40` and the deactivation pass `0x1c50c0` are the machines
/// of their own modules, run inline by [`Rebuild::new`] and asked for as calls by
/// [`Rebuild::with_callouts`].
#[derive(Clone, Debug)]
pub struct Rebuild {
    /// The entry's `ESP`, the return address' address.
    esp: u32,
    inline: bool,
    stage: RStage,
    level: Option<crate::havok_level_body::LevelBody>,
    build: Option<crate::havok_world_build::Build>,
    pass: Option<crate::havok_rebuild::Rebuild>,
    array: Option<crate::havok_array::ArrayOp>,
    check: Option<crate::havok_pressure::Check>,
    after_check: RStage,
    /// `esi` of the object sweep: the object pool header.
    objects: u32,
    /// `ebp` of the second sweep: the object's handle.
    handle: u32,
    /// The level body, as `ebx` holds it in `0x1c39c0`.
    body: u32,
    /// The second argument of `0x1c39c0`, 0 here.
    flag: u8,
}

impl Rebuild {
    /// A rebuild entered with `ESP` = `esp`, its machines inline; [`REBUILD_FRAME`] bytes below
    /// `esp` are its locals.
    pub fn new(esp: u32) -> Self {
        Self::make(esp, true)
    }

    /// A rebuild whose level body, world builder and deactivation pass are calls
    /// ([`RebuildCallee::Level`], [`RebuildCallee::Build`], [`RebuildCallee::Deactivate`]).
    pub fn with_callouts(esp: u32) -> Self {
        Self::make(esp, false)
    }

    fn make(esp: u32, inline: bool) -> Self {
        Rebuild {
            esp,
            inline,
            stage: RStage::Start,
            level: None,
            build: None,
            pass: None,
            array: None,
            check: None,
            after_check: RStage::Finished,
            objects: 0,
            handle: 0,
            body: 0,
            flag: 0,
        }
    }

    /// The iterator `0x1c2a10` keeps at the top of its frame (the entry's `ESP` less 4 for the
    /// call, less `0x10`).
    fn iterator(&self) -> u32 {
        self.esp.wrapping_sub(0x14)
    }

    fn call(callee: RebuildCallee) -> RebuildStep {
        RebuildStep::Call(RebuildCall::new(callee))
    }

    /// `0x146bf0`: a pressure check starts, and `after` follows it.
    fn begin_check(&mut self, after: RStage) {
        self.check = Some(crate::havok_pressure::Check::new());
        self.after_check = after;
        self.stage = RStage::Checking;
    }

    /// The iterator's words for a sweep, and its first next.
    fn sweep(&mut self, m: &mut dyn GuestMemory, stage: RStage) -> R<RebuildStep> {
        let it = self.iterator();
        m.set_u32(it.wrapping_add(0xc), ITERATOR_GUARD)?;
        m.set_u32(it, u32::MAX)?;
        m.set_u8(it.wrapping_add(4), 0)?;
        m.set_u16(it.wrapping_add(6), 0)?;
        m.set_u32(it.wrapping_add(8), u32::MAX)?;
        self.stage = stage;
        Ok(self.next())
    }

    /// `lea eax, [iterator]; push eax; call 0xbaeb0`.
    fn next(&self) -> RebuildStep {
        let mut call = RebuildCall::new(RebuildCallee::Next);
        call.args = vec![self.iterator()];
        RebuildStep::Call(call)
    }

    /// The handle the iterator's last next gave and its object, through the pool `objects`.
    fn object(&self, m: &dyn GuestMemory, objects: u32) -> R<(u32, u32)> {
        let handle = m.u32(self.iterator().wrapping_add(8))?;
        let data = m.u32(objects.wrapping_add(0x44))?;
        let object = m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))?;
        Ok((handle, object))
    }

    /// The end of `0x30be40`: the listener is stored at the array's count, the count up one.
    fn append(&mut self, m: &mut dyn GuestMemory) -> R<()> {
        let array = self.body.wrapping_add(BODY_LISTENERS);
        let listener = m.u32(LISTENER)?;
        let count = m.u32(array.wrapping_add(4))?;
        let data = m.u32(array)?;
        m.set_u32(data.wrapping_add(count.wrapping_mul(4)), listener)?;
        let count = m.u32(array.wrapping_add(4))?;
        m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
        self.stage = RStage::Sweep;
        Ok(())
    }

    /// `push 4; call 0x3202bb`.
    fn listener_block(&mut self) -> RebuildStep {
        self.stage = RStage::ListenerBlock;
        let mut call = RebuildCall::new(RebuildCallee::Alloc);
        call.args = vec![LISTENER_NEW];
        RebuildStep::Call(call)
    }

    /// The next call, or [`RebuildStep::Done`]. `eax` is the last call's return value. A fault is
    /// the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<RebuildStep> {
        loop {
            match self.stage {
                RStage::Start => {
                    // 1: `0x146a20`; 2: `call [0x461df0]`.
                    memory_init(m)?;
                    self.stage = RStage::BaseInit;
                    let mut call = RebuildCall::new(RebuildCallee::BaseInit);
                    call.target = m.u32(BASE_INIT)?;
                    return Ok(RebuildStep::Call(call));
                }
                RStage::BaseInit => {
                    // 3: the step record and the listener.
                    m.set_u32(ACTIVITY_CURSOR, 0)?;
                    self.stage = RStage::RecordBlock;
                    let mut call = RebuildCall::new(RebuildCallee::Alloc);
                    call.args = vec![RECORD_NEW];
                    return Ok(RebuildStep::Call(call));
                }
                RStage::RecordBlock => {
                    if eax == 0 {
                        m.set_u32(RECORD, 0)?;
                        return Ok(self.listener_block());
                    }
                    self.stage = RStage::RecordBuilt;
                    let mut call = RebuildCall::new(RebuildCallee::Record);
                    call.eax = Some(eax);
                    return Ok(RebuildStep::Call(call));
                }
                RStage::RecordBuilt => {
                    m.set_u32(RECORD, eax)?;
                    return Ok(self.listener_block());
                }
                RStage::ListenerBlock => {
                    if eax != 0 {
                        m.set_u32(eax, LISTENER_VTABLE)?;
                        m.set_u32(LISTENER, eax)?;
                    } else {
                        m.set_u32(LISTENER, 0)?;
                    }
                    // 4: empty activity and component pools.
                    let (a, b) = (m.u32(ACTIVITY_A)?, m.u32(ACTIVITY_B)?);
                    DatumArray::at(a).make_valid(m)?;
                    DatumArray::at(b).make_valid(m)?;
                    let components = m.u32(COMPONENTS)?;
                    m.set_u32(COMPONENT_CURSOR, u32::MAX)?;
                    DatumArray::at(components).make_valid(m)?;
                    // 5: the level body.
                    m.set_u8(COMPONENTS_LIVE, 1)?;
                    self.stage = RStage::Leveling;
                    if self.inline {
                        self.level = Some(crate::havok_level_body::LevelBody::new(self.esp.wrapping_sub(0x300) & !0xf));
                    } else {
                        return Ok(Self::call(RebuildCallee::Level));
                    }
                }
                RStage::Leveling => {
                    if let Some(level) = self.level.as_mut() {
                        match level.advance(m, eax)? {
                            crate::havok_level_body::LevelNext::Call(call) => return Ok(RebuildStep::Level(call)),
                            crate::havok_level_body::LevelNext::Done => self.level = None,
                        }
                    }
                    // 6: the world.
                    self.stage = RStage::Building;
                    if self.inline {
                        // The entry `ESP` of the builder: the two saved registers and its return address.
                        self.build = Some(crate::havok_world_build::Build::new(self.esp.wrapping_sub(12)));
                    } else {
                        return Ok(Self::call(RebuildCallee::Build));
                    }
                }
                RStage::Building => {
                    if let Some(build) = self.build.as_mut() {
                        match build.advance(m, eax)? {
                            crate::havok_world_build::Next::Call(call) => return Ok(RebuildStep::Build(call)),
                            crate::havok_world_build::Next::Done => self.build = None,
                        }
                    }
                    self.stage = RStage::Built;
                }
                RStage::Built => {
                    // 7: the allocator's mode; 8: the borrowed pool.
                    if m.u8(MODE_HELD)? == 0 {
                        m.set_u32(MODE, 2)?;
                    }
                    if m.u32(BORROWED_POOL)? == 0 {
                        crate::havok_pressure::rebuild_pool(m)?;
                    }
                    // 9: `0x1c39c0(level body, 0)`.
                    self.body = m.u32(LEVEL_BODY)?;
                    self.flag = 0;
                    self.stage = RStage::Shrunk;
                    if m.i32(WORLD_COUNT)? >= ENTER_LIMIT {
                        let count = m.i32(self.body.wrapping_add(BODY_PROPERTY_COUNT))?;
                        let data = m.u32(self.body.wrapping_add(BODY_PROPERTIES))?;
                        let mut value = 0;
                        for at in 0..count.max(0) as u32 {
                            let entry = data.wrapping_add(at.wrapping_mul(8));
                            if m.u32(entry)? == PROPERTY_KEY {
                                value = m.u32(entry.wrapping_add(4))?;
                                break;
                            }
                        }
                        let mut call = RebuildCall::new(RebuildCallee::Shrink);
                        call.edi = Some(value);
                        return Ok(RebuildStep::Call(call));
                    }
                }
                RStage::Shrunk => {
                    let count = m.u32(WORLD_COUNT)?;
                    let world = m.u32(WORLD)?;
                    m.set_u32(WORLD_COUNT, count.wrapping_add(1))?;
                    self.stage = RStage::Entered;
                    let mut call = RebuildCall::new(RebuildCallee::Enter);
                    (call.ecx, call.args) = (Some(world), vec![self.body]);
                    return Ok(RebuildStep::Call(call));
                }
                RStage::Entered => {
                    self.stage = RStage::Notified;
                    if self.flag != 0 {
                        let shape = m.u32(self.body.wrapping_add(BODY_SHAPE))?;
                        if m.u32(shape.wrapping_add(SHAPE_MARKER))? == 1 {
                            let mut call = RebuildCall::new(RebuildCallee::Notify);
                            call.ecx = Some(self.body);
                            return Ok(RebuildStep::Call(call));
                        }
                    }
                }
                RStage::Notified => {
                    self.stage = RStage::Overflowed;
                    return Ok(Self::call(RebuildCallee::Overflow));
                }
                RStage::Overflowed => {
                    // 10: `0x30be40(level body, listener)`.
                    self.body = m.u32(LEVEL_BODY)?;
                    let array = self.body.wrapping_add(BODY_LISTENERS);
                    let capacity = m.u32(self.body.wrapping_add(BODY_LISTENER_CAPACITY))? & 0x7fff_ffff;
                    if m.u32(array.wrapping_add(4))? == capacity {
                        self.array = Some(crate::havok_array::ArrayOp::grow(array, 4));
                        self.stage = RStage::Appending;
                    } else {
                        self.append(m)?;
                    }
                }
                RStage::Appending => {
                    let Some(op) = self.array.as_mut() else { unreachable!("the regrowth is made before it runs") };
                    match op.advance(m, eax)? {
                        Some(want) => return Ok(RebuildStep::Array(want)),
                        None => {
                            self.array = None;
                            self.append(m)?;
                        }
                    }
                }
                RStage::Sweep => {
                    // 11: `0x1c2a10`. Every object loses its body handle.
                    return self.sweep(m, RStage::First);
                }
                RStage::First => {
                    // `mov esi, [0x4e0300]` follows the first next, whatever it returned.
                    self.objects = m.u32(OBJECTS)?;
                    self.stage = RStage::ItemA;
                }
                RStage::ItemA => {
                    if eax == 0 {
                        return self.sweep(m, RStage::ItemB);
                    }
                    let (_, object) = self.object(m, self.objects)?;
                    m.set_u32(object.wrapping_add(OBJECT_BODY), u32::MAX)?;
                    return Ok(self.next());
                }
                RStage::ItemB => {
                    if eax == 0 {
                        // `0x1c50c0`.
                        self.stage = RStage::Deactivating;
                        if self.inline {
                            let block = self.esp.wrapping_sub(0x400).wrapping_sub(crate::havok_shell::FRAME) & !0xf;
                            self.pass = Some(crate::havok_rebuild::Rebuild::new(block));
                        } else {
                            return Ok(Self::call(RebuildCallee::Deactivate));
                        }
                        continue;
                    }
                    let (handle, object) = self.object(m, self.objects)?;
                    self.handle = handle;
                    if m.u32(object.wrapping_add(OBJECT_BODY))? != u32::MAX {
                        return Ok(self.next());
                    }
                    self.begin_check(RStage::CheckedA);
                }
                RStage::Checking => {
                    let Some(check) = self.check.as_mut() else { unreachable!("the pressure check is made before it runs") };
                    match check.advance(m, eax)? {
                        crate::havok_pressure::Step::Call(out) => return Ok(RebuildStep::Call(pressure_call(out))),
                        crate::havok_pressure::Step::Done => {
                            self.check = None;
                            self.stage = self.after_check;
                        }
                    }
                }
                RStage::CheckedA => {
                    self.stage = RStage::ObjectBuilt;
                    let mut call = RebuildCall::new(RebuildCallee::Object);
                    call.args = vec![self.handle];
                    return Ok(RebuildStep::Call(call));
                }
                RStage::ObjectBuilt => {
                    self.stage = RStage::ObjectOverflowed;
                    return Ok(Self::call(RebuildCallee::Overflow));
                }
                RStage::ObjectOverflowed => self.begin_check(RStage::CheckedB),
                RStage::CheckedB => {
                    self.objects = m.u32(OBJECTS)?;
                    self.stage = RStage::ItemB;
                    return Ok(self.next());
                }
                RStage::Deactivating => {
                    if let Some(pass) = self.pass.as_mut() {
                        match pass.advance(m, eax)? {
                            crate::havok_shell::Next::Call(want) => return Ok(RebuildStep::Pass(want)),
                            crate::havok_shell::Next::Done => self.pass = None,
                        }
                    }
                    // The tick the objects were rebuilt at.
                    let time = m.u32(TIME_RECORD)?;
                    let tick = m.u32(time.wrapping_add(8))?;
                    m.set_u32(BUILT_TICK, tick)?;
                    // 12.
                    let components = m.u32(COMPONENTS)?;
                    m.set_u32(LAST_POOL, components)?;
                    m.set_u32(LAST_B, u32::MAX)?;
                    m.set_u32(LAST_A, u32::MAX)?;
                    self.stage = RStage::Finished;
                }
                RStage::Finished => return Ok(RebuildStep::Done),
            }
        }
    }
}

/// A pressure check's callout as a rebuild call.
fn pressure_call(out: crate::havok_pressure::Out) -> RebuildCall {
    use crate::havok_pressure::Out;
    match out {
        Out::Evict { round, last, step, recent } => {
            let mut call = RebuildCall::new(RebuildCallee::Evict);
            (call.eax, call.ecx, call.args) = (Some(u32::from(last)), Some(round), vec![u32::from(step), u32::from(recent), u32::MAX]);
            call
        }
        Out::Teardown => RebuildCall::new(RebuildCallee::Teardown),
        Out::Rebuild => RebuildCall::new(RebuildCallee::Rebuild),
        Out::Eviction(call) => panic!("havok_teardown::Rebuild: the rebuild runs the unstaged pressure check, which makes no staged eviction call ({call:?})"),
    }
}

/// The guest's words, for the memory system's journal.
struct GuestWords<'a>(&'a dyn GuestMemory);

impl sim_havok::mem::Words for GuestWords<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// `0x146a20`, the memory system's init, is [`sim_havok::mem::init`] over a journal of the guest's
/// words, then its words stored. A decline (a fault in the heap's words) has no lifted entry to go
/// to: a named gap, and the memory system is left as it was.
fn memory_init(m: &mut dyn GuestMemory) -> R<()> {
    let writes = {
        let words = GuestWords(&*m);
        let mut journal = sim_havok::mem::Journal::new(&words);
        match sim_havok::mem::init(&mut journal) {
            Some(()) => journal.finish(),
            None => logging::gap!(std::collections::BTreeMap::new(), "physics.rebuild: the memory system's init declined (0x146a20 has no lifted fallback), the heap is left as it was"),
        }
    };
    for (at, word) in writes {
        m.set_u32(at, word)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    fn put32(m: &mut FlatMemory, at: u32, v: u32) {
        m.set_u32(at, v).unwrap();
    }

    #[test]
    fn the_listener_slot_is_zeroed_or_the_word_before_the_array() {
        let mut m = FlatMemory::new(0, 0x1000);
        let (body, array) = (0x100, 0x200);
        put32(&mut m, body + BODY_LISTENERS, array);
        put32(&mut m, body + BODY_LISTENER_COUNT, 3);
        for (i, v) in [7u32, 9, 9].into_iter().enumerate() {
            put32(&mut m, array + 4 * i as u32, v);
        }
        put32(&mut m, array - 4, 5);
        zero_listener(&mut m, body, 9).unwrap();
        assert_eq!((m.u32(array).unwrap(), m.u32(array + 4).unwrap(), m.u32(array + 8).unwrap()), (7, 0, 9));
        zero_listener(&mut m, body, 1234).unwrap();
        assert_eq!(m.u32(array - 4).unwrap(), 0);
        put32(&mut m, array - 4, 5);
        put32(&mut m, body + BODY_LISTENER_COUNT, 0);
        zero_listener(&mut m, body, 7).unwrap();
        assert_eq!(m.u32(array - 4).unwrap(), 0);
    }

    #[test]
    fn every_callee_is_named_once() {
        let mut seen = std::collections::BTreeSet::new();
        for (_, name) in CALLEES {
            assert!(seen.insert(name), "{name} is listed twice");
        }
        for (entry, _) in CALLEES {
            assert!(entry == 0 || GUEST_CALLS.contains(&entry));
        }
    }
}
