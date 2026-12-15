//! The island collide's three passes as stage machines in the Havok shell
//! (docs/engine/havok-world-design.md, slice HV3; docs/engine/sim-havok/havok-collide.md,
//! "The island's broadphase pass", "The agent pass", "The pair passes"):
//! the broadphase pass `0x003175e0`, the agent pass `0x003173f0` it ends
//! with, and the two pair passes `0x00317950` (adaptive) and `0x00317c00`
//! (plain). Each was a frame replay of the lifted function; here each is a
//! machine over guest memory that [`crate::havok_shell::Shell`] drives.
//! [`collide`] handles nested agents and the pair pass processes points.
//! Each remaining external call is counted under its [`Callee`].
//!
//! Retail's frame is kept where a callee reads it: the added and removed
//! pair arrays, the agent pass's scratch array, the pair passes' point
//! array and the slot that points at it (the `&points` every agent virtual
//! takes) sit in the shell's block ([`frame`]), and the LIFO allocator's
//! cursor words are moved exactly as the lifted body moves them, since the
//! blocks it hands out are addresses later code sees. What is not kept: the
//! structured-exception record (`fs:[0]`, handler `0x375d70`, `0x375d48`,
//! `0x375d88`, `0x375da8`) and its state words, which only an unwinding
//! fault reads, and the scope byte; a fault is the guest's own here and
//! comes back as a [`MemFault`].
//!
//! With the timer stream open (`[0x480154] < [0x480158]`) each pass writes
//! retail's records at retail's points ([`crate::havok_timer`]): the
//! broadphase pass `0x415010` at its entry, `0x415004` before the AABB
//! tolerance, `0x414ff4` and `0x414fe8` around the broadphase update,
//! `0x4129fc` after the agent pass; each pair pass `0x415028` at its entry
//! and `0x4122b4` at its exit. The driver stamps their times.
//!
//! x87 terms run on [`sim_havok::fp::X87`] under the control word
//! `_controlfp` left ([`X87_CONTROL`]): the AABB tolerance, the pair's time
//! of impact `state * [W+0x248] + [W+0x244]` and the sub-step's `toi +
//! [W+0x248]`. The earliest-point scan `0x003163c0` is [`earliest`]: the
//! smallest of the points' times, which the pass compares against the time
//! of impact as binary64 operands, as the x87 does.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_havok::fp::X87;
use sim_havok::halo::process;

use crate::havok_array::{ArrayOp, sort_pairs};
use crate::havok_shell::{Callee, Want, X87_CONTROL};

// The timer records' tags (names in the image).
const TAG_BROADPHASE: u32 = 0x0041_5010;
const TAG_BROADPHASE_AABBS: u32 = 0x0041_5004;
const TAG_BROADPHASE_UPDATE: u32 = 0x0041_4ff4;
const TAG_BROADPHASE_UPDATED: u32 = 0x0041_4fe8;
const TAG_END: u32 = 0x0041_29fc;
const TAG_PAIRS: u32 = 0x0041_5028;
const TAG_PAIRS_END: u32 = 0x0041_22b4;

mod collide;
mod substep;
use collide::Dispatch;

type R<T> = Result<T, MemFault>;

/// What a machine wants next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Call(Want),
    Done,
}

// --- the frame ---------------------------------------------------------

/// Where the passes' guest-held locals begin in the shell's block (the
/// shell's own locals come first, [`crate::havok_shell::FRAME`] bytes of
/// it, aligned up to 16).
pub const LOCALS: u32 = 0x30;
const BP_ADDED: u32 = 0x00;
const BP_REMOVED: u32 = 0x20;
const AG_SCRATCH: u32 = 0x40;
const PAIR_HANDLE: u32 = 0x60;
const PAIR_POINTS: u32 = 0x70;
/// The bytes the passes need from [`LOCALS`], plus 15 for the alignment: the
/// island split's locals ([`crate::havok_split`], `0xcc`) are the widest.
pub const BYTES: u32 = 0xcc + 0xf;

/// The first 16-aligned address of the passes' locals in the block at
/// `block`.
pub fn frame(block: u32) -> u32 {
    block.wrapping_add(LOCALS).wrapping_add(0xf) & !0xf
}

// --- retail's words ----------------------------------------------------

