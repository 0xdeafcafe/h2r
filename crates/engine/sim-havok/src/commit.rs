//! The contact commit: the contact manager's add (`0x00318c10`, vtable
//! `0x00415074` slot 1), which the add-point call `0x00302c70` makes for a
//! point no slot matches (docs/engine/sim-havok/havok-convex.md, "The contact
//! commit").
//!
//! - [`head`]: the call up to its listener walk. The constraint's point
//!   and property (`0x0031be80`, the island's sizes `0x00315f60`, the ID
//!   map `0x0031be20`), both bodies' point velocities (`0x003198b0`), the
//!   separating speed, friction and restitution, and the event on the
//!   frame. A first point's world add goes through [`Calls::world_add`].
//! - [`Commit`]: the whole call as a walk that stops at each guest call it
//!   does not answer ([`Step`]). A first point's world add (`0x0030d2b0`,
//!   [`WorldAdd`]) with its island's activation (`0x0030ccd0`,
//!   [`Activation`]) and both listener walks, the world's contact listener
//!   walk (`0x00318320`) and each body's (`0x00315d20`), a rejected
//!   contact's removal, then the impulse seed. Contact listeners and the
//!   removal go through [`Calls`] when it answers them; the activation and
//!   constraint listeners are always guest calls ([`Callout`]). A contact
//!   listener or the removal answered in Rust may itself stop at a guest
//!   call it does not port ([`Calls::listener_resumable`],
//!   [`Calls::remove_resumable`], [`Step::Guest`]): the walk resumes it
//!   after the guest's call by replaying it ([`Resume`]).
//! - [`add`]: [`Commit`] on one journal, a guest call a decline.
//!
//! The array growth (`0x002d9160`, `0x002d91d0`) runs the memory system's
//! dispatcher on the journal, the overflow pool included ([`grow_array`]).
//!
//! Exact: SSE under the entry's MXCSR, the x87 under its control word,
//! memory read and written in the guest's order. A float the x87 code
//! loads must be finite.
use crate::fp::Exact;
use crate::jacobian::{Fpu, Fx, Sse, put_vector, shuf, vector};
use crate::layout;
use crate::mem::{self, Journal, System};
use crate::solver::{finite, load};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use x87::{F80, Mode};

/// The manager's add.
pub const ADD: u32 = 0x0031_8c10;
/// The world's contact listener walk, cdecl `(world, event)`.
pub const WORLD_WALK: u32 = 0x0031_8320;
/// A body's contact listener walk, cdecl `(entity, event)`.
pub const ENTITY_WALK: u32 = 0x0031_5d20;
/// The return site of [`ADD`]'s call to [`WORLD_WALK`].
pub const WALK_SITE: u32 = 0x0031_8d9b;
/// The world add a constraint's first point makes, thiscall on the world.
pub const WORLD_ADD: u32 = 0x0030_d2b0;
/// Every motion class's `vt[+0x58]`: the velocity at a point.
pub const POINT_VELOCITY: u32 = 0x0031_98b0;
/// The island's `vt[+0x08]`: a constraint's solver sizes added.
pub const ISLAND_SIZES: u32 = 0x0031_5f60;
/// The contact constraint's vtable: `vt[+0x28]` (`0x0031bd90`) is its
/// solver sizes.
pub const CONSTRAINT_VTABLE: u32 = 0x0041_53c8;
/// More properties than this and the manager refuses the point.
pub const MAX_PROPERTIES: i32 = 250;

/// `1e-10`-ish: keeps the effective mass finite.
const EPSILON: u32 = 0x0041_5068;
const ONE: u32 = 0x0045_dbc0;
/// `1.3`: the approach speed's scale in property `+0x04`.
const APPROACH: u32 = 0x0045_dff0;
/// `0.2`: the impulse seed's scale.
const SEED: u32 = 0x0045_dc5c;

/// The manager: its world, its constraint, the property count.
pub mod manager {
    pub const WORLD: u32 = 0x08;
    pub const CONSTRAINT: u32 = 0x10;
    pub const PROPERTIES: u32 = 0xa4;
}

/// The contact constraint ([`manager::CONSTRAINT`]).
pub mod constraint {
    pub const ISLAND: u32 = 0x14;
    pub const ID_MAP: u32 = 0x20;
    pub const FLAGS: u32 = 0x50;
    pub const POINTS: u32 = 0x34;
    pub const PROPERTIES: u32 = 0x90;
    pub const POINT_BYTES: u32 = 0x20;
    pub const PROPERTY_BYTES: u32 = 0x1c;
}

/// A collidable's parent (`+0x0c`) and, at the root, its entity (`+0x20`).
pub const COLLIDABLE_PARENT: u32 = 0x0c;
pub const COLLIDABLE_ENTITY: u32 = 0x20;
/// An entity's motion (`+0x3c`), friction (`+0x4c`), restitution
/// (`+0x50`), listeners (`+0x60`, count `+0x64`).
pub mod entity {
    pub const MOTION: u32 = 0x3c;
    pub const FRICTION: u32 = 0x4c;
    pub const RESTITUTION: u32 = 0x50;
    pub const LISTENERS: u32 = 0x60;
}
/// The world's contact listeners (`+0xb4`, count `+0xb8`).
pub const WORLD_LISTENERS: u32 = 0xb4;
/// The step input's restitution scale.
pub const INPUT_RESTITUTION: u32 = 0x30;

/// The event the listeners get, on the frame at `F + 0x5c`.
pub mod event {
    pub const AT: u32 = 0x5c;
    pub const MANAGER: u32 = 0x04;
    pub const A: u32 = 0x08;
    pub const B: u32 = 0x0c;
    /// The entity whose listeners run, `0` for the world's.
    pub const OWNER: u32 = 0x10;
    pub const POINT: u32 = 0x14;
    pub const PROPERTY: u32 = 0x18;
    pub const SPEED: u32 = 0x1c;
    /// `1`: a listener rejects the contact.
    pub const REJECT: u32 = 0x20;
}

/// Why a commit is not answered in Rust. Each is counted ([`fallbacks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word the call reads is unmapped or unaligned, a vector is not
    /// 16-byte aligned, a store is not plain writable memory, or a
    /// collidable chain or listener array is longer than the game builds.
    /// Not on valid state.
    Memory,
    /// The constraint holds more than [`MAX_PROPERTIES`] properties: the
    /// head arm's count for the entry's own exit (`eax | 0xffff`), which
    /// [`head`] and [`Commit`] answer as [`Committed::Full`].
    Full,
    /// A guest call on one journal: a constraint class whose sizes are not
    /// in [`CLASS_SIZES`], a listener [`add`] or [`world_add`] would call
    /// (activation, constraint, or a contact listener [`Calls`] does not
    /// answer), or a callee of Halo's contact callback that
    /// `halo::calls::Halo` does not transcribe.
    First,
    /// The memory system's dispatcher is not the one transcribed, every
    /// pool answers null, or the overflow pool is not built yet.
    Grow,
    /// A motion's `vt[+0x58]` is not [`POINT_VELOCITY`]. Every motion
    /// class in the image has it: not on valid state.
    Motion,
    /// The island's `vt[+0x08]` is not [`ISLAND_SIZES`]. The image has one
    /// island class: not on valid state.
    Island,
    /// An unmasked float exception, an x87 stack not empty at the entry,
    /// or a non-finite float the x87 code would load (a NaN or infinite
    /// friction, restitution, distance or mass in the guest's data).
    Float,
    /// The guest answered an audited call whose listener walk was not
    /// reached, so it went uncompared.
    Unobserved,
}

impl Fallback {
    pub const ALL: [Fallback; 8] =
        [Self::Memory, Self::Full, Self::First, Self::Grow, Self::Motion, Self::Island, Self::Float, Self::Unobserved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Full => "full",
            Self::First => "first",
            Self::Grow => "grow",
            Self::Motion => "motion",
            Self::Island => "island",
            Self::Float => "float",
            Self::Unobserved => "unobserved",
        }
    }
}

static FALLBACKS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// Count a commit sent to the guest.
pub fn count(reason: Fallback) {
    FALLBACKS[reason as usize].fetch_add(1, Ordering::Relaxed);
}

