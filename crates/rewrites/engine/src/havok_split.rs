//! The island split pass `0x0030e720` as a stage machine in the Havok shell
//! (docs/engine/havok-integrate.md, "The split pass"; slice HV5). The
//! integrate phase calls it, thiscall on the world, when the world's split
//! byte `W+0x23c` is set. It walks the world's islands from the last, and
//! for each:
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 0 | no entity: the last island takes its slot and index, the count falls, the island's virtual destructor `vt[0](1)` | [`Callee::Destroy`] |
//! | 1 | split byte `+0x28` clear: next | [`S::Top`] |
//! | 2 | the pair array `A` (`0x30d870`, inline: a stack array of eight-byte elements, as `B` and `C` are of four; capacity `+0x6c + 4 * +0x50 + +0x5c`), the island's entity pairs into it (`0x317d90`, inline: `A` cleared, `T` on ten inline slots, each constraint's entities by `vt[+0x18]`, the first unflagged entity (`+0x40` clear) paired with each later one, then the pairs and the records whose two entities are unflagged, each element growing `A` through `0x2d9160` ([`ArrayOp`]) when full, then `T`'s storage released by the LIFO's `vt[+0x14]` when it grew) | [`Callee::LifoBlock`], [`Callee::ConstraintEntities`], [`Callee::LifoTake`], [`Callee::LifoGrow`] |
//! | 3 | two LIFO arrays of integers, `B` (one per entity) and `C` (one per pair) (`0x2e1ab0`, inline: the cursor moves or `vt[+0x24]`); the union-find `{B, C}` (`0x3720a0`, two stores) built over the pairs (`0x372200`, inline: `B` made `n` roots of -1, `C` room for a root per pair, each pair united by `0x3720c0` (lower index first; path compression, the lower root wins, sizes add), then `0x372180` points every entry at its root) | [`Callee::LifoBlock`], [`Callee::LifoTake`], [`Callee::LifoGrow`] |
//! | 4 | `B[0] == -count`: one component, nothing to split; else `0x372390` groups the entities into `G` (twelve bytes a group: members, size, fill; inline: a root of `B` opens a group of its size, its slot becomes the group index, a member joins its root's group in index order; `B` and `C` end empty) | [`Callee::LifoTake`], [`Callee::LifoGrow`], [`Callee::LifoAlloc`] |
//! | 5 | each group from the second: a new island (`vt[+0x10](0xb0, 0x2d)`, its constructor `0x3171a0` inline), appended to the world's array (growth `0x2d91d0`), its index, its `+0x30` byte, its entity array reserved twice (`0x2d9160`), the `+0xae` byte copied; each member entity moved (island `+0x44`, index `+0x58`, its body's `vt[+0x14]` bytes moved from `+0x14` of the old island to the new) | [`Callee::LifoTake`], [`ArrayOp`], [`Callee::EntityBytes`] |
//! | 6 | the island's entities that left it are squeezed out, the rest re-indexed | [`S::Compact`] |
//! | 7 | each constraint from the last: its entities (`vt[+0x18]`, into `T`, a sixteen-slot LIFO-borrowed array), the island of the first placed one (else the last) stored at `+0x10`; one outside the island moves to that island's array `+0x4c` | [`Callee::ConstraintEntities`], [`ArrayOp`], [`Callee::LifoGrow`] |
//! | 8 | each pair `+0x58` from the last: the island of its first entity (the second when the first is unplaced); one outside moves to that island's array `+0x58`, its `+0x14` set, `vt[+0x28](&buf)`, the other island's `vt[+8](p, &buf)` (`0x315f60`, inline) and this island's `vt[+0x0c](p, &buf)` (`0x315fb0`, inline; another class's slot is a named panic) | [`Callee::PairMove`] |
//! | 9 | each sixteen-byte record `+0x68`: the island of its first object's entity (the second when unplaced); one outside moves to that island, the others are packed; the array shrinks to the kept count (`0x2d9160`) | [`ArrayOp`] |
//! | 10 | `G` freed (`0x372300`, inline: each group's members through the LIFO's `vt[+4]`, then the storage `vt[+0x14]` unless borrowed), the split byte cleared; `C`, `B` (`0x2e1b40`: the cursor steps back, or `vt[+0x28]`, then the storage `vt[+0x14]` unless borrowed) and `A` (`0x30d900`) freed | [`Callee::LifoFree`], [`Callee::LifoRelease`], [`Callee::LifoGrow`] |
//!
//! `0x175f40` (the union-find's destructor) is a bare `ret`: no call is
//! made. The structured-exception record the lifted function keeps is not:
//! a fault is the guest's own here ([`MemFault`]).
//!
//! The locals the callees read sit in the shell's block, from
//! [`crate::havok_passes::frame`]: [`A`], [`G`], [`UF`], [`B`], [`C`], [`T`]
//! (with its sixteen-slot buffer at [`T_BUFFER`]) and the sixteen-byte
//! scratch the pair virtuals fill ([`SCRATCH`]).

use std::collections::VecDeque;

use guest_layout::memory::{GuestMemory, MemFault};

use crate::havok_array::ArrayOp;
use crate::havok_passes::{Block, LIFO, Step, frame, lifo_alloc, lifo_free};
use crate::havok_shell::{Callee, Want};

type R<T> = Result<T, MemFault>;

/// The locals, from the passes' frame.
const A: u32 = 0x00;
const G: u32 = 0x20;
const UF: u32 = 0x30;
const B: u32 = 0x40;
const C: u32 = 0x58;
const T: u32 = 0x70;
const T_BUFFER: u32 = 0x7c;
const SCRATCH: u32 = 0xbc;

/// The world's island array (data, count, capacity).
const W_ISLANDS: u32 = 0x08;
const W_COUNT: u32 = 0x0c;
const W_CAPACITY: u32 = 0x10;
/// An island's words.
const I_AMOUNT: u32 = 0x14;
const I_INDEX: u32 = 0x24;
const I_SPLIT: u32 = 0x28;
const I_BYTE: u32 = 0x30;
const I_ENTITIES: u32 = 0x3c;
const I_ENTITY_COUNT: u32 = 0x40;
const I_ENTITY_CAPACITY: u32 = 0x44;
const I_CONSTRAINTS: u32 = 0x4c;
const I_CONSTRAINT_COUNT: u32 = 0x50;
const I_CONSTRAINT_CAPACITY: u32 = 0x54;
const I_PAIRS: u32 = 0x58;
const I_PAIR_COUNT: u32 = 0x5c;
const I_PAIR_CAPACITY: u32 = 0x60;
const I_RECORDS: u32 = 0x68;
const I_RECORD_COUNT: u32 = 0x6c;
const I_FLAG: u32 = 0xae;
/// An entity's body, island and index in the island.
const E_BODY: u32 = 0x3c;
const E_ISLAND: u32 = 0x44;
const E_INDEX: u32 = 0x58;
const CAPACITY_MASK: u32 = 0x7fff_ffff;
/// The Havok class the island's own storage is in, and the island's size class.
const ARRAY_CLASS: u32 = 0x12;
const ISLAND_CLASS: u32 = 0x2d;
const ISLAND_BYTES: u32 = 0xb0;
/// The island's table, which its constructor installs.
const ISLAND_TABLE: u32 = 0x0041_4fd0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum S {
    /// The world's island count is read.
    Start,
    /// Island `b` of the world.
    Top,
    /// `A`'s block is taken (`eax`, or the inline one).
    AMade,
    /// `C` is freed: `B` is next, then `A`.
    CleanB,
    CleanA,
    /// `A` is made: the collector `0x317d90` starts, which clears `A`, borrows `T`'s ten-slot buffer
    /// and goes to constraint 0 (or the pairs).
    Collect,
    /// Constraint `c`: its entities into `T` (`vt[+0x18]`).
    ColConstraint,
    /// The entities are in `T`: the first unflagged one and the pairs it makes with the later ones.
    ColEntities,
    /// The second loop's entity `p`.
    ColSecond,
    ColSecondNext,
    /// A pair is in hand (`pv`): `A` was grown, the pair is stored and `after` runs.
    ColStored,
    ColConstraintNext,
    /// `T`'s own storage is released when it grew.
    ColFreeT,
    /// The island's pairs `p`, then its records `p`.
    ColPair,
    ColPairNext,
    ColRecords,
    ColRecord,
    ColRecordNext,
    /// The pairs are in: `B`'s block is next.
    BAlloc,
    /// `B`'s block is taken (`eax`, or the inline one): `C`'s is next.
    BMade,
    CMade,
    /// The union-find's build (`0x372200`): `B`'s reserve is settled and it is filled with -1; `C`'s
    /// first, then second reserve; then the pairs are united and the sets flattened.
    UBuild1,
    UBuild2,
    UBuild3,
    /// The union-find is built.
    Built,
    /// The groups (`0x372390`): entry `p` of `B`; a root's group is grown for, then made.
    UGroup,
    UGroupRoot,
    UGroupMade,
    /// The groups are freed (`0x372300`): group `p`'s members, then the array's own storage.
    GFree,
    /// The groups are made: the first new island is next.
    Grouped,
    /// Group `k`: its new island's memory.
    NewIsland,
    NewMade,
    NewCtor,
    /// The world's island array has room: the new island joins it.
    NewAppend,
    /// The first reserve of the new island's entity array is settled.
    NewReserve1,
    NewReserve2,
    /// Member `j` of the group moves.
    NewMember,
    NewMembered,
    NewNext,
    /// The entities that left the island are squeezed out.
    Compact,
    /// Constraint `ci` of the island.
    Constraint,
    ConstraintArray,
    ConstraintGrown,
    /// The constraint's scratch array is released.
    ConstraintNext,
    /// Pair `pi` of the island.
    Pairs,
    PairGrown,
    PairMoved,
    PairJoined,
    PairNext,
    /// The records.
    Records,
    RecordTop,
    RecordGrown,
    RecordNext,
    RecordsEnd,
    RecordsDone,
    /// The groups are freed: the island is done.
    Cleanup,
    /// The next island, from the last.
    Next,
    Finished,
}