/// The island's words.
const I_COLLECTOR: u32 = 0x1c;
const I_WORLD: u32 = 0x20;
const I_COLLIDED: u32 = 0x30;
const I_ENTITIES: u32 = 0x3c;
const I_ENTITY_COUNT: u32 = 0x40;
const I_PAIRS: u32 = 0x68;
const I_PAIR_COUNT: u32 = 0x6c;
const I_PAIR_CAPACITY: u32 = 0x70;
const I_QUEUED: u32 = 0x74;
const I_QUEUED_COUNT: u32 = 0x78;
const I_INPUT: u32 = 0x98;
const I_OLD: u32 = 0x9c;
const I_OLD_END: u32 = 0xa0;
const I_NEW: u32 = 0xa4;
/// The world's words.
const W_INPUT_SOURCE: u32 = 0xcc;
const W_FILTER: u32 = 0xd0;
const W_MANAGER: u32 = 0x138;
const W_ALLOCATOR: u32 = 0x238;
const W_TOI_BASE: u32 = 0x244;
const W_TOI_STEP: u32 = 0x248;
const W_COLLIDE_INPUT: u32 = 0x254;
/// The pair manager's current collector and its own.
const M_COLLECTOR: u32 = 0x24;
const M_OWN_COLLECTOR: u32 = 0x100;
/// The thread's LIFO allocator: `+0x08` the cursor, `+0x0c` the bytes
/// left, `+0x14` the block the cursor sits in; `vt[+0x10]` allocates
/// (bytes, class), `vt[+0x14]` regrows (storage, bytes, class), `vt[+0x24]`
/// allocates past the block, `vt[+0x28]` frees (block, bytes).
pub(crate) const LIFO: u32 = 0x0048_0118;
/// The tolerance scale `fmul [0x0045dbbc]`.
const TOLERANCE_SCALE: u32 = 0x0045_dbbc;
/// The distance a fresh manifold point must beat on the far pass.
const FAR_LIMIT: u32 = 0x0045_dbd8;
/// `0xc47a0000`, -1000.0: the far pass's time of impact.
const FAR_TOI: u32 = 0xc47a_0000;
/// The Havok class the island's pair storage is taken in.
const PAIR_CLASS: u32 = 0x12;

// --- float helpers -----------------------------------------------------

/// A binary32 widened to the x87's binary64 operand.
fn wide(bits: u32) -> u64 {
    f64::from(f32::from_bits(bits)).to_bits()
}

/// `fstp m32`: the 53-bit register value rounded to binary32.
fn narrow(r: u64) -> u32 {
    (f64::from_bits(r) as f32).to_bits()
}

fn op(r: Option<u64>, what: &str) -> u64 {
    r.unwrap_or_else(|| panic!("physics.collide: an x87 fault in {what}"))
}

/// `state * step + base`, `fild`, `fmul m32`, `fadd m32`, `fstp m32`.
fn time_of_impact(state: u32, step: u32, base: u32) -> u32 {
    let mut x = X87::new(X87_CONTROL);
    let product = op(x.mul(f64::from(state as i32).to_bits(), wide(step)), "the pair's time of impact");
    narrow(op(x.add(product, wide(base)), "the pair's time of impact"))
}

/// `fcomp m32` then `test ah, 5; jp`: true when the point is below the
/// bound and the pair is ordered.
fn below(point: u32, bound: u32) -> bool {
    f32::from_bits(point) < f32::from_bits(bound)
}

// --- the LIFO ----------------------------------------------------------

pub(crate) enum Block {
    Here(u32),
    Virtual(Want),
}

/// `vt[+0x24](bytes)` when the block does not fit in the bytes left, else
/// the cursor moves inline.
pub(crate) fn lifo_alloc(m: &mut dyn GuestMemory, bytes: u32) -> R<Block> {
    let lifo = m.u32(LIFO)?;
    let left = m.u32(lifo.wrapping_add(0xc))?;
    if (bytes as i32) > (left as i32) {
        let vt = m.u32(lifo)?;
        let target = m.u32(vt.wrapping_add(0x24))?;
        return Ok(Block::Virtual(Want::new(Callee::LifoBlock).ecx(lifo).args(&[bytes]).at(target)));
    }
    let cursor = m.u32(lifo.wrapping_add(8))?;
    m.set_u32(lifo.wrapping_add(8), cursor.wrapping_add(bytes))?;
    m.set_u32(lifo.wrapping_add(0xc), left.wrapping_sub(bytes))?;
    Ok(Block::Here(cursor))
}

/// A block back: `vt[+0x28](block, bytes)` when it is the cursor's own
/// block or the cursor is in none, else the cursor steps back inline.
/// Nothing for 0 bytes.
pub(crate) fn lifo_free(m: &mut dyn GuestMemory, block: u32, bytes: u32) -> R<Option<Want>> {
    if bytes == 0 {
        return Ok(None);
    }
    let lifo = m.u32(LIFO)?;
    let top = m.u32(lifo.wrapping_add(0x14))?;
    if block == top || top == 0 {
        let vt = m.u32(lifo)?;
        let target = m.u32(vt.wrapping_add(0x28))?;
        return Ok(Some(Want::new(Callee::LifoRelease).ecx(lifo).args(&[block, bytes]).at(target)));
    }
    let cursor = m.u32(lifo.wrapping_add(8))?;
    let left = m.u32(lifo.wrapping_add(0xc))?;
    m.set_u32(lifo.wrapping_add(8), cursor.wrapping_sub(bytes))?;
    m.set_u32(lifo.wrapping_add(0xc), left.wrapping_add(bytes))?;
    Ok(None)
}

/// `array.init(allocator)`: `0x0030d870` on `array`, the allocator the
/// island's world holds.
fn array_init(m: &mut dyn GuestMemory, island: u32, array: u32) -> R<ArrayOp> {
    let world = m.u32(island.wrapping_add(I_WORLD))?;
    let allocator = m.u32(world.wrapping_add(W_ALLOCATOR))?;
    Ok(ArrayOp::init(array, allocator, 8))
}

