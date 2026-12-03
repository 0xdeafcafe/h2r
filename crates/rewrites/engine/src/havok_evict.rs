//! Halo's Havok pressure eviction `0x001c4040` and its candidate test
//! `0x001c3f30`, in Rust (docs/rewrites/engine/world-teardown.md, "One eviction
//! `0x1c4040`"). The pressure loop ([`crate::havok_pressure::Check`]) calls
//! it once per attempt to delete one object that owns a Havok body, the
//! object whose island is the largest of those that may go.
//!
//! [`Evict`] is a stage machine in the shape of
//! [`crate::havok_teardown::Teardown`]: [`Evict::advance`] takes the `eax` of
//! the call it last asked for and returns the next [`Step`]. The candidate
//! test `0x1c3f30` and the nested pressure check `0x146bf0` run inline; what
//! stays a guest call is a [`Callee`].
//!
//! The eviction, in retail's order (`h2 disasm 0x1c4040 200`; thiscall,
//! `ecx` the round, `al` the last tier, stack `(step, recent, third)`, `ret
//! 0xc`, `al` whether an object went):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | `al` clear: the fixed island `[w + 0x2c]`, then the islands of the array at `w + 0x14`; `al` set: the array at `w + 8` only | [`Stage::Entity`], [`Stage::Island`] |
//! | 2 | each entity `e` whose word `+0x8c` is above the best so far (signed, the first is `i32::MIN`): `0x1c3f30(e)`; a result other than -1 becomes the best | [`candidate`], [`Stage::Exempt`] |
//! | 3 | none found: return 0 | [`Step::Done`] |
//! | 4 | the game globals' byte `+0xc` is 4 and the object's word `+0xd4` is not -1: bit `0x20` of `+0xc0` set, `0x1c3770(object, 0)`, return 1 | [`Callee::Strip`] |
//! | 5 | else the globals tag's effect `[[0x4e034c] + 0xb4] + 4`, unless -1: `0x1765e0(effect, 0, 1)` with `eax` = `[0x4687b0]`, `ebx` = object + `0x70`, `esi` = object + `0x30` | [`Callee::Effect`] |
//! | 6 | the body handle `+0xb4` unless -1: `0x1d1260(component)`; bit 6 of `+0xc0` cleared and read again; set: `0x146bf0` | [`Callee::Component`], [`check`] |
//! | 7 | `0x1c37f0(object)`; bit 6 was set: `0x278f00`, `0x146bf0` | [`Callee::Release`], [`Callee::Overflow`] |
//! | 8 | `0xb8540(object)`; return 1 | [`Callee::Delete`] |
//!
//! The candidate test `0x1c3f30` (`eax` = entity, `ebx` = round, stack
//! `(step, recent, third)`, `ret 0xc`) answers the entity's object handle or
//! -1, as [`candidate`] and [`Stage::Exempt`] read it:
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | the entity's property list (`+0x30`, `+0x34` pairs of two words) searched for the key `0x2001`; no key reads the value 0; -1, or `third`, is -1 | [`component_handle`] |
//! | 2 | the component's object `[[0x51e9b8] + 0x44] + 160 * index + 8`; `0xa7670(object)`: `al` set and `recent` clear is -1 | [`Callee::Exempt`] |
//! | 3 | the object's slot (12 bytes at `[[0x4e0300] + 0x44]`): `step` clear needs bit 0 of the byte `+2`, else -1 | [`Stage::Exempt`] |
//! | 4 | bit 14 of the word `[slot + 8] + 4`: the object | the same |
//! | 5 | else bit `n` of the byte `+3` (`1 << (n & 31)` is `0` or `1`): needs the round at least 2 and the word `[slot + 8] + 0x13c` -1; bit 11: needs the round at least 1; no other bit goes | the same |
//!
//! `0x146bf0` is the pressure check, which returns at once while the
//! re-entrancy byte is set; the loop that calls the eviction holds it. With
//! the byte clear the nested check would run a loop of its own: that is a
//! named gap, not a fallback to the lifted check.
//!
//! The differential is `tests/sim_havok_differential.rs::havok_evict_matches_lifted`.