/// The island class's virtuals this pass calls inline: `vt[+8]` and `vt[+0x0c]`.
const ISLAND_JOIN: u32 = 0x0031_5f60;
const ISLAND_LEAVE: u32 = 0x0031_5fb0;

/// `0x00315f60(island; pair, scratch)`, `ret 8`: the island's `+8` takes the larger of itself and the
/// scratch's first two words (signed), and its `+0x0c`, `+0x10` and `+0x18` take the scratch's `+4`,
/// `+8` and `+0x0c` added.
fn island_join(m: &mut dyn GuestMemory, island: u32, scratch: u32) -> R<()> {
    let at = |off: u32| island.wrapping_add(off);
    let mut v = m.u32(scratch)?;
    let held = m.u32(at(8))?;
    if (held as i32) > (v as i32) {
        v = held;
    }
    m.set_u32(at(8), v)?;
    let second = m.u32(scratch.wrapping_add(4))?;
    if (v as i32) <= (second as i32) {
        v = second;
    }
    m.set_u32(at(8), v)?;
    for (off, word) in [(0x0c, 4), (0x10, 8), (0x18, 0x0c)] {
        let sum = m.u32(at(off))?.wrapping_add(m.u32(scratch.wrapping_add(word))?);
        m.set_u32(at(off), sum)?;
    }
    Ok(())
}

/// `0x00315fb0(island; pair, scratch)`, `ret 8`: the scratch's `+4`, `+8` and `+0x0c` come off the island's
/// `+0x0c`, `+0x10` and `+0x18`.
fn island_leave(m: &mut dyn GuestMemory, island: u32, scratch: u32) -> R<()> {
    let at = |off: u32| island.wrapping_add(off);
    for (off, word) in [(0x0c, 4), (0x10, 8), (0x18, 0x0c)] {
        let rest = m.u32(at(off))?.wrapping_sub(m.u32(scratch.wrapping_add(word))?);
        m.set_u32(at(off), rest)?;
    }
    Ok(())
}

/// The union-find's `B` data (`[[uf]]`), read afresh as retail does.
fn uf_data(m: &mut dyn GuestMemory, uf: u32) -> R<u32> {
    let array = m.u32(uf)?;
    m.u32(array)
}

/// The union-find's `B[i]` (a word, signed: negative is a root holding minus its size).
fn uf_get(m: &mut dyn GuestMemory, uf: u32, i: u32) -> R<u32> {
    let data = uf_data(m, uf)?;
    m.u32(data.wrapping_add(i.wrapping_mul(4)))
}

fn uf_set(m: &mut dyn GuestMemory, uf: u32, i: u32, v: u32) -> R<()> {
    let data = uf_data(m, uf)?;
    m.set_u32(data.wrapping_add(i.wrapping_mul(4)), v)
}

/// `0x003720c0(uf; a, b)`, `ret 8`: the roots of `a` and `b` are found, each node on the way
/// pointed at its root (`a` first), and when they differ the lower index becomes the root of the
/// two, taking the sum of the sizes; the root is returned (`eax`).
fn uf_union(m: &mut dyn GuestMemory, uf: u32, a: u32, b: u32) -> R<u32> {
    let mut ra = a;
    let parent = uf_get(m, uf, a)?;
    if (parent as i32) >= 0 {
        let mut up = parent;
        let root = loop {
            let node = up;
            up = uf_get(m, uf, node)?;
            if (up as i32) < 0 {
                break node;
            }
        };
        let mut at = a;
        loop {
            let old = uf_get(m, uf, at)?;
            uf_set(m, uf, at, root)?;
            at = old;
            if (uf_get(m, uf, at)? as i32) < 0 {
                break;
            }
        }
        ra = at;
    }
    let mut rb = b;
    let parent = uf_get(m, uf, b)?;
    if (parent as i32) >= 0 {
        let mut up = parent;
        let root = loop {
            let node = up;
            up = uf_get(m, uf, node)?;
            if (up as i32) < 0 {
                break node;
            }
        };
        let mut at = b;
        loop {
            let old = uf_get(m, uf, at)?;
            uf_set(m, uf, at, root)?;
            at = old;
            if (uf_get(m, uf, at)? as i32) < 0 {
                break;
            }
        }
        rb = at;
    }
    if ra == rb {
        return Ok(rb);
    }
    let (size_a, size_b) = (uf_get(m, uf, ra)?, uf_get(m, uf, rb)?);
    if (ra as i32) < (rb as i32) {
        uf_set(m, uf, ra, size_a.wrapping_add(size_b))?;
        uf_set(m, uf, rb, ra)?;
        Ok(ra)
    } else {
        uf_set(m, uf, rb, size_b.wrapping_add(size_a))?;
        uf_set(m, uf, ra, rb)?;
        Ok(rb)
    }
}

/// `0x00372180(uf)`: every entry of `B` that is not a root and does not point at one is pointed at
/// its root, then every entry of `C` that does not name a root is.
fn uf_flatten(m: &mut dyn GuestMemory, uf: u32) -> R<()> {
    let b = m.u32(uf)?;
    let data = m.u32(b)?;
    let end = data.wrapping_add(m.u32(b.wrapping_add(4))?.wrapping_mul(4));
    let mut at = data;
    while at != end {
        let mut v = m.u32(at)?;
        if (v as i32) >= 0 && (uf_get(m, uf, v)? as i32) >= 0 {
            loop {
                let up = uf_get(m, uf, v)?;
                m.set_u32(at, up)?;
                v = m.u32(at)?;
                if (uf_get(m, uf, v)? as i32) < 0 {
                    break;
                }
            }
        }
        at = at.wrapping_add(4);
    }
    let c = m.u32(uf.wrapping_add(4))?;
    let data = m.u32(c)?;
    let end = data.wrapping_add(m.u32(c.wrapping_add(4))?.wrapping_mul(4));
    let mut at = data;
    while at != end {
        let v = m.u32(at)?;
        if (uf_get(m, uf, v)? as i32) >= 0 {
            let mut v = v;
            loop {
                let up = uf_get(m, uf, v)?;
                m.set_u32(at, up)?;
                v = m.u32(at)?;
                if (uf_get(m, uf, v)? as i32) < 0 {
                    break;
                }
            }
        }
        at = at.wrapping_add(4);
    }
    Ok(())
}

/// `0x003171a0(island, world)`: the constructor of an island, a run of stores.
fn island_new(m: &mut dyn GuestMemory, island: u32, world: u32) -> R<()> {
    let at = |off: u32| island.wrapping_add(off);
    for off in [0x08, 0x0c, 0x10, 0x14, 0x18] {
        m.set_u32(at(off), 0)?;
    }
    m.set_u32(at(0x1c), 0x0041_387c)?;
    m.set_u32(at(0x20), world)?;
    m.set_u32(at(0x00), ISLAND_TABLE)?;
    m.set_u32(at(0x1c), 0x0041_4fc4)?;
    m.set_u8(at(0x28), 0)?;
    m.set_u8(at(0x29), 1)?;
    m.set_u8(at(0x2c), 0)?;
    m.set_u8(at(0x30), 1)?;
    m.set_u32(at(0x34), 0)?;
    m.set_u32(at(0x38), 0)?;
    // The entity array starts on the island's own storage; the others are empty and borrowed.
    m.set_u32(at(0x40), 0)?;
    m.set_u32(at(0x44), 0x8000_0001)?;
    m.set_u32(at(0x3c), at(0x48))?;
    m.set_u32(at(0x4c + 4), 0)?;
    m.set_u32(at(0x4c), 0)?;
    m.set_u32(at(0x54), 0x8000_0000)?;
    m.set_u32(at(0x5c), 0)?;
    m.set_u32(at(0x60), 0x8000_0001)?;
    m.set_u32(at(0x58), at(0x64))?;
    for array in [0x68, 0x74, 0x80, 0x8c] {
        m.set_u32(at(array), 0)?;
        m.set_u32(at(array + 4), 0)?;
        m.set_u32(at(array + 8), 0x8000_0000)?;
    }
    m.set_u32(at(0xa8), u32::MAX)?;
    m.set_u16(at(0xac), 0)?;
    m.set_u8(at(0xae), 0)?;
    Ok(())
}

