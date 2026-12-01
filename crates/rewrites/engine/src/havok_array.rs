//! The base library's array regrowth, `0x002d9160` and `0x002d91d0`, as a stage machine
//! (docs/rewrites/sim-havok/havok-integrate.md, "The split pass"). An array is `{data, count, capacity}`
//! with the top bit of the capacity set while the storage is borrowed (the inline slots of a stack
//! array, an island's own words).
//!
//! | Retail | Here |
//! |---|---|
//! | `0x002d9160(array, capacity, element)`, cdecl | [`ArrayOp::reserve`] |
//! | `0x002d91d0(array, element)`, cdecl: twice the count, or 1 when it is empty | [`ArrayOp::grow`] |
//!
//! Both take `capacity * element` bytes of class `0x12` from the thread LIFO (`vt[+0x10](bytes,
//! 0x12)`, [`Callee::LifoTake`]), copy `count * element` bytes of the old storage over (`0x002d8db0`:
//! `rep movsd`, then `rep movsb`, forwards), return the old storage through `vt[+0x14](data,
//! (capacity & 0x7fffffff) * element, 0x12)` ([`Callee::LifoGrow`]) unless it was borrowed, and
//! store the new data and capacity. The products are 32-bit. The return value (`eax`) is dead.
//!
//! The stack arrays' constructors and destructors are the same machine ([`ArrayOp::init`],
//! [`ArrayOp::free`]), one per element size:
//!
//! | Retail | Element | Here |
//! |---|---|---|
//! | `0x0030d870(array, n)`, `0x0030d900(array)` | 8 (the pair arrays) | `init(array, n, 8)`, `free(array, 8)` |
//! | `0x0030d9a0(array, n)`, `0x0030da30(array)` | 16 (the agent pass's scratch pairs) | `init(array, n, 16)`, `free(array, 16)` |
//! | `0x00317060(array, n)`, `0x00317100(array)` | 48 (a pair pass's points) | `init(array, n, 48)`, `free(array, 48)` |
//!
//! [`ArrayOp::init`] clears `{0, 0, 0x80000000}`, then a block of `n * element` bytes (16-aligned)
//! from the LIFO (inline, or `vt[+0x24]`) is the storage, borrowed (`+0` and `+0xc` the block, `+8`
//! `n | 0x80000000`, `+0x10` `n`). [`ArrayOp::free`] gives the block back (the cursor steps back, or
//! `vt[+0x28]`), then the storage by `vt[+0x14]` unless the capacity is borrowed. Neither stores
//! anything of the array's afterwards.
//!
//! [`sort_pairs`] is the pair list's sort `0x00372b50`, which the agent pass runs on both of its
//! lists.

use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_agent::{Destroy, drop_record};
use crate::havok_passes::{Block, LIFO, lifo_alloc, lifo_free};
use crate::havok_shell::{Callee, Want};

type R<T> = Result<T, MemFault>;

const CLASS: u32 = 0x12;
const CAPACITY_MASK: u32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The new storage is taken from the LIFO.
    Take,
    /// The storage is here (`eax`): the elements are copied, the old storage returned.
    Copy,
    /// The old storage is back: the words are stored.
    Done,
    /// A stack array is made: its words are cleared and its block taken.
    InitStart,
    /// A stack array's block is taken by `vt[+0x24]` (`eax`).
    InitStore,
    /// A stack array is freed: its block goes back.
    FreeBlock,
    /// The block is back: the storage is released unless it is borrowed.
    FreeStorage,
    /// Nothing is left to do.
    End,
}

/// One regrowth in progress: [`advance`] gives the next call, the first with `eax` 0, then each
/// call's return; `None` is the end.
///
/// [`advance`]: ArrayOp::advance
#[derive(Clone, Debug)]
pub struct ArrayOp {
    array: u32,
    /// The capacity to reach; `None` for the growth, which reads the count.
    capacity: Option<u32>,
    element: u32,
    new: u32,
    stage: Stage,
    /// The element count of a stack array's init.
    n: u32,
}

impl ArrayOp {
    /// `0x002d9160(array, capacity, element)`.
    pub fn reserve(array: u32, capacity: u32, element: u32) -> Self {
        ArrayOp { array, capacity: Some(capacity), element, new: 0, stage: Stage::Take, n: 0 }
    }