use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};

type R<T> = Result<T, MemFault>;

/// The entry.
pub const ENTRY: u32 = 0x001c_4040;
/// The candidate test, inline.
pub const CANDIDATE_ENTRY: u32 = 0x001c_3f30;

/// The re-entrancy byte, as the pressure check's.
const ACTIVE: u32 = crate::havok_pressure::ACTIVE;
/// The world: its fixed island, active array and inactive array.
const WORLD: u32 = 0x0051_e9a4;
const FIXED_ISLAND: u32 = 0x2c;
const ACTIVE_ARRAY: u32 = 0x8;
const INACTIVE_ARRAY: u32 = 0x14;
/// An island: its entity array and count. An array's data and count words.
const ISLAND_ENTITIES: u32 = 0x3c;
const ISLAND_COUNT: u32 = 0x40;
const ARRAY_COUNT: u32 = 4;
/// An entity: its island amount, property list and its count.
const ENTITY_AMOUNT: u32 = 0x8c;
const ENTITY_PROPS: u32 = 0x30;
const ENTITY_PROP_COUNT: u32 = 0x34;
/// The property key whose value is the component handle.
const COMPONENT_KEY: u32 = 0x2001;
/// The component pool, its data pointer and a record's size and object word.
const COMPONENTS: u32 = 0x0051_e9b8;
const POOL_DATA: u32 = 0x44;
const RECORD_BYTES: u32 = 160;
const RECORD_OBJECT: u32 = 8;
/// The object table, the data and slot size, and a slot's data pointer.
const OBJECTS: u32 = 0x004e_0300;
const SLOT_BYTES: u32 = 12;
const SLOT_DATA: u32 = 8;
/// A slot's flag byte, and its class byte.
const SLOT_FLAGS: u32 = 2;
const SLOT_CLASS: u32 = 3;
/// An object's header word (bit 14 marks an object that always goes), its
/// body handle, effect handle, flag byte and the word the second class reads.
const OBJECT_HEADER: u32 = 4;
const OBJECT_BODY: u32 = 0xb4;
const OBJECT_EFFECT_SLOT: u32 = 0xd4;
const OBJECT_FLAGS: u32 = 0xc0;
const OBJECT_HELD: u32 = 0x13c;
/// The game globals and its mode byte; 4 is the mode that keeps the datum.
const GLOBALS: u32 = 0x004e_6948;
const MODE: u32 = 0xc;
const MODE_KEEPS: u8 = 4;
/// The globals tag's pointer, its effect block and the handle in it.
const GLOBALS_TAG: u32 = 0x004e_034c;
const TAG_EFFECT: u32 = 0xb4;
const EFFECT_HANDLE: u32 = 4;
/// The word `0x1765e0` is handed in `eax`.
const EFFECT_CONTEXT: u32 = 0x0046_87b0;

/// Every guest function the eviction calls itself, in [`CALLEES`]' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// `0xa7670`: whether an object may not go (`eax` = object handle, `al`).
    Exempt,
    /// `0x1c3770`: the object loses its body and keeps its datum (stdcall `(object, 0)`, `ret 8`).
    Strip,
    /// `0x1765e0`: the globals tag's effect at the object (`eax` = `[0x4687b0]`, `ebx` = object + `0x70`, `esi` = object + `0x30`, stdcall `(effect, 0, 1)`, `ret 0xc`).
    Effect,
    /// `0x1d1260`: the body's component is released (thiscall, `ecx` = record).
    Component,
    /// `0x1c37f0`: the object's physics mark is released (`eax` = object handle).
    Release,
    /// `0x278f00`: Halo's overflow handling.
    Overflow,
    /// `0xb8540`: the object is deleted (stdcall `(object)`, `ret 4`).
    Delete,
}

/// `(entry, name)` of [`Callee`], in its order.
pub const CALLEES: [(u32, &str); 7] = [
    (0x000a_7670, "object_exempt"),
    (0x001c_3770, "object_strip_body"),
    (0x0017_65e0, "effect_at_object"),
    (0x001d_1260, "component_release"),
    (0x001c_37f0, "object_release_mark"),
    (0x0027_8f00, "physics_overflow"),
    (0x000b_8540, "object_delete"),
];