// --- 0x003175e0: the broadphase pass -----------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum B {
    Start,
    RemovedInit,
    AabbBlock,
    AabbBlockMade,
    HandleBlock,
    HandleBlockMade,
    Tolerance,
    Entity,
    Aabbed,
    Update,
    Updated,
    Grown,
    FreeHandles,
    HandlesFreed,
    FreeAabbs,
    AabbsFreed,
    Agents,
    Agented,
    RemovedFreed,
    AddedFreed,
}

/// The island's broadphase pass, thiscall on the island, `(broadphase,
/// input)`: the AABBs of the island's entities go to the broadphase, the
/// queued pairs join the added ones, and the agent pass makes and frees
/// the agents.
#[derive(Clone, Debug)]
pub struct Broadphase {
    island: u32,
    broadphase: u32,
    added: u32,
    removed: u32,
    frame: u32,
    stage: B,
    count: u32,
    aabb_bytes: u32,
    handle_bytes: u32,
    aabbs: u32,
    handles: u32,
    tolerance: u32,
    entity: u32,
    handle: u32,
    out: u32,
    left: u32,
    old: u32,
    grown: u32,
    agents: Option<Agents>,
    /// The array operation in progress: its LIFO calls come first, the stage already set runs after.
    op: Option<ArrayOp>,
}

impl Broadphase {
    pub fn new(block: u32, island: u32, broadphase: u32) -> Self {
        let frame = frame(block);
        Broadphase {
            island,
            broadphase,
            added: frame.wrapping_add(BP_ADDED),
            removed: frame.wrapping_add(BP_REMOVED),
            frame,
            stage: B::Start,
            count: 0,
            aabb_bytes: 0,
            handle_bytes: 0,
            aabbs: 0,
            handles: 0,
            tolerance: 0,
            entity: 0,
            handle: 0,
            out: 0,
            left: 0,
            old: 0,
            grown: 0,
            agents: None,
            op: None,
        }
    }