/// The commit's declines since start, by reason, in [`Fallback::ALL`] order.
pub fn fallbacks() -> [(&'static str, u64); 8] {
    Fallback::ALL.map(|f| (f.name(), FALLBACKS[f as usize].load(Ordering::Relaxed)))
}

/// The memory system's two slots `0x002d9160` and `0x002d91d0` call
/// (`[[0x00480118]]` `+0x10` and `+0x14`) and the bodies transcribed.
const DISPATCH_ALLOCATE: u32 = 0x0014_72c0;
const DISPATCH_FREE: u32 = 0x0014_7320;

/// `0x001472c0`, class `0x12`: mode 1 is the directory pool alone;
/// otherwise the class pool, then the borrowed directory pool, then the
/// overflow pool `0x00146e30` returns (`[0x004798a0]`, a directory pool).
/// `None`: every pool answered null, the overflow pool is not built yet
/// (`0x00146e30` builds it from the kernel's allocator), or a pool's
/// vtable is not the one transcribed.
fn allocate(j: &mut Journal, size: u32) -> Option<u32> {
    let sys = System::read(j)?;
    let block = if sys.mode == 1 {
        mem::directory_allocate(j, sys.directory, size)?
    } else {
        match mem::class_allocate(j, sys.classes, size)? {
            0 => match mem::directory_allocate(j, sys.borrowed, size)? {
                0 => {
                    let overflow = j.get(layout::OVERFLOW_POOL)?;
                    if overflow == 0 {
                        return None;
                    }
                    mem::directory_allocate(j, overflow, size)?
                }
                block => block,
            },
            block => block,
        }
    };
    (block != 0).then_some(block)
}

/// `0x00147320`: the pool whose range holds `ptr` takes it back (signed
/// compares): the class pool, the directory pool, the borrowed one, and
/// past every range the overflow pool.
fn release(j: &mut Journal, ptr: u32, size: u32) -> Option<()> {
    if ptr == 0 {
        return Some(());
    }
    let sys = System::read(j)?;
    let at = ptr as i32;
    let classes = sys.classes as i32;
    if classes.wrapping_add(layout::CLASS_PAGES as i32) <= at && at <= classes.wrapping_add(layout::CLASS_PAGE_COUNT as i32) {
        return mem::class_free(j, sys.classes, ptr, size);
    }
    let directory = sys.directory as i32;
    if directory.wrapping_add(0x30) <= at && at <= directory.wrapping_add(0x15030) {
        return mem::directory_free(j, sys.directory, ptr).map(|_| ());
    }
    let base = j.get(sys.borrowed.wrapping_add(layout::DIR_BASE))? as i32;
    let bytes = j.get(sys.borrowed.wrapping_add(layout::DIR_BYTES))? as i32;
    if base <= at && at <= base.wrapping_add(bytes) {
        return mem::directory_free(j, sys.borrowed, ptr).map(|_| ());
    }
    let overflow = j.get(layout::OVERFLOW_POOL)?;
    if overflow == 0 {
        return None;
    }
    mem::directory_free(j, overflow, ptr).map(|_| ())
}

/// `rep movsd` then `rep movsb` (`0x002d8db0`), forward.
fn copy(j: &mut Journal, from: u32, to: u32, bytes: u32) -> Option<()> {
    let words = bytes / 4;
    for i in 0..words {
        let w = j.get(from.wrapping_add(4 * i))?;
        j.put(to.wrapping_add(4 * i), w)?;
    }
    for i in 4 * words..bytes {
        let b = j.byte(from.wrapping_add(i))?;
        j.put_byte(to.wrapping_add(i), b)?;
    }
    Some(())
}

fn grow(j: &mut Journal, array: u32, capacity: Option<u32>, bytes: u32) -> Option<()> {
    let h = crate::array::Header { data: j.get(array)?, count: j.get(array.wrapping_add(4))?, capacity: j.get(array.wrapping_add(8))? };
    let g = match capacity {
        Some(capacity) => h.reserve(capacity, bytes),
        None => h.grow(bytes),
    };
    let table = j.get(j.get(layout::MEMORY_SYSTEM)?)?;
    if j.get(table.wrapping_add(0x10))? != DISPATCH_ALLOCATE || j.get(table.wrapping_add(0x14))? != DISPATCH_FREE {
        return None;
    }
    let block = allocate(j, g.allocate)?;
    copy(j, h.data, block, g.copy)?;
    if let Some((old, size)) = g.free {
        release(j, old, size)?;
    }
    j.put(array, block)?;
    j.put(array.wrapping_add(8), g.capacity)
}

/// `0x002d9160` (`capacity` given) and `0x002d91d0` (twice the count, one
/// when empty) on the journal: allocate, copy the count's elements, free
/// the old block when the array owns it, then the data and capacity.
/// [`Fallback::Grow`] when the memory system's dispatcher is not the one
/// transcribed, every pool answers null, or the overflow pool is not
/// built yet.
pub fn grow_array(j: &mut Journal, array: u32, capacity: Option<u32>, bytes: u32) -> Result<(), Fallback> {
    grow(j, array, capacity, bytes).ok_or(Fallback::Grow)
}

/// A constraint's `vt[+0x28]`, its solver sizes: the contact constraint's
/// `0x0031bd90` ([`contact_sizes`]), or one of the two Halo classes that
/// wrap it and add rows to `s[2]`: the event constraint's `0x00315720`
/// (`+0x88`) and the scaled one's `0x003155f0` (`+0x28`).
pub const CLASS_SIZES: [(u32, u32); 3] = [(0x0031_bd90, 0), (0x0031_5720, 0x88), (0x0031_55f0, 0x28)];

/// The rows a constraint's class adds to [`contact_sizes`]: [`Fallback::First`]
/// for a class whose sizes are not in [`CLASS_SIZES`].
fn class_rows(j: &Journal, k: u32) -> Result<u32, Fallback> {
    let sizes = j.get(k).and_then(|vt| j.get(vt.wrapping_add(0x28))).ok_or(Fallback::First)?;
    CLASS_SIZES.iter().find(|c| c.0 == sizes).map(|c| c.1).ok_or(Fallback::First)
}

/// `0x0031bd90`: the contact constraint's solver sizes for `n` properties,
/// the four words `0x00315f60` adds to its island.
pub(crate) fn contact_sizes(n: u32) -> [u32; 4] {
    let (row, more, words, rest) =
        (n.wrapping_mul(0x30).wrapping_add(0x80), n.wrapping_add(2).wrapping_mul(0x30), n.wrapping_mul(4).wrapping_add(0x2c), n.wrapping_add(2));
    if (n as i32) < 2 {
        [row, more, words, rest]
    } else {
        [row, more.wrapping_add(0x20), words.wrapping_add(4), rest.wrapping_add(1)]
    }
}

/// `0x002d9160` called as `0x0030d160` and `0x0030d390` call it: the new
/// capacity for one more element is the larger of twice the capacity and
/// the count wanted, signed.
fn grown_capacity(capacity: u32, want: u32) -> u32 {
    if (want as i32) < (capacity.wrapping_add(capacity) as i32) { capacity.wrapping_add(capacity) } else { want }
}

/// `0x00316cf0`, thiscall on the island, `(constraint)`, `ret 4`: the
/// constraint appended to the island's constraint array (`+0x58`), its
/// class's sizes (`rows` from [`class_rows`]) added to the island, its
/// reference count and island set.
fn island_add(j: &mut Journal, island: u32, k: u32, rows: u32) -> Result<(), Fallback> {
    let array = island.wrapping_add(0x58);
    let capacity = word(j, island.wrapping_add(0x60))? & 0x7fff_ffff;
    if word(j, island.wrapping_add(0x5c))? == capacity {
        grow_array(j, array, None, 4)?;
    }
    let count = word(j, array.wrapping_add(4))?;
    let data = word(j, array)?;
    put_word(j, data.wrapping_add(count.wrapping_mul(4)), k)?;
    let count = word(j, array.wrapping_add(4))?.wrapping_add(1);
    put_word(j, array.wrapping_add(4), count)?;
    let n = word(j, k.wrapping_add(constraint::PROPERTIES + 4))?;
    let mut sizes = contact_sizes(n);
    sizes[2] = sizes[2].wrapping_add(rows);
    island_sizes(j, island, sizes)?;
    let references = half(j, k.wrapping_add(6))?.wrapping_add(1);
    put_half(j, k.wrapping_add(6), references)?;
    put_word(j, k.wrapping_add(0x14), island)
}

/// `0x0030d160`, thiscall on the world, `(a, b)`, `ret 8`: the two
/// bodies appended as a pair to the world's merge queue (`+0x20`).
fn queue_merge(j: &mut Journal, world: u32, a: u32, b: u32) -> Result<(), Fallback> {
    let array = world.wrapping_add(0x20);
    let want = word(j, world.wrapping_add(0x24))?.wrapping_add(1);
    let capacity = word(j, world.wrapping_add(0x28))? & 0x7fff_ffff;
    if (capacity as i32) < (want as i32) {
        grow_array(j, array, Some(grown_capacity(capacity, want)), 8)?;
    }
    put_word(j, array.wrapping_add(4), want)?;
    let count = word(j, world.wrapping_add(0x24))?;
    let data = word(j, array)?;
    put_word(j, data.wrapping_add(count.wrapping_mul(8)).wrapping_sub(8), a)?;
    let data = word(j, array)?;
    let count = word(j, world.wrapping_add(0x24))?;
    put_word(j, data.wrapping_add(count.wrapping_mul(8)).wrapping_sub(4), b)
}

/// A listener walk longer than this is not one the game builds.
const MAX_LISTENERS: u32 = 1 << 16;

/// One listener array walked the way `0x00318240`, `0x00318320`,
/// `0x00315d20` and `0x00318540` walk theirs: the count read once, each
/// entry from the last to the first, a null one skipped, then
/// [`Listeners::compact`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listeners {
    /// The array's header: the data, then the count.
    array: u32,
    next: i32,
}