/// The split pass over guest memory ([`advance`] takes the `eax` of the last
/// call, the first with 0).
///
/// [`advance`]: Split::advance
#[derive(Clone, Debug)]
pub struct Split {
    /// The array regrowth in progress, which the stage waits for.
    op: Option<ArrayOp>,
    frame: u32,
    world: u32,
    stage: S,
    /// Calls to make before the stage runs, which ignore their `eax`.
    queue: VecDeque<Want>,
    /// The island index from the last (`ebx` of the outer loop) and the island.
    b: i32,
    island: u32,
    /// The inline block a stack array took, when `vt[+0x24]` was not needed.
    inline: Option<u32>,
    /// The stack array being made: its address and entity count.
    array: u32,
    count: u32,
    /// The group loop: its index, its record's byte offset, the new island
    /// and its entity array, and the group's size.
    k: u32,
    offset: u32,
    new: u32,
    entities: u32,
    size: u32,
    j: u32,
    entity: u32,
    /// The constraint, pair and record loops, the island they move to and the
    /// element in hand.
    i: i32,
    other: u32,
    element: u32,
    slot: u32,
    kept: u32,
    read: u32,
    write: u32,
    /// The collector's loops: the constraint (or pair or record) index, the entity index, the first
    /// unflagged entity's index, the pair in hand and where to go after it is stored.
    c: u32,
    p: u32,
    f: u32,
    pv: [u32; 2],
    after: S,
    /// The union-find's entity count, then the grown group count, and the group record in hand.
    un: u32,
    rec: u32,
}

impl Split {
    /// The split pass of the world `world`, its locals in the block at `block`.
    pub fn new(block: u32, world: u32) -> Self {
        Split {
            op: None,
            frame: frame(block),
            world,
            stage: S::Start,
            queue: VecDeque::new(),
            b: 0,
            island: 0,
            inline: None,
            array: 0,
            count: 0,
            k: 0,
            offset: 0,
            new: 0,
            entities: 0,
            size: 0,
            j: 0,
            entity: 0,
            i: 0,
            other: 0,
            element: 0,
            slot: 0,
            kept: 0,
            read: 0,
            write: 0,
            c: 0,
            p: 0,
            f: 0,
            pv: [0; 2],
            after: S::Start,
            un: 0,
            rec: 0,
        }
    }

    fn at(&self, off: u32) -> u32 {
        self.frame.wrapping_add(off)
    }

    /// The first island, from the last: the count less one, signed.
    fn start(&mut self, m: &mut dyn GuestMemory) -> R<()> {
        self.b = m.u32(self.world.wrapping_add(W_COUNT))?.wrapping_sub(1) as i32;
        self.stage = if self.b < 0 { S::Finished } else { S::Top };
        Ok(())
    }