/// The fixed functions the eviction calls, for the lift.
pub const GUEST_CALLS: &[u32] = &[0x000a_7670, 0x001c_3770, 0x0017_65e0, 0x001d_1260, 0x001c_37f0, 0x0027_8f00, 0x000b_8540];

/// One call the eviction makes itself: no more than three stack arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub callee: Callee,
    pub target: u32,
    pub eax: Option<u32>,
    pub ecx: Option<u32>,
    pub esi: Option<u32>,
    pub ebx: Option<u32>,
    args: [u32; 3],
    count: u8,
}

impl Call {
    fn new(callee: Callee) -> Self {
        Call { callee, target: CALLEES[callee as usize].0, eax: None, ecx: None, esi: None, ebx: None, args: [0; 3], count: 0 }
    }

    fn with_args(mut self, args: &[u32]) -> Self {
        self.args[..args.len()].copy_from_slice(args);
        self.count = args.len() as u8;
        self
    }

    /// Stack arguments, first first.
    pub fn args(&self) -> &[u32] {
        &self.args[..self.count as usize]
    }

    /// The call with `reserve` bytes below the entry's `ESP` kept clear.
    pub fn guest_call(&self, reserve: u32) -> GuestCall {
        let mut call = GuestCall::new(self.target).reserve(reserve).args(self.args().iter().copied());
        if let Some(v) = self.eax {
            call = call.eax(v);
        }
        if let Some(v) = self.ecx {
            call = call.ecx(v);
        }
        if let Some(v) = self.esi {
            call = call.esi(v);
        }
        if let Some(v) = self.ebx {
            call = call.ebx(v);
        }
        call
    }
}

/// What the eviction does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A call of the eviction's own.
    Call(Call),
    /// The eviction returned: `al`, whether an object went.
    Done(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The next entity of the island being walked.
    Entity,
    /// The next island of the array being walked.
    Island,
    /// `0xa7670` returned for `object`, a candidate of `size`.
    Exempt { object: u32, size: i32 },
    /// The scan is over: the best object, if any, is dealt with.
    Chosen,
    /// `0x1c3770` returned.
    Stripped,
    /// `0x1765e0` returned (or none was owed): the body's component.
    Effected,
    /// `0x1d1260` returned (or none was owed): the flag bit.
    Released,
    /// The first nested check ran: the physics mark.
    Checked,
    /// `0x1c37f0` returned.
    Marked,
    /// `0x278f00` returned.
    Overflowed,
    /// The last nested check ran: the deletion.
    Deleting,
    /// `0xb8540` returned.
    Deleted,
    Finished,
}

/// One eviction as guest calls between memory steps.
#[derive(Clone, Debug)]
pub struct Evict {
    stage: Stage,
    round: u32,
    last: bool,
    step: bool,
    recent: bool,
    /// The third stack word, -1 for the loop.
    third: u32,
    /// Whether the fixed island is the one being walked.
    fixed: bool,
    /// `[esp + 0x1c]`: the array being walked.
    array: u32,
    /// `[esp + 0x20]`: the array's island index; `esi`/`edi`: the island; `ebp`: the entity index.
    outer: i32,
    island: u32,
    index: i32,
    /// `[esp + 0x14]` and `[esp + 0x18]`: the largest island amount and its object.
    best_size: i32,
    best: u32,
    /// Whether bit 6 of the object's flags was set when read after the clear.
    marked: bool,
    /// The byte offset of the best object's slot.
    slot: u32,
    /// What `ebx` holds across the component release: the object's data.
    data: u32,
}

impl Evict {
    /// An eviction of `round` (`ecx`), `last` (`al`) and the stack words `(step, recent, third)`.
    pub fn new(round: u32, last: bool, step: bool, recent: bool, third: u32) -> Self {
        Evict { stage: Stage::Start, round, last, step, recent, third, fixed: false, array: 0, outer: 0, island: 0, index: 0, best_size: i32::MIN, best: u32::MAX, marked: false, slot: 0, data: 0 }
    }