impl Listeners {
    fn begin(j: &Journal, array: u32) -> Result<Self, Fallback> {
        let count = word(j, array.wrapping_add(4))?;
        if count as i32 > MAX_LISTENERS as i32 {
            return Err(Fallback::Memory);
        }
        Ok(Self { array, next: (count as i32).wrapping_sub(1) })
    }

    /// The next listener that is not null, or `None` at the end.
    fn next(&mut self, j: &Journal) -> Result<Option<u32>, Fallback> {
        while self.next >= 0 {
            let data = word(j, self.array)?;
            let listener = word(j, data.wrapping_add(4 * self.next as u32))?;
            self.next -= 1;
            if listener != 0 {
                return Ok(Some(listener));
            }
        }
        Ok(None)
    }

    /// The null entries removed from the last to the first, the later
    /// ones moved down one each time.
    fn compact(&self, j: &mut Journal) -> Result<(), Fallback> {
        let data = self.array;
        let size = data.wrapping_add(4);
        let count = word(j, size)?;
        if count as i32 > MAX_LISTENERS as i32 {
            return Err(Fallback::Memory);
        }
        let mut i = (count as i32).wrapping_sub(1);
        while i >= 0 {
            if word(j, word(j, data)?.wrapping_add(4 * i as u32))? == 0 {
                let left = word(j, size)?.wrapping_sub(1);
                put_word(j, size, left)?;
                let mut at = i;
                if at < left as i32 {
                    loop {
                        let base = word(j, data)?;
                        let next = word(j, base.wrapping_add(4 * at as u32 + 4))?;
                        put_word(j, base.wrapping_add(4 * at as u32), next)?;
                        at += 1;
                        if at >= word(j, size)? as i32 {
                            break;
                        }
                    }
                }
            }
            i -= 1;
        }
        Ok(())
    }
}

/// A guest call the commit makes and resumes after: thiscall `target` on
/// `this` with one stack argument, `ret 4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Callout {
    /// The function: `vt[slot]` of `this`.
    pub target: u32,
    /// ecx.
    pub this: u32,
    pub arg: u32,
    /// esp at the entry: the return address at `esp`, `arg` at `esp + 4`.
    pub esp: u32,
    /// The return address, in the walk that makes the call.
    pub ret: u32,
}

impl Callout {
    fn new(j: &Journal, this: u32, slot: u32, arg: u32, esp: u32, ret: u32) -> Result<Self, Fallback> {
        let target = word(j, word(j, this)?.wrapping_add(slot))?;
        Ok(Self { target, this, arg, esp, ret })
    }

    /// The argument and the return address on the guest's stack, as the
    /// call leaves them.
    fn push(&self, j: &mut Journal) -> Result<(), Fallback> {
        put_word(j, self.esp.wrapping_add(4), self.arg)?;
        put_word(j, self.esp, self.ret)
    }
}

/// The return sites of the listener calls in `0x00318540` (the world's
/// `vt[+0x04]`, a body's `vt[+0x08]`), `0x00318240` (`vt[+0x08]`),
/// `0x00318320` and `0x00315d20` (`vt[+0x00]`), and of the commit's call
/// to the manager's removal `vt[+0x08]`.
pub mod site {
    pub const ACTIVATION_WORLD: u32 = 0x0031_8562;
    pub const ACTIVATION_BODY: u32 = 0x0031_85d5;
    pub const CONSTRAINT: u32 = 0x0031_8261;
    pub const CONTACT_WORLD: u32 = 0x0031_8352;
    pub const CONTACT_BODY: u32 = 0x0031_5d43;
    pub const REMOVE: u32 = 0x0031_8de5;
}

/// `0x0030ccd0`, thiscall on the world, `(island)`, `ret 4`, as a walk
/// that stops at each listener it calls: the island moved from the
/// inactive list (`+0x14`, count `+0x18`) to the active one (`+0x08`,
/// count `+0x0c`), flagged active, its two timers cleared; then
/// `0x00318540`: the world's activation listeners (`+0x78`, count
/// `+0x7c`, `vt[+0x04](island)`), then each body's of the island (`+0x3c`,
/// count `+0x40` read after each body; `+0x70`, count `+0x74`,
/// `vt[+0x08](body)`), each list compacted after its calls; then the
/// island's `+0x30` byte cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    island: u32,
    /// esp at `0x00318540`'s entry.
    walk_esp: u32,
    /// `None` the world's listeners, `Some(i)` the island's body `i`.
    body: Option<u32>,
    list: Listeners,
}

impl Activation {
    /// `0x0030ccd0` up to its walk, `esp` at its entry.
    pub fn begin(j: &mut Journal, world: u32, island: u32, esp: u32) -> Result<Self, Fallback> {
        let array = world.wrapping_add(8);
        let capacity = word(j, world.wrapping_add(0x10))? & 0x7fff_ffff;
        if word(j, world.wrapping_add(0x0c))? == capacity {
            grow_array(j, array, None, 4)?;
        }
        let count = word(j, array.wrapping_add(4))?;
        let data = word(j, array)?;
        put_word(j, data.wrapping_add(count.wrapping_mul(4)), island)?;
        let count = word(j, array.wrapping_add(4))?.wrapping_add(1);
        put_word(j, array.wrapping_add(4), count)?;
        let inactive = word(j, world.wrapping_add(0x14))?;
        let last = word(j, world.wrapping_add(0x18))?;
        let moved = word(j, inactive.wrapping_add(last.wrapping_mul(4)).wrapping_sub(4))?;
        let slot = word(j, island.wrapping_add(0x24))?;
        put_word(j, inactive.wrapping_add(slot.wrapping_mul(4)), moved)?;
        let inactive = word(j, world.wrapping_add(0x14))?;
        let slot = word(j, island.wrapping_add(0x24))?;
        let moved = word(j, inactive.wrapping_add(slot.wrapping_mul(4)))?;
        put_word(j, moved.wrapping_add(0x24), slot)?;
        let last = word(j, world.wrapping_add(0x18))?.wrapping_sub(1);
        put_word(j, world.wrapping_add(0x18), last)?;
        let active = word(j, world.wrapping_add(0x0c))?.wrapping_sub(1);
        put_word(j, island.wrapping_add(0x24), active)?;
        put_byte(j, island.wrapping_add(0x29), 1)?;
        put_word(j, island.wrapping_add(0x34), 0)?;
        put_word(j, island.wrapping_add(0x38), 0)?;
        // Three pushes, the two arguments and the return address.
        let walk_esp = esp.wrapping_sub(24);
        Ok(Self { island, walk_esp, body: None, list: Listeners::begin(j, world.wrapping_add(0x78))? })
    }