    /// The next call, or [`Step::Done`]; `eax` is the last call's return.
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        let island = self.island;
        loop {
            if let Some(op) = self.op.as_mut() {
                match op.advance(m, eax)? {
                    Some(want) => return Ok(Step::Call(want)),
                    None => self.op = None,
                }
            }
            match self.stage {
                B::Start => {
                    crate::havok_timer::record(m, TAG_BROADPHASE)?;
                    self.stage = B::RemovedInit;
                    self.op = Some(array_init(m, island, self.added)?);
                }
                B::RemovedInit => {
                    self.stage = B::AabbBlock;
                    self.op = Some(array_init(m, island, self.removed)?);
                }
                B::AabbBlock => {
                    // 32 bytes an entity, 16-aligned.
                    self.count = m.u32(island.wrapping_add(I_ENTITY_COUNT))?;
                    self.aabb_bytes = self.count.wrapping_shl(5).wrapping_add(0xf) & !0xf;
                    self.stage = B::HandleBlock;
                    match lifo_alloc(m, self.aabb_bytes)? {
                        Block::Here(p) => self.aabbs = p,
                        Block::Virtual(w) => {
                            self.stage = B::AabbBlockMade;
                            return Ok(Step::Call(w));
                        }
                    }
                }
                B::AabbBlockMade => {
                    self.aabbs = eax;
                    self.stage = B::HandleBlock;
                }
                B::HandleBlock => {
                    // 4 bytes an entity, 16-aligned.
                    self.handle_bytes = self.count.wrapping_mul(4).wrapping_add(0xf) & !0xf;
                    self.stage = B::Tolerance;
                    match lifo_alloc(m, self.handle_bytes)? {
                        Block::Here(p) => self.handles = p,
                        Block::Virtual(w) => {
                            self.stage = B::HandleBlockMade;
                            return Ok(Step::Call(w));
                        }
                    }
                }
                B::HandleBlockMade => {
                    self.handles = eax;
                    self.stage = B::Tolerance;
                }
                B::Tolerance => {
                    // `input[+8] * [0x0045dbbc]` on the x87.
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let source = m.u32(world.wrapping_add(W_INPUT_SOURCE))?;
                    let width = m.u32(source.wrapping_add(8))?;
                    let scale = m.u32(TOLERANCE_SCALE)?;
                    crate::havok_timer::record(m, TAG_BROADPHASE_AABBS)?;
                    let mut x = X87::new(X87_CONTROL);
                    self.tolerance = narrow(op(x.mul(wide(width), wide(scale)), "the AABB tolerance"));
                    if (self.count as i32) <= 0 {
                        self.stage = B::Update;
                    } else {
                        self.left = self.count;
                        self.entity = m.u32(island.wrapping_add(I_ENTITIES))?;
                        self.handle = self.handles;
                        self.out = self.aabbs;
                        self.stage = B::Entity;
                    }
                }
                B::Entity => {
                    // The entity's collidable at `+0xc`, its handle `+0x10`
                    // on (0 for none), its shape's AABB `vt[+0x18](motion +
                    // 0x20, tolerance, out)`.
                    let collidable = m.u32(self.entity)?.wrapping_add(0xc);
                    let handle = if collidable == 0 { 0 } else { collidable.wrapping_add(0x10) };
                    m.set_u32(self.handle, handle)?;
                    let shape = m.u32(collidable)?;
                    let motion = m.u32(collidable.wrapping_add(8))?;
                    let vt = m.u32(shape)?;
                    let target = m.u32(vt.wrapping_add(0x18))?;
                    self.stage = B::Aabbed;
                    return Ok(Step::Call(
                        Want::new(Callee::Aabb).ecx(shape).args(&[motion.wrapping_add(0x20), self.tolerance, self.out]).at(target),
                    ));
                }
                B::Aabbed => {
                    self.out = self.out.wrapping_add(0x20);
                    self.entity = self.entity.wrapping_add(4);
                    self.handle = self.handle.wrapping_add(4);
                    self.left = self.left.wrapping_sub(1);
                    self.stage = if self.left != 0 { B::Entity } else { B::Update };
                }
                B::Update => {
                    // `vt[+0x14](handles, aabbs, n, &added, &removed)`.
                    crate::havok_timer::record(m, TAG_BROADPHASE_UPDATE)?;
                    let n = m.u32(island.wrapping_add(I_ENTITY_COUNT))?;
                    let vt = m.u32(self.broadphase)?;
                    let target = m.u32(vt.wrapping_add(0x14))?;
                    self.stage = B::Updated;
                    return Ok(Step::Call(
                        Want::new(Callee::BroadphaseUpdate)
                            .ecx(self.broadphase)
                            .args(&[self.handles, self.aabbs, n, self.added, self.removed])
                            .at(target),
                    ));
                }
                B::Updated => {
                    crate::havok_timer::record(m, TAG_BROADPHASE_UPDATED)?;
                    // The island's queued pairs append to the added array.
                    let queued = m.u32(island.wrapping_add(I_QUEUED_COUNT))?;
                    self.stage = B::FreeHandles;
                    if (queued as i32) <= 0 {
                        continue;
                    }
                    self.old = m.u32(self.added.wrapping_add(4))?;
                    self.grown = self.old.wrapping_add(queued);
                    let capacity = m.u32(self.added.wrapping_add(8))? & 0x7fff_ffff;
                    if capacity as i32 >= self.grown as i32 {
                        self.copy_queued(m)?;
                        continue;
                    }
                    let doubled = capacity.wrapping_add(capacity);
                    let wanted = if self.grown as i32 >= doubled as i32 { self.grown } else { doubled };
                    self.stage = B::Grown;
                    self.op = Some(ArrayOp::reserve(self.added, wanted, 8));
                }
                B::Grown => {
                    self.copy_queued(m)?;
                    self.stage = B::FreeHandles;
                }
                B::FreeHandles => {
                    self.stage = B::FreeAabbs;
                    if let Some(w) = lifo_free(m, self.handles, self.handle_bytes)? {
                        self.stage = B::HandlesFreed;
                        return Ok(Step::Call(w));
                    }
                }
                B::HandlesFreed => self.stage = B::FreeAabbs,
                B::FreeAabbs => {
                    self.stage = B::Agents;
                    if let Some(w) = lifo_free(m, self.aabbs, self.aabb_bytes)? {
                        self.stage = B::AabbsFreed;
                        return Ok(Step::Call(w));
                    }
                }
                B::AabbsFreed => self.stage = B::Agents,
                B::Agents => {
                    // `0x003173f0(added, n, removed, n)`.
                    let removed_n = m.u32(self.removed.wrapping_add(4))?;
                    let removed = m.u32(self.removed)?;
                    let added_n = m.u32(self.added.wrapping_add(4))?;
                    let added = m.u32(self.added)?;
                    self.agents = Some(Agents::new(self.frame, island, added, added_n, removed, removed_n));
                    self.stage = B::Agented;
                }
                B::Agented => {
                    let Some(agents) = self.agents.as_mut() else { unreachable!("the agent pass is made before it runs") };
                    match agents.advance(m, eax)? {
                        Step::Call(w) => return Ok(Step::Call(w)),
                        Step::Done => {
                            self.agents = None;
                            m.set_u8(island.wrapping_add(I_COLLIDED), 1)?;
                            crate::havok_timer::record(m, TAG_END)?;
                            self.stage = B::RemovedFreed;
                            self.op = Some(ArrayOp::free(self.removed, 8));
                        }
                    }
                }
                B::RemovedFreed => {
                    self.stage = B::AddedFreed;
                    self.op = Some(ArrayOp::free(self.added, 8));
                }
                B::AddedFreed => return Ok(Step::Done),
            }
        }
    }

    /// `0x00317820`: the queued pairs' words into the added array after the
    /// pairs it holds, its count raised, the island's queue emptied.
    fn copy_queued(&mut self, m: &mut dyn GuestMemory) -> R<()> {
        let island = self.island;
        let queued = m.u32(island.wrapping_add(I_QUEUED_COUNT))?;
        m.set_u32(self.added.wrapping_add(4), self.grown)?;
        if (queued as i32) > 0 {
            for k in 0..queued {
                let source = m.u32(island.wrapping_add(I_QUEUED))?.wrapping_add(k.wrapping_mul(8));
                let at = self.old.wrapping_add(k).wrapping_mul(8);
                let first = m.u32(source)?;
                let data = m.u32(self.added)?;
                m.set_u32(data.wrapping_add(at), first)?;
                let second = m.u32(source.wrapping_add(4))?;
                let data = m.u32(self.added)?;
                m.set_u32(data.wrapping_add(at).wrapping_add(4), second)?;
            }
        }
        m.set_u32(island.wrapping_add(I_QUEUED_COUNT), 0)?;
        Ok(())
    }
}