    /// `0x002d91d0(array, element)`.
    pub fn grow(array: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::Take, n: 0 }
    }

    /// `0x0030d870(array, n)` (`element` 8), `0x0030d9a0` (16) and `0x00317060` (48): a stack array.
    pub fn init(array: u32, n: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::InitStart, n }
    }

    /// `0x0030d900(array)` (`element` 8), `0x0030da30` (16) and `0x00317100` (48): a stack array freed.
    pub fn free(array: u32, element: u32) -> Self {
        ArrayOp { array, capacity: None, element, new: 0, stage: Stage::FreeBlock, n: 0 }
    }

    /// The next call, or `None` when the array is regrown.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Option<Want>> {
        let array = self.array;
        match self.stage {
            Stage::Take => {
                let capacity = match self.capacity {
                    Some(c) => c,
                    None => {
                        let count = m.u32(array.wrapping_add(4))?;
                        let doubled = count.wrapping_add(count);
                        let c = if count == 0 { 1 } else { doubled };
                        self.capacity = Some(c);
                        c
                    }
                };
                let lifo = m.u32(LIFO)?;
                let table = m.u32(lifo)?;
                let target = m.u32(table.wrapping_add(0x10))?;
                self.stage = Stage::Copy;
                Ok(Some(Want::new(Callee::LifoTake).ecx(lifo).args(&[capacity.wrapping_mul(self.element), CLASS]).at(target)))
            }
            Stage::Copy => {
                self.new = eax;
                let count = m.u32(array.wrapping_add(4))?;
                let old = m.u32(array)?;
                copy_forward(m, eax, old, count.wrapping_mul(self.element))?;
                let word = m.u32(array.wrapping_add(8))?;
                self.stage = Stage::Done;
                if (word as i32) >= 0 {
                    let lifo = m.u32(LIFO)?;
                    let table = m.u32(lifo)?;
                    let target = m.u32(table.wrapping_add(0x14))?;
                    let storage = m.u32(array)?;
                    let bytes = (word & CAPACITY_MASK).wrapping_mul(self.element);
                    return Ok(Some(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, bytes, CLASS]).at(target)));
                }
                self.finish(m)
            }
            Stage::Done => self.finish(m),
            Stage::InitStart => {
                m.set_u32(array, 0)?;
                m.set_u32(array.wrapping_add(4), 0)?;
                m.set_u32(array.wrapping_add(8), 0x8000_0000)?;
                let bytes = self.n.wrapping_mul(self.element).wrapping_add(15) & !15;
                self.stage = Stage::End;
                match lifo_alloc(m, bytes)? {
                    Block::Here(block) => {
                        self.store_block(m, block)?;
                        Ok(None)
                    }
                    Block::Virtual(want) => {
                        self.stage = Stage::InitStore;
                        Ok(Some(want))
                    }
                }
            }
            Stage::InitStore => {
                self.stage = Stage::End;
                self.store_block(m, eax)?;
                Ok(None)
            }
            Stage::FreeBlock => {
                let n = m.u32(array.wrapping_add(0x10))?;
                let block = m.u32(array.wrapping_add(0xc))?;
                let bytes = n.wrapping_mul(self.element).wrapping_add(15) & !15;
                self.stage = Stage::FreeStorage;
                match lifo_free(m, block, bytes)? {
                    Some(want) => Ok(Some(want)),
                    None => self.free_storage(m),
                }
            }
            Stage::FreeStorage => self.free_storage(m),
            Stage::End => Ok(None),
        }
    }

    /// The block is the array's borrowed storage.
    fn store_block(&mut self, m: &mut dyn GuestMemory, block: u32) -> R<()> {
        let (array, n) = (self.array, self.n);
        m.set_u32(array, block)?;
        m.set_u32(array.wrapping_add(0xc), block)?;
        m.set_u32(array.wrapping_add(8), n | 0x8000_0000)?;
        m.set_u32(array.wrapping_add(0x10), n)
    }

    /// `vt[+0x14](storage, capacity * element, 0x12)` unless the capacity is borrowed.
    fn free_storage(&mut self, m: &mut dyn GuestMemory) -> R<Option<Want>> {
        self.stage = Stage::End;
        let word = m.u32(self.array.wrapping_add(8))?;
        if (word as i32) < 0 {
            return Ok(None);
        }
        let lifo = m.u32(LIFO)?;
        let table = m.u32(lifo)?;
        let target = m.u32(table.wrapping_add(0x14))?;
        let storage = m.u32(self.array)?;
        let bytes = (word & CAPACITY_MASK).wrapping_mul(self.element);
        Ok(Some(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, bytes, CLASS]).at(target)))
    }

    fn finish(&mut self, m: &mut dyn GuestMemory) -> R<Option<Want>> {
        m.set_u32(self.array, self.new)?;
        m.set_u32(self.array.wrapping_add(8), self.capacity.unwrap_or(0))?;
        self.stage = Stage::Done;
        Ok(None)
    }
}

/// The body virtual `vt[+0x14]` of every body class the game builds (`0x4143bc`, `0x41443c`,
/// `0x415144`, `0x4151c4`, `0x415244`, `0x4152c4`): `0x31aac0`, `mov eax, 0x80; ret`, the bytes the
/// body adds to its island's amount. A body whose slot names another function is a named gap.
pub const BODY_BYTES_ENTRY: u32 = 0x0031_aac0;
/// What [`BODY_BYTES_ENTRY`] returns.
pub const BODY_BYTES: u32 = 0x80;

/// `body->vt[+0x14]()`, inline: [`BODY_BYTES`] when the slot is [`BODY_BYTES_ENTRY`].
pub fn entity_bytes(m: &mut dyn GuestMemory, body: u32) -> Result<u32, MemFault> {
    let table = m.u32(body)?;
    let target = m.u32(table.wrapping_add(0x14))?;
    if target != BODY_BYTES_ENTRY {
        // A named gap: the body counts as the one class the game builds.
        logging::gap!((), "physics.bodies: a body's bytes virtual is {target:#x}, not {BODY_BYTES_ENTRY:#x}: no lifted fallback; it counts as {BODY_BYTES:#x} bytes");
    }
    Ok(BODY_BYTES)
}

/// An island's `+0x4c` array holds actions, whose `vt[+0x18](array)` fills the entities they bind.
/// No action class exists in the image (docs/rewrites/sim-havok/havok-step.md, "Actions": no record descends
/// from the action record `0x00480b68`, and no `vt[+0x0c]` returns it), so the set of functions that
/// can sit in the slot is empty: an island that holds an action is a named gap (it binds none).
pub fn action_entities(m: &mut dyn GuestMemory, action: u32, _array: u32) -> Result<(), MemFault> {
    let table = m.u32(action)?;
    let target = m.u32(table.wrapping_add(0x18))?;
    // A named gap: the action binds no entities.
    logging::gap!(Ok(()), "physics.actions: an island holds an action whose entities virtual is {target:#x}: no action class exists in the image, and there is no lifted fallback; it binds none")
}

/// The constraint classes' `vt[+0x28](scratch)` (`ret 4`), each a named function of its own; the
/// class tables are `0x4153c8` (contact), `0x41498c` (ball and socket), `0x41490c` (hinge),
/// `0x414b4c` (stiff spring), `0x414860` (limited hinge), `0x414ca4` (prismatic) and `0x4146fc`
/// (ragdoll), and the two contact subclasses `0x414d0c` and `0x414ce0`.
pub const PAIR_CONTACT: u32 = 0x0031_bd90;
pub const PAIR_BALL: u32 = 0x0031_41f0;
pub const PAIR_HINGE: u32 = 0x0031_3c90;
pub const PAIR_SPRING: u32 = 0x0031_49b0;
pub const PAIR_LIMITED: u32 = 0x0031_3520;
pub const PAIR_PRISMATIC: u32 = 0x0031_4dd0;
pub const PAIR_RAGDOLL: u32 = 0x0031_2b30;
/// The mass-scaled contact's (`0x414d0c`) and the driven contact's (`0x414ce0`): the contact's words, the
/// schema bytes (`+8`) grown by the header, scale and restore records, or by the offset record.
pub const PAIR_CONTACT_SCALED: u32 = 0x0031_5720;
pub const PAIR_CONTACT_DRIVEN: u32 = 0x0031_55f0;
/// The ragdoll's float `0x45dbd8` its `+0x94` is compared against.
const RAGDOLL_LIMIT: u32 = 0x0045_dbd8;