    /// The walk to its next listener, which the caller runs in the guest
    /// before advancing again, or `None` at the end (the island's byte
    /// cleared).
    pub fn advance(&mut self, j: &mut Journal) -> Result<Option<Callout>, Fallback> {
        // Four pushes, the argument and the return address.
        let esp = self.walk_esp.wrapping_sub(24);
        let island = self.island;
        loop {
            if let Some(listener) = self.list.next(j)? {
                return match self.body {
                    None => Callout::new(j, listener, 4, island, esp, site::ACTIVATION_WORLD).map(Some),
                    Some(i) => {
                        let body = word(j, word(j, island.wrapping_add(0x3c))?.wrapping_add(4 * i))?;
                        Callout::new(j, listener, 8, body, esp, site::ACTIVATION_BODY).map(Some)
                    }
                };
            }
            self.list.compact(j)?;
            let i = self.body.map_or(0, |i| i.wrapping_add(1));
            if i as i32 >= word(j, island.wrapping_add(0x40))? as i32 {
                put_byte(j, island.wrapping_add(0x30), 0)?;
                return Ok(None);
            }
            if i > MAX_LISTENERS {
                return Err(Fallback::Memory);
            }
            let body = word(j, word(j, island.wrapping_add(0x3c))?.wrapping_add(4 * i))?;
            self.body = Some(i);
            self.list = Listeners::begin(j, body.wrapping_add(0x70))?;
        }
    }
}

/// [`Activation`] whole, its listeners refused: [`Fallback::First`] when
/// one would be called. Null entries are compacted.
pub fn activate(j: &mut Journal, world: u32, island: u32) -> Result<(), Fallback> {
    let mut walk = Activation::begin(j, world, island, 0)?;
    match walk.advance(j)? {
        None => Ok(()),
        Some(_) => Err(Fallback::First),
    }
}

/// `0x0030d2b0`, thiscall on the world, `(constraint)`, `ret 4`, as a walk
/// that stops at each listener it calls. The constraint's class first
/// ([`class_rows`]). It goes to its second body's island when the first
/// body's is the world's fixed island, else to the first's, the two bodies
/// queued for a merge (`0x0030d160`) unless the second's island is the
/// fixed one or the same. An inactive island is activated
/// ([`Activation`]). Then `0x00318240`: the world's constraint listeners
/// (`+0x60`, count `+0x64`, `vt[+0x08](constraint)`), compacted after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldAdd {
    k: u32,
    world: u32,
    /// esp at the entry.
    esp: u32,
    activation: Option<Activation>,
    /// The constraint walk, once the activation is done.
    list: Option<Listeners>,
}

impl WorldAdd {
    pub fn begin(j: &mut Journal, world: u32, k: u32, esp: u32) -> Result<Self, Fallback> {
        let rows = class_rows(j, k)?;
        let entity_b = word(j, k.wrapping_add(0x10))?;
        let island_b = word(j, entity_b.wrapping_add(0x44))?;
        let entity_a = word(j, k.wrapping_add(0x0c))?;
        let island_a = word(j, entity_a.wrapping_add(0x44))?;
        let fixed = word(j, world.wrapping_add(0x2c))?;
        let home = if island_a == fixed {
            island_b
        } else {
            if island_b != fixed && island_a != island_b {
                queue_merge(j, world, entity_a, entity_b)?;
            }
            island_a
        };
        island_add(j, home, k, rows)?;
        // Four pushes, the argument and the return address.
        let activation =
            if byte(j, home.wrapping_add(0x29))? == 0 { Some(Activation::begin(j, world, home, esp.wrapping_sub(24))?) } else { None };
        Ok(Self { k, world, esp, activation, list: None })
    }

    /// The add to its next listener, which the caller runs in the guest
    /// before advancing again, or `None` at the end.
    pub fn advance(&mut self, j: &mut Journal) -> Result<Option<Callout>, Fallback> {
        if let Some(walk) = self.activation.as_mut() {
            if let Some(call) = walk.advance(j)? {
                return Ok(Some(call));
            }
            self.activation = None;
        }
        let mut list = match self.list {
            Some(list) => list,
            None => Listeners::begin(j, self.world.wrapping_add(0x60))?,
        };
        let next = list.next(j)?;
        self.list = Some(list);
        match next {
            // Four pushes, two arguments and the return address to the
            // walk, then three pushes, the argument and the return address.
            Some(listener) => Callout::new(j, listener, 8, self.k, self.esp.wrapping_sub(48), site::CONSTRAINT).map(Some),
            None => {
                list.compact(j)?;
                Ok(None)
            }
        }
    }
}

/// [`WorldAdd`] whole, its listeners refused: [`Fallback::First`] when one
/// would be called.
pub fn world_add(j: &mut Journal, world: u32, k: u32) -> Result<(), Fallback> {
    let mut add = WorldAdd::begin(j, world, k, 0)?;
    match add.advance(j)? {
        None => Ok(()),
        Some(_) => Err(Fallback::First),
    }
}

/// The calls the commit makes out. `esp` is the stack pointer at the
/// call's entry (at the return address).
pub trait Calls {
    /// `0x0030d2b0`, thiscall on the world, `(constraint)`, `ret 4`, for
    /// [`head`]; [`Commit`] walks it itself ([`WorldAdd`]).
    fn world_add(&mut self, j: &mut Journal, world: u32, constraint: u32, esp: u32) -> Result<(), Fallback>;
    /// `0x002d9160`, cdecl `(array, capacity, element bytes)`.
    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, esp: u32) -> Result<(), Fallback>;
    /// `0x002d91d0`, cdecl `(array, element bytes)`.
    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, esp: u32) -> Result<(), Fallback>;
    /// A listener's `vt[+0x00]`, thiscall `(event)`, `ret 4`.
    fn listener(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32) -> Result<(), Fallback>;
    /// The manager's `vt[+0x08]`, thiscall `(id)`, `ret 4`: its eax.
    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<u32, Fallback>;
    /// [`Calls::listener`] answers this contact listener in Rust; one it
    /// does not is a [`Callout`] from [`Commit`].
    fn answers(&mut self, _j: &Journal, _listener: u32) -> bool {
        true
    }
    /// [`Calls::remove`] answers this manager's removal in Rust; one it
    /// does not is a [`Step::Remove`] from [`Commit`].
    fn answers_removal(&mut self, _j: &Journal, _manager: u32) -> bool {
        true
    }
    /// [`Calls::listener`] as a walk that may stop at a guest call inside
    /// the listener: `Some` is that call, its stack (return address and
    /// arguments) and the memory it reads written to `j`; the listener has
    /// not finished. [`Commit`] keeps `resume` across the call, adds the
    /// call's eax to it ([`Commit::returned`]) and calls this again for the
    /// same listener, which replays what ran before ([`Resume`]). The
    /// default answers the whole listener at once.
    fn listener_resumable(&mut self, j: &mut Journal, listener: u32, event: u32, esp: u32, resume: &mut Resume) -> Result<Option<GuestCall>, Fallback> {
        let _ = resume;
        self.listener(j, listener, event, esp).map(|()| None)
    }
    /// [`Calls::remove`] as a walk that may stop at a guest call inside the
    /// removal (a listener it does not transcribe, a contact's effect code,
    /// a constraint's destructor), kept across the call in `resume` as
    /// [`Calls::listener_resumable`] keeps a listener. The default answers
    /// the whole removal at once.
    fn remove_resumable(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32, resume: &mut Resume) -> Result<Removed, Fallback> {
        let _ = resume;
        self.remove(j, manager, id, esp).map(Removed::Done)
    }
}

/// What [`Calls::remove_resumable`] got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// The removal returned this eax.
    Done(u32),
    /// The removal stopped at this guest call.
    Guest(GuestCall),
}

/// A call a Rust listener makes into guest code it does not port: the
/// guest runs `target` from `esp` (the return address `ret` and the stack
/// arguments above it already stored) with these registers until it
/// returns to `ret` with `esp + 4 + pop`. Registers not named by the
/// callee's convention are retail's where the port knows them and zero
/// otherwise; the callees read only their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuestCall {
    pub target: u32,
    pub esp: u32,
    pub ret: u32,
    /// The stack bytes the callee pops besides the return address.
    pub pop: u32,
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esi: u32,
    pub edi: u32,
    /// `xmm0`'s low lane.
    pub xmm0: u32,
}