// --- 0x003173f0: the agent pass ----------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum A {
    Start,
    SortedRemoved,
    ScratchMade,
    Updated,
    Freed,
    Allocated,
    Copied,
}

/// The island's agent pass, thiscall on the island, `(added, n, removed,
/// m)`: both pair lists sorted, the pair manager's update creating and
/// destroying agents through the collector, and the island's pair array
/// rebuilt from the scratch pairs.
#[derive(Clone, Debug)]
pub struct Agents {
    island: u32,
    scratch: u32,
    added: u32,
    added_n: u32,
    removed: u32,
    removed_n: u32,
    stage: A,
    /// The array operation in progress: its LIFO calls come first, the stage already set runs after.
    op: Option<ArrayOp>,
}

impl Agents {
    pub(crate) fn new(frame: u32, island: u32, added: u32, added_n: u32, removed: u32, removed_n: u32) -> Self {
        Agents { island, scratch: frame.wrapping_add(AG_SCRATCH), added, added_n, removed, removed_n, stage: A::Start, op: None }
    }

    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<Step> {
        let island = self.island;
        loop {
            if let Some(op) = self.op.as_mut() {
                match op.advance(m, eax)? {
                    Some(want) => return Ok(Step::Call(want)),
                    None => self.op = None,
                }
            }
            match self.stage {
                A::Start => {
                    if self.added_n == 0 && self.removed_n == 0 {
                        return Ok(Step::Done);
                    }
                    // `0x372b50(added, n)` and `0x372b50(removed, m)`.
                    sort_pairs(m, self.added, self.added_n)?;
                    sort_pairs(m, self.removed, self.removed_n)?;
                    self.stage = A::SortedRemoved;
                }
                A::SortedRemoved => {
                    // The scratch array for the island's pairs and the added ones.
                    let pairs = m.u32(island.wrapping_add(I_PAIR_COUNT))?;
                    self.stage = A::ScratchMade;
                    self.op = Some(ArrayOp::init(self.scratch, pairs.wrapping_add(self.added_n), 16));
                }
                A::ScratchMade => {
                    // The collector: the old pairs' cursor and end, the new
                    // pairs' cursor, the input; the manager collects into it.
                    let pairs = m.u32(island.wrapping_add(I_PAIRS))?;
                    let data = m.u32(self.scratch)?;
                    m.set_u32(island.wrapping_add(I_OLD), pairs)?;
                    let count = m.u32(island.wrapping_add(I_PAIR_COUNT))?;
                    m.set_u32(island.wrapping_add(I_OLD_END), pairs.wrapping_add(count.wrapping_shl(4)))?;
                    m.set_u32(island.wrapping_add(I_NEW), data)?;
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let source = m.u32(world.wrapping_add(W_INPUT_SOURCE))?;
                    m.set_u32(island.wrapping_add(I_INPUT), source)?;
                    let manager = m.u32(world.wrapping_add(W_MANAGER))?;
                    m.set_u32(manager.wrapping_add(M_COLLECTOR), island.wrapping_add(I_COLLECTOR))?;
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let filter = m.u32(world.wrapping_add(W_FILTER))?;
                    let filter = if filter == 0 { 0 } else { filter.wrapping_add(8) };
                    let manager = m.u32(world.wrapping_add(W_MANAGER))?;
                    self.stage = A::Updated;
                    return Ok(Step::Call(
                        Want::new(Callee::PairUpdate)
                            .ecx(manager)
                            .args(&[self.added, self.added_n, self.removed, self.removed_n, filter]),
                    ));
                }
                A::Updated => {
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let manager = m.u32(world.wrapping_add(W_MANAGER))?;
                    m.set_u32(manager.wrapping_add(M_COLLECTOR), manager.wrapping_add(M_OWN_COLLECTOR))?;
                    // The pairs the update kept after the ones it added.
                    loop {
                        let old = m.u32(island.wrapping_add(I_OLD))?;
                        let end = m.u32(island.wrapping_add(I_OLD_END))?;
                        if old >= end {
                            break;
                        }
                        let new = m.u32(island.wrapping_add(I_NEW))?;
                        for k in 0..4 {
                            let w = m.u32(old.wrapping_add(4 * k))?;
                            m.set_u32(new.wrapping_add(4 * k), w)?;
                        }
                        m.set_u32(island.wrapping_add(I_NEW), new.wrapping_add(0x10))?;
                        m.set_u32(island.wrapping_add(I_OLD), old.wrapping_add(0x10))?;
                    }
                    // The new count; the pair array regrows when it is short.
                    let data = m.u32(self.scratch)?;
                    let cursor = m.u32(island.wrapping_add(I_NEW))?;
                    let capacity = m.u32(island.wrapping_add(I_PAIR_CAPACITY))?;
                    let count = ((cursor.wrapping_sub(data) as i32) >> 4) as u32;
                    m.set_u32(self.scratch.wrapping_add(4), count)?;
                    if ((capacity & 0x7fff_ffff) as i32) >= count as i32 {
                        self.copy_back(m, count)?;
                        self.stage = A::Copied;
                        self.op = Some(ArrayOp::free(self.scratch, 16));
                        continue;
                    }
                    if (capacity as i32) < 0 {
                        // Borrowed storage stays with its owner.
                        self.stage = A::Freed;
                        continue;
                    }
                    let storage = m.u32(island.wrapping_add(I_PAIRS))?;
                    let lifo = m.u32(LIFO)?;
                    let vt = m.u32(lifo)?;
                    let target = m.u32(vt.wrapping_add(0x14))?;
                    self.stage = A::Freed;
                    return Ok(Step::Call(
                        Want::new(Callee::LifoGrow)
                            .ecx(lifo)
                            .args(&[storage, (capacity & 0x7fff_ffff).wrapping_shl(4), PAIR_CLASS])
                            .at(target),
                    ));
                }
                A::Freed => {
                    // `vt[+0x10](count * 16, 0x12)`.
                    let count = m.u32(self.scratch.wrapping_add(4))?;
                    let lifo = m.u32(LIFO)?;
                    let vt = m.u32(lifo)?;
                    let target = m.u32(vt.wrapping_add(0x10))?;
                    self.stage = A::Allocated;
                    return Ok(Step::Call(
                        Want::new(Callee::LifoTake).ecx(lifo).args(&[count.wrapping_shl(4), PAIR_CLASS]).at(target),
                    ));
                }
                A::Allocated => {
                    m.set_u32(island.wrapping_add(I_PAIRS), eax)?;
                    let count = m.u32(self.scratch.wrapping_add(4))?;
                    m.set_u32(island.wrapping_add(I_PAIR_CAPACITY), count)?;
                    self.copy_back(m, count)?;
                    self.stage = A::Copied;
                    self.op = Some(ArrayOp::free(self.scratch, 16));
                }
                A::Copied => return Ok(Step::Done),
            }
        }
    }