    /// The next call, or [`Step::Done`]; `eax` is the last call's return.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        loop {
            if let Some(op) = self.op.as_mut() {
                match op.advance(m, eax)? {
                    Some(want) => return Ok(Step::Call(want)),
                    None => self.op = None,
                }
            }
            if let Some(want) = self.queue.pop_front() {
                return Ok(Step::Call(want));
            }
            let w = self.world;
            let isl = self.island;
            match self.stage {
                S::Start => self.start(m)?,
                S::Top => {
                    let b = self.b as u32;
                    let array = m.u32(w.wrapping_add(W_ISLANDS))?;
                    let island = m.u32(array.wrapping_add(b.wrapping_mul(4)))?;
                    self.island = island;
                    if m.u32(island.wrapping_add(I_ENTITY_COUNT))? == 0 {
                        // No entity: the last island takes the slot, and this one is destroyed.
                        let count = m.u32(w.wrapping_add(W_COUNT))?;
                        let last = m.u32(array.wrapping_add(count.wrapping_mul(4)).wrapping_sub(4))?;
                        m.set_u32(array.wrapping_add(b.wrapping_mul(4)), last)?;
                        let array = m.u32(w.wrapping_add(W_ISLANDS))?;
                        let moved = m.u32(array.wrapping_add(b.wrapping_mul(4)))?;
                        m.set_u32(moved.wrapping_add(I_INDEX), b)?;
                        let count = m.u32(w.wrapping_add(W_COUNT))?;
                        m.set_u32(w.wrapping_add(W_COUNT), count.wrapping_sub(1))?;
                        let table = m.u32(island)?;
                        let target = m.u32(table)?;
                        self.stage = S::Next;
                        return Ok(Step::Call(Want::new(Callee::Destroy).ecx(island).args(&[1]).at(target)));
                    }
                    if m.u8(island.wrapping_add(I_SPLIT))? == 0 {
                        self.stage = S::Next;
                        continue;
                    }
                    let capacity = m
                        .u32(island.wrapping_add(I_RECORD_COUNT))?
                        .wrapping_add(m.u32(island.wrapping_add(I_CONSTRAINT_COUNT))?.wrapping_mul(4))
                        .wrapping_add(m.u32(island.wrapping_add(I_PAIR_COUNT))?);
                    // `0x30d870(A, capacity)`: a stack array of eight-byte elements, as `B` and `C` are of four.
                    self.stage = S::AMade;
                    if let Some(want) = self.stack_begin(m, self.at(A), capacity, 8)? {
                        return Ok(Step::Call(want));
                    }
                }
                S::AMade => {
                    let block = self.inline.take().unwrap_or(eax);
                    self.stack_end(m, block)?;
                    self.stage = S::Collect;
                }
                S::Collect => {
                    // `0x317d90(island; A)`: `A` is cleared, `T` is a stack array on its ten inline slots.
                    m.set_u32(self.at(A + 4), 0)?;
                    m.set_u32(self.at(T), self.at(T_BUFFER))?;
                    m.set_u32(self.at(T + 4), 0)?;
                    m.set_u32(self.at(T + 8), 0x8000_000a)?;
                    self.c = 0;
                    self.stage = if (m.u32(isl.wrapping_add(I_CONSTRAINT_COUNT))? as i32) > 0 { S::ColConstraint } else { S::ColFreeT };
                }
                S::ColConstraint => {
                    m.set_u32(self.at(T + 4), 0)?;
                    let all = m.u32(isl.wrapping_add(I_CONSTRAINTS))?;
                    let constraint = m.u32(all.wrapping_add(self.c.wrapping_mul(4)))?;
                    let table = m.u32(constraint)?;
                    let target = m.u32(table.wrapping_add(0x18))?;
                    self.stage = S::ColEntities;
                    return Ok(Step::Call(Want::new(Callee::ConstraintEntities).ecx(constraint).args(&[self.at(T)]).at(target)));
                }
                S::ColEntities => {
                    // The first entity whose byte `+0x40` is clear, then a pair of it with each later clear one.
                    let n = m.u32(self.at(T + 4))? as i32;
                    let data = m.u32(self.at(T))?;
                    self.p = 0;
                    self.f = u32::MAX;
                    while (self.p as i32) < n {
                        let entity = m.u32(data.wrapping_add(self.p.wrapping_mul(4)))?;
                        if m.u8(entity.wrapping_add(0x40))? == 0 {
                            self.f = self.p;
                        }
                        self.p = self.p.wrapping_add(1);
                        if self.f != u32::MAX {
                            break;
                        }
                    }
                    self.stage = if self.f != u32::MAX && (self.p as i32) < n { S::ColSecond } else { S::ColConstraintNext };
                }
                S::ColSecond => {
                    let n = m.u32(self.at(T + 4))? as i32;
                    if (self.p as i32) >= n {
                        self.stage = S::ColConstraintNext;
                        continue;
                    }
                    let data = m.u32(self.at(T))?;
                    let entity = m.u32(data.wrapping_add(self.p.wrapping_mul(4)))?;
                    if m.u8(entity.wrapping_add(0x40))? != 0 {
                        self.stage = S::ColSecondNext;
                        continue;
                    }
                    let first = m.u32(data.wrapping_add(self.f.wrapping_mul(4)))?;
                    let pv = [m.u32(first.wrapping_add(E_INDEX))?, m.u32(entity.wrapping_add(E_INDEX))?];
                    if let Some(op) = self.col_push(m, pv, S::ColSecondNext)? {
                        return self.start_op(m, op);
                    }
                }
                S::ColSecondNext => {
                    self.p = self.p.wrapping_add(1);
                    self.stage = S::ColSecond;
                }
                S::ColStored => {
                    self.col_store(m)?;
                    self.stage = self.after;
                }
                S::ColConstraintNext => {
                    self.c = self.c.wrapping_add(1);
                    let count = m.u32(isl.wrapping_add(I_CONSTRAINT_COUNT))? as i32;
                    self.stage = if (self.c as i32) < count { S::ColConstraint } else { S::ColFreeT };
                }
                S::ColFreeT => {
                    // `T`'s storage goes back through the LIFO's `vt[+0x14]` when it left the inline slots.
                    let capacity = m.u32(self.at(T + 8))?;
                    self.p = 0;
                    self.stage = if (m.u32(isl.wrapping_add(I_PAIR_COUNT))? as i32) > 0 { S::ColPair } else { S::ColRecords };
                    if (capacity as i32) >= 0 {
                        let storage = m.u32(self.at(T))?;
                        return Ok(Step::Call(self.release(m, storage, capacity, 4)?));
                    }
                }
                S::ColPair => {
                    let all = m.u32(isl.wrapping_add(I_PAIRS))?;
                    let pair = m.u32(all.wrapping_add(self.p.wrapping_mul(4)))?;
                    let a = m.u32(pair.wrapping_add(0x0c))?;
                    self.stage = S::ColPairNext;
                    if m.u8(a.wrapping_add(0x40))? != 0 {
                        continue;
                    }
                    let b = m.u32(pair.wrapping_add(0x10))?;
                    if m.u8(b.wrapping_add(0x40))? != 0 {
                        continue;
                    }
                    let pv = [m.u32(a.wrapping_add(E_INDEX))?, m.u32(b.wrapping_add(E_INDEX))?];
                    if let Some(op) = self.col_push(m, pv, S::ColPairNext)? {
                        return self.start_op(m, op);
                    }
                }
                S::ColPairNext => {
                    self.p = self.p.wrapping_add(1);
                    let count = m.u32(isl.wrapping_add(I_PAIR_COUNT))? as i32;
                    self.stage = if (self.p as i32) < count { S::ColPair } else { S::ColRecords };
                }
                S::ColRecords => {
                    self.p = 0;
                    self.stage = if (m.u32(isl.wrapping_add(I_RECORD_COUNT))? as i32) > 0 { S::ColRecord } else { S::BAlloc };
                }
                S::ColRecord => {
                    let all = m.u32(isl.wrapping_add(I_RECORDS))?;
                    let at = all.wrapping_add(self.p.wrapping_mul(0x10));
                    let object = m.u32(at)?;
                    let first = m.u32(object.wrapping_add(0x10))?;
                    let object = m.u32(at.wrapping_add(4))?;
                    let second = m.u32(object.wrapping_add(0x10))?;
                    self.stage = S::ColRecordNext;
                    if m.u8(first.wrapping_add(0x40))? != 0 || m.u8(second.wrapping_add(0x40))? != 0 {
                        continue;
                    }
                    let pv = [m.u32(first.wrapping_add(E_INDEX))?, m.u32(second.wrapping_add(E_INDEX))?];
                    if let Some(op) = self.col_push(m, pv, S::ColRecordNext)? {
                        return self.start_op(m, op);
                    }
                }
                S::ColRecordNext => {
                    self.p = self.p.wrapping_add(1);
                    let count = m.u32(isl.wrapping_add(I_RECORD_COUNT))? as i32;
                    self.stage = if (self.p as i32) < count { S::ColRecord } else { S::BAlloc };
                }
                S::BAlloc => {
                    let n = m.u32(isl.wrapping_add(I_ENTITY_COUNT))?;
                    self.stage = S::BMade;
                    if let Some(want) = self.stack_begin(m, self.at(B), n, 4)? {
                        return Ok(Step::Call(want));
                    }
                }
                S::BMade => {
                    let block = self.inline.take().unwrap_or(eax);
                    self.stack_end(m, block)?;
                    let n = m.u32(self.at(A + 4))?;
                    self.stage = S::CMade;
                    if let Some(want) = self.stack_begin(m, self.at(C), n, 4)? {
                        return Ok(Step::Call(want));
                    }
                }
                S::CMade => {
                    let block = self.inline.take().unwrap_or(eax);
                    self.stack_end(m, block)?;
                    // `0x3720a0(uf, &B, &C)`: two stores.
                    m.set_u32(self.at(UF), self.at(B))?;
                    m.set_u32(self.at(UF + 4), self.at(C))?;
                    // `0x372200(uf; A, n)`: `B` holds `n` roots, -1 each.
                    self.un = m.u32(isl.wrapping_add(I_ENTITY_COUNT))?;
                    self.stage = S::UBuild1;
                    if let Some(op) = self.grow_for(m, self.at(B), self.un, 4)? {
                        return self.start_op(m, op);
                    }
                }
                S::UBuild1 => {
                    let b = m.u32(self.at(UF))?;
                    m.set_u32(b.wrapping_add(4), self.un)?;
                    let mut at = 0u32;
                    while (at as i32) < (self.un as i32) {
                        let data = m.u32(b)?;
                        m.set_u32(data.wrapping_add(at.wrapping_mul(4)), u32::MAX)?;
                        at = at.wrapping_add(1);
                    }
                    // `C` is emptied and made room for one root per pair.
                    let c = m.u32(self.at(UF + 4))?;
                    m.set_u32(c.wrapping_add(4), 0)?;
                    let pairs = m.u32(self.at(A + 4))?;
                    self.stage = S::UBuild2;
                    if let Some(op) = self.grow_for(m, c, pairs, 4)? {
                        return self.start_op(m, op);
                    }
                }
                S::UBuild2 => {
                    // The second reserve is retail's own: it stands when the first did not make room.
                    let c = m.u32(self.at(UF + 4))?;
                    let pairs = m.u32(self.at(A + 4))?;
                    self.stage = S::UBuild3;
                    if let Some(op) = self.grow_for(m, c, pairs, 4)? {
                        return self.start_op(m, op);
                    }
                }
                S::UBuild3 => {
                    let uf = self.at(UF);
                    let c = m.u32(uf.wrapping_add(4))?;
                    let pairs = m.u32(self.at(A + 4))?;
                    m.set_u32(c.wrapping_add(4), pairs)?;
                    let mut at = 0u32;
                    while (at as i32) < (m.u32(self.at(A + 4))? as i32) {
                        let data = m.u32(self.at(A))?;
                        let first = m.u32(data.wrapping_add(at.wrapping_mul(8)))?;
                        let second = m.u32(data.wrapping_add(at.wrapping_mul(8)).wrapping_add(4))?;
                        let c_data = m.u32(c)?;
                        let (low, high) = if (first as i32) >= (second as i32) { (second, first) } else { (first, second) };
                        let root = uf_union(m, uf, low, high)?;
                        m.set_u32(c_data.wrapping_add(at.wrapping_mul(4)), root)?;
                        at = at.wrapping_add(1);
                    }
                    uf_flatten(m, uf)?;
                    m.set_u32(uf.wrapping_add(8), 0)?;
                    self.stage = S::Built;
                }
                S::Built => {
                    let first = m.u32(self.at(UF))?;
                    let count = m.u32(first.wrapping_add(4))?;
                    let data = m.u32(first)?;
                    if m.u32(data)? == 0u32.wrapping_sub(count) {
                        // One component: nothing to split.
                        self.stage = S::Cleanup;
                        continue;
                    }
                    m.set_u32(self.at(G), 0)?;
                    m.set_u32(self.at(G + 4), 0)?;
                    m.set_u32(self.at(G + 8), 0x8000_0000)?;
                    self.p = 0;
                    self.stage = S::UGroup;
                }
                S::UGroup => {
                    // `0x372390(uf; G)`: a root of `B` opens a group of its size, a member joins its root's.
                    let b = m.u32(self.at(UF))?;
                    let size = m.u32(b.wrapping_add(4))? as i32;
                    if (self.p as i32) >= size {
                        // `B` and `C` are emptied (retail's two reserves to 0 are dead code: `and` clears the sign).
                        m.set_u32(b.wrapping_add(4), 0)?;
                        let c = m.u32(self.at(UF + 4))?;
                        m.set_u32(c.wrapping_add(4), 0)?;
                        self.stage = S::Grouped;
                        continue;
                    }
                    let data = m.u32(b)?;
                    let value = m.u32(data.wrapping_add(self.p.wrapping_mul(4)))?;
                    if (value as i32) < 0 {
                        self.un = m.u32(self.at(G + 4))?.wrapping_add(1);
                        self.stage = S::UGroupRoot;
                        if let Some(op) = self.grow_for(m, self.at(G), self.un, 0xc)? {
                            return self.start_op(m, op);
                        }
                    } else {
                        let group = m.u32(data.wrapping_add(value.wrapping_mul(4)))?;
                        let groups = m.u32(self.at(G))?;
                        let rec = groups.wrapping_add(group.wrapping_mul(12));
                        let fill = m.u32(rec.wrapping_add(8))?;
                        let members = m.u32(rec)?;
                        m.set_u32(members.wrapping_add(fill.wrapping_mul(4)), self.p)?;
                        m.set_u32(rec.wrapping_add(8), fill.wrapping_add(1))?;
                        self.p = self.p.wrapping_add(1);
                    }
                }
                S::UGroupRoot => {
                    let groups = m.u32(self.at(G))?;
                    m.set_u32(self.at(G + 4), self.un)?;
                    self.rec = groups.wrapping_add(self.un.wrapping_mul(12)).wrapping_sub(12);
                    let b = m.u32(self.at(UF))?;
                    let data = m.u32(b)?;
                    let size = m.u32(data.wrapping_add(self.p.wrapping_mul(4)))?;
                    let bytes = size.wrapping_neg().wrapping_shl(2);
                    let lifo = m.u32(LIFO)?;
                    let table = m.u32(lifo)?;
                    let target = m.u32(table)?;
                    self.stage = S::UGroupMade;
                    return Ok(Step::Call(Want::new(Callee::LifoAlloc).ecx(lifo).args(&[bytes, 1]).at(target)));
                }
                S::UGroupMade => {
                    // `eax` is the members' storage: the root first, the group's size, one filled.
                    let rec = self.rec;
                    m.set_u32(rec, eax)?;
                    let b = m.u32(self.at(UF))?;
                    let data = m.u32(b)?;
                    let size = m.u32(data.wrapping_add(self.p.wrapping_mul(4)))?;
                    m.set_u32(rec.wrapping_add(4), size.wrapping_neg())?;
                    m.set_u32(eax, self.p)?;
                    m.set_u32(rec.wrapping_add(8), 1)?;
                    // The root's slot now holds its group's index.
                    let groups = m.u32(self.at(G + 4))?;
                    let b = m.u32(self.at(UF))?;
                    let data = m.u32(b)?;
                    m.set_u32(data.wrapping_add(self.p.wrapping_mul(4)), groups.wrapping_sub(1))?;
                    self.p = self.p.wrapping_add(1);
                    self.stage = S::UGroup;
                }
                S::GFree => {
                    // `0x372300(G)`: each group's members back through the LIFO's `vt[+4]`, then the groups' storage.
                    let g = self.at(G);
                    let count = m.u32(g.wrapping_add(4))? as i32;
                    let lifo = m.u32(LIFO)?;
                    let table = m.u32(lifo)?;
                    if (self.p as i32) < count {
                        let data = m.u32(g)?;
                        let members = m.u32(data.wrapping_add(self.p.wrapping_mul(12)))?;
                        self.p = self.p.wrapping_add(1);
                        let target = m.u32(table.wrapping_add(4))?;
                        return Ok(Step::Call(Want::new(Callee::LifoFree).ecx(lifo).args(&[members]).at(target)));
                    }
                    self.stage = S::Cleanup;
                    let capacity = m.u32(g.wrapping_add(8))?;
                    if (capacity as i32) >= 0 {
                        let data = m.u32(g)?;
                        let target = m.u32(table.wrapping_add(0x14))?;
                        let bytes = (capacity & CAPACITY_MASK).wrapping_mul(12);
                        return Ok(Step::Call(Want::new(Callee::LifoGrow).ecx(lifo).args(&[data, bytes, ARRAY_CLASS]).at(target)));
                    }
                }
                S::Grouped => {
                    let groups = m.u32(self.at(G + 4))?;
                    self.k = 1;
                    self.offset = 0xc;
                    self.stage = if (groups as i32) <= 1 { S::Compact } else { S::NewIsland };
                }
                S::NewIsland => {
                    let lifo = m.u32(LIFO)?;
                    let table = m.u32(lifo)?;
                    let target = m.u32(table.wrapping_add(0x10))?;
                    self.stage = S::NewMade;
                    return Ok(Step::Call(Want::new(Callee::LifoTake).ecx(lifo).args(&[ISLAND_BYTES, ISLAND_CLASS]).at(target)));
                }
                S::NewMade => {
                    m.set_u16(eax.wrapping_add(4), ISLAND_BYTES as u16)?;
                    island_new(m, eax, w)?;
                    self.new = eax;
                    self.stage = S::NewCtor;
                }
                S::NewCtor => {
                    let array = w.wrapping_add(W_ISLANDS);
                    let capacity = m.u32(w.wrapping_add(W_CAPACITY))? & CAPACITY_MASK;
                    let count = m.u32(array.wrapping_add(4))?;
                    self.stage = S::NewAppend;
                    if count == capacity {
                        return self.start_op(m, ArrayOp::grow(array, 4));
                    }
                }
                S::NewAppend => {
                    let new = self.new;
                    let array = w.wrapping_add(W_ISLANDS);
                    let count = m.u32(array.wrapping_add(4))?;
                    let data = m.u32(array)?;
                    m.set_u32(data.wrapping_add(count.wrapping_mul(4)), new)?;
                    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
                    let live = m.u32(w.wrapping_add(W_COUNT))?;
                    m.set_u32(new.wrapping_add(I_INDEX), live.wrapping_sub(1))?;
                    let byte = m.u8(isl.wrapping_add(I_BYTE))?;
                    m.set_u8(new.wrapping_add(I_BYTE), byte)?;
                    let groups = m.u32(self.at(G))?;
                    let size = m.u32(groups.wrapping_add(self.offset).wrapping_add(4))?;
                    let capacity = m.u32(new.wrapping_add(I_ENTITY_CAPACITY))? & CAPACITY_MASK;
                    self.entities = new.wrapping_add(I_ENTITIES);
                    self.stage = S::NewReserve1;
                    if (capacity as i32) < (size as i32) {
                        return self.start_op(m, ArrayOp::reserve(self.entities, size, 4));
                    }
                }
                S::NewReserve1 => {
                    let groups = m.u32(self.at(G))?;
                    let size = m.u32(groups.wrapping_add(self.offset).wrapping_add(4))?;
                    let capacity = m.u32(self.entities.wrapping_add(8))? & CAPACITY_MASK;
                    self.size = size;
                    self.stage = S::NewReserve2;
                    if (capacity as i32) < (size as i32) {
                        let mut grown = capacity.wrapping_add(capacity);
                        if (size as i32) >= (grown as i32) {
                            grown = size;
                        }
                        return self.start_op(m, ArrayOp::reserve(self.entities, grown, 4));
                    }
                }
                S::NewReserve2 => {
                    let new = self.new;
                    m.set_u32(self.entities.wrapping_add(4), self.size)?;
                    if m.u8(isl.wrapping_add(I_FLAG))? != 0 {
                        m.set_u8(new.wrapping_add(I_FLAG), 1)?;
                    }
                    let groups = m.u32(self.at(G))?;
                    let size = m.u32(groups.wrapping_add(self.offset).wrapping_add(4))?;
                    self.j = 0;
                    self.stage = if (size as i32) <= 0 { S::NewNext } else { S::NewMember };
                }
                S::NewMember => {
                    let groups = m.u32(self.at(G))?;
                    let members = m.u32(groups.wrapping_add(self.offset))?;
                    let member = m.u32(members.wrapping_add(self.j.wrapping_mul(4)))?;
                    let all = m.u32(isl.wrapping_add(I_ENTITIES))?;
                    let entity = m.u32(all.wrapping_add(member.wrapping_mul(4)))?;
                    self.entity = entity;
                    let body = m.u32(entity.wrapping_add(E_BODY))?;
                    m.set_u32(entity.wrapping_add(E_ISLAND), self.new)?;
                    m.set_u32(entity.wrapping_add(E_INDEX), self.j)?;
                    let table = m.u32(body)?;
                    let target = m.u32(table.wrapping_add(0x14))?;
                    self.stage = S::NewMembered;
                    return Ok(Step::Call(Want::new(Callee::EntityBytes).ecx(body).at(target)));
                }
                S::NewMembered => {
                    let new = self.new;
                    let old = m.u32(isl.wrapping_add(I_AMOUNT))?;
                    m.set_u32(isl.wrapping_add(I_AMOUNT), old.wrapping_sub(eax))?;
                    let amount = m.u32(new.wrapping_add(I_AMOUNT))?;
                    m.set_u32(new.wrapping_add(I_AMOUNT), amount.wrapping_add(eax))?;
                    let array = m.u32(new.wrapping_add(I_ENTITIES))?;
                    m.set_u32(array.wrapping_add(self.j.wrapping_mul(4)), self.entity)?;
                    let groups = m.u32(self.at(G))?;
                    let size = m.u32(groups.wrapping_add(self.offset).wrapping_add(4))?;
                    self.j = self.j.wrapping_add(1);
                    self.stage = if (self.j as i32) < (size as i32) { S::NewMember } else { S::NewNext };
                }
                S::NewNext => {
                    self.k = self.k.wrapping_add(1);
                    self.offset = self.offset.wrapping_add(0xc);
                    let groups = m.u32(self.at(G + 4))?;
                    self.stage = if (self.k as i32) < (groups as i32) { S::NewIsland } else { S::Compact };
                }
                S::Compact => {
                    let mut i = 0u32;
                    if (m.u32(isl.wrapping_add(I_ENTITY_COUNT))? as i32) > 0 {
                        loop {
                            let all = m.u32(isl.wrapping_add(I_ENTITIES))?;
                            let entity = m.u32(all.wrapping_add(i.wrapping_mul(4)))?;
                            if m.u32(entity.wrapping_add(E_ISLAND))? == isl {
                                m.set_u32(entity.wrapping_add(E_INDEX), i)?;
                                i = i.wrapping_add(1);
                            } else {
                                let count = m.u32(isl.wrapping_add(I_ENTITY_COUNT))?.wrapping_sub(1);
                                m.set_u32(isl.wrapping_add(I_ENTITY_COUNT), count)?;
                                let all = m.u32(isl.wrapping_add(I_ENTITIES))?;
                                let last = m.u32(all.wrapping_add(count.wrapping_mul(4)))?;
                                m.set_u32(all.wrapping_add(i.wrapping_mul(4)), last)?;
                            }
                            if (i as i32) >= (m.u32(isl.wrapping_add(I_ENTITY_COUNT))? as i32) {
                                break;
                            }
                        }
                    }
                    self.i = m.u32(isl.wrapping_add(I_CONSTRAINT_COUNT))?.wrapping_sub(1) as i32;
                    self.stage = if self.i < 0 { S::Pairs } else { S::Constraint };
                    if self.stage == S::Pairs {
                        self.i = m.u32(isl.wrapping_add(I_PAIR_COUNT))?.wrapping_sub(1) as i32;
                    }
                }
                S::Constraint => {
                    // The scratch array borrows its sixteen-slot buffer.
                    m.set_u32(self.at(T), self.at(T_BUFFER))?;
                    m.set_u32(self.at(T + 4), 0)?;
                    m.set_u32(self.at(T + 8), 0x8000_0010)?;
                    let all = m.u32(isl.wrapping_add(I_CONSTRAINTS))?;
                    let constraint = m.u32(all.wrapping_add((self.i as u32).wrapping_mul(4)))?;
                    let table = m.u32(constraint)?;
                    let target = m.u32(table.wrapping_add(0x18))?;
                    self.stage = S::ConstraintArray;
                    return Ok(Step::Call(Want::new(Callee::ConstraintEntities).ecx(constraint).args(&[self.at(T)]).at(target)));
                }
                S::ConstraintArray => {
                    let count = m.u32(self.at(T + 4))? as i32;
                    let mut found = 0u32;
                    if count > 0 {
                        let data = m.u32(self.at(T))?;
                        let mut at = 0u32;
                        loop {
                            let entity = m.u32(data.wrapping_add(at.wrapping_mul(4)))?;
                            found = m.u32(entity.wrapping_add(E_ISLAND))?;
                            if m.u32(found.wrapping_add(I_INDEX))? != u32::MAX {
                                break;
                            }
                            at = at.wrapping_add(1);
                            if (at as i32) >= count {
                                break;
                            }
                        }
                    }
                    let i = self.i as u32;
                    let all = m.u32(isl.wrapping_add(I_CONSTRAINTS))?;
                    let constraint = m.u32(all.wrapping_add(i.wrapping_mul(4)))?;
                    m.set_u32(constraint.wrapping_add(0x10), found)?;
                    let all = m.u32(isl.wrapping_add(I_CONSTRAINTS))?;
                    self.slot = all.wrapping_add(i.wrapping_mul(4));
                    let constraint = m.u32(self.slot)?;
                    self.other = m.u32(constraint.wrapping_add(0x10))?;
                    self.stage = S::ConstraintGrown;
                    if self.other == isl {
                        self.stage = S::ConstraintNext;
                        continue;
                    }
                    let other = self.other;
                    let capacity = m.u32(other.wrapping_add(I_CONSTRAINT_CAPACITY))? & CAPACITY_MASK;
                    let count = m.u32(other.wrapping_add(I_CONSTRAINT_COUNT))?;
                    if count == capacity {
                        return self.start_op(m, ArrayOp::grow(other.wrapping_add(I_CONSTRAINTS), 4));
                    }
                }
                S::ConstraintGrown => {
                    let other = self.other;
                    let array = other.wrapping_add(I_CONSTRAINTS);
                    let at = m.u32(array.wrapping_add(4))?;
                    let constraint = m.u32(self.slot)?;
                    let data = m.u32(array)?;
                    m.set_u32(data.wrapping_add(at.wrapping_mul(4)), constraint)?;
                    let count = m.u32(array.wrapping_add(4))?;
                    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
                    let count = m.u32(isl.wrapping_add(I_CONSTRAINT_COUNT))?.wrapping_sub(1);
                    m.set_u32(isl.wrapping_add(I_CONSTRAINT_COUNT), count)?;
                    let all = m.u32(isl.wrapping_add(I_CONSTRAINTS))?;
                    let last = m.u32(all.wrapping_add(count.wrapping_mul(4)))?;
                    m.set_u32(all.wrapping_add((self.i as u32).wrapping_mul(4)), last)?;
                    self.stage = S::ConstraintNext;
                }
                S::ConstraintNext => {
                    // The scratch array's storage goes back unless it is the borrowed buffer.
                    let capacity = m.u32(self.at(T + 8))?;
                    if (capacity as i32) >= 0 {
                        let storage = m.u32(self.at(T))?;
                        let want = self.release(m, storage, capacity, 4)?;
                        self.queue.push_back(want);
                    }
                    self.i -= 1;
                    self.stage = if self.i >= 0 { S::Constraint } else { S::Pairs };
                    if self.stage == S::Pairs {
                        self.i = m.u32(isl.wrapping_add(I_PAIR_COUNT))?.wrapping_sub(1) as i32;
                    }
                }
                S::Pairs => {
                    if self.i < 0 {
                        self.stage = S::Records;
                        continue;
                    }
                    let i = self.i as u32;
                    let data = m.u32(isl.wrapping_add(I_PAIRS))?;
                    let slot = data.wrapping_add(i.wrapping_mul(4));
                    let pair = m.u32(slot)?;
                    let first = m.u32(pair.wrapping_add(0xc))?;
                    let mut other = m.u32(first.wrapping_add(E_ISLAND))?;
                    if m.u32(other.wrapping_add(I_INDEX))? == u32::MAX {
                        let second = m.u32(pair.wrapping_add(0x10))?;
                        other = m.u32(second.wrapping_add(E_ISLAND))?;
                    }
                    if other == isl {
                        self.stage = S::PairNext;
                        continue;
                    }
                    let pair = m.u32(slot)?;
                    let count = m.u32(isl.wrapping_add(I_PAIR_COUNT))?.wrapping_sub(1);
                    m.set_u32(isl.wrapping_add(I_PAIR_COUNT), count)?;
                    let data = m.u32(isl.wrapping_add(I_PAIRS))?;
                    let last = m.u32(data.wrapping_add(count.wrapping_mul(4)))?;
                    m.set_u32(data.wrapping_add(i.wrapping_mul(4)), last)?;
                    self.other = other;
                    self.element = pair;
                    let capacity = m.u32(other.wrapping_add(I_PAIR_CAPACITY))? & CAPACITY_MASK;
                    let count = m.u32(other.wrapping_add(I_PAIR_COUNT))?;
                    self.stage = S::PairGrown;
                    if count == capacity {
                        return self.start_op(m, ArrayOp::grow(other.wrapping_add(I_PAIRS), 4));
                    }
                }
                S::PairGrown => {
                    let (other, pair) = (self.other, self.element);
                    let array = other.wrapping_add(I_PAIRS);
                    let at = m.u32(array.wrapping_add(4))?;
                    let data = m.u32(array)?;
                    m.set_u32(data.wrapping_add(at.wrapping_mul(4)), pair)?;
                    let count = m.u32(array.wrapping_add(4))?;
                    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
                    let table = m.u32(pair)?;
                    m.set_u32(pair.wrapping_add(0x14), other)?;
                    let target = m.u32(table.wrapping_add(0x28))?;
                    self.stage = S::PairMoved;
                    return Ok(Step::Call(Want::new(Callee::PairMove).ecx(pair).args(&[self.at(SCRATCH)]).at(target)));
                }
                S::PairMoved => {
                    // The islands' join (`0x315f60`) and leave (`0x315fb0`) are inline; another class's is a stop.
                    let other = self.other;
                    let table = m.u32(other)?;
                    let target = m.u32(table.wrapping_add(8))?;
                    assert_eq!(target, ISLAND_JOIN, "physics.split: an island's join virtual is {target:#x}, not {ISLAND_JOIN:#x}");
                    island_join(m, other, self.at(SCRATCH))?;
                    self.stage = S::PairJoined;
                }
                S::PairJoined => {
                    let table = m.u32(isl)?;
                    let target = m.u32(table.wrapping_add(0xc))?;
                    assert_eq!(target, ISLAND_LEAVE, "physics.split: an island's leave virtual is {target:#x}, not {ISLAND_LEAVE:#x}");
                    island_leave(m, isl, self.at(SCRATCH))?;
                    self.stage = S::PairNext;
                }
                S::PairNext => {
                    self.i -= 1;
                    self.stage = S::Pairs;
                }
                S::Records => {
                    self.kept = 0;
                    self.j = 0;
                    self.read = 0;
                    self.write = 0;
                    let count = m.u32(isl.wrapping_add(I_RECORD_COUNT))?;
                    self.stage = if (count as i32) <= 0 { S::RecordsEnd } else { S::RecordTop };
                }
                S::RecordTop => {
                    let data = m.u32(isl.wrapping_add(I_RECORDS))?;
                    let record = data.wrapping_add(self.read);
                    self.element = record;
                    let object = m.u32(record)?;
                    let owner = m.u32(object.wrapping_sub(0x10).wrapping_add(0x20))?;
                    let mut other = m.u32(owner.wrapping_add(E_ISLAND))?;
                    if m.u32(other.wrapping_add(I_INDEX))? == u32::MAX {
                        let object = m.u32(record.wrapping_add(4))?;
                        let owner = m.u32(object.wrapping_sub(0x10).wrapping_add(0x20))?;
                        other = m.u32(owner.wrapping_add(E_ISLAND))?;
                    }
                    if other == isl {
                        // Kept: packed down to the write cursor.
                        let to = data.wrapping_add(self.write);
                        for word in 0..4u32 {
                            let v = m.u32(record.wrapping_add(4 * word))?;
                            m.set_u32(to.wrapping_add(4 * word), v)?;
                        }
                        self.kept = self.kept.wrapping_add(1);
                        self.write = self.write.wrapping_add(0x10);
                        self.stage = S::RecordNext;
                        continue;
                    }
                    self.other = other;
                    let capacity = m.u32(other.wrapping_add(I_RECORDS + 8))? & CAPACITY_MASK;
                    let count = m.u32(other.wrapping_add(I_RECORD_COUNT))?;
                    self.stage = S::RecordGrown;
                    if count == capacity {
                        return self.start_op(m, ArrayOp::grow(other.wrapping_add(I_RECORDS), 0x10));
                    }
                }
                S::RecordGrown => {
                    let (other, record) = (self.other, self.element);
                    let array = other.wrapping_add(I_RECORDS);
                    let count = m.u32(array.wrapping_add(4))?;
                    let data = m.u32(array)?;
                    let to = data.wrapping_add(count.wrapping_shl(4));
                    for word in 0..4u32 {
                        let v = m.u32(record.wrapping_add(4 * word))?;
                        m.set_u32(to.wrapping_add(4 * word), v)?;
                    }
                    let count = m.u32(array.wrapping_add(4))?;
                    m.set_u32(array.wrapping_add(4), count.wrapping_add(1))?;
                    self.stage = S::RecordNext;
                }
                S::RecordNext => {
                    self.j = self.j.wrapping_add(1);
                    self.read = self.read.wrapping_add(0x10);
                    let count = m.u32(isl.wrapping_add(I_RECORD_COUNT))?;
                    self.stage = if (self.j as i32) < (count as i32) { S::RecordTop } else { S::RecordsEnd };
                }
                S::RecordsEnd => {
                    let array = isl.wrapping_add(I_RECORDS);
                    let capacity = m.u32(array.wrapping_add(8))? & CAPACITY_MASK;
                    self.stage = S::RecordsDone;
                    if (capacity as i32) < (self.kept as i32) {
                        let mut grown = capacity.wrapping_add(capacity);
                        if (self.kept as i32) >= (grown as i32) {
                            grown = self.kept;
                        }
                        return self.start_op(m, ArrayOp::reserve(array, grown, 0x10));
                    }
                }
                S::RecordsDone => {
                    m.set_u32(isl.wrapping_add(I_RECORDS + 4), self.kept)?;
                    // `0x372300(G)`, then the common tail.
                    self.p = 0;
                    self.stage = S::GFree;
                }
                S::Cleanup => {
                    m.set_u8(isl.wrapping_add(I_SPLIT), 0)?;
                    // `C`, `B` and `A` freed, in that order (`0x175f40` is a bare `ret`), each after the
                    // last one's calls have returned: the LIFO's state decides the next.
                    for want in self.stack_free(m, self.at(C), 4)? {
                        self.queue.push_back(want);
                    }
                    self.stage = S::CleanB;
                }
                S::CleanB => {
                    for want in self.stack_free(m, self.at(B), 4)? {
                        self.queue.push_back(want);
                    }
                    self.stage = S::CleanA;
                }
                S::CleanA => {
                    // `0x30d900(A)`: the same, over eight-byte elements.
                    for want in self.stack_free(m, self.at(A), 8)? {
                        self.queue.push_back(want);
                    }
                    self.stage = S::Next;
                }
                S::Next => {
                    self.b -= 1;
                    self.stage = if self.b >= 0 { S::Top } else { S::Finished };
                }
                S::Finished => return Ok(Step::Done),
            }
        }
    }

    /// An array regrowth begins: its first call is returned, the rest follow from [`Split::advance`].
    fn start_op(&mut self, m: &mut dyn GuestMemory, mut op: ArrayOp) -> R<Step> {
        let first = op.advance(m, 0)?.expect("a regrowth begins with the LIFO's take");
        self.op = Some(op);
        Ok(Step::Call(first))
    }

    /// The array reserve every retail array append inlines: when the capacity (signed, borrowed bit
    /// masked) is below `need`, `0x2d9160(array, max(2 * capacity, need), element)`.
    fn grow_for(&mut self, m: &mut dyn GuestMemory, array: u32, need: u32, element: u32) -> R<Option<ArrayOp>> {
        let capacity = m.u32(array.wrapping_add(8))? & CAPACITY_MASK;
        if (capacity as i32) >= (need as i32) {
            return Ok(None);
        }
        let mut grown = capacity.wrapping_add(capacity);
        if (need as i32) >= (grown as i32) {
            grown = need;
        }
        Ok(Some(ArrayOp::reserve(array, grown, element)))
    }

    /// The collector's append of the pair `pv` to `A` (eight bytes an element): when the capacity is
    /// below the new size, `0x2d9160(A, max(2 * capacity, size), 8)` first (the call is returned and
    /// [`S::ColStored`] stores); otherwise the pair is stored and the stage is `after`.
    fn col_push(&mut self, m: &mut dyn GuestMemory, pv: [u32; 2], after: S) -> R<Option<ArrayOp>> {
        self.pv = pv;
        self.after = after;
        let size = m.u32(self.at(A + 4))?.wrapping_add(1);
        let capacity = m.u32(self.at(A + 8))? & CAPACITY_MASK;
        if (capacity as i32) >= (size as i32) {
            self.col_store(m)?;
            self.stage = after;
            return Ok(None);
        }
        let mut grown = capacity.wrapping_add(capacity);
        if (size as i32) >= (grown as i32) {
            grown = size;
        }
        self.stage = S::ColStored;
        Ok(Some(ArrayOp::reserve(self.at(A), grown, 8)))
    }

    /// The store: the size rises, the pair goes at the new last element of `A`.
    fn col_store(&mut self, m: &mut dyn GuestMemory) -> R<()> {
        let size = m.u32(self.at(A + 4))?.wrapping_add(1);
        let data = m.u32(self.at(A))?;
        m.set_u32(self.at(A + 4), size)?;
        let at = data.wrapping_add(size.wrapping_mul(8)).wrapping_sub(8);
        m.set_u32(at, self.pv[0])?;
        m.set_u32(at.wrapping_add(4), self.pv[1])?;
        Ok(())
    }

    /// `0x2e1ab0(array, n)`: the first half. The array is cleared and a
    /// block of `n` words (16-aligned) is taken from the LIFO, inline or by
    /// `vt[+0x24]`; the call, when there is one, is returned.
    fn stack_begin(&mut self, m: &mut dyn GuestMemory, array: u32, n: u32, element: u32) -> R<Option<Want>> {
        m.set_u32(array, 0)?;
        m.set_u32(array.wrapping_add(4), 0)?;
        m.set_u32(array.wrapping_add(8), 0x8000_0000)?;
        self.array = array;
        self.count = n;
        let bytes = n.wrapping_mul(element).wrapping_add(15) & !15;
        match lifo_alloc(m, bytes)? {
            Block::Here(block) => {
                self.inline = Some(block);
                Ok(None)
            }
            Block::Virtual(want) => Ok(Some(want)),
        }
    }

    /// The second half: the block is the array's storage.
    fn stack_end(&mut self, m: &mut dyn GuestMemory, block: u32) -> R<()> {
        let (array, n) = (self.array, self.count);
        m.set_u32(array, block)?;
        m.set_u32(array.wrapping_add(0xc), block)?;
        m.set_u32(array.wrapping_add(8), n | 0x8000_0000)?;
        m.set_u32(array.wrapping_add(0x10), n)?;
        Ok(())
    }

    /// `0x2e1b40(array)`: the block goes back to the LIFO, then the storage
    /// when it is not the borrowed one.
    fn stack_free(&mut self, m: &mut dyn GuestMemory, array: u32, element: u32) -> R<Vec<Want>> {
        let mut wants = Vec::new();
        let n = m.u32(array.wrapping_add(0x10))?;
        let block = m.u32(array.wrapping_add(0xc))?;
        let bytes = n.wrapping_mul(element).wrapping_add(15) & !15;
        if let Some(want) = lifo_free(m, block, bytes)? {
            wants.push(want);
        }
        let capacity = m.u32(array.wrapping_add(8))?;
        if (capacity as i32) >= 0 {
            let storage = m.u32(array)?;
            wants.push(self.release(m, storage, capacity, element)?);
        }
        Ok(wants)
    }

    /// `vt[+0x14](storage, capacity * element, 0x12)` on the LIFO object.
    fn release(&mut self, m: &mut dyn GuestMemory, storage: u32, capacity: u32, element: u32) -> R<Want> {
        let lifo = m.u32(LIFO)?;
        let table = m.u32(lifo)?;
        let target = m.u32(table.wrapping_add(0x14))?;
        Ok(Want::new(Callee::LifoGrow).ecx(lifo).args(&[storage, (capacity & CAPACITY_MASK).wrapping_mul(element), ARRAY_CLASS]).at(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const BLOCK: u32 = 0x0060_0000;
    const W: u32 = 0x0060_2000;
    const ARRAY: u32 = 0x0060_3000;
    const ISLAND: u32 = 0x0060_4000;
    const OTHER: u32 = 0x0060_5000;
    const TABLE: u32 = 0x0060_6000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [BLOCK, BLOCK + 0x1000, W, ARRAY, ISLAND, OTHER, TABLE] {
            g.map(page, 0x1000);
        }
        g
    }

    fn run(g: &mut FakeGuest) -> Vec<Want> {
        let mut pass = Split::new(BLOCK, W);
        let mut calls = Vec::new();
        loop {
            match pass.advance(g, 0).unwrap() {
                Step::Done => return calls,
                Step::Call(want) => calls.push(want),
            }
        }
    }

    /// An island with no entity is replaced by the last one and destroyed
    /// through its table's first slot.
    #[test]
    fn an_island_with_no_entity_is_removed_and_destroyed() {
        let mut g = guest();
        g.put_u32(W + W_ISLANDS, ARRAY).put_u32(W + W_COUNT, 2).put_u32(ARRAY, ISLAND).put_u32(ARRAY + 4, OTHER);
        g.put_u32(ISLAND, TABLE).put_u32(OTHER, TABLE).put_u32(TABLE, 0x0070_0000).put_u32(OTHER + I_INDEX, 1);
        let calls = run(&mut g);
        // The second island has no entity either: destroyed first, then the first.
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| c.callee == Callee::Destroy && c.args == [1]));
        assert_eq!(g.u32(W + W_COUNT).unwrap(), 0);
    }

    /// An island whose split byte is clear is left alone.
    #[test]
    fn an_island_with_the_split_byte_clear_is_skipped() {
        let mut g = guest();
        g.put_u32(W + W_ISLANDS, ARRAY).put_u32(W + W_COUNT, 1).put_u32(ARRAY, ISLAND).put_u32(ISLAND + I_ENTITY_COUNT, 1);
        assert!(run(&mut g).is_empty());
        assert_eq!(g.u32(W + W_COUNT).unwrap(), 1);
    }

    /// The LIFO a pass allocates from: nothing left, so every block is the virtual `vt[+0x24]`;
    /// slots `+0x10` and `+0x14` are the take and the storage return.
    const LIFO_OBJECT: u32 = 0x0048_0200;
    const LIFO_TABLE: u32 = 0x0048_0300;
    const TAKE: u32 = 0x0071_0010;
    const GROW: u32 = 0x0071_0014;
    const BLOCK_CALL: u32 = 0x0071_0024;

    fn lifo(g: &mut FakeGuest) {
        g.map(0x0048_0000, 0x1000);
        g.put_u32(LIFO, LIFO_OBJECT).put_u32(LIFO_OBJECT, LIFO_TABLE);
        g.put_u32(LIFO_TABLE + 0x10, TAKE).put_u32(LIFO_TABLE + 0x14, GROW).put_u32(LIFO_TABLE + 0x24, BLOCK_CALL);
    }

    /// The first call of a split island takes the pair array's block, `eight * capacity` bytes
    /// from the island's three counts, rounded to sixteen.
    #[test]
    fn a_split_island_starts_with_its_pair_array() {
        let mut g = guest();
        lifo(&mut g);
        g.put_u32(W + W_ISLANDS, ARRAY).put_u32(W + W_COUNT, 1).put_u32(ARRAY, ISLAND).put_u32(ISLAND + I_ENTITY_COUNT, 1);
        g.put_u8(ISLAND + I_SPLIT, 1).put_u32(ISLAND + I_RECORD_COUNT, 3).put_u32(ISLAND + I_CONSTRAINT_COUNT, 2).put_u32(ISLAND + I_PAIR_COUNT, 5);
        let mut pass = Split::new(BLOCK, W);
        let Step::Call(first) = pass.advance(&mut g, 0).unwrap() else { panic!("a call") };
        assert_eq!((first.callee, first.target, first.ecx, first.args.clone()), (Callee::LifoBlock, BLOCK_CALL, Some(LIFO_OBJECT), vec![(8 * (3 + 4 * 2 + 5) + 15) & !15]));
        assert_eq!(g.u32(frame(BLOCK) + A).unwrap(), 0);
    }

    /// The union-find (`0x3720c0`, `0x372180`): the lower index is the root, sizes add, paths are
    /// compressed, and the flatten points every `B` and `C` entry at its root.
    #[test]
    fn the_union_find_roots_at_the_lowest_index() {
        const UFA: u32 = 0x0060_7000;
        const BARR: u32 = UFA + 0x20;
        const CARR: u32 = UFA + 0x40;
        const BDATA: u32 = UFA + 0x100;
        const CDATA: u32 = UFA + 0x200;
        let mut g = guest();
        g.map(UFA, 0x1000);
        g.put_u32(UFA, BARR).put_u32(UFA + 4, CARR);
        g.put_u32(BARR, BDATA).put_u32(BARR + 4, 5).put_u32(CARR, CDATA).put_u32(CARR + 4, 2);
        for k in 0..5 {
            g.put_u32(BDATA + 4 * k, u32::MAX);
        }
        let roots: Vec<u32> = [(0, 1), (3, 4), (1, 2), (2, 4)].into_iter().map(|(a, b)| uf_union(&mut g, UFA, a, b).unwrap()).collect();
        assert_eq!(roots, vec![0, 3, 0, 0]);
        let b: Vec<i32> = (0..5).map(|k| g.u32(BDATA + 4 * k).unwrap() as i32).collect();
        // 4 still points at 3, which now points at 0: not yet flat.
        assert_eq!(b, vec![-5, 0, 0, 0, 3]);
        g.put_u32(CDATA, 3).put_u32(CDATA + 4, 0);
        uf_flatten(&mut g, UFA).unwrap();
        let b: Vec<i32> = (0..5).map(|k| g.u32(BDATA + 4 * k).unwrap() as i32).collect();
        assert_eq!(b, vec![-5, 0, 0, 0, 0]);
        assert_eq!((g.u32(CDATA).unwrap(), g.u32(CDATA + 4).unwrap()), (0, 0));
    }

    /// The collector (`0x317d90`) pairs the first unflagged entity of each constraint with the later
    /// unflagged ones, then the island's pairs and its records whose entities are both unflagged;
    /// a full `A` grows through `0x2d9160(A, max(2 * capacity, size), 8)` first.
    #[test]
    fn the_collector_fills_the_pair_array() {
        const E: u32 = 0x0060_7000;
        const MISC: u32 = 0x0060_8000;
        const ABUF: u32 = 0x0060_9000;
        const CONSTRAINT_TARGET: u32 = 0x0071_0000;
        let entity = |k: u32| E + 0x80 * k;
        let mut g = guest();
        for page in [E, MISC, ABUF] {
            g.map(page, 0x1000);
        }
        for k in 0..8 {
            g.put_u32(entity(k) + E_INDEX, 10 + k).put_u8(entity(k) + 0x40, (k == 1 || k == 7) as u8);
        }
        // The island: one constraint, one pair (entities 2 and 4), two records (4 and 5, then 6 and 7).
        let (constraints, constraint, pairs, pair, records) = (MISC, MISC + 0x10, MISC + 0x20, MISC + 0x30, MISC + 0x100);
        g.put_u32(W + W_ISLANDS, ARRAY).put_u32(W + W_COUNT, 1).put_u32(ARRAY, ISLAND).put_u8(ISLAND + I_SPLIT, 1);
        g.put_u32(ISLAND + I_ENTITY_COUNT, 1);
        g.put_u32(ISLAND + I_CONSTRAINTS, constraints).put_u32(ISLAND + I_CONSTRAINT_COUNT, 1).put_u32(constraints, constraint);
        g.put_u32(constraint, TABLE).put_u32(TABLE + 0x18, CONSTRAINT_TARGET);
        g.put_u32(ISLAND + I_PAIRS, pairs).put_u32(ISLAND + I_PAIR_COUNT, 1).put_u32(pairs, pair);
        g.put_u32(pair + 0x0c, entity(2)).put_u32(pair + 0x10, entity(4));
        g.put_u32(ISLAND + I_RECORDS, records).put_u32(ISLAND + I_RECORD_COUNT, 2);
        for (k, (a, b)) in [(4, 5), (6, 7)].into_iter().enumerate() {
            let (first, second) = (MISC + 0x200 + 0x40 * k as u32, MISC + 0x220 + 0x40 * k as u32);
            g.put_u32(first + 0x10, entity(a)).put_u32(second + 0x10, entity(b));
            g.put_u32(records + 0x10 * k as u32, first).put_u32(records + 0x10 * k as u32 + 4, second);
        }
        lifo(&mut g);
        let frame = frame(BLOCK);
        let mut pass = Split::new(BLOCK, W);
        let (mut eax, mut calls, mut blocks, mut entities_of) = (0, Vec::new(), 0, 0);
        loop {
            let Step::Call(want) = pass.advance(&mut g, eax).unwrap() else { panic!("done early") };
            eax = 0xdead_beef;
            match want.callee {
                // `A`'s block, then `B`'s: the collector is over.
                Callee::LifoBlock => {
                    blocks += 1;
                    if blocks == 2 {
                        break;
                    }
                    eax = ABUF;
                }
                Callee::ConstraintEntities => {
                    assert_eq!((want.ecx, want.target, want.args.clone()), (Some(constraint), CONSTRAINT_TARGET, vec![frame + T]));
                    let data = g.u32(frame + T).unwrap();
                    for (k, e) in [0u32, 1, 2, 3].into_iter().enumerate() {
                        g.put_u32(data + 4 * k as u32, entity(e));
                    }
                    g.put_u32(frame + T + 4, 4);
                    // `A` holds one element: each append past it regrows.
                    g.put_u32(frame + A + 8, 0x8000_0001);
                    entities_of += 1;
                }
                Callee::LifoTake => {
                    calls.push((want.callee, want.target, want.args.clone()));
                    eax = ABUF + 0x400 * calls.len() as u32;
                }
                Callee::LifoGrow => calls.push((want.callee, want.target, want.args.clone())),
                other => panic!("the collector called {other:?}"),
            }
        }
        assert_eq!(entities_of, 1);
        // Two elements, then four (the old storage, the first block, goes back): `A` is regrown twice.
        assert_eq!(
            calls,
            vec![(Callee::LifoTake, TAKE, vec![16, 0x12]), (Callee::LifoTake, TAKE, vec![32, 0x12]), (Callee::LifoGrow, GROW, vec![ABUF + 0x400, 16, 0x12])]
        );
        // The constraint: 10 with 12 and 13 (11 is flagged); the pair: 12 with 14; the records: 14 with 15
        // (16 with 17 has a flagged entity).
        assert_eq!(g.u32(frame + A + 4).unwrap(), 4);
        let data = g.u32(frame + A).unwrap();
        let got: Vec<u32> = (0..8).map(|k| g.u32(data + 4 * k).unwrap()).collect();
        assert_eq!(got, vec![10, 12, 10, 13, 12, 14, 14, 15]);
        // `T` stayed on its inline slots: no storage was released.
        assert_eq!(g.u32(frame + T + 8).unwrap(), 0x8000_000a);
    }
}