    /// The next call, or [`Step::Done`]. `eax` is the last call's return
    /// value. A fault is the guest's own.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        loop {
            match self.stage {
                Stage::Start => {
                    let world = m.u32(WORLD)?;
                    self.array = world.wrapping_add(if self.last { ACTIVE_ARRAY } else { INACTIVE_ARRAY });
                    self.outer = 0;
                    if self.last {
                        self.stage = Stage::Island;
                    } else {
                        self.island = m.u32(world.wrapping_add(FIXED_ISLAND))?;
                        self.fixed = true;
                        self.index = 0;
                        self.stage = Stage::Entity;
                    }
                }
                Stage::Entity => {
                    if self.index >= m.i32(self.island.wrapping_add(ISLAND_COUNT))? {
                        // The fixed island is followed by the array from its first island.
                        if self.fixed {
                            self.fixed = false;
                        } else {
                            self.outer += 1;
                        }
                        self.stage = Stage::Island;
                        continue;
                    }
                    let entities = m.u32(self.island.wrapping_add(ISLAND_ENTITIES))?;
                    let entity = m.u32(entities.wrapping_add((self.index as u32).wrapping_mul(4)))?;
                    self.index += 1;
                    let size = m.i32(entity.wrapping_add(ENTITY_AMOUNT))?;
                    if size <= self.best_size {
                        continue;
                    }
                    let Some(object) = self.object_of(m, entity)? else { continue };
                    let mut call = Call::new(Callee::Exempt);
                    call.eax = Some(object);
                    self.stage = Stage::Exempt { object, size };
                    return Ok(Step::Call(call));
                }
                Stage::Island => {
                    if self.outer >= m.i32(self.array.wrapping_add(ARRAY_COUNT))? {
                        self.stage = Stage::Chosen;
                        continue;
                    }
                    let data = m.u32(self.array)?;
                    self.island = m.u32(data.wrapping_add((self.outer as u32).wrapping_mul(4)))?;
                    self.index = 0;
                    self.stage = Stage::Entity;
                }
                Stage::Exempt { object, size } => {
                    if let Some(found) = self.slot_test(m, object, eax & 0xff != 0)? {
                        if found != u32::MAX {
                            self.best_size = size;
                            self.best = found;
                        }
                    }
                    self.stage = Stage::Entity;
                }
                Stage::Chosen => {
                    if self.best == u32::MAX {
                        // The flag byte, never set.
                        self.stage = Stage::Finished;
                        return Ok(Step::Done(false));
                    }
                    self.slot = (self.best & 0xffff).wrapping_mul(SLOT_BYTES);
                    let globals = m.u32(GLOBALS)?;
                    let mode = m.u8(globals.wrapping_add(MODE))?;
                    let data = self.object_data(m)?;
                    if mode == MODE_KEEPS && m.u32(data.wrapping_add(OBJECT_EFFECT_SLOT))? != u32::MAX {
                        let at = data.wrapping_add(OBJECT_FLAGS);
                        let flags = m.u8(at)?;
                        m.set_u8(at, flags | 0x20)?;
                        self.stage = Stage::Stripped;
                        return Ok(Step::Call(Call::new(Callee::Strip).with_args(&[self.best, 0])));
                    }
                    let tag = m.u32(GLOBALS_TAG)?;
                    let block = m.u32(tag.wrapping_add(TAG_EFFECT))?;
                    let effect = m.u32(block.wrapping_add(EFFECT_HANDLE))?;
                    self.stage = Stage::Effected;
                    if effect != u32::MAX {
                        let mut call = Call::new(Callee::Effect).with_args(&[effect, 0, 1]);
                        call.eax = Some(m.u32(EFFECT_CONTEXT)?);
                        call.ebx = Some(data.wrapping_add(0x70));
                        call.esi = Some(data.wrapping_add(0x30));
                        return Ok(Step::Call(call));
                    }
                }
                Stage::Stripped => {
                    self.stage = Stage::Finished;
                    return Ok(Step::Done(true));
                }
                Stage::Effected => {
                    // `ebx` is the object's data, read again after the effect.
                    self.data = self.object_data(m)?;
                    let body = m.u32(self.data.wrapping_add(OBJECT_BODY))?;
                    self.stage = Stage::Released;
                    if body != u32::MAX {
                        let pool = m.u32(COMPONENTS)?;
                        let records = m.u32(pool.wrapping_add(POOL_DATA))?;
                        let mut call = Call::new(Callee::Component);
                        call.ecx = Some(records.wrapping_add((body & 0xffff).wrapping_mul(RECORD_BYTES)));
                        return Ok(Step::Call(call));
                    }
                }
                Stage::Released => {
                    let at = self.data.wrapping_add(OBJECT_FLAGS);
                    let flags = m.u8(at)?;
                    m.set_u8(at, flags & 0xbf)?;
                    let data = self.object_data(m)?;
                    self.marked = (m.u8(data.wrapping_add(OBJECT_FLAGS))? >> 6) & 1 != 0;
                    if self.marked {
                        check(m)?;
                    }
                    self.stage = Stage::Checked;
                }
                Stage::Checked => {
                    let mut call = Call::new(Callee::Release);
                    call.eax = Some(self.best);
                    self.stage = Stage::Marked;
                    return Ok(Step::Call(call));
                }
                Stage::Marked => {
                    if self.marked {
                        self.stage = Stage::Overflowed;
                        return Ok(Step::Call(Call::new(Callee::Overflow)));
                    }
                    self.stage = Stage::Deleting;
                }
                Stage::Overflowed => {
                    check(m)?;
                    self.stage = Stage::Deleting;
                }
                Stage::Deleting => {
                    self.stage = Stage::Deleted;
                    return Ok(Step::Call(Call::new(Callee::Delete).with_args(&[self.best])));
                }
                Stage::Deleted => {
                    self.stage = Stage::Finished;
                    return Ok(Step::Done(true));
                }
                Stage::Finished => return Ok(Step::Done(false)),
            }
        }
    }

    /// `0x1c3f30`, up to its call of `0xa7670`: the entity's object handle, or `None` for -1.
    fn object_of(&self, m: &dyn GuestMemory, entity: u32) -> R<Option<u32>> {
        let handle = component_handle(m, entity)?;
        if handle == u32::MAX || handle == self.third {
            return Ok(None);
        }
        let pool = m.u32(COMPONENTS)?;
        let records = m.u32(pool.wrapping_add(POOL_DATA))?;
        let record = records.wrapping_add((handle & 0xffff).wrapping_mul(RECORD_BYTES));
        Ok(Some(m.u32(record.wrapping_add(RECORD_OBJECT))?))
    }

    /// `0x1c3f30` after `0xa7670` answered `exempt`: the object, or `None` for -1.
    fn slot_test(&self, m: &dyn GuestMemory, object: u32, exempt: bool) -> R<Option<u32>> {
        if exempt && !self.recent {
            return Ok(None);
        }
        let table = m.u32(OBJECTS)?;
        let slots = m.u32(table.wrapping_add(POOL_DATA))?;
        let slot = slots.wrapping_add((object & 0xffff).wrapping_mul(SLOT_BYTES));
        let data = m.u32(slot.wrapping_add(SLOT_DATA))?;
        let always = (m.u32(data.wrapping_add(OBJECT_HEADER))? >> 14) & 1 != 0;
        if !self.step && m.u8(slot.wrapping_add(SLOT_FLAGS))? & 1 == 0 {
            return Ok(None);
        }
        if always {
            return Ok(Some(object));
        }
        // `shl eax, cl` masks the count to five bits.
        let bit = 1u32 << (m.u8(slot.wrapping_add(SLOT_CLASS))? & 31);
        let goes = if bit & 3 != 0 {
            // The round is compared signed.
            self.round as i32 >= 2 && m.u32(m.u32(slot.wrapping_add(SLOT_DATA))?.wrapping_add(OBJECT_HELD))? == u32::MAX
        } else {
            bit & 0x800 != 0 && self.round as i32 >= 1
        };
        Ok(goes.then_some(object))
    }

    /// The best object's data, through the object table as it stands.
    fn object_data(&self, m: &dyn GuestMemory) -> R<u32> {
        let table = m.u32(OBJECTS)?;
        let slots = m.u32(table.wrapping_add(POOL_DATA))?;
        m.u32(slots.wrapping_add(self.slot).wrapping_add(SLOT_DATA))
    }
}