    /// `0x00317580`: the scratch pairs into the island's array, the count
    /// into the island.
    fn copy_back(&mut self, m: &mut dyn GuestMemory, count: u32) -> R<()> {
        let island = self.island;
        let pairs = m.u32(island.wrapping_add(I_PAIRS))?;
        m.set_u32(island.wrapping_add(I_PAIR_COUNT), count)?;
        if (count as i32) > 0 {
            let data = m.u32(self.scratch)?;
            for i in 0..count {
                let (from, to) = (data.wrapping_add(i.wrapping_mul(0x10)), pairs.wrapping_add(i.wrapping_mul(0x10)));
                for k in 0..4 {
                    let w = m.u32(from.wrapping_add(4 * k))?;
                    m.set_u32(to.wrapping_add(4 * k), w)?;
                }
            }
        }
        Ok(())
    }
}

// --- 0x00317950 and 0x00317c00: the pair passes -------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum P {
    Start,
    Inited,
    Top,
    /// The plain pass keeps the collidables in esi/edi across the call.
    PlainCollided { a: u32, b: u32 },
    /// The adaptive pass's near collide returned.
    NearCollided,
    /// The adaptive pass's far collide returned.
    FarCollided,
    /// The near pass begins a sub-step.
    Substep,
    /// The current time sample's agent dispatch has completed.
    Retry(substep::Search),
    /// The earliest-point scan returned.
    Earliest,
    Process,
    Refresh { manager: u32, a: u32, b: u32 },
    Next,
    Free,
    Finish,
}

/// `0x003163c0(&points)`, `eax` the slot holding the point array's address: the smallest time (the
/// word at `+0x0c` of each 48-byte point, first to last, a point replacing the least so far only
/// when the least is above it, ordered) from `[0x00414fb4]`, as a binary32. Retail returns it in
/// `st(0)`, a binary32 widened, so the pass compares binary64 operands exactly.
pub(crate) fn earliest(m: &dyn GuestMemory, handle: u32) -> R<u32> {
    let array = m.u32(handle)?;
    let count = m.u32(array.wrapping_add(4))?;
    let mut least = m.u32(EARLIEST_START)?;
    if (count as i32) > 0 {
        let data = m.u32(array)?;
        for i in 0..count {
            let time = m.u32(data.wrapping_add(i.wrapping_mul(48)).wrapping_add(0xc))?;
            if f64::from(f32::from_bits(least)) > f64::from(f32::from_bits(time)) {
                least = time;
            }
        }
    }
    Ok(least)
}

/// The least time before any point: the constant `0x003163c0` loads first.
const EARLIEST_START: u32 = 0x0041_4fb4;

/// An impulse may wake another island. The shell runs its activation
/// walk and resumes the in-flight contact before continuing the pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairStep {
    Call(Want),
    Activate { world: u32, island: u32 },
    Done,
}

