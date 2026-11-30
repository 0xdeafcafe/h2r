//! Physics' deactivate slot `0x001c27a0`, the world's teardown, in Rust
//! (docs/engine/world-teardown.md, "Physics teardown `0x1c27a0`"). Halo's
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