/// `0x1c3f30`'s property search: the value of the key `0x2001` in the entity's list, 0 when it has none.
/// The Halo object an entity belongs to: its component record's object
/// (`0x1c3f30`'s read before `0xa7670`), or `None` when it has no component
/// or a read faults. For diagnostics (`engine::sim_tick::slow_args`).
pub fn entity_object(m: &dyn GuestMemory, entity: u32) -> Option<u32> {
    let handle = component_handle(m, entity).ok()?;
    if handle == 0 || handle == u32::MAX {
        return None;
    }
    let pool = m.u32(COMPONENTS).ok()?;
    let records = m.u32(pool.wrapping_add(POOL_DATA)).ok()?;
    let record = records.wrapping_add((handle & 0xffff).wrapping_mul(RECORD_BYTES));
    m.u32(record.wrapping_add(RECORD_OBJECT)).ok()
}

fn component_handle(m: &dyn GuestMemory, entity: u32) -> R<u32> {
    let count = m.i32(entity.wrapping_add(ENTITY_PROP_COUNT))?;
    let list = m.u32(entity.wrapping_add(ENTITY_PROPS))?;
    for at in 0..count.max(0) as u32 {
        let pair = list.wrapping_add(at.wrapping_mul(8));
        if m.u32(pair)? == COMPONENT_KEY {
            return m.u32(pair.wrapping_add(4));
        }
    }
    Ok(0)
}