/// An island's pair pass, thiscall on the island, `(input)`: per pair with
/// an agent, the point array emptied, the agent's collide and then its
/// manager's process. The adaptive pass (`0x00317950`) also steers the
/// pair's step state by the points' times of impact.
#[derive(Clone, Debug)]
pub struct Pairs {
    dispatch: Dispatch,
    refresh: Option<process::Refresh>,
    pending: Option<Want>,
    island: u32,
    input: u32,
    adaptive: bool,
    /// The slot holding the point array's address: the `&points` the
    /// agent virtuals take.
    handle: u32,
    points: u32,
    stage: P,
    left: u32,
    pair: u32,
    /// The pair's time of impact word (a float), then the earlier term.
    toi: u32,
    /// The state one lower, kept for the earliest-point test.
    lower: u32,
    /// The array operation in progress: its LIFO calls come first, the stage already set runs after.
    op: Option<ArrayOp>,
}

impl Pairs {
    pub fn new(block: u32, island: u32, input: u32, adaptive: bool) -> Self {
        let frame = frame(block);
        Pairs {
            dispatch: Dispatch::new(block),
            refresh: None,
            pending: None,
            island,
            input,
            adaptive,
            handle: frame.wrapping_add(PAIR_HANDLE),
            points: frame.wrapping_add(PAIR_POINTS),
            stage: P::Start,
            left: 0,
            pair: 0,
            toi: 0,
            lower: 0,
            op: None,
        }
    }

    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> R<PairStep> {
        let island = self.island;
        loop {
            if let Some(op) = self.op.as_mut() {
                match op.advance(m, eax)? {
                    Some(want) => return Ok(PairStep::Call(want)),
                    None => self.op = None,
                }
            }
            if let Some(call) = self.pending.take() {
                return Ok(PairStep::Call(call));
            }
            self.dispatch.complete(m, self.handle, eax)?;
            if let Some(call) = self.dispatch.advance(m, self.input, self.handle)? {
                return Ok(PairStep::Call(call));
            }
            match self.stage {
                P::Start => {
                    crate::havok_timer::record(m, TAG_PAIRS)?;
                    self.stage = P::Inited;
                    // `0x317060(points, 0x40)`: 48 bytes a point.
                    self.op = Some(ArrayOp::init(self.points, 0x40, 48));
                }
                P::Inited => {
                    let pairs = m.u32(island.wrapping_add(I_PAIRS))?;
                    let count = m.u32(island.wrapping_add(I_PAIR_COUNT))?;
                    m.set_u32(self.handle, self.points)?;
                    if (count as i32) <= 0 {
                        self.stage = P::Free;
                        continue;
                    }
                    self.pair = pairs;
                    self.left = count;
                    self.stage = P::Top;
                }
                P::Top => {
                    let agent = m.u32(self.pair.wrapping_add(8))?;
                    if agent == 0 {
                        self.stage = P::Next;
                        continue;
                    }
                    let array = m.u32(self.handle)?;
                    m.set_u32(array.wrapping_add(4), 0)?;
                    if !self.adaptive {
                        let (a, b) = self.collide(m, agent)?;
                        self.stage = P::PlainCollided { a, b };
                        continue;
                    }
                    let state = m.u32(self.pair.wrapping_add(0xc))?;
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    if (state as i32) < 0 {
                        // The far pass: time of impact -1000.
                        let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                        m.set_u32(input.wrapping_add(0xc), 2)?;
                        let world = m.u32(island.wrapping_add(I_WORLD))?;
                        let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                        m.set_u32(input.wrapping_add(0x10), FAR_TOI)?;
                        self.stage = P::FarCollided;
                    } else {
                        let step = m.u32(world.wrapping_add(W_TOI_STEP))?;
                        let base = m.u32(world.wrapping_add(W_TOI_BASE))?;
                        self.toi = time_of_impact(state, step, base);
                        let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                        m.set_u32(input.wrapping_add(0xc), 2)?;
                        let world = m.u32(island.wrapping_add(I_WORLD))?;
                        let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                        m.set_u32(input.wrapping_add(0x10), self.toi)?;
                        self.stage = P::NearCollided;
                    }
                    self.collide(m, agent)?;
                }
                P::PlainCollided { a, b } => {
                    // The process call only when a point came back.
                    let array = m.u32(self.handle)?;
                    self.stage = if m.u32(array.wrapping_add(4))? == 0 {
                        P::Next
                    } else {
                        let agent = m.u32(self.pair.wrapping_add(8))?;
                        P::Refresh { manager: m.u32(agent.wrapping_add(8))?, a, b }
                    };
                }
                P::NearCollided => {
                    // `0x00317a41`: with the input's `+0x0c` still set and no
                    // point nearer than the time of impact, a pair with a
                    // state counts one down when the earliest point is past
                    // the previous step's time; with a point nearer (or the
                    // flag cleared) the state counts up and the pair queues a
                    // sub-step.
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                    let flag = m.u32(input.wrapping_add(0xc))?;
                    if flag == 0 || self.any_below(m, self.toi)? {
                        self.stage = P::Substep;
                        continue;
                    }
                    let state = m.u32(self.pair.wrapping_add(0xc))?;
                    if (state as i32) <= 0 {
                        self.stage = P::Process;
                        continue;
                    }
                    self.lower = state.wrapping_sub(1);
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let step = m.u32(world.wrapping_add(W_TOI_STEP))?;
                    let base = m.u32(world.wrapping_add(W_TOI_BASE))?;
                    self.toi = time_of_impact(self.lower, step, base);
                    self.stage = P::Earliest;
                }
                P::Substep => {
                    // The state counts up; `0x00316460(input, pair, &points,
                    // toi + [W+0x248])`.
                    let state = m.u32(self.pair.wrapping_add(0xc))?.wrapping_add(1);
                    m.set_u32(self.pair.wrapping_add(0xc), state)?;
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let step = m.u32(world.wrapping_add(W_TOI_STEP))?;
                    let mut x = X87::new(X87_CONTROL);
                    self.toi = narrow(op(x.add(wide(self.toi), wide(step)), "the sub-step's time of impact"));
                    self.start_search(m)?;
                }
                P::FarCollided => {
                    // A state of -2 with no point under the limit settles at 0.
                    self.stage = P::Process;
                    let state = m.u32(self.pair.wrapping_add(0xc))?;
                    if state != 0xffff_fffe {
                        continue;
                    }
                    let world = m.u32(island.wrapping_add(I_WORLD))?;
                    let input = m.u32(world.wrapping_add(W_COLLIDE_INPUT))?;
                    if m.u32(input.wrapping_add(0xc))? == 0 {
                        continue;
                    }
                    let limit = m.u32(FAR_LIMIT)?;
                    if self.any_below(m, limit)? {
                        continue;
                    }
                    m.set_u32(self.pair.wrapping_add(0xc), 0)?;
                }
                P::Retry(search) => self.resume_search(m, search)?,
                P::Earliest => {
                    // `0x3163c0(&points)`, then `fcomp [toi]` of its result: above it, the state steps down.
                    let earliest = earliest(m, self.handle)?;
                    if f64::from(f32::from_bits(earliest)) > f64::from(f32::from_bits(self.toi)) {
                        m.set_u32(self.pair.wrapping_add(0xc), self.lower)?;
                    }
                    self.stage = P::Process;
                }
                P::Process => {
                    // The agent's manager `vt[+0x0c](a, b, input, &points)`.
                    let a = m.u32(self.pair)?.wrapping_sub(0x10);
                    let b = m.u32(self.pair.wrapping_add(4))?.wrapping_sub(0x10);
                    let agent = m.u32(self.pair.wrapping_add(8))?;
                    let manager = m.u32(agent.wrapping_add(8))?;
                    self.stage = P::Refresh { manager, a, b };
                }
                P::Refresh { manager, a, b } => {
                    // Five words for a listener's event follow the collector in this frame.
                    let event = self.points.wrapping_add(0x20);
                    match crate::havok_agent::process_points(m, &mut self.refresh, manager, a, b, self.handle, event)? {
                        process::Action::Done => {
                            self.refresh = None;
                            self.stage = P::Next;
                        }
                        process::Action::Activate { world, island } => return Ok(PairStep::Activate { world, island }),
                        process::Action::Destroy { target, body } => {
                            return Ok(PairStep::Call(Want::new(Callee::Destroy).ecx(body).args(&[1]).at(target)));
                        }
                        process::Action::Listener { target, listener, event } => {
                            return Ok(PairStep::Call(Want::new(Callee::Listener).ecx(listener).args(&[event]).at(target)));
                        }
                    }
                }
                P::Next => {
                    self.pair = self.pair.wrapping_add(0x10);
                    self.left = self.left.wrapping_sub(1);
                    self.stage = if self.left != 0 { P::Top } else { P::Free };
                }
                P::Free => {
                    self.stage = P::Finish;
                    self.op = Some(ArrayOp::free(self.points, 48));
                }
                P::Finish => {
                    crate::havok_timer::record(m, TAG_PAIRS_END)?;
                    return Ok(PairStep::Done);
                }
            }
        }
    }