/// What a resumable listener needs to replay up to its next guest call:
/// for each guest call already made, the guest words the listener read
/// before it (the memory as it was then; the listener's own writes are in
/// the guest already) and the call's eax. Replaying is exact because the
/// listener is a function of those reads and answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resume {
    pub segments: Vec<BTreeMap<u32, u32>>,
    pub answers: Vec<u32>,
}

/// [`ADD`]'s arguments: thiscall on `manager`, `(A, B, input, contact)`,
/// `ret 0x10`; `esp` at the entry (at the return address) and the
/// registers the call reads or keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args {
    pub manager: u32,
    pub a: u32,
    pub b: u32,
    pub input: u32,
    /// The contact: the world point with the distance in `w`, then the
    /// normal.
    pub contact: u32,
    pub esp: u32,
    pub eax: u32,
    pub ebx: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
}

/// The call at its listener walk (`call 0x00318320` at `0x00318d96`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// The frame: esp after the three pushes.
    pub frame: u32,
    /// The ID (ebx): `0x0031be80`'s eax.
    pub id: u32,
    pub world: u32,
    pub entity_a: u32,
    pub entity_b: u32,
    pub point: u32,
    pub property: u32,
}

impl Head {
    pub fn event(&self) -> u32 {
        self.frame.wrapping_add(event::AT)
    }

    /// The registers at the walk's entry: eax, ecx, edx, ebx, ebp, esi,
    /// edi; esp is [`Head::walk_esp`].
    pub fn walk_regs(&self, a: &Args) -> [u32; 7] {
        [a.manager, self.event(), self.world, self.id, a.esp.wrapping_sub(4), a.contact, a.b]
    }

    /// esp at the walk's entry: its two arguments and the return to
    /// [`WALK_SITE`] pushed.
    pub fn walk_esp(&self) -> u32 {
        self.frame.wrapping_sub(12)
    }
}

/// How [`add`] ended, with the registers it leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Committed {
    /// Added: eax the property address's high half and the ID, ecx and
    /// edx B's and A's motions.
    Added { eax: u32, ecx: u32, edx: u32 },
    /// A listener rejected it and the manager removed it: eax the
    /// removal's with `0xffff` in the low half.
    Rejected { eax: u32 },
    /// Past [`MAX_PROPERTIES`]: eax the entry's with `0xffff` in the low
    /// half, ecx the manager, edx the property count.
    Full { eax: u32, ecx: u32, edx: u32 },
}

fn word(j: &Journal, at: u32) -> Result<u32, Fallback> {
    j.get(at).ok_or(Fallback::Memory)
}

fn x87_word(j: &Journal, at: u32) -> Result<F80, Fallback> {
    let v = word(j, at)?;
    if finite(v) { Ok(load(v)) } else { Err(Fallback::Float) }
}

fn vec(j: &Journal, at: u32) -> Result<u128, Fallback> {
    vector(j, at).ok_or(Fallback::Memory)
}

fn put(j: &mut Journal, at: u32, v: u128) -> Result<(), Fallback> {
    if at & 15 != 0 {
        return Err(Fallback::Memory);
    }
    put_vector(j, at, v).ok_or(Fallback::Memory)
}

fn put_word(j: &mut Journal, at: u32, v: u32) -> Result<(), Fallback> {
    j.put(at, v).ok_or(Fallback::Memory)
}

/// A 16-bit store: the word's other half kept.
fn put_half(j: &mut Journal, at: u32, v: u16) -> Result<(), Fallback> {
    let base = at & !3;
    if at & 1 != 0 {
        return Err(Fallback::Memory);
    }
    let shift = 8 * (at & 2);
    let old = word(j, base)?;
    put_word(j, base, (old & !(0xffff << shift)) | (u32::from(v) << shift))
}

fn half(j: &Journal, at: u32) -> Result<u16, Fallback> {
    if at & 1 != 0 {
        return Err(Fallback::Memory);
    }
    Ok((word(j, at & !3)? >> (8 * (at & 2))) as u16)
}

/// A byte store: the word's other bytes kept.
fn put_byte(j: &mut Journal, at: u32, v: u8) -> Result<(), Fallback> {
    let base = at & !3;
    let shift = 8 * (at & 3);
    let old = word(j, base)?;
    put_word(j, base, (old & !(0xff << shift)) | (u32::from(v) << shift))
}

fn byte(j: &Journal, at: u32) -> Result<u8, Fallback> {
    j.byte(at).ok_or(Fallback::Memory)
}

/// The root collidable's entity: `+0x0c` followed to null, then `+0x20`.
fn entity_of(j: &Journal, mut c: u32) -> Result<u32, Fallback> {
    // A chain longer than this is not a hierarchy the game builds.
    for _ in 0..64 {
        let parent = word(j, c.wrapping_add(COLLIDABLE_PARENT))?;
        if parent == 0 {
            return word(j, c.wrapping_add(COLLIDABLE_ENTITY));
        }
        c = parent;
    }
    Err(Fallback::Memory)
}

/// `0x003198b0`, thiscall on the motion, `(point, out)`: `w x (p - c) +
/// v` with the cross product's two halves as `mulps` gives them; the
/// partial result is stored to `out` before the sum.
fn point_velocity(j: &mut Journal, sse: &mut Sse, motion: u32, point: u32, out: u32) -> Result<(), Fallback> {
    let vt = word(j, motion)?;
    if word(j, vt.wrapping_add(0x58))? != POINT_VELOCITY {
        return Err(Fallback::Motion);
    }
    let centre = vec(j, motion.wrapping_add(0x70))?;
    let p = vec(j, point)?;
    let d = sse.sub(p, centre);
    let w = vec(j, motion.wrapping_add(0x50))?;
    let right = sse.mul(shuf(w, 0xd2), shuf(d, 0xc9));
    let left = sse.mul(shuf(w, 0xc9), shuf(d, 0xd2));
    let cross = sse.sub(left, right);
    put(j, out, cross)?;
    let v = vec(j, motion.wrapping_add(0x40))?;
    let sum = sse.add(cross, v);
    put(j, out, sum)
}

/// `0x00315f60`, thiscall on the island, `(constraint, sizes)`: the
/// largest of its `+0x08`, `s0` and `s1` (signed) to `+0x08`, `s1`, `s2`
/// and `s3` added to `+0x0c`, `+0x10` and `+0x18`.
pub(crate) fn island_sizes(j: &mut Journal, island: u32, s: [u32; 4]) -> Result<(), Fallback> {
    let vt = word(j, island)?;
    if word(j, vt.wrapping_add(0x08))? != ISLAND_SIZES {
        return Err(Fallback::Island);
    }
    let mut m = s[0];
    let held = word(j, island.wrapping_add(0x08))?;
    if held as i32 > m as i32 {
        m = held;
    }
    put_word(j, island.wrapping_add(0x08), m)?;
    if (m as i32) <= (s[1] as i32) {
        m = s[1];
    }
    let total = word(j, island.wrapping_add(0x0c))?;
    put_word(j, island.wrapping_add(0x08), m)?;
    put_word(j, island.wrapping_add(0x0c), total.wrapping_add(s[1]))?;
    let rows = word(j, island.wrapping_add(0x10))?;
    put_word(j, island.wrapping_add(0x10), rows.wrapping_add(s[2]))?;
    let more = word(j, island.wrapping_add(0x18))?;
    put_word(j, island.wrapping_add(0x18), more.wrapping_add(s[3]))
}

/// `0x0031be20`, thiscall on the ID map, `(index)`: the last free (`0xff`)
/// byte takes the index; none free, a byte appended. Returns the ID.
fn map_id(j: &mut Journal, map: u32, index: u8, esp: u32, calls: &mut dyn Calls) -> Result<u32, Fallback> {
    let count = word(j, map.wrapping_add(4))?;
    let data = word(j, map)?;
    let mut i = count.wrapping_sub(1) as i32;
    while i >= 0 {
        if byte(j, data.wrapping_add(i as u32))? == 0xff {
            put_byte(j, data.wrapping_add(i as u32), index)?;
            return Ok(i as u32);
        }
        i -= 1;
    }
    let capacity = word(j, map.wrapping_add(8))? & 0x7fff_ffff;
    if count == capacity {
        // `push esi` and two pushes and the return address.
        calls.expand(j, map, 1, esp.wrapping_sub(16))?;
    }
    let count = word(j, map.wrapping_add(4))?;
    let data = word(j, map)?;
    put_byte(j, data.wrapping_add(count), index)?;
    let count = word(j, map.wrapping_add(4))?.wrapping_add(1);
    put_word(j, map.wrapping_add(4), count)?;
    Ok(count.wrapping_sub(1))
}