/// `0x0031bd90`, the contact's words: they follow its manifold count `n = [+0x94]` (signed): `48n + 0x80`, `48(n + 2)`,
/// `4n + 0x2c`, `n + 2`, the last three grown by 0x20, 4 and 1 from two points up.
fn contact_words(m: &mut dyn GuestMemory, pair: u32) -> Result<[u32; 4], MemFault> {
    let n = m.u32(pair.wrapping_add(0x94))?;
    let first = n.wrapping_mul(3).wrapping_shl(4).wrapping_add(0x80);
    let (mut bytes, mut second, mut third) = (n.wrapping_add(2).wrapping_mul(3).wrapping_shl(4), n.wrapping_mul(4).wrapping_add(0x2c), n.wrapping_add(2));
    if (n as i32) >= 2 {
        bytes = bytes.wrapping_add(0x20);
        second = second.wrapping_add(4);
        third = third.wrapping_add(1);
    }
    Ok([first, bytes, second, third])
}

/// `pair->vt[+0x28](scratch)`, inline: the four words a constraint adds to its island's amounts,
/// `{0, bytes, +8, +0x0c}` (the first is always 0). A pair whose slot names another function is a
/// named stop.
pub fn pair_scratch(m: &mut dyn GuestMemory, pair: u32) -> Result<[u32; 4], MemFault> {
    let table = m.u32(pair)?;
    let target = m.u32(table.wrapping_add(0x28))?;
    Ok(match target {
        PAIR_CONTACT => contact_words(m, pair)?,
        // The mass-scaled contact adds a zero-output header (0x18) and two call records (8 + 0x30 each) to the
        // contact's schema bytes, the driven one a call record (8 + 0x20); `0x00315720` and `0x003155f0` add
        // `0x88` and `0x28` to the contact's `+8` word.
        PAIR_CONTACT_SCALED => {
            let mut w = contact_words(m, pair)?;
            w[2] = w[2].wrapping_add(0x88);
            w
        }
        PAIR_CONTACT_DRIVEN => {
            let mut w = contact_words(m, pair)?;
            w[2] = w[2].wrapping_add(0x28);
            w
        }
        PAIR_BALL => [0, 0x90, 0x24, 3],
        PAIR_HINGE => [0, 0xd0, 0x2c, 5],
        PAIR_SPRING => [0, 0x30, 0x1c, 1],
        PAIR_LIMITED => [0, 0x110, 0x44, 7],
        PAIR_PRISMATIC => [0, 0x120, 0x40, 7],
        // The ragdoll's words are the plain ones when `[+0x94]` equals the float at `0x45dbd8` (an
        // unordered compare takes the second).
        PAIR_RAGDOLL => {
            let limit = f32::from_bits(m.u32(RAGDOLL_LIMIT)?);
            let held = f32::from_bits(m.u32(pair.wrapping_add(0x94))?);
            if held == limit { [0, 0xf0, 0x54, 6] } else { [0, 0x150, 0x6c, 9] }
        }
        // A named gap: the constraint adds nothing to its island's amounts.
        other => logging::gap!([0; 4], "physics.pairs: a constraint's scratch virtual is {other:#x}, not one of the nine classes' (no lifted fallback); it adds nothing"),
    })
}

/// `0x00315f60(island; pair, scratch)`, `ret 8`: the island's `+8` takes the larger of itself and the
/// scratch's first two words (signed), and its `+0x0c`, `+0x10` and `+0x18` take the scratch's `+4`,
/// `+8` and `+0x0c` added.
pub fn island_join(m: &mut dyn GuestMemory, island: u32, scratch: &[u32; 4]) -> Result<(), MemFault> {
    let at = |off: u32| island.wrapping_add(off);
    let mut v = scratch[0];
    let held = m.u32(at(8))?;
    if (held as i32) > (v as i32) {
        v = held;
    }
    m.set_u32(at(8), v)?;
    let second = scratch[1];
    if (v as i32) <= (second as i32) {
        v = second;
    }
    m.set_u32(at(8), v)?;
    for (off, word) in [(0x0c, 1), (0x10, 2), (0x18, 3)] {
        let sum = m.u32(at(off))?.wrapping_add(scratch[word]);
        m.set_u32(at(off), sum)?;
    }
    Ok(())
}

/// `0x00315fb0(island; pair, scratch)`, `ret 8`: the scratch's `+4`, `+8` and `+0x0c` come off the island's
/// `+0x0c`, `+0x10` and `+0x18`.
pub fn island_leave(m: &mut dyn GuestMemory, island: u32, scratch: &[u32; 4]) -> Result<(), MemFault> {
    let at = |off: u32| island.wrapping_add(off);
    for (off, word) in [(0x0c, 1), (0x10, 2), (0x18, 3)] {
        let rest = m.u32(at(off))?.wrapping_sub(scratch[word]);
        m.set_u32(at(off), rest)?;
    }
    Ok(())
}

/// The islands' `vt[+8]` (join) and `vt[+0x0c]` (leave): the one island class's, `0x414fd0`.
pub const ISLAND_JOIN: u32 = 0x0031_5f60;
pub const ISLAND_LEAVE: u32 = 0x0031_5fb0;
/// The island's `vt[+4]` (a constraint leaves it): `0x316060`, inline in the shell.
pub const ISLAND_CONSTRAINT_LEAVE: u32 = 0x0031_6060;