    /// The agent's `vt[+0x10](a, b, input, &points)`.
    fn collide(&mut self, m: &dyn GuestMemory, agent: u32) -> R<(u32, u32)> {
        let a = m.u32(self.pair)?.wrapping_sub(0x10);
        let b = m.u32(self.pair.wrapping_add(4))?.wrapping_sub(0x10);
        self.dispatch.begin(agent, a, b);
        Ok((a, b))
    }

    pub(super) fn has_sibling_work(&self) -> bool {
        self.dispatch.has_work()
    }

    /// Group only calls through the agent slot. A new sphere contact
    /// leaves the group and takes the manager's own call boundary.
    pub(super) fn next_sibling(&mut self, m: &mut dyn GuestMemory) -> R<Option<Want>> {
        match self.dispatch.advance(m, self.input, self.handle)? {
            Some(call) if call.callee != Callee::AgentCollide => {
                self.pending = Some(call);
                Ok(None)
            }
            next => Ok(next),
        }
    }

    /// Whether any collected point's time (`+0x0c` of the 48-byte point) is
    /// below `bound`, ordered.
    fn any_below(&self, m: &dyn GuestMemory, bound: u32) -> R<bool> {
        let array = m.u32(self.handle)?;
        let count = m.u32(array.wrapping_add(4))?;
        if (count as i32) <= 0 {
            return Ok(false);
        }
        let data = m.u32(array)?;
        for i in 0..count {
            let point = m.u32(data.wrapping_add(i.wrapping_mul(0x30)).wrapping_add(0xc))?;
            if below(point, bound) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