/// `0x146bf0` run inline: it returns at once while the re-entrancy byte is
/// set, as it is for the loop that calls the eviction.
fn check(m: &dyn GuestMemory) -> R<()> {
    if m.u8(ACTIVE)? == 0 {
        logging::gap!((), "havok_evict: the nested pressure check 0x146bf0 runs with its re-entrancy byte clear; the loop it would run is not nested here; skipped");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_world_with_no_islands_evicts_nothing() {
        let mut g = FakeGuest::new();
        // A world whose fixed island and both island arrays hold nothing.
        g.put_u32(WORLD, 0x0060_0000).put_u32(0x0060_0000 + FIXED_ISLAND, 0x0060_0100);
        g.put_u32(0x0060_0100 + ISLAND_COUNT, 0).put_u32(0x0060_0000 + ACTIVE_ARRAY + ARRAY_COUNT, 0).put_u32(0x0060_0000 + INACTIVE_ARRAY + ARRAY_COUNT, 0);
        for last in [false, true] {
            let mut evict = Evict::new(0, last, false, false, u32::MAX);
            assert_eq!(evict.advance(&mut g, 0).unwrap(), Step::Done(false));
        }
    }

    #[test]
    fn the_property_search_reads_zero_without_the_key() {
        let mut g = FakeGuest::new();
        let (entity, props) = (0x0060_0000, 0x0060_0100);
        g.put_u32(entity + ENTITY_PROPS, props).put_u32(entity + ENTITY_PROP_COUNT, 2);
        g.put_u32(props, 0x2000).put_u32(props + 4, 7).put_u32(props + 8, 0x1000).put_u32(props + 12, 9);
        assert_eq!(component_handle(&g, entity).unwrap(), 0);
        g.put_u32(props + 8, COMPONENT_KEY);
        assert_eq!(component_handle(&g, entity).unwrap(), 9);
    }

    #[test]
    fn every_callee_is_named_once_and_lifted() {
        let mut seen = std::collections::BTreeSet::new();
        for (entry, name) in CALLEES {
            assert!(seen.insert(name), "{name} is listed twice");
            assert!(GUEST_CALLS.contains(&entry));
        }
    }
}