/// `0x00316060(island; pair)` up to the reference count, inline: `pair` leaves the island's array
/// `+0x58` (count `+0x5c`; the later elements slide down one; a pair not in the array is searched as
/// `-1`, which slides the array from index 0 over index `-1`), its scratch words (`vt[+0x28]`) come off
/// the island (`vt[+0x0c]`, [`ISLAND_LEAVE`]), the island's byte `+0x28` is set, the pair's count `+6`
/// falls and its island `+0x14` is cleared. The island's table is read at both virtuals; another
/// function is a named stop. The return is the pair's new count.
pub fn island_constraint_leave(m: &mut dyn GuestMemory, island: u32, pair: u32) -> Result<u16, MemFault> {
    let count = m.u32(island.wrapping_add(0x5c))? as i32;
    // `eax`: the index of the pair, or -1 (also for an empty array).
    let mut found = -1i32;
    if count > 0 {
        let data = m.u32(island.wrapping_add(0x58))?;
        for at in 0..count {
            if m.u32(data.wrapping_add((at as u32).wrapping_mul(4)))? == pair {
                found = at;
                break;
            }
        }
    }
    let left = (m.u32(island.wrapping_add(0x5c))? as i32).wrapping_sub(1);
    m.set_u32(island.wrapping_add(0x5c), left as u32)?;
    if found < left {
        let mut at = found;
        loop {
            let data = m.u32(island.wrapping_add(0x58))?;
            let next = m.u32(data.wrapping_add((at as u32).wrapping_mul(4)).wrapping_add(4))?;
            m.set_u32(data.wrapping_add((at as u32).wrapping_mul(4)), next)?;
            at += 1;
            if at >= m.u32(island.wrapping_add(0x5c))? as i32 {
                break;
            }
        }
    }
    let scratch = pair_scratch(m, pair)?;
    let table = m.u32(island)?;
    let target = m.u32(table.wrapping_add(0x0c))?;
    if target == ISLAND_LEAVE {
        island_leave(m, island, &scratch)?;
    } else {
        // A named gap: the island's amounts are left as they are.
        logging::gap!((), "physics.island: an island's leave virtual is {target:#x}, not {ISLAND_LEAVE:#x}: no lifted fallback; its amounts are left");
    }
    m.set_u8(island.wrapping_add(0x28), 1)?;
    let refs = m.u16(pair.wrapping_add(6))?.wrapping_sub(1);
    m.set_u16(pair.wrapping_add(6), refs)?;
    m.set_u32(pair.wrapping_add(0x14), 0)?;
    Ok(refs)
}

fn copy_record(m: &mut dyn GuestMemory, from: u32, to: u32) -> Result<(), MemFault> {
    for word in 0..4u32 {
        let v = m.u32(from.wrapping_add(4 * word))?;
        m.set_u32(to.wrapping_add(4 * word), v)?;
    }
    Ok(())
}

/// `0x0030ed40`'s merge, after the copy of `a`'s records into the stack array `tmp` and the reserve of
/// `a` (both arrays of sixteen-byte records `{first, second, agent, word}`; `first` and `second`
/// point at objects whose key is the word at `+4`): the two sorted lists, `tmp` (`a`'s old records)
/// and `b`, merge into `a`, ordered by the key of `first`, then the key of `second` (unsigned), a
/// `tmp` record winning a tie in order; what is left of one list follows. `a`'s count word ends at
/// `tmp`'s count plus `b`'s less the records dropped. A record of `b` that equals one of `tmp` (the
/// same two keys) is dropped through its agent's `vt[+0x14]` and its manager's `vt[+0x10]`
/// ([`crate::havok_agent::drop_record`]): it is skipped, and the calls the destroy owes are in `d`.
pub fn merge_records(m: &mut dyn GuestMemory, a: u32, tmp: u32, b: u32, d: &mut Destroy) -> Result<(), MemFault> {
    let key = |m: &dyn GuestMemory, object: u32| m.u32(object.wrapping_add(4));
    let tmp_count = m.u32(tmp.wrapping_add(4))? as i32;
    let (mut ia, mut ib, mut out, mut dropped) = (0i32, 0i32, 0u32, 0u32);
    if tmp_count > 0 {
        loop {
            if ib >= m.u32(b.wrapping_add(4))? as i32 {
                break;
            }
            let from_a = m.u32(tmp)?.wrapping_add((ia as u32).wrapping_shl(4));
            let from_b = m.u32(b)?.wrapping_add((ib as u32).wrapping_shl(4));
            let (a0, b0) = (m.u32(from_a)?, m.u32(from_b)?);
            let (ka, kb) = (key(m, a0)?, key(m, b0)?);
            let take_a = if ka != kb {
                ka < kb
            } else {
                let (a1, b1) = (m.u32(from_a.wrapping_add(4))?, m.u32(from_b.wrapping_add(4))?);
                let (ka1, kb1) = (key(m, a1)?, key(m, b1)?);
                if ka1 == kb1 {
                    // The record of `b` is dropped: its agent and manager go, nothing is copied, and
                    // neither list's place in the output moves.
                    let agent = m.u32(from_b.wrapping_add(8))?;
                    drop_record(m, d, agent)?;
                    ib += 1;
                    dropped = dropped.wrapping_add(1);
                    if ia >= tmp_count {
                        break;
                    }
                    continue;
                }
                ka1 < kb1
            };
            let to = m.u32(a)?.wrapping_add(out.wrapping_shl(4));
            if take_a {
                copy_record(m, from_a, to)?;
                ia += 1;
            } else {
                copy_record(m, from_b, to)?;
                ib += 1;
            }
            out = out.wrapping_add(1);
            if ia >= tmp_count {
                break;
            }
        }
    }
    // The count is `tmp`'s less the dropped records, plus `b`'s.
    let total = (tmp_count as u32).wrapping_sub(dropped).wrapping_add(m.u32(b.wrapping_add(4))?);
    m.set_u32(a.wrapping_add(4), total)?;
    if ia == tmp_count {
        // `b`'s rest.
        if ib < m.u32(b.wrapping_add(4))? as i32 {
            loop {
                let from = m.u32(b)?.wrapping_add((ib as u32).wrapping_shl(4));
                let to = m.u32(a)?.wrapping_add(out.wrapping_shl(4));
                copy_record(m, from, to)?;
                ib += 1;
                out = out.wrapping_add(1);
                if ib >= m.u32(b.wrapping_add(4))? as i32 {
                    break;
                }
            }
        }
    } else if ia < tmp_count {
        // `tmp`'s rest.
        loop {
            let from = m.u32(tmp)?.wrapping_add((ia as u32).wrapping_shl(4));
            let to = m.u32(a)?.wrapping_add(out.wrapping_shl(4));
            copy_record(m, from, to)?;
            ia += 1;
            out = out.wrapping_add(1);
            if ia >= m.u32(tmp.wrapping_add(4))? as i32 {
                break;
            }
        }
    }
    Ok(())
}