/// `0x0031be80`, thiscall on the constraint, `(point out, property out)`,
/// `esp` at its entry: the island's sizes for one more point, a point
/// appended, a property inserted at the old point count (the ones past
/// it moved up), then the ID. Returns (ID, point, property).
fn add_point(j: &mut Journal, k: u32, esp: u32, calls: &mut dyn Calls) -> Result<(u32, u32, u32), Fallback> {
    use self::constraint::*;
    // `sub esp,0x24` and four pushes.
    let s = esp.wrapping_sub(0x34);
    let n = word(j, k.wrapping_add(PROPERTIES + 4))?;
    let (more, rows) = if n == 1 { (0x50, 8) } else { (0x30, 4) };
    let rest = if n == 1 { 2 } else { 1 };
    let sizes = [n.wrapping_mul(0x30).wrapping_add(0xb0), more, rows, rest];
    let island = word(j, k.wrapping_add(ISLAND))?;
    island_sizes(j, island, sizes)?;
    let flags = word(j, k.wrapping_add(FLAGS))?;
    put_word(j, k.wrapping_add(FLAGS), flags | 6)?;
    let p = word(j, k.wrapping_add(POINTS + 4))?;
    let capacity = word(j, k.wrapping_add(POINTS + 8))? & 0x7fff_ffff;
    let want = p.wrapping_add(1);
    if (capacity as i32) < (want as i32) {
        let grown = if (want as i32) < (capacity.wrapping_add(capacity) as i32) { capacity.wrapping_add(capacity) } else { want };
        calls.reserve(j, k.wrapping_add(POINTS), grown, POINT_BYTES, s.wrapping_sub(16))?;
    }
    put_word(j, k.wrapping_add(POINTS + 4), want)?;
    let points = word(j, k.wrapping_add(POINTS))?;
    let n = word(j, k.wrapping_add(PROPERTIES + 4))?;
    let point = (p << 5).wrapping_add(points);
    let above = n.wrapping_sub(p);
    let props = word(j, k.wrapping_add(PROPERTIES + 8))? & 0x7fff_ffff;
    let need = n.wrapping_add(1);
    if (props as i32) < (need as i32) {
        let grown = if (need as i32) < (props.wrapping_add(props) as i32) { props.wrapping_add(props) } else { need };
        calls.reserve(j, k.wrapping_add(PROPERTIES), grown, PROPERTY_BYTES, s.wrapping_sub(16))?;
    }
    let base = word(j, k.wrapping_add(PROPERTIES))?;
    let at = base.wrapping_add(p.wrapping_mul(PROPERTY_BYTES));
    if above.wrapping_sub(1) as i32 >= 0 {
        if above as i32 > MAX_PROPERTIES + 1 {
            return Err(Fallback::Memory);
        }
        // From the top down: each property past the old point count up one.
        let mut dst = at.wrapping_add(above.wrapping_mul(PROPERTY_BYTES));
        for _ in 0..above {
            let src = dst.wrapping_sub(PROPERTY_BYTES);
            for w in 0..7 {
                let v = word(j, src.wrapping_add(4 * w))?;
                put_word(j, dst.wrapping_add(4 * w), v)?;
            }
            dst = src;
        }
    }
    put_word(j, k.wrapping_add(PROPERTIES + 4), need)?;
    let property = word(j, k.wrapping_add(PROPERTIES))?.wrapping_add(p.wrapping_mul(PROPERTY_BYTES));
    put_word(j, property, 0)?;
    put_word(j, property.wrapping_add(4), 0)?;
    put_half(j, property.wrapping_add(0x18), 0)?;
    if p as i32 > 0 && half(j, property.wrapping_sub(4))? == 0 {
        put_half(j, property.wrapping_add(0x18), 1)?;
    }
    let point_out = word(j, esp.wrapping_add(4))?;
    put_word(j, point_out, point)?;
    let property_out = word(j, esp.wrapping_add(8))?;
    put_word(j, property_out, property)?;
    // One push and the return address.
    let id = map_id(j, k.wrapping_add(ID_MAP), p as u8, s.wrapping_sub(8), calls)?;
    Ok((id, point, property))
}

/// [`ADD`] up to its world add: the frame, the property count, the
/// constraint, the world and the first body's entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Open {
    frame: u32,
    n: u32,
    k: u32,
    world: u32,
    entity_a: u32,
}

/// [`ADD`] to its world add. `Ok(Err(_))`: past [`MAX_PROPERTIES`], the
/// call returns at once.
fn open(j: &mut Journal, a: &Args, fpu: Fpu) -> Result<Result<Open, Committed>, Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let m = a.manager;
    // `push ebp; mov ebp,esp; and esp,-16; sub esp,0x74`, then three pushes.
    let ebp = a.esp.wrapping_sub(4);
    let f = (ebp & !15).wrapping_sub(0x80);
    put_word(j, ebp, a.ebp)?;
    put_word(j, f.wrapping_add(8), a.ebx)?;
    let n = word(j, m.wrapping_add(manager::PROPERTIES))?;
    put_word(j, f.wrapping_add(4), a.esi)?;
    put_word(j, f, a.edi)?;
    put_word(j, f.wrapping_add(0x28), m)?;
    if n as i32 > MAX_PROPERTIES {
        return Ok(Err(Committed::Full { eax: a.eax | 0xffff, ecx: m, edx: n }));
    }
    let entity_a = entity_of(j, a.a)?;
    put_word(j, f.wrapping_add(0x2c), entity_a)?;
    let entity_b = entity_of(j, a.b)?;
    put_word(j, f.wrapping_add(0x1c), entity_b)?;
    let k = m.wrapping_add(manager::CONSTRAINT);
    let world = word(j, m.wrapping_add(manager::WORLD))?;
    Ok(Ok(Open { frame: f, n, k, world, entity_a }))
}

/// [`ADD`] from its world add (or past it) to its listener walk.
fn point(j: &mut Journal, a: &Args, o: &Open, fpu: Fpu, calls: &mut dyn Calls) -> Result<Head, Fallback> {
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let mut sse = Sse { e: Exact::new(fpu.mxcsr) };
    let (m, f, k, entity_a) = (a.manager, o.frame, o.k, o.entity_a);
    // Two pushes and the return address.
    let at = f.wrapping_sub(12);
    put_word(j, at.wrapping_add(4), f.wrapping_add(0x24))?;
    put_word(j, at.wrapping_add(8), f.wrapping_add(0x18))?;
    let (id, point, property) = add_point(j, k, at, calls)?;
    let motion_a = word(j, entity_a.wrapping_add(entity::MOTION))?;
    point_velocity(j, &mut sse, motion_a, a.contact, f.wrapping_add(0x30))?;
    let entity_b = word(j, f.wrapping_add(0x1c))?;
    let motion_b = word(j, entity_b.wrapping_add(entity::MOTION))?;
    point_velocity(j, &mut sse, motion_b, a.contact, f.wrapping_add(0x40))?;
    let va = vec(j, f.wrapping_add(0x30))?;
    let vb = vec(j, f.wrapping_add(0x40))?;
    let normal = vec(j, a.contact.wrapping_add(0x10))?;
    let rel = sse.sub(vb, va);
    let along = sse.mul(rel, normal);
    let speed = sse.hsum(along);
    put_word(j, f.wrapping_add(0x20), speed)?;
    if sse.e.trapped {
        return Err(Fallback::Float);
    }
    // 0x00318d1c: friction then restitution, `sqrt(B * A)` on the x87.
    let ea = entity_of(j, a.a)?;
    let eb = entity_of(j, a.b)?;
    let friction = x.mul(x87_word(j, eb.wrapping_add(entity::FRICTION))?, x87_word(j, ea.wrapping_add(entity::FRICTION))?);
    put_half(j, f.wrapping_add(event::AT), id as u16)?;
    put_word(j, f.wrapping_add(0x68), a.b)?;
    let friction = x87::sqrt(friction, x.mode).0;
    put_word(j, f.wrapping_add(0x7c), 0)?;
    let prop = word(j, f.wrapping_add(0x18))?;
    put_word(j, prop.wrapping_add(8), x.st(friction))?;
    let restitution = x.mul(x87_word(j, eb.wrapping_add(entity::RESTITUTION))?, x87_word(j, ea.wrapping_add(entity::RESTITUTION))?);
    put_word(j, f.wrapping_add(0x64), a.a)?;
    let restitution = x87::sqrt(restitution, x.mode).0;
    put_word(j, word(j, f.wrapping_add(0x18))?.wrapping_add(0x0c), x.st(restitution))?;
    // 0x00318d55: the contact copied to the point, its distance through
    // the x87.
    let pt = word(j, f.wrapping_add(0x24))?;
    let distance = x87_word(j, a.contact.wrapping_add(0x0c))?;
    let c0 = vec(j, a.contact)?;
    put(j, pt, c0)?;
    let c1 = vec(j, a.contact.wrapping_add(0x10))?;
    put(j, pt.wrapping_add(0x10), c1)?;
    put_word(j, pt.wrapping_add(0x0c), x.st(distance))?;
    let pt = word(j, f.wrapping_add(0x24))?;
    let prop = word(j, f.wrapping_add(0x18))?;
    put_word(j, f.wrapping_add(0x70), pt)?;
    let speed = word(j, f.wrapping_add(0x20))?;
    put_word(j, f.wrapping_add(0x74), prop)?;
    put_word(j, f.wrapping_add(0x78), speed)?;
    let world = word(j, m.wrapping_add(manager::WORLD))?;
    // The walk's two arguments, then (in the call) the return address.
    put_word(j, f.wrapping_sub(4), f.wrapping_add(event::AT))?;
    put_word(j, f.wrapping_sub(8), world)?;
    put_word(j, f.wrapping_add(0x60), m)?;
    put_word(j, f.wrapping_sub(12), WALK_SITE)?;
    Ok(Head { frame: f, id, world, entity_a, entity_b, point, property })
}