/// `0x00372b50(pairs, n)`: a list of `n` eight-byte entries, each two pointers to records whose
/// key is the word at `+4`. A first pass puts each entry's two pointers in key order (swapped when
/// the first key is above the second, unsigned); then, for `n` above 1, `0x00372a80(pairs, 0, n - 1)`
/// sorts the entries (a quicksort on the middle entry, ordered by the first key, then the second;
/// the left scan, the right scan and the swap in retail's order, indices signed, keys unsigned,
/// the right half looped and the left recursed). The fourth argument retail passes is dead.
pub fn sort_pairs(m: &mut dyn GuestMemory, pairs: u32, n: u32) -> R<()> {
    if n == 0 {
        return Ok(());
    }
    let slot = |i: i32| pairs.wrapping_add((i as u32).wrapping_mul(8));
    let key = |m: &dyn GuestMemory, pointer: u32| m.u32(pointer.wrapping_add(4));
    if (n as i32) > 0 {
        for i in 0..n as i32 {
            let b = m.u32(slot(i).wrapping_add(4))?;
            let a = m.u32(slot(i))?;
            if key(m, a)? > key(m, b)? {
                m.set_u32(slot(i), b)?;
                m.set_u32(slot(i).wrapping_add(4), a)?;
            }
        }
    }
    if (n as i32) <= 1 {
        return Ok(());
    }
    quicksort(m, pairs, 0, n as i32 - 1)
}

/// `0x00372a80(pairs, lo, hi)`.
fn quicksort(m: &mut dyn GuestMemory, pairs: u32, lo: i32, hi: i32) -> R<()> {
    let slot = |i: i32| pairs.wrapping_add((i as u32).wrapping_mul(8));
    let key = |m: &dyn GuestMemory, pointer: u32| m.u32(pointer.wrapping_add(4));
    let mut lo = lo;
    loop {
        let (mut i, mut j) = (lo, hi);
        let mid = (lo.wrapping_add(hi)) >> 1;
        let pivot = (m.u32(slot(mid))?, m.u32(slot(mid).wrapping_add(4))?);
        loop {
            // The left scan: entries below the pivot (first key, then second).
            let pivot_key = key(m, pivot.0)?;
            loop {
                let first = key(m, m.u32(slot(i))?)?;
                if first < pivot_key {
                    i = i.wrapping_add(1);
                } else if first != pivot_key {
                    break;
                } else if key(m, m.u32(slot(i).wrapping_add(4))?)? < key(m, pivot.1)? {
                    i = i.wrapping_add(1);
                } else {
                    break;
                }
            }
            // The right scan: entries above the pivot.
            loop {
                let first = key(m, m.u32(slot(j))?)?;
                if pivot_key < first {
                    j = j.wrapping_sub(1);
                } else if pivot_key != first {
                    break;
                } else if key(m, pivot.1)? < key(m, m.u32(slot(j).wrapping_add(4))?)? {
                    j = j.wrapping_sub(1);
                } else {
                    break;
                }
            }
            if j < i {
                break;
            }
            if j != i {
                let (a0, a1) = (m.u32(slot(i))?, m.u32(slot(i).wrapping_add(4))?);
                let (b0, b1) = (m.u32(slot(j))?, m.u32(slot(j).wrapping_add(4))?);
                m.set_u32(slot(j), a0)?;
                m.set_u32(slot(j).wrapping_add(4), a1)?;
                m.set_u32(slot(i), b0)?;
                m.set_u32(slot(i).wrapping_add(4), b1)?;
            }
            j = j.wrapping_sub(1);
            i = i.wrapping_add(1);
            if i > j {
                break;
            }
        }
        if lo < j {
            quicksort(m, pairs, lo, j)?;
        }
        if i < hi {
            lo = i;
            continue;
        }
        return Ok(());
    }
}