/// [`ADD`] to its listener walk: the frame, the constraint's new point
/// and property, the event. A first point's world add goes through
/// [`Calls::world_add`]. `Ok(Err(_))`: past [`MAX_PROPERTIES`], the call
/// returns at once.
pub fn head(j: &mut Journal, a: &Args, fpu: Fpu, calls: &mut dyn Calls) -> Result<Result<Head, Committed>, Fallback> {
    let o = match open(j, a, fpu)? {
        Ok(o) => o,
        Err(full) => return Ok(Err(full)),
    };
    if o.n == 0 {
        // One push and the return address.
        calls.world_add(j, o.world, o.k, o.frame.wrapping_sub(8))?;
    }
    point(j, a, &o, fpu, calls).map(Ok)
}

/// What [`Commit::advance`] stopped at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A guest call inside a Rust listener ([`GuestCall`]) for the guest to
    /// run, then [`Commit::returned`] with its eax and [`Commit::advance`]
    /// again.
    Guest(GuestCall),
    /// A listener for the guest to run (its argument and return address
    /// stored), then [`Commit::advance`] again.
    Call(Callout),
    /// The manager's removal `vt[+0x08]` for the guest to run, then
    /// [`Commit::removed`] with its eax.
    Remove(Callout),
    /// The call returns.
    Done(Committed),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The first point's world add.
    Adding(Open, WorldAdd),
    Point(Open),
    /// The contact walks from `0` (the world's), `1` (A's) or `2` (B's).
    Walks(Head, u8),
    /// Walk `n`'s listeners.
    Walk(Head, u8, Listeners),
    /// Walk `n`'s listener `listener` (the walk past it) stopped at a
    /// guest call ([`Step::Guest`]).
    Listening(Head, u8, Listeners, u32),
    Settle(Head),
    /// The removal of manager `m`, answered in Rust, stopped at a guest
    /// call ([`Step::Guest`]).
    Unlinking(Head, u32),
    Removing,
    Done,
}

/// [`ADD`] whole, as a walk that stops at each call it does not answer in
/// Rust: the activation and constraint listeners of a first point's world
/// add ([`WorldAdd`]), a contact listener [`Calls::answers`] refuses, and
/// a removal [`Calls::answers_removal`] refuses, and a guest call inside a
/// contact listener or the removal answered in Rust
/// ([`Calls::listener_resumable`], [`Calls::remove_resumable`]).
/// State is plain values; each advance may use a new journal over the
/// guest's memory as the call out left it. A decline after a call out is
/// the caller's to handle: the guest's call has run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    args: Args,
    stage: Stage,
    /// The listener stopped at a guest call: what it replays.
    resume: Resume,
    /// A [`Step::Guest`] waits for [`Commit::returned`].
    awaiting: bool,
}

impl Commit {
    pub fn new(args: Args) -> Self {
        Self { args, stage: Stage::Start, resume: Resume::default(), awaiting: false }
    }

    /// [`ADD`] from its listener walk, after [`head`].
    pub fn after(args: Args, head: Head) -> Self {
        Self { args, stage: Stage::Walks(head, 0), resume: Resume::default(), awaiting: false }
    }

    /// The eax of the guest call after [`Step::Guest`].
    pub fn returned(&mut self, eax: u32) {
        self.resume.answers.push(eax);
        self.awaiting = false;
    }

    /// The removal's eax after [`Step::Remove`]: the call returns.
    pub fn removed(&mut self, eax: u32) -> Committed {
        self.stage = Stage::Done;
        Committed::Rejected { eax: eax | 0xffff }
    }

    pub fn advance(&mut self, j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls) -> Result<Step, Fallback> {
        if !fpu.masked() {
            return Err(Fallback::Float);
        }
        if self.awaiting {
            return Err(Fallback::Unobserved);
        }
        let a = self.args;
        loop {
            match self.stage {
                Stage::Start => match open(j, &a, fpu)? {
                    Err(full) => {
                        self.stage = Stage::Done;
                        return Ok(Step::Done(full));
                    }
                    // One push and the return address.
                    Ok(o) if o.n == 0 => self.stage = Stage::Adding(o, WorldAdd::begin(j, o.world, o.k, o.frame.wrapping_sub(8))?),
                    Ok(o) => self.stage = Stage::Point(o),
                },
                Stage::Adding(o, mut add) => {
                    let next = add.advance(j)?;
                    self.stage = Stage::Adding(o, add);
                    if let Some(call) = next {
                        call.push(j)?;
                        return Ok(Step::Call(call));
                    }
                    self.stage = Stage::Point(o);
                }
                Stage::Point(o) => {
                    let h = point(j, &a, &o, fpu, calls)?;
                    self.stage = Stage::Walks(h, 0);
                }
                Stage::Walks(h, from) => {
                    self.stage = Stage::Settle(h);
                    for n in from..3 {
                        let ev = h.event();
                        // 0x00318d9b, 0x00318db7: each body's walk only
                        // when it has listeners.
                        let (owner, array) = match n {
                            0 => (0, h.world.wrapping_add(WORLD_LISTENERS)),
                            _ => {
                                let e = word(j, h.frame.wrapping_add(if n == 1 { 0x2c } else { 0x1c }))?;
                                if word(j, e.wrapping_add(entity::LISTENERS + 4))? == 0 {
                                    continue;
                                }
                                (e, e.wrapping_add(entity::LISTENERS))
                            }
                        };
                        put_word(j, ev.wrapping_add(event::OWNER), owner)?;
                        self.stage = Stage::Walk(h, n, Listeners::begin(j, array)?);
                        break;
                    }
                }
                Stage::Walk(h, n, mut list) => {
                    let ev = h.event();
                    // Three pushes, then the argument and the return address.
                    let esp = h.walk_esp().wrapping_sub(20);
                    while let Some(listener) = list.next(j)? {
                        if !calls.answers(j, listener) {
                            self.stage = Stage::Walk(h, n, list);
                            let ret = if n == 0 { site::CONTACT_WORLD } else { site::CONTACT_BODY };
                            let call = Callout::new(j, listener, 0, ev, esp, ret)?;
                            call.push(j)?;
                            return Ok(Step::Call(call));
                        }
                        if let Some(call) = calls.listener_resumable(j, listener, ev, esp, &mut self.resume)? {
                            self.stage = Stage::Listening(h, n, list, listener);
                            self.awaiting = true;
                            return Ok(Step::Guest(call));
                        }
                    }
                    list.compact(j)?;
                    self.stage = Stage::Walks(h, n + 1);
                }
                Stage::Listening(h, n, list, listener) => {
                    let esp = h.walk_esp().wrapping_sub(20);
                    if let Some(call) = calls.listener_resumable(j, listener, h.event(), esp, &mut self.resume)? {
                        self.awaiting = true;
                        return Ok(Step::Guest(call));
                    }
                    self.resume = Resume::default();
                    self.stage = Stage::Walk(h, n, list);
                }
                Stage::Settle(h) => {
                    let f = h.frame;
                    if word(j, f.wrapping_add(0x7c))? == 1 {
                        let m = word(j, f.wrapping_add(0x28))?;
                        // One push and the return address.
                        let esp = f.wrapping_sub(8);
                        if calls.answers_removal(j, m) {
                            self.stage = Stage::Unlinking(h, m);
                            continue;
                        }
                        let call = Callout::new(j, m, 8, h.id, esp, site::REMOVE)?;
                        call.push(j)?;
                        self.stage = Stage::Removing;
                        return Ok(Step::Remove(call));
                    }
                    let done = seed(j, &a, &h, fpu)?;
                    self.stage = Stage::Done;
                    return Ok(Step::Done(done));
                }
                Stage::Unlinking(h, m) => {
                    // One push and the return address.
                    let esp = h.frame.wrapping_sub(8);
                    match calls.remove_resumable(j, m, h.id, esp, &mut self.resume)? {
                        Removed::Done(eax) => {
                            self.resume = Resume::default();
                            return Ok(Step::Done(self.removed(eax)));
                        }
                        Removed::Guest(call) => {
                            self.awaiting = true;
                            return Ok(Step::Guest(call));
                        }
                    }
                }
                Stage::Removing | Stage::Done => return Err(Fallback::Unobserved),
            }
        }
    }
}