/// `0x002d8db0(dst, src, n)`: `n / 4` words, then `n % 4` bytes, front to back.
fn copy_forward(m: &mut dyn GuestMemory, dst: u32, src: u32, n: u32) -> R<()> {
    let words = n >> 2;
    for i in 0..words {
        let at = i.wrapping_mul(4);
        let v = m.u32(src.wrapping_add(at))?;
        m.set_u32(dst.wrapping_add(at), v)?;
    }
    for i in (words << 2)..n {
        let v = m.u8(src.wrapping_add(i))?;
        m.set_u8(dst.wrapping_add(i), v)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const PAGE: u32 = 0x0061_0000;
    const ARRAY: u32 = PAGE;
    const OLD: u32 = PAGE + 0x100;
    const NEW: u32 = PAGE + 0x400;
    const OBJECT: u32 = PAGE + 0x80;
    const TABLE: u32 = PAGE + 0xc0;
    const TAKE: u32 = 0x0071_0010;
    const GROW: u32 = 0x0071_0014;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(PAGE, 0x1000);
        g.map(LIFO & !0xfff, 0x1000);
        g.put_u32(LIFO, OBJECT).put_u32(OBJECT, TABLE).put_u32(TABLE + 0x10, TAKE).put_u32(TABLE + 0x14, GROW);
        g
    }

    fn drive(g: &mut FakeGuest, mut op: ArrayOp) -> Vec<Want> {
        let (mut calls, mut eax) = (Vec::new(), 0);
        while let Some(want) = op.advance(g, eax).unwrap() {
            eax = NEW;
            calls.push(want);
        }
        calls
    }

    /// A reserve over owned storage takes the block, copies the elements, returns the old
    /// storage by its capacity and stores the new words.
    #[test]
    fn reserve_copies_and_returns_the_old_storage() {
        let mut g = guest();
        g.put_u32(ARRAY, OLD).put_u32(ARRAY + 4, 3).put_u32(ARRAY + 8, 5);
        for k in 0..12 {
            g.put_u8(OLD + k, 0x10 + k as u8);
        }
        let calls = drive(&mut g, ArrayOp::reserve(ARRAY, 8, 4));
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].ecx, calls[0].args.clone()), (Callee::LifoTake, TAKE, Some(OBJECT), vec![32, 0x12]));
        assert_eq!((calls[1].callee, calls[1].target, calls[1].args.clone()), (Callee::LifoGrow, GROW, vec![OLD, 20, 0x12]));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 4).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 3, 8));
        assert_eq!(g.u8(NEW + 11).unwrap(), 0x1b);
    }

    /// Borrowed storage is not returned; the growth doubles the count, or makes one slot.
    #[test]
    fn grow_doubles_the_count_and_keeps_borrowed_storage() {
        let mut g = guest();
        g.put_u32(ARRAY, OLD).put_u32(ARRAY + 4, 3).put_u32(ARRAY + 8, 0x8000_0003);
        let calls = drive(&mut g, ArrayOp::grow(ARRAY, 8));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].args, vec![48, 0x12]);
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 6));
        g.put_u32(ARRAY + 4, 0);
        let calls = drive(&mut g, ArrayOp::grow(ARRAY, 4));
        assert_eq!(calls[0].args, vec![4, 0x12]);
        assert_eq!(g.u32(ARRAY + 8).unwrap(), 1);
    }

    /// A stack array takes its block from the cursor when it fits, and by `vt[+0x24]` when it
    /// does not; freeing it steps the cursor back (or releases the block), then returns the
    /// storage unless it is borrowed.
    #[test]
    fn stack_array_init_and_free() {
        let mut g = guest();
        g.put_u32(TABLE + 0x24, 0x0071_0024).put_u32(TABLE + 0x28, 0x0071_0028);
        g.put_u32(OBJECT + 8, 0x0062_0000).put_u32(OBJECT + 0xc, 0x100).put_u32(OBJECT + 0x14, 0x1234);
        // Inline: 3 elements of 8 bytes round up to 32.
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3, 8));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0020, 0xe0));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 4).unwrap(), g.u32(ARRAY + 8).unwrap()), (0x0062_0000, 0, 0x8000_0003));
        assert_eq!((g.u32(ARRAY + 0xc).unwrap(), g.u32(ARRAY + 0x10).unwrap()), (0x0062_0000, 3));
        // Free: not the cursor's own block, so the cursor steps back; the storage is borrowed.
        let calls = drive(&mut g, ArrayOp::free(ARRAY, 8));
        assert!(calls.is_empty());
        assert_eq!((g.u32(OBJECT + 8).unwrap(), g.u32(OBJECT + 0xc).unwrap()), (0x0062_0000, 0x100));
        // Past the block: `vt[+0x24]` answers (`eax` = NEW), and the block is the storage.
        g.put_u32(OBJECT + 0xc, 8);
        let calls = drive(&mut g, ArrayOp::init(ARRAY, 3, 8));
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoBlock, 0x0071_0024, vec![32]));
        assert_eq!((g.u32(ARRAY).unwrap(), g.u32(ARRAY + 8).unwrap()), (NEW, 0x8000_0003));
        // The block is the cursor's own (`+0x14`): `vt[+0x28]`; owned storage is then returned.
        g.put_u32(OBJECT + 0x14, NEW).put_u32(ARRAY + 8, 5).put_u32(ARRAY, OLD);
        let calls = drive(&mut g, ArrayOp::free(ARRAY, 8));
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].callee, calls[0].target, calls[0].args.clone()), (Callee::LifoRelease, 0x0071_0028, vec![NEW, 32]));
        assert_eq!((calls[1].callee, calls[1].args.clone()), (Callee::LifoGrow, vec![OLD, 40, 0x12]));
        // Nothing for a zero count.
        g.put_u32(ARRAY + 0x10, 0).put_u32(ARRAY + 8, 0x8000_0000);
        assert!(drive(&mut g, ArrayOp::free(ARRAY, 8)).is_empty());
    }

    /// The sort orders each entry's two pointers by key, then the entries by first key and second.
    #[test]
    fn sort_pairs_orders_the_entries() {
        let mut g = guest();
        let (records, list) = (PAGE + 0x600, PAGE + 0x800);
        let keys = [9u32, 3, 7, 3, 3, 8, 1, 0xffff_fff0, 5, 3, 7, 2];
        for (k, key) in keys.into_iter().enumerate() {
            g.put_u32(records + 8 * k as u32 + 4, key);
        }
        // Six entries, each two record pointers.
        for k in 0..12u32 {
            g.put_u32(list + 4 * k, records + 8 * k);
        }
        sort_pairs(&mut g, list, 6).unwrap();
        let key = |g: &FakeGuest, at: u32| g.u32(g.u32(at).unwrap() + 4).unwrap();
        let mut last = (0u32, 0u32);
        for k in 0..6u32 {
            let (a, b) = (key(&g, list + 8 * k), key(&g, list + 8 * k + 4));
            assert!(a <= b, "entry {k}: {a} above {b}");
            assert!(last <= (a, b), "entry {k} out of order");
            last = (a, b);
        }
        // Every record is still there once.
        let mut seen: Vec<u32> = (0..12u32).map(|k| g.u32(list + 4 * k).unwrap()).collect();
        seen.sort();
        assert_eq!(seen, (0..12u32).map(|k| records + 8 * k).collect::<Vec<_>>());
        // Nothing for no entries.
        sort_pairs(&mut g, list, 0).unwrap();
    }

    /// The nine constraint classes' scratch words, the contact's from its manifold count, the
    /// ragdoll's from the float it is compared with; another function is a named stop.
    #[test]
    fn the_pair_scratch_words_follow_the_class() {
        const PAIR: u32 = 0x0061_2000;
        let mut g = FakeGuest::new();
        g.map(PAIR, 0x1000);
        g.map(0x0045_d000, 0x1000);
        g.put_u32(RAGDOLL_LIMIT, 1.5f32.to_bits());
        g.put_u32(PAIR, PAIR + 0x100);
        let mut words = |target: u32, n: u32| {
            g.put_u32(PAIR + 0x100 + 0x28, target).put_u32(PAIR + 0x94, n);
            pair_scratch(&mut g, PAIR).unwrap()
        };
        assert_eq!(words(PAIR_BALL, 0), [0, 0x90, 0x24, 3]);
        assert_eq!(words(PAIR_HINGE, 0), [0, 0xd0, 0x2c, 5]);
        assert_eq!(words(PAIR_SPRING, 0), [0, 0x30, 0x1c, 1]);
        assert_eq!(words(PAIR_LIMITED, 0), [0, 0x110, 0x44, 7]);
        assert_eq!(words(PAIR_PRISMATIC, 0), [0, 0x120, 0x40, 7]);
        // Contact: `{48n + 0x80, 48(n + 2), 4n + 0x2c, n + 2}`, the last three grown from two points.
        assert_eq!(words(PAIR_CONTACT, 1), [0xb0, 144, 0x30, 3]);
        assert_eq!(words(PAIR_CONTACT, 2), [0xe0, 192 + 0x20, 0x34 + 4, 5]);
        assert_eq!(words(PAIR_CONTACT, u32::MAX), [0x80u32.wrapping_sub(48), 48, 0x28, 1]);
        // The contact subclasses (`0x414d0c`, `0x414ce0`): the contact's words, `+8` grown by the records
        // (`0x18 + 2 * 0x38`, and `0x28`), as `0x00315720` and `0x003155f0` add.
        assert_eq!(words(PAIR_CONTACT_SCALED, 1), [0xb0, 144, 0x30 + 0x88, 3]);
        assert_eq!(words(PAIR_CONTACT_DRIVEN, 1), [0xb0, 144, 0x30 + 0x28, 3]);
        assert_eq!(words(PAIR_CONTACT_SCALED, 3), [0x110, 0xf0 + 0x20, 0x38 + 4 + 0x88, 6]);
        // Ragdoll: the plain words only when `+0x94` equals the float.
        assert_eq!(words(PAIR_RAGDOLL, 1.5f32.to_bits()), [0, 0xf0, 0x54, 6]);
        assert_eq!(words(PAIR_RAGDOLL, 2.0f32.to_bits()), [0, 0x150, 0x6c, 9]);
        assert_eq!(words(PAIR_RAGDOLL, f32::NAN.to_bits()), [0, 0x150, 0x6c, 9]);
    }

    #[test]
    #[should_panic(expected = "not one of the nine classes")]
    fn another_pair_class_is_a_named_stop() {
        const PAIR: u32 = 0x0061_2000;
        let mut g = FakeGuest::new();
        g.map(PAIR, 0x1000);
        g.put_u32(PAIR, PAIR + 0x100).put_u32(PAIR + 0x128, 0x0031_5740);
        let _ = pair_scratch(&mut g, PAIR);
    }

    /// `0x30ed40`'s merge: `tmp` (a's old records) and `b` merge into `a` by the keys of the two
    /// objects of each record; the rest of either list follows.
    #[test]
    fn the_record_merge_orders_by_both_keys() {
        const BASE: u32 = 0x0062_0000;
        let mut g = FakeGuest::new();
        g.map(BASE, 0x2000);
        // Objects with keys: object `k` is at `BASE + 0x1000 + 0x10 * k`, key `keys[k]`.
        let keys = [1u32, 2, 5, 5, 7, 9];
        let object = |k: u32| BASE + 0x1000 + 0x10 * k;
        for (k, key) in keys.iter().enumerate() {
            g.put_u32(object(k as u32) + 4, *key);
        }
        let (a, tmp, b) = (BASE, BASE + 0x20, BASE + 0x40);
        let (a_data, tmp_data, b_data) = (BASE + 0x100, BASE + 0x200, BASE + 0x300);
        // tmp: (1, 5), (5, 5#2), (9, 1); b: (1, 2), (5, 5), (7, 1), (9, 9).
        let tmp_records = [(0u32, 2u32, 0xa0u32), (2, 3, 0xa1), (5, 0, 0xa2)];
        let b_records = [(0u32, 1u32, 0xb0u32), (3, 1, 0xb1), (4, 0, 0xb2), (5, 5, 0xb3)];
        g.put_u32(a, a_data).put_u32(a + 4, 0).put_u32(tmp, tmp_data).put_u32(tmp + 4, 3).put_u32(b, b_data).put_u32(b + 4, 4);
        for (k, (x, y, agent)) in tmp_records.into_iter().enumerate() {
            let at = tmp_data + 0x10 * k as u32;
            g.put_u32(at, object(x)).put_u32(at + 4, object(y)).put_u32(at + 8, agent).put_u32(at + 12, agent + 0x100);
        }
        for (k, (x, y, agent)) in b_records.into_iter().enumerate() {
            let at = b_data + 0x10 * k as u32;
            g.put_u32(at, object(x)).put_u32(at + 4, object(y)).put_u32(at + 8, agent).put_u32(at + 12, agent + 0x100);
        }
        let mut destroy = Destroy::new(BASE + 0x1f00);
        merge_records(&mut g, a, tmp, b, &mut destroy).unwrap();
        assert!(destroy.items.is_empty());
        // Keys (first, second): tmp (1,5) (5,5) (9,1); b (1,2) (5,2) (7,1) (9,9): merged (1,2)b (1,5)t (5,2)b (5,5)t (7,1)b (9,1)t (9,9)b.
        assert_eq!(g.u32(a + 4).unwrap(), 7);
        let agents: Vec<u32> = (0..7).map(|k| g.u32(a_data + 0x10 * k + 8).unwrap()).collect();
        assert_eq!(agents, vec![0xb0, 0xa0, 0xb1, 0xa1, 0xb2, 0xa2, 0xb3]);
        assert_eq!(g.u32(a_data + 0x10 + 12).unwrap(), 0x1a0);
    }

    /// Two records of the same pair: the record of `b` is dropped through its agent's destroy (the shared
    /// empty agent's `vt[+0x14]` is a bare `ret`) and its manager's release, whose deleting destructor gives
    /// the manager's block back; `a` keeps `tmp`'s record and its count is one.
    #[test]
    fn a_repeated_pair_drops_the_record_of_b_through_its_agent_and_manager() {
        use crate::havok_agent::Item;
        const BASE: u32 = 0x0062_0000;
        let mut g = FakeGuest::new();
        g.map(BASE, 0x2000);
        let (x, y) = (BASE + 0x1000, BASE + 0x1010);
        g.put_u32(x + 4, 3).put_u32(y + 4, 4);
        let (a, tmp, b) = (BASE, BASE + 0x20, BASE + 0x40);
        g.put_u32(a, BASE + 0x100).put_u32(tmp, BASE + 0x200).put_u32(tmp + 4, 1).put_u32(b, BASE + 0x300).put_u32(b + 4, 1);
        let (agent, agent_table, manager, manager_table) = (BASE + 0x1100, BASE + 0x1200, BASE + 0x1400, BASE + 0x1600);
        g.put_u32(agent, agent_table).put_u32(agent_table + 0x14, 0x0017_5f40).put_u32(agent + 8, manager);
        g.put_u32(manager, manager_table).put_u32(manager_table, 0x0031_9190).put_u32(manager_table + 0x10, 0x0031_8a80);
        g.put_u16(manager + 4, 0x120);
        // The constraint part's three arrays are borrowed (top bit set): no frees but the manager's block.
        for capacity in [0xa8, 0x4c, 0x38] {
            g.put_u32(manager + capacity, 0x8000_0004);
        }
        for at in [BASE + 0x200, BASE + 0x300] {
            g.put_u32(at, x).put_u32(at + 4, y);
        }
        g.put_u32(BASE + 0x200 + 8, 0x99).put_u32(BASE + 0x300 + 8, agent);
        let mut destroy = Destroy::new(BASE + 0x1f00);
        merge_records(&mut g, a, tmp, b, &mut destroy).unwrap();
        assert_eq!(destroy.items, vec![Item::Free { storage: manager, bytes: 0x120, class: 0x1d }]);
        assert_eq!(g.u32(a + 4).unwrap(), 1);
        assert_eq!(g.u32(BASE + 0x100 + 8).unwrap(), 0x99);
    }

    /// A destroy function no agent table holds is a named stop.
    #[test]
    #[should_panic(expected = "not one of the fourteen")]
    fn another_agent_destroy_is_a_named_stop() {
        const BASE: u32 = 0x0062_0000;
        let mut g = FakeGuest::new();
        g.map(BASE, 0x2000);
        let (x, y) = (BASE + 0x1000, BASE + 0x1010);
        g.put_u32(x + 4, 3).put_u32(y + 4, 4);
        let (a, tmp, b) = (BASE, BASE + 0x20, BASE + 0x40);
        g.put_u32(a, BASE + 0x100).put_u32(tmp, BASE + 0x200).put_u32(tmp + 4, 1).put_u32(b, BASE + 0x300).put_u32(b + 4, 1);
        let (agent, table) = (BASE + 0x1100, BASE + 0x1200);
        g.put_u32(agent, table).put_u32(table + 0x14, 0x0070_0000);
        for at in [BASE + 0x200, BASE + 0x300] {
            g.put_u32(at, x).put_u32(at + 4, y);
        }
        g.put_u32(BASE + 0x300 + 8, agent);
        let mut destroy = Destroy::new(BASE + 0x1f00);
        let _ = merge_records(&mut g, a, tmp, b, &mut destroy);
    }

    /// The island's `vt[+4]` (`0x316060`): the pair leaves its array (the rest slides down), its
    /// scratch comes off the island, the pair's count falls and its island is cleared.
    #[test]
    fn a_constraint_leaves_its_island() {
        const BASE: u32 = 0x0063_0000;
        let mut g = FakeGuest::new();
        g.map(BASE, 0x2000);
        let (island, table, data) = (BASE, BASE + 0x200, BASE + 0x300);
        let (p, q, r) = (BASE + 0x1000, BASE + 0x1100, BASE + 0x1200);
        let pair_table = BASE + 0x400;
        g.put_u32(island, table).put_u32(table + 0xc, ISLAND_LEAVE);
        g.put_u32(island + 0x58, data).put_u32(island + 0x5c, 3);
        g.put_u32(data, p).put_u32(data + 4, q).put_u32(data + 8, r);
        g.put_u32(island + 0x0c, 1000).put_u32(island + 0x10, 2000).put_u32(island + 0x18, 3000);
        for pair in [p, q, r] {
            g.put_u32(pair, pair_table).put_u16(pair + 6, 2).put_u32(pair + 0x14, island);
        }
        g.put_u32(pair_table + 0x28, PAIR_BALL);
        let refs = island_constraint_leave(&mut g, island, q).unwrap();
        assert_eq!(refs, 1);
        assert_eq!((g.u32(island + 0x5c).unwrap(), g.u32(data).unwrap(), g.u32(data + 4).unwrap()), (2, p, r));
        assert_eq!((g.u32(island + 0x0c).unwrap(), g.u32(island + 0x10).unwrap(), g.u32(island + 0x18).unwrap()), (1000 - 0x90, 2000 - 0x24, 3000 - 3));
        assert_eq!((g.u8(island + 0x28).unwrap(), g.u32(q + 0x14).unwrap(), g.u16(q + 6).unwrap()), (1, 0, 1));
        // A pair on its last reference is the destructor's.
        g.put_u16(r + 6, 1);
        let refs = island_constraint_leave(&mut g, island, r).unwrap();
        assert_eq!(refs, 0);
        assert_eq!(g.u32(island + 0x5c).unwrap(), 1);
    }
}