/// 0x00318df2: the property's approach speed and target, then the impulse
/// seed, on the x87.
fn seed(j: &mut Journal, a: &Args, h: &Head, fpu: Fpu) -> Result<Committed, Fallback> {
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let f = h.frame;
    let ea = word(j, f.wrapping_add(0x2c))?;
    let eb = word(j, f.wrapping_add(0x1c))?;
    let prop = word(j, f.wrapping_add(0x18))?;
    let speed = x87_word(j, f.wrapping_add(0x20))?;
    let t = x.mul(x87_word(j, prop.wrapping_add(0x0c))?, x87_word(j, a.input.wrapping_add(INPUT_RESTITUTION))?);
    let t = x.mul(t, speed);
    let t = x.mul(t, x87_word(j, APPROACH)?);
    put_word(j, prop.wrapping_add(4), x.st(t))?;
    let prop = word(j, f.wrapping_add(0x18))?;
    let target = x.add(t, x87_word(j, a.contact.wrapping_add(0x0c))?);
    put_word(j, prop.wrapping_add(0x14), x.st(target))?;
    let motion_b = word(j, eb.wrapping_add(entity::MOTION))?;
    let motion_a = word(j, ea.wrapping_add(entity::MOTION))?;
    let mass = x.add(x87_word(j, motion_b.wrapping_add(0x2c))?, x87_word(j, motion_a.wrapping_add(0x2c))?);
    let prop = word(j, f.wrapping_add(0x18))?;
    let mass = x.add(mass, x87_word(j, EPSILON)?);
    let one = x87_word(j, ONE)?;
    let effective = x.div(one, mass);
    let bounce = x.add(x87_word(j, prop.wrapping_add(0x0c))?, one);
    let seed = x.mul(effective, bounce);
    let seed = x.mul(seed, speed);
    let seed = x.mul(seed, x87_word(j, SEED)?);
    put_word(j, prop, x.st(seed))?;
    Ok(Committed::Added { eax: (prop & 0xffff_0000) | (h.id & 0xffff), ecx: motion_b, edx: motion_a })
}

/// [`Commit`] whole on one journal: a call out it would make is
/// [`Fallback::First`].
fn run(mut c: Commit, j: &mut Journal, fpu: Fpu, calls: &mut dyn Calls) -> Result<Committed, Fallback> {
    match c.advance(j, fpu, calls)? {
        Step::Done(done) => Ok(done),
        Step::Call(_) | Step::Remove(_) | Step::Guest(_) => Err(Fallback::First),
    }
}

/// [`ADD`] whole: [`Commit`] with every listener and the removal answered
/// by `calls`.
pub fn add(j: &mut Journal, a: &Args, fpu: Fpu, calls: &mut dyn Calls) -> Result<Committed, Fallback> {
    run(Commit::new(*a), j, fpu, calls)
}

/// [`ADD`] from its listener walk to the return, after [`head`].
pub fn tail(j: &mut Journal, a: &Args, h: &Head, fpu: Fpu, calls: &mut dyn Calls) -> Result<Committed, Fallback> {
    run(Commit::after(*a, *h), j, fpu, calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::BTreeMap;

    struct Mem(BTreeMap<u32, u32>);

    impl Words for Mem {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied()
        }
    }

    #[test]
    fn declines_are_counted_by_reason_in_order() {
        let before = fallbacks();
        count(Fallback::First);
        let after = fallbacks();
        assert_eq!(after.map(|f| f.0), ["memory", "full", "first", "grow", "motion", "island", "float", "unobserved"]);
        assert!(after[2].1 > before[2].1);
    }

    #[test]
    fn half_and_byte_stores_keep_the_rest_of_the_word() {
        let mem = Mem(BTreeMap::from([(0x100, 0xaabb_ccdd)]));
        let mut j = Journal::new(&mem);
        put_half(&mut j, 0x102, 0x1234).unwrap();
        assert_eq!(j.get(0x100), Some(0x1234_ccdd));
        put_byte(&mut j, 0x101, 0x56).unwrap();
        assert_eq!(j.get(0x100), Some(0x1234_56dd));
        assert_eq!(half(&j, 0x100), Ok(0x56dd));
        assert_eq!(put_half(&mut j, 0x101, 0), Err(Fallback::Memory));
    }

    /// A listener walk removes the null entries a listener left, the
    /// later ones moving down, and calls the others last to first.
    #[test]
    fn the_walk_calls_last_to_first_and_drops_nulls() {
        let world = 0x2000;
        let mem = Mem(BTreeMap::from([
            (world + WORLD_LISTENERS, 0x1000),
            (world + WORLD_LISTENERS + 4, 4),
            (0x1000, 0x11),
            (0x1004, 0x22),
            (0x1008, 0),
            (0x100c, 0x44),
        ]));
        let mut j = Journal::new(&mem);
        let mut list = Listeners::begin(&j, world + WORLD_LISTENERS).unwrap();
        let mut log = Vec::new();
        while let Some(listener) = list.next(&j).unwrap() {
            log.push(listener);
            // The second listener clears its own entry.
            if listener == 0x22 {
                j.put(0x1004, 0).unwrap();
            }
        }
        list.compact(&mut j).unwrap();
        assert_eq!(log, [0x44, 0x22, 0x11]);
        assert_eq!(j.get(world + WORLD_LISTENERS + 4), Some(2));
        assert_eq!((j.get(0x1000), j.get(0x1004)), (Some(0x11), Some(0x44)));
    }

    /// Each Halo constraint class adds its rows to the contact
    /// constraint's sizes; any other class is the commit's `first`.
    #[test]
    fn the_constraint_classes_add_their_rows() {
        let mem = Mem(BTreeMap::from([
            (0x100, 0x400),
            (0x428, 0x0031_5720),
            (0x200, 0x500),
            (0x528, 0x0031_55f0),
            (0x300, 0x600),
            (0x628, 0x0031_bd90),
            (0x700, 0x800),
            (0x828, 0x1234),
        ]));
        let j = Journal::new(&mem);
        assert_eq!(class_rows(&j, 0x100), Ok(0x88));
        assert_eq!(class_rows(&j, 0x200), Ok(0x28));
        assert_eq!(class_rows(&j, 0x300), Ok(0));
        assert_eq!(class_rows(&j, 0x700), Err(Fallback::First));
        assert_eq!(class_rows(&j, 0x900), Err(Fallback::First), "an unmapped vtable");
    }
}
