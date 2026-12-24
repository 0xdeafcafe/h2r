//! A transient view of the small Havok pool. Offsets count up from its
//! first byte. The directory grows down from its end, eight bytes per
//! live allocation, in increasing offset order.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub offset: u32,
    pub bytes: u32,
}

#[derive(Debug)]
pub struct Pool {
    bytes: u32,
    blocks: Vec<Block>,
}

impl Pool {
    /// The guest performs signed comparisons. Decline a malformed
    /// directory rather than treating wrapped sizes as available space.
    pub fn gather(bytes: u32, blocks: Vec<Block>) -> Option<Self> {
        let count = u32::try_from(blocks.len()).ok()?;
        let directory = bytes.checked_sub(count.checked_mul(8)?)?;
        let mut end = 0;
        if bytes > i32::MAX as u32 {
            return None;
        }
        for block in &blocks {
            if block.offset < end {
                return None;
            }
            end = block.offset.checked_add(block.bytes)?;
        }
        (end <= directory).then_some(Self { bytes, blocks })
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The 16-byte-aligned virtual. The guest tests whether it can fit a
    /// new directory entry before looking at any interior hole. Equality
    /// at that first test also fails, even if an earlier hole is free.
    pub fn allocate(&mut self, bytes: u32) -> Option<Block> {
        let count = u32::try_from(self.blocks.len()).ok()?;
        let limit = self.bytes.checked_sub((count + 1).checked_mul(8)?)?;
        let end = self.blocks.last().map_or(0, |b| b.offset + b.bytes);
        if end >= limit {
            return None;
        }
        let mut cursor = 0u32;
        for i in 0..=self.blocks.len() {
            let offset = cursor.checked_next_multiple_of(16)?;
            let next = self.blocks.get(i).map_or(limit, |b| b.offset);
            if offset.checked_add(bytes)? <= next {
                let block = Block { offset, bytes };
                self.blocks.insert(i, block);
                return Some(block);
            }
            if let Some(block) = self.blocks.get(i) {
                cursor = block.offset + block.bytes;
            }
        }
        None
    }

    /// Only a block's starting offset matches. Sliding the trailing
    /// entries leaves the inactive last slot in guest memory untouched.
    pub fn free(&mut self, offset: u32) {
        if let Some(i) = self.blocks.iter().position(|b| b.offset == offset) {
            self.blocks.remove(i);
        }
    }
}

/// Overflow blocks start with a copy of the previous LIFO descriptor. The
/// fast path that has sufficient room never calls these overflow virtuals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifo {
    pub cursor: u32,
    pub remaining: u32,
    pub block: u32,
    pub payload: u32,
}

impl Lifo {
    pub const HEADER_BYTES: u32 = 16;

    pub fn block_bytes(request: u32, minimum: u32) -> Option<u32> {
        request.max(minimum).checked_add(Self::HEADER_BYTES)
    }

    pub fn push(block: u32, bytes: u32, request: u32) -> Option<Self> {
        let payload = block.checked_add(Self::HEADER_BYTES)?;
        Some(Self {
            cursor: payload.checked_add(request)?,
            remaining: bytes.checked_sub(Self::HEADER_BYTES)?.checked_sub(request)?,
            block,
            payload,
        })
    }
}

// ---- the memory system, as retail's four entries drive it ----------------
//
// `0x0022c300` and `0x0022c320` allocate from and free into a directory
// pool (vtable `0x004576a4`); `0x002d7020` and `0x002d7090` push and pop an
// overflow block on any pool's LIFO descriptor, taking the block from the
// dispatcher `[0x00480118]` (`0x001472c0`, `0x00147320`), which routes by
// the mode word `[0x00479890]` and by address between the directory pool,
// the class pool (`0x0022c830`, `0x0022ca00`) and the borrowed block's
// directory pool. Each model below is a transcription over guest words.
// The overflow object `0x00146e30` (`havok_get_2nd_overflow_pool`) is the
// directory pool at `[0x004798a0]` once something has built it: the model
// routes to it then. A route the model does not cover (the overflow
// object not built yet, a class free of more than `0x2000` bytes, an
// unaligned or unreadable word) returns `None` before anything is written,
// and the adapter lets the guest run.
//
// Every model that calls the dispatcher's slots checks its table first:
// [`System::read_dispatched`] for the allocate and free pair, and
// [`System::read_lifo`] when the LIFO's push and pop are called too.

use crate::layout as l;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

/// Guest words, read only here; the adapter applies a finished journal.
pub trait Words {
    fn get(&self, addr: u32) -> Option<u32>;
}

/// A multiply-rotate hash of a word address (the scheme rustc-hash 2 uses):
/// SipHash would cost more than the map work it guards. The multiply mixes
/// the address into the high bits and the rotate brings them down to the low
/// bits the table indexes by, so word-aligned keys spread evenly.
#[derive(Default, Clone, Copy)]
struct AddrHasher(u64);

const ADDR_HASH_K: u64 = 0xf135_7aea_2e62_a9c5;

impl Hasher for AddrHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(ADDR_HASH_K);
        }
    }
    fn write_u32(&mut self, x: u32) {
        self.0 = (self.0 ^ u64::from(x)).wrapping_mul(ADDR_HASH_K);
    }
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

/// Reads see this journal's writes; the base never changes until the
/// adapter applies [`Journal::finish`].
///
/// The writes are a hash map, last write winning. The address order that
/// [`Journal::writes`] and [`Journal::finish`] promise comes from one sort
/// when they are called, so the solver's many puts and reads cost a hash
/// probe each instead of a tree walk.
pub struct Journal<'a> {
    base: &'a dyn Words,
    writes: HashMap<u32, u32, BuildHasherDefault<AddrHasher>>,
}

impl<'a> Journal<'a> {
    pub fn new(base: &'a dyn Words) -> Self {
        Self { base, writes: HashMap::default() }
    }

    /// Retail's accesses are word-aligned; anything else declines.
    pub fn get(&self, addr: u32) -> Option<u32> {
        if addr & 3 != 0 {
            return None;
        }
        self.writes.get(&addr).copied().or_else(|| self.base.get(addr))
    }

    pub fn byte(&self, addr: u32) -> Option<u8> {
        Some((self.get(addr & !3)? >> (8 * (addr & 3))) as u8)
    }

    /// One byte stored: its aligned word read, changed and put.
    pub fn put_byte(&mut self, addr: u32, value: u8) -> Option<()> {
        let at = addr & !3;
        let shift = 8 * (addr & 3);
        let word = self.get(at)? & !(0xff << shift) | u32::from(value) << shift;
        self.put(at, word)
    }

    /// A little-endian value of `bytes` (1 to 4) bytes at any alignment, as
    /// retail's unaligned loads see it.
    pub fn load(&self, addr: u32, bytes: u32) -> Option<u32> {
        let mut value = 0;
        for i in 0..bytes {
            value |= u32::from(self.byte(addr.wrapping_add(i))?) << (8 * i);
        }
        Some(value)
    }

    /// The store matching [`Journal::load`].
    pub fn store(&mut self, addr: u32, bytes: u32, value: u32) -> Option<()> {
        for i in 0..bytes {
            self.put_byte(addr.wrapping_add(i), (value >> (8 * i)) as u8)?;
        }
        Some(())
    }

    pub fn put(&mut self, addr: u32, value: u32) -> Option<()> {
        if addr & 3 != 0 {
            return None;
        }
        self.writes.insert(addr, value);
        Some(())
    }

    /// The words put so far, in address order: what a call out run on
    /// another copy of the guest's memory starts from.
    pub fn writes(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let mut sorted: Vec<(u32, u32)> = self.writes.iter().map(|(&a, &v)| (a, v)).collect();
        sorted.sort_unstable_by_key(|&(a, _)| a);
        sorted.into_iter()
    }

    /// Every write so far dropped: a replayed stretch of a resumable walk
    /// whose writes the guest's memory already holds.
    pub fn discard(&mut self) {
        self.writes.clear();
    }

    /// The words to store, in address order.
    pub fn finish(self) -> BTreeMap<u32, u32> {
        // Collecting sorts once and builds the tree in bulk.
        self.writes.into_iter().collect()
    }
}

/// A pool's `vt[+0x10]` and `vt[+0x14]`, allocate and free; the dispatcher
/// table's slots are the same two.
pub const ALLOC_SLOT: u32 = 0x10;
pub const FREE_SLOT: u32 = 0x14;
/// The dispatcher table's LIFO push and pop (`vt[+0x24]`, `vt[+0x28]`).
pub const LIFO_PUSH_SLOT: u32 = 0x24;
pub const LIFO_POP_SLOT: u32 = 0x28;
/// The directory (startup) pool's allocate and free chunk, and the aligned
/// allocate and free they forward to.
const DIRECTORY_ALLOCATE: u32 = 0x0022_c300;
const DIRECTORY_FREE: u32 = 0x0022_c320;
const DIRECTORY_ALLOCATE_BODY: u32 = 0x0022_c0d0;
const DIRECTORY_FREE_BODY: u32 = 0x0022_c280;
/// The class (runtime) pool's allocate and free chunk.
const CLASS_ALLOCATE: u32 = 0x0022_c830;
const CLASS_FREE: u32 = 0x0022_ca00;

fn directory_vtable_ok(j: &Journal, pool: u32) -> Option<()> {
    let vt = j.get(pool)?;
    (vt == l::DIRECTORY_VTABLE
        && j.get(vt + 8)? == DIRECTORY_ALLOCATE_BODY
        && j.get(vt + 0xc)? == DIRECTORY_FREE_BODY
        && j.get(vt + ALLOC_SLOT)? == DIRECTORY_ALLOCATE
        && j.get(vt + FREE_SLOT)? == DIRECTORY_FREE)
        .then_some(())
}

fn class_vtable_ok(j: &Journal, pool: u32) -> Option<()> {
    let vt = j.get(pool)?;
    (vt == l::CLASS_VTABLE
        && j.get(vt + ALLOC_SLOT)? == CLASS_ALLOCATE
        && j.get(vt + FREE_SLOT)? == CLASS_FREE)
        .then_some(())
}

fn directory_slot(base: u32, bytes: u32, index: u32) -> u32 {
    base.wrapping_add(bytes).wrapping_sub(8 * (index + 1))
}

/// A directory pool read from its object.
fn read_directory(j: &Journal, pool: u32) -> Option<(u32, Pool)> {
    directory_vtable_ok(j, pool)?;
    let base = j.get(pool + l::DIR_BASE)?;
    let bytes = j.get(pool + l::DIR_BYTES)?;
    let count = j.get(pool + l::DIR_COUNT)?;
    if count > bytes / 8 {
        return None;
    }
    let mut blocks = Vec::with_capacity(count as usize);
    for i in 0..count {
        let slot = directory_slot(base, bytes, i);
        blocks.push(Block { offset: j.get(slot)?, bytes: j.get(slot + 4)? });
    }
    Some((base, Pool::gather(bytes, blocks)?))
}

/// Rewrite the count and every slot from `from` on.
fn write_directory(j: &mut Journal, pool: u32, base: u32, bytes: u32, p: &Pool, from: usize) -> Option<()> {
    j.put(pool + l::DIR_COUNT, p.blocks().len() as u32)?;
    for (i, b) in p.blocks().iter().enumerate().skip(from) {
        let slot = directory_slot(base, bytes, i as u32);
        j.put(slot, b.offset)?;
        j.put(slot + 4, b.bytes)?;
    }
    Some(())
}

/// `0x0022c300`: the 16-byte-aligned allocation. `Some(0)` is the guest's
/// null; a refusal writes nothing.
pub fn directory_allocate(j: &mut Journal, pool: u32, size: u32) -> Option<u32> {
    let (base, mut p) = read_directory(j, pool)?;
    let bytes = j.get(pool + l::DIR_BYTES)?;
    if size > i32::MAX as u32 {
        return None;
    }
    let Some(block) = p.allocate(size) else { return Some(0) };
    // Equal blocks (zero sizes) are interchangeable, and rewriting an
    // unchanged slot is harmless: start at the first equal one.
    let first = p.blocks().iter().position(|b| *b == block)?;
    write_directory(j, pool, base, bytes, &p, first)?;
    Some(base.wrapping_add(block.offset))
}

/// `0x0022c320` into `0x0022c280`: the entry whose address is `ptr` goes.
/// The result is the guest's `eax` when found, the new count. A miss
/// writes nothing and returns 0 (the guest's `eax` is unspecified then).
pub fn directory_free(j: &mut Journal, pool: u32, ptr: u32) -> Option<u32> {
    let (base, mut p) = read_directory(j, pool)?;
    let bytes = j.get(pool + l::DIR_BYTES)?;
    let count = p.blocks().len() as u32;
    let Some(i) = p.blocks().iter().position(|b| base.wrapping_add(b.offset) == ptr) else {
        return Some(0);
    };
    p.free(ptr.wrapping_sub(base));
    // The vacated last slot keeps its stale words.
    write_directory(j, pool, base, bytes, &p, i)?;
    Some(count - 1)
}

fn class_of(j: &Journal, pool: u32, size: u32) -> Option<u32> {
    let size = i32::try_from(size).ok()?;
    let class = if size <= 0x200 {
        i32::from(j.byte(pool + l::CLASS_BY_SIZE + size as u32)? as i8)
    } else {
        j.get(pool + l::CLASS_BY_KILOBYTE + 4 * ((size - 1) >> 10) as u32)? as i32
    };
    (1..l::CLASSES as i32).contains(&class).then_some(class as u32)
}

fn bump(j: &mut Journal, addr: u32, delta: i32) -> Option<u32> {
    let v = j.get(addr)?.wrapping_add(delta as u32);
    j.put(addr, v)?;
    Some(v)
}

/// The class pool's page limit (docs/engine/sim-havok/havok-step.md,
/// "Allocator", "Page limit"). Retail's `0x0022c830` stops at
/// [`l::CLASS_PAGE_MAX`] pages (`0x76`, an immediate) and its counters
/// start right after the last one, at `pool + 0xf0340`. A larger limit
/// skips the page under the counters ([`l::CLASS_PAGE_SKIP`]): page `n`
/// from `0x76` on lies one page further up, and the heap grows to hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClassPages {
    /// Pages the class pool may carve.
    pub max: u32,
}

impl ClassPages {
    /// Retail's `0x76` pages in a `0x105470`-byte heap.
    pub const RETAIL: Self = Self { max: l::CLASS_PAGE_MAX };

    /// A limit of `max` pages; at most retail's keeps retail's heap.
    pub const fn new(max: u32) -> Self {
        Self { max }
    }

    /// Whether the limit is retail's.
    pub const fn is_retail(&self) -> bool {
        self.max == l::CLASS_PAGE_MAX
    }

    /// Where page `page` starts in the class pool at `pool`: retail's
    /// `(page << 13) + pool + 0x4340`, one page further up from `0x76`.
    pub const fn page(&self, pool: u32, page: u32) -> u32 {
        let at = if page >= l::CLASS_PAGE_MAX { page + l::CLASS_PAGE_SKIP } else { page };
        (at << 13).wrapping_add(pool).wrapping_add(l::CLASS_PAGES)
    }

    /// The heap's usable bytes (the word `0x00146b30` stores at `base -
    /// 8`): retail's `0x105470`, or up to the end of the last page.
    pub const fn heap_bytes(&self) -> u32 {
        if self.max <= l::CLASS_PAGE_MAX {
            crate::heap::HEAP_SIZE
        } else {
            l::CLASS_POOL_AT + l::CLASS_PAGES + (self.max + l::CLASS_PAGE_SKIP) * l::CLASS_PAGE_BYTES
        }
    }

    /// The bytes `0x00146b30` reserves: the heap and the page its base is
    /// rounded up past (`push 0x106470` at `0x00146b38` for retail's).
    pub const fn reservation(&self) -> u32 {
        self.heap_bytes() + 0x1000
    }

    /// The limit a heap of `heap_bytes` usable bytes holds: retail's for
    /// retail's size, `None` for a size no limit gives.
    pub fn of_heap(heap_bytes: u32) -> Option<Self> {
        if heap_bytes == crate::heap::HEAP_SIZE {
            return Some(Self::RETAIL);
        }
        let pages = heap_bytes.checked_sub(l::CLASS_POOL_AT + l::CLASS_PAGES)?;
        if pages % l::CLASS_PAGE_BYTES != 0 {
            return None;
        }
        let max = (pages / l::CLASS_PAGE_BYTES).checked_sub(l::CLASS_PAGE_SKIP)?;
        (max > l::CLASS_PAGE_MAX).then_some(Self { max })
    }
}

/// The page limit the heap was made at: the usable size `0x00146b30`
/// stores below the heap's base ([`ClassPages::of_heap`]). `None` with no
/// heap, an unreadable word or a size no limit gives.
pub fn pages_in_effect(j: &Journal) -> Option<ClassPages> {
    let base = j.get(crate::heap::BASE_GLOBAL)?;
    if base == 0 {
        return None;
    }
    ClassPages::of_heap(j.get(base.wrapping_sub(crate::heap::HEADER))?)
}

/// `0x0022c830`: the class pool's allocation, free list first, then the
/// bump page, carving a page's worth of free blocks for small classes.
/// The call counter moves even when the answer is null.
pub fn class_allocate(j: &mut Journal, pool: u32, size: u32) -> Option<u32> {
    class_allocate_in(j, pool, size, ClassPages::RETAIL)
}

/// [`class_allocate`] under `pages`: pages up to `pages.max`, from `0x76`
/// on past the counters.
pub fn class_allocate_in(j: &mut Journal, pool: u32, size: u32, pages: ClassPages) -> Option<u32> {
    class_vtable_ok(j, pool)?;
    if size as i32 > l::CLASS_PAGE_BYTES as i32 {
        return Some(0);
    }
    let c = class_of(j, pool, size)?;
    let w = 4 * c;
    let heads = pool + l::CLASS_FREE_HEADS + w;
    let allocations = pool + l::CLASS_ALLOCATIONS + w;
    let charged = pool + l::CLASS_CHARGED + w;
    let free = pool + l::CLASS_FREE + w;
    let counted = bump(j, allocations, 1)?;
    let head = j.get(heads)?;
    if head != 0 {
        let next = j.get(head)?;
        j.put(heads, next)?;
        bump(j, free, -1)?;
        return Some(head);
    }
    let slot = j.get(pool + l::CLASS_SIZES + w)?;
    let page_count = pool + l::CLASS_PAGE_COUNT;
    let cursor = pool + l::CLASS_PAGE_CURSOR;
    let limit = pool + l::CLASS_PAGE_LIMIT;
    let result;
    if size as i32 <= 0x200 {
        if j.get(cursor)?.wrapping_add(slot) > j.get(limit)? {
            let page = j.get(page_count)?;
            if page as i32 >= pages.max as i32 {
                return Some(0);
            }
            let start = pages.page(pool, page);
            j.put(pool + l::CLASS_PAGE_BASE, start)?;
            j.put(cursor, start)?;
            j.put(limit, start.wrapping_add(0x1fc0))?;
            bump(j, pool + l::CLASS_PAGES_CARVED, 1)?;
            j.put(page_count, page + 1)?;
        }
        result = j.get(cursor)?;
        let mut next = result.wrapping_add(slot);
        j.put(cursor, next)?;
        if (slot as i32) < 0x100 {
            let mut carved = slot;
            loop {
                if next.wrapping_add(slot) >= j.get(limit)? {
                    break;
                }
                bump(j, charged, 1)?;
                bump(j, free, 1)?;
                bump(j, allocations, -1)?;
                j.put(next, j.get(heads)?)?;
                j.put(heads, next)?;
                next = j.get(cursor)?.wrapping_add(slot);
                carved = carved.wrapping_add(slot);
                j.put(cursor, next)?;
                if (carved as i32) >= 0x100 {
                    break;
                }
            }
        }
    } else {
        let page = j.get(page_count)?;
        if page as i32 >= pages.max as i32 {
            return Some(0);
        }
        bump(j, pool + l::CLASS_PAGES_CARVED, 1)?;
        j.put(page_count, page + 1)?;
        result = pages.page(pool, page);
        // A class whose block is a whole page keeps it.
        if (slot as i32) < l::CLASS_PAGE_BYTES as i32 {
            let mut node = result.wrapping_add(slot);
            let mut carved = slot;
            loop {
                bump(j, charged, 1)?;
                bump(j, free, 1)?;
                bump(j, allocations, -1)?;
                j.put(node, j.get(heads)?)?;
                j.put(heads, node)?;
                carved = carved.wrapping_add(slot);
                node = node.wrapping_add(slot);
                if (carved as i32) >= l::CLASS_PAGE_BYTES as i32 {
                    break;
                }
            }
        }
    }
    // The carving's decrements are undone: the counter reads as it did
    // after the call's own increment.
    j.put(allocations, counted)?;
    bump(j, charged, 1)?;
    Some(result)
}

/// `0x0022ca00`: push `ptr` on its size's free list. A free of more than
/// `0x2000` bytes calls an import and is not modelled.
pub fn class_free(j: &mut Journal, pool: u32, ptr: u32, size: u32) -> Option<()> {
    class_vtable_ok(j, pool)?;
    if size as i32 > l::CLASS_PAGE_BYTES as i32 {
        return None;
    }
    let c = class_of(j, pool, size)?;
    let w = 4 * c;
    bump(j, pool + l::CLASS_FREE + w, 1)?;
    bump(j, pool + l::CLASS_ALLOCATIONS + w, -1)?;
    let heads = pool + l::CLASS_FREE_HEADS + w;
    j.put(ptr, j.get(heads)?)?;
    j.put(heads, ptr)
}

/// The dispatcher's pools, read once per entry.
#[derive(Clone, Copy, Debug)]
pub struct System {
    pub mode: u32,
    pub directory: u32,
    pub classes: u32,
    pub borrowed: u32,
    /// The class pool's page limit [`System::allocate`] and
    /// [`System::free`] run under.
    pub pages: ClassPages,
}

impl System {
    /// The pools, under the page limit the heap was made at
    /// ([`pages_in_effect`]), or retail's with no heap or a header that
    /// names none.
    pub fn read(j: &Journal) -> Option<Self> {
        Self::read_in(j, pages_in_effect(j).unwrap_or(ClassPages::RETAIL))
    }

    /// The pools, under `pages`.
    pub fn read_in(j: &Journal, pages: ClassPages) -> Option<Self> {
        Some(Self {
            mode: j.get(l::POOL_MODE)?,
            directory: j.get(l::DIRECTORY_POOL)?,
            classes: j.get(l::CLASS_POOL)?,
            borrowed: j.get(l::BORROWED_POOL)?,
            pages,
        })
    }

    /// The pools, when the memory system's table holds the dispatcher's
    /// allocate and free (`0x001472c0`, `0x00147320`) that [`System::allocate`]
    /// and [`System::free`] transcribe. A caller that reaches the pools
    /// through the table (`0x002d9160`, `0x002d91d0`, the island's
    /// destructor, the contact commit) reads them this way, so a table that
    /// holds another function stays the guest's call.
    pub fn read_dispatched(j: &Journal) -> Option<Self> {
        table_holds(j, &[(ALLOC_SLOT, DISPATCH_ALLOCATE), (FREE_SLOT, DISPATCH_FREE)])?;
        Self::read(j)
    }

    /// [`System::read_dispatched`] with the LIFO's push and pop
    /// ([`lifo_allocate`], [`lifo_free`]) held too: the dispatcher object
    /// and the pools.
    pub fn read_lifo(j: &Journal) -> Option<(u32, Self)> {
        table_holds(
            j,
            &[
                (LIFO_PUSH_SLOT, LIFO_ALLOCATE),
                (LIFO_POP_SLOT, LIFO_FREE),
                (ALLOC_SLOT, DISPATCH_ALLOCATE),
                (FREE_SLOT, DISPATCH_FREE),
            ],
        )?;
        Some((j.get(l::MEMORY_SYSTEM)?, Self::read(j)?))
    }

    /// The overflow object `0x00146e30` returns: `[0x004798a0]`, a directory
    /// pool once something has built it. `None` while it is not built, which
    /// retail builds from the kernel's allocator and the model does not.
    fn overflow(j: &Journal) -> Option<u32> {
        Some(j.get(l::OVERFLOW_POOL)?).filter(|&pool| pool != 0)
    }

    /// `0x001472c0`. Mode 1 is the directory pool alone. Otherwise the
    /// class pool, then the borrowed directory pool, then the overflow
    /// object's pool; `None` when every pool answers null and the overflow
    /// object is not built yet.
    pub fn allocate(&self, j: &mut Journal, size: u32) -> Option<u32> {
        self.allocate_in(j, size, self.pages)
    }

    /// [`System::allocate`] with the class pool under `pages`.
    pub fn allocate_in(&self, j: &mut Journal, size: u32, pages: ClassPages) -> Option<u32> {
        if self.mode == 1 {
            return directory_allocate(j, self.directory, size);
        }
        let from_classes = class_allocate_in(j, self.classes, size, pages)?;
        if from_classes != 0 {
            return Some(from_classes);
        }
        if self.borrowed == 0 {
            return None;
        }
        match directory_allocate(j, self.borrowed, size)? {
            0 => {
                let overflow = Self::overflow(j)?;
                let block = directory_allocate(j, overflow, size)?;
                (block != 0).then_some(block)
            }
            block => Some(block),
        }
    }

    /// `0x00147320`: the pool whose address range holds `ptr` takes it back,
    /// and past every range the overflow object's pool. Ranges compare
    /// signed, as retail's `jg`/`jge` do.
    pub fn free(&self, j: &mut Journal, ptr: u32, size: u32) -> Option<()> {
        self.free_in(j, ptr, size, self.pages)
    }

    /// [`System::free`] with the class pool under `pages`: a block on a
    /// page past the counters goes back to the class pool too. Retail's
    /// `0x00147320` bounds the class pool at its counters (`classes +
    /// 0xf0340`, an immediate), so such a block needs this route.
    pub fn free_in(&self, j: &mut Journal, ptr: u32, size: u32, pages: ClassPages) -> Option<()> {
        if ptr == 0 {
            return Some(());
        }
        let at = ptr as i32;
        let classes = self.classes as i32;
        if classes.wrapping_add(l::CLASS_PAGES as i32) <= at
            && at <= classes.wrapping_add(l::CLASS_PAGE_COUNT as i32)
        {
            return class_free(j, self.classes, ptr, size);
        }
        if !pages.is_retail()
            && pages.page(self.classes, l::CLASS_PAGE_MAX) as i32 <= at
            && at < pages.page(self.classes, pages.max) as i32
        {
            return class_free(j, self.classes, ptr, size);
        }
        let directory = self.directory as i32;
        if directory.wrapping_add(0x30) <= at && at <= directory.wrapping_add(0x15030) {
            directory_free(j, self.directory, ptr)?;
            return Some(());
        }
        let borrowed = self.borrowed;
        let (base, bytes) = (j.get(borrowed.checked_add(l::DIR_BASE)?)?, j.get(borrowed + l::DIR_BYTES)?);
        if base as i32 <= at && at <= (base as i32).wrapping_add(bytes as i32) {
            directory_free(j, borrowed, ptr)?;
            return Some(());
        }
        let overflow = Self::overflow(j)?;
        directory_free(j, overflow, ptr)?;
        Some(())
    }
}

/// `table[slot] == entry` for each pair, `table` being `[[0x00480118]]`.
fn table_holds(j: &Journal, slots: &[(u32, u32)]) -> Option<()> {
    let table = j.get(j.get(l::MEMORY_SYSTEM)?)?;
    for &(slot, entry) in slots {
        if j.get(table.wrapping_add(slot))? != entry {
            return None;
        }
    }
    Some(())
}

/// The class `0x2d7020` asks the dispatcher for, and the smallest block.
pub const LIFO_CLASS: u32 = 0x12;
pub const LIFO_MINIMUM: u32 = 0x1000;

/// `0x002d7020`: the new overflow block becomes `this`'s descriptor, the
/// old descriptor is saved in the block's header. Returns the payload.
pub fn lifo_allocate(sys: &System, j: &mut Journal, this: u32, request: u32) -> Option<u32> {
    if request > i32::MAX as u32 {
        return None;
    }
    let bytes = Lifo::block_bytes(request, LIFO_MINIMUM)?;
    let block = sys.allocate(j, bytes)?;
    if block == 0 {
        return None;
    }
    let descriptor = this.checked_add(l::POOL_LIFO_CURSOR)?;
    for i in 0..4 {
        j.put(block + 4 * i, j.get(descriptor + 4 * i)?)?;
    }
    let lifo = Lifo::push(block, bytes, request)?;
    j.put(this + l::POOL_LIFO_REMAINING, lifo.remaining)?;
    j.put(this + l::POOL_LIFO_BLOCK, lifo.block)?;
    j.put(this + l::POOL_LIFO_PAYLOAD, lifo.payload)?;
    j.put(this + l::POOL_LIFO_CURSOR, lifo.cursor)?;
    Some(lifo.payload)
}

/// `0x002d7090`: the descriptor returns to the saved one and the block
/// goes back to the dispatcher, sized remaining + `request` + 16.
pub fn lifo_free(sys: &System, j: &mut Journal, this: u32, request: u32) -> Option<()> {
    let payload = j.get(this + l::POOL_LIFO_PAYLOAD)?;
    let remaining = j.get(this + l::POOL_LIFO_REMAINING)?;
    let block = payload.wrapping_sub(Lifo::HEADER_BYTES);
    let bytes = remaining.wrapping_add(request).wrapping_add(Lifo::HEADER_BYTES);
    for i in 0..4 {
        j.put(this + l::POOL_LIFO_CURSOR + 4 * i, j.get(block + 4 * i)?)?;
    }
    sys.free(j, block, bytes)
}

// ---- the entries by address ------------------------------------------------

/// The dispatcher's allocate and free chunk, its table's `vt[+0x10]` and
/// `vt[+0x14]` ([`System::allocate`], [`System::free`]).
pub const DISPATCH_ALLOCATE: u32 = 0x0014_72c0;
pub const DISPATCH_FREE: u32 = 0x0014_7320;
/// The LIFO's stack overflow and underflow (the block push and pop), a
/// pool's `vt[+0x24]` and `vt[+0x28]` ([`lifo_allocate`], [`lifo_free`]).
pub const LIFO_ALLOCATE: u32 = 0x002d_7020;
pub const LIFO_FREE: u32 = 0x002d_7090;

/// One call of an entry this model covers, as the entry reads it: `this`
/// from `ecx`, the rest from its stack words. A caller that reads the
/// target from a table at the call decodes it by that target, so a table
/// that holds another function is no [`Call`] and stays the guest's call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// `0x0022c300 (size, tag)`: [`directory_allocate`].
    DirectoryAllocate { pool: u32, size: u32 },
    /// `0x0022c320 (block, size, tag)`: [`directory_free`].
    DirectoryFree { pool: u32, block: u32 },
    /// `0x001472c0 (size, class)`: [`System::allocate`]; the class word is
    /// one the pools ignore.
    Allocate { size: u32 },
    /// `0x00147320 (block, size, tag)`: [`System::free`].
    Free { block: u32, size: u32 },
    /// `0x002d7020 (request)`: [`lifo_allocate`] on `this`'s descriptor.
    LifoAllocate { this: u32, request: u32 },
    /// `0x002d7090 (block, request)`: [`lifo_free`]; the block word is
    /// unused, the descriptor names the block.
    LifoFree { this: u32, request: u32 },
}

/// What a [`Call`] leaves in `eax`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Returned {
    /// The block, the guest's null, or the directory's new count.
    Eax(u32),
    /// A free whose `eax` no caller reads: the LIFO pop's, and the
    /// dispatcher free's (its pool free's scratch).
    Unread,
}

impl Call {
    /// The call `entry` makes of `this` and its stack words `args`, first
    /// first; `None` for an entry the model does not cover, or too few
    /// words.
    pub fn decode(entry: u32, this: u32, args: &[u32]) -> Option<Self> {
        let arg = |i: usize| args.get(i).copied();
        Some(match entry {
            DIRECTORY_ALLOCATE => Self::DirectoryAllocate { pool: this, size: arg(0)? },
            DIRECTORY_FREE => Self::DirectoryFree { pool: this, block: arg(0)? },
            DISPATCH_ALLOCATE => Self::Allocate { size: arg(0)? },
            DISPATCH_FREE => Self::Free { block: arg(0)?, size: arg(1)? },
            LIFO_ALLOCATE => Self::LifoAllocate { this, request: arg(0)? },
            LIFO_FREE => Self::LifoFree { this, request: arg(1)? },
            _ => return None,
        })
    }

    /// The stack bytes the entry's `ret` pops.
    pub const fn pop(&self) -> u32 {
        match self {
            Self::LifoAllocate { .. } => 4,
            Self::DirectoryAllocate { .. } | Self::Allocate { .. } | Self::LifoFree { .. } => 8,
            Self::DirectoryFree { .. } | Self::Free { .. } => 12,
        }
    }

    /// The entry on `j`. The dispatcher's routes read the pools once, under
    /// the page limit the heap was made at ([`System::read`]). `None` is a
    /// route the model declines (an overflow pool not built yet, a class free over
    /// `0x2000` bytes, a foreign vtable, an unreadable word); the journal's
    /// writes are then the caller's to drop.
    pub fn run(&self, j: &mut Journal) -> Option<Returned> {
        Some(match *self {
            Self::DirectoryAllocate { pool, size } => Returned::Eax(directory_allocate(j, pool, size)?),
            Self::DirectoryFree { pool, block } => Returned::Eax(directory_free(j, pool, block)?),
            Self::Allocate { size } => Returned::Eax(System::read(j)?.allocate(j, size)?),
            Self::Free { block, size } => {
                System::read(j)?.free(j, block, size)?;
                Returned::Unread
            }
            Self::LifoAllocate { this, request } => Returned::Eax(lifo_allocate(&System::read(j)?, j, this, request)?),
            Self::LifoFree { this, request } => {
                lifo_free(&System::read(j)?, j, this, request)?;
                Returned::Unread
            }
        })
    }
}

// ---- the memory system's init and quit ------------------------------------

/// The size class `0x0022c3e0`'s compare ladder gives a size up to
/// `0x2000`; the ladder's tops, then the whole page for the rest.
fn size_class(size: u32) -> u32 {
    const TOPS: [u32; 15] = [8, 0x10, 0x20, 0x30, 0x40, 0x60, 0x80, 0xa0, 0xc0, 0x100, 0x140, 0x200, 0x400, 0x800, 0x1000];
    TOPS.iter().position(|&top| size <= top).map_or(16, |i| i as u32 + 1)
}

/// `0x0022c3e0` (`this` in `esi`): a class pool built over zeroed counters.
/// Every list head and count is cleared, the size tables are filled (the
/// byte table for sizes up to `0x200`, the large table for each
/// kilobyte up to `0x2000`; a class's size is the largest size that
/// maps to it), and the LIFO descriptor points at the scratch area
/// `CLASS_LIFO_AT` rounded down to 16. Returns `this`.
pub fn class_construct(j: &mut Journal, this: u32) -> Option<u32> {
    j.put(this + l::POOL_REFS, 1)?;
    j.put(this + l::POOL_LIFO_PAYLOAD, u32::MAX)?;
    j.put(this + l::POOL_LIFO_CURSOR, 0)?;
    j.put(this + l::POOL_LIFO_REMAINING, 0)?;
    j.put(this + l::POOL_LIFO_BLOCK, 0)?;
    j.put(this, l::CLASS_VTABLE)?;
    for i in 0..l::CLASSES {
        for table in [l::CLASS_ALLOCATIONS, l::CLASS_CHARGED, l::CLASS_FREE, l::CLASS_FREE_HEADS] {
            j.put(this + table + 4 * i, 0)?;
        }
    }
    for off in [l::CLASS_PAGE_BASE, l::CLASS_PAGE_LIMIT, l::CLASS_PAGE_CURSOR, l::CLASS_PAGE_COUNT] {
        j.put(this + off, 0)?;
    }
    let mut sizes = [0u32; l::CLASSES as usize];
    for size in 0..=0x200u32 {
        let class = size_class(size);
        j.put_byte(this + l::CLASS_BY_SIZE + size, class as u8)?;
        sizes[class as usize] = size;
    }
    for (k, size) in (0x400..0x2400u32).step_by(0x400).enumerate() {
        let class = size_class(size);
        j.put(this + l::CLASS_BY_KILOBYTE + 4 * k as u32, class)?;
        sizes[class as usize] = size;
    }
    // Class 0 is never written.
    for (class, size) in sizes.iter().enumerate().skip(1) {
        j.put(this + l::CLASS_SIZES + 4 * class as u32, *size)?;
    }
    for i in 0..4 {
        j.put(this + l::CLASS_PAGES_CARVED + 4 * i, 0)?;
    }
    j.put(this + l::CLASS_PAGE_BYTES_AT, l::CLASS_PAGE_BYTES)?;
    j.put(this + l::CLASS_PAGE_BYTES_AT + 4, l::CLASS_SMALL_BLOCKS)?;
    j.put(this + l::POOL_LIFO_CURSOR, this.wrapping_add(l::CLASS_LIFO_AT) & !0xf)?;
    j.put(this + l::POOL_LIFO_REMAINING, l::CLASS_LIFO_BYTES)?;
    Some(this)
}

/// `0x00146a20`: the directory pool at the heap's base and the class pool
/// above it, the mode set to 1 (the directory pool alone), the flag byte
/// and the minus-one word set, the initialisation count raised. A heap
/// that failed to reserve (base 0) gets no directory pool but still the
/// class constructor at `CLASS_POOL_AT`, as retail's `lea` does.
pub fn init(j: &mut Journal) -> Option<()> {
    let base = j.get(crate::heap::BASE_GLOBAL)?;
    j.put(l::MEM_MINUS_ONE, u32::MAX)?;
    j.put(l::POOL_MODE, 1)?;
    j.put_byte(l::MEM_FLAG, 1)?;
    if base == 0 {
        j.put(l::DIRECTORY_POOL, 0)?;
    } else {
        j.put(base + l::POOL_REFS, 1)?;
        j.put(base + l::POOL_LIFO_CURSOR, 0)?;
        j.put(base + l::POOL_LIFO_REMAINING, 0)?;
        j.put(base + l::POOL_LIFO_BLOCK, 0)?;
        j.put(base + l::POOL_LIFO_PAYLOAD, u32::MAX)?;
        j.put(base + l::DIR_BASE, base + l::DIRECTORY_AT)?;
        j.put(base + l::DIR_BYTES, l::DIRECTORY_POOL_BYTES)?;
        j.put(base + l::DIR_COUNT, 0)?;
        j.put(base, l::DIRECTORY_VTABLE)?;
        j.put(l::DIRECTORY_POOL, base)?;
    }
    let class_at = base.wrapping_add(l::CLASS_POOL_AT);
    if class_at == 0 {
        j.put(l::CLASS_POOL, 0)?;
    } else {
        class_construct(j, class_at)?;
        j.put(l::CLASS_POOL, class_at)?;
    }
    let inits = j.get(l::MEM_INITS)?;
    j.put(l::MEM_INITS, inits.wrapping_add(1))
}

/// `pool->vt[+0x20](0)`: only `0x001470f0` is modelled, which stores the
/// base pool vtable in the object. Any other function declines.
fn release_pool(j: &mut Journal, pool: u32) -> Option<()> {
    let vt = j.get(pool)?;
    if j.get(vt.wrapping_add(l::POOL_RELEASE_SLOT))? != l::POOL_RELEASE {
        return None;
    }
    j.put(pool, l::POOL_BASE_VTABLE)
}

/// The overflow pool `[0x004798a0]` is built lazily (`0x00146e30`) and its
/// teardown runs `0x0012d520` on its block; neither is modelled, so a quit
/// that finds one declines (a named gap in the caller).
fn overflow_absent(j: &Journal) -> Option<()> {
    (j.get(l::OVERFLOW_POOL)? == 0).then_some(())
}

/// `0x00146de0`: the borrowed pool, when there is one, is released and its
/// global and the lent byte cleared; then the overflow pool (declined when
/// present).
pub fn quit_borrowed(j: &mut Journal) -> Option<()> {
    let pool = j.get(l::BORROWED_POOL)?;
    if pool != 0 {
        release_pool(j, pool)?;
        j.put(l::BORROWED_POOL, 0)?;
        j.put_byte(l::BORROWED_LENT, 0)?;
    }
    overflow_absent(j)
}

/// `0x00146ac0`: the borrowed pool (`0x00146de0`), the overflow pool, then
/// the directory and class pools released and their globals, the mode and
/// the flag byte zeroed. The base `[0x00479888]`, the minus-one word and the
/// initialisation count stay. A null directory or class pool is a call
/// through null in retail and declines here.
pub fn quit(j: &mut Journal) -> Option<()> {
    if j.get(l::BORROWED_POOL)? != 0 {
        quit_borrowed(j)?;
    }
    overflow_absent(j)?;
    let directory = j.get(l::DIRECTORY_POOL)?;
    if directory == 0 {
        return None;
    }
    release_pool(j, directory)?;
    let class = j.get(l::CLASS_POOL)?;
    if class == 0 {
        return None;
    }
    j.put(l::DIRECTORY_POOL, 0)?;
    release_pool(j, class)?;
    j.put(l::CLASS_POOL, 0)?;
    j.put(l::POOL_MODE, 0)?;
    j.put_byte(l::MEM_FLAG, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent occupancy model: try every aligned offset against
    /// the byte ranges in an ascending list. All fixture sizes are positive.
    fn reference(bytes: u32, live: &[Block], request: u32) -> Option<Block> {
        let limit = bytes.checked_sub((live.len() as u32 + 1) * 8)?;
        if live.iter().map(|b| b.offset + b.bytes).max().unwrap_or(0) >= limit {
            return None;
        }
        (0..limit).step_by(16).find_map(|offset| {
            let end = offset + request;
            (end <= limit && live.iter().all(|b| end <= b.offset || offset >= b.offset + b.bytes))
                .then_some(Block { offset, bytes: request })
        })
    }

    #[test]
    fn fragmented_pool_matches_byte_range_first_fit() {
        let bytes = 809;
        let mut pool = Pool::gather(bytes, vec![]).unwrap();
        let mut live = Vec::new();
        let mut seed = 17u32;
        for _ in 0..2000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if seed & 3 == 0 && !live.is_empty() {
                let index = (seed >> 8) as usize % live.len();
                let block: Block = live.remove(index);
                pool.free(block.offset);
            } else {
                let request = 1 + (seed >> 12) % 57;
                let want = reference(bytes, &live, request);
                assert_eq!(pool.allocate(request), want);
                if let Some(block) = want {
                    live.push(block);
                    live.sort_by_key(|b| b.offset);
                }
            }
            assert_eq!(pool.blocks(), live.as_slice());
        }
    }

    #[test]
    fn end_of_directory_precedes_hole_search() {
        let block = Block { offset: 32, bytes: 32 };
        let mut pool = Pool::gather(80, vec![block]).unwrap();
        assert_eq!(pool.allocate(1), None);
        pool.free(block.offset + 1);
        assert_eq!(pool.blocks(), &[block]);
    }

    #[test]
    fn zero_sized_allocations_share_an_offset_and_free_the_first() {
        let mut pool = Pool::gather(128, vec![]).unwrap();
        pool.allocate(8).unwrap();
        let zero = pool.allocate(0).unwrap();
        assert_eq!(zero.offset, 0);
        pool.free(0);
        assert_eq!(pool.blocks(), &[Block { offset: 0, bytes: 8 }]);
    }
}

#[cfg(test)]
mod retail_tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            Some(*self.0.get(&addr).unwrap_or(&0))
        }
    }

    impl Heap {
        fn run<T>(&mut self, f: impl FnOnce(&mut Journal) -> Option<T>) -> Option<T> {
            let mut j = Journal::new(&*self);
            let r = f(&mut j)?;
            let w = j.finish();
            self.0.extend(w);
            Some(r)
        }
        fn w(&self, a: u32) -> u32 {
            self.0.get(&a).copied().unwrap_or(0)
        }
    }

    const DIR: u32 = 0x1000_0000;
    const DIR_BYTES_: u32 = 0x15000;
    const CLS: u32 = 0x2000_0000;

    fn vtables(h: &mut Heap) {
        for (i, v) in [0x22c0a0, 0x22c0c0, 0x22c0d0, 0x22c280, 0x22c300, 0x22c320].into_iter().enumerate() {
            h.0.insert(l::DIRECTORY_VTABLE + 4 * i as u32, v);
        }
        h.0.insert(l::CLASS_VTABLE + 0x10, 0x22c830);
        h.0.insert(l::CLASS_VTABLE + 0x14, 0x22ca00);
    }

    fn directory(h: &mut Heap, at: u32) {
        h.0.insert(at, l::DIRECTORY_VTABLE);
        h.0.insert(at + l::DIR_BASE, at + 0x30);
        h.0.insert(at + l::DIR_BYTES, DIR_BYTES_);
        h.0.insert(at + l::DIR_COUNT, 0);
    }

    /// The constructor `0x0022c3e0`'s tables for the classes the tests use.
    fn classes(h: &mut Heap, at: u32) {
        h.0.insert(at, l::CLASS_VTABLE);
        let ladder = [(8, 1), (0x10, 2), (0x20, 3), (0x30, 4), (0x40, 5), (0x60, 6), (0x80, 7), (0xa0, 8),
            (0xc0, 9), (0x100, 10), (0x140, 11), (0x200, 12)];
        for (size, class) in ladder {
            h.0.insert(at + l::CLASS_SIZES + 4 * class, size);
        }
        for (size, class) in [(0x400, 13), (0x800, 14), (0x1000, 15), (0x2000, 16)] {
            h.0.insert(at + l::CLASS_SIZES + 4 * class, size);
        }
        // Byte table: one word holds four sizes.
        for s in 0..=0x200u32 {
            let class = ladder.iter().find(|(m, _)| s <= *m).unwrap().1;
            let a = (at + l::CLASS_BY_SIZE + s) & !3;
            let old = h.w(a);
            let sh = 8 * ((at + l::CLASS_BY_SIZE + s) & 3);
            h.0.insert(a, (old & !(0xff << sh)) | (class << sh));
        }
        for (k, class) in [13, 14, 15, 15, 16, 16, 16, 16].into_iter().enumerate() {
            h.0.insert(at + l::CLASS_BY_KILOBYTE + 4 * k as u32, class);
        }
    }

    fn directory_blocks(h: &Heap, at: u32) -> Vec<(u32, u32)> {
        let base = h.w(at + l::DIR_BASE);
        (0..h.w(at + l::DIR_COUNT))
            .map(|i| {
                let s = directory_slot(base, DIR_BYTES_, i);
                (h.w(s), h.w(s + 4))
            })
            .collect()
    }

    #[test]
    fn directory_allocates_in_first_fit_order_and_writes_the_slots() {
        let mut h = Heap::default();
        vtables(&mut h);
        directory(&mut h, DIR);
        let base = DIR + 0x30;
        assert_eq!(h.run(|j| directory_allocate(j, DIR, 40)), Some(base));
        assert_eq!(h.run(|j| directory_allocate(j, DIR, 8)), Some(base + 48));
        assert_eq!(h.run(|j| directory_allocate(j, DIR, 100)), Some(base + 64));
        assert_eq!(directory_blocks(&h, DIR), [(0, 40), (48, 8), (64, 100)]);
        // Freeing the middle block opens a hole the next small one takes.
        assert_eq!(h.run(|j| directory_free(j, DIR, base + 48)), Some(2));
        assert_eq!(directory_blocks(&h, DIR), [(0, 40), (64, 100)]);
        // The vacated last slot keeps its stale words.
        let last = directory_slot(base, DIR_BYTES_, 2);
        assert_eq!((h.w(last), h.w(last + 4)), (64, 100));
        assert_eq!(h.run(|j| directory_allocate(j, DIR, 16)), Some(base + 48));
        assert_eq!(directory_blocks(&h, DIR), [(0, 40), (48, 16), (64, 100)]);
        // A miss changes nothing.
        let before = h.0.clone();
        assert_eq!(h.run(|j| directory_free(j, DIR, base + 1)), Some(0));
        assert_eq!(h.0, before);
    }

    #[test]
    fn directory_full_returns_null_and_a_foreign_vtable_declines() {
        let mut h = Heap::default();
        vtables(&mut h);
        directory(&mut h, DIR);
        assert_eq!(h.run(|j| directory_allocate(j, DIR, DIR_BYTES_)), Some(0));
        assert_eq!(h.w(DIR + l::DIR_COUNT), 0);
        h.0.insert(DIR, 0x1234);
        assert_eq!(h.run(|j| directory_allocate(j, DIR, 8)), None);
    }

    #[test]
    fn class_pool_carves_a_page_and_hands_blocks_back_last_carved_first() {
        let mut h = Heap::default();
        vtables(&mut h);
        classes(&mut h, CLS);
        let page = CLS + l::CLASS_PAGES;
        let w = 4 * 4;
        assert_eq!(h.run(|j| class_allocate(j, CLS, 40)), Some(page));
        assert_eq!(h.w(CLS + l::CLASS_PAGE_COUNT), 1);
        assert_eq!(h.w(CLS + l::CLASS_PAGES_CARVED), 1);
        assert_eq!(h.w(CLS + l::CLASS_PAGE_LIMIT), page + 0x1fc0);
        // Five blocks carved after the first: 0x30 each until 0x100 is reached.
        assert_eq!(h.w(CLS + l::CLASS_CHARGED + w), 6);
        assert_eq!(h.w(CLS + l::CLASS_FREE + w), 5);
        assert_eq!(h.w(CLS + l::CLASS_ALLOCATIONS + w), 1);
        assert_eq!(h.w(CLS + l::CLASS_FREE_HEADS + w), page + 0xf0);
        assert_eq!(h.w(CLS + l::CLASS_PAGE_CURSOR), page + 0x120);
        assert_eq!(h.w(page + 0xf0), page + 0xc0);
        assert_eq!(h.w(page + 0x30), 0);
        assert_eq!(h.run(|j| class_allocate(j, CLS, 40)), Some(page + 0xf0));
        assert_eq!(h.w(CLS + l::CLASS_FREE + w), 4);
        assert_eq!(h.w(CLS + l::CLASS_ALLOCATIONS + w), 2);
        assert_eq!(h.run(|j| class_free(j, CLS, page + 0xf0, 40)), Some(()));
        assert_eq!(h.w(CLS + l::CLASS_FREE + w), 5);
        assert_eq!(h.w(CLS + l::CLASS_ALLOCATIONS + w), 1);
        assert_eq!(h.w(CLS + l::CLASS_FREE_HEADS + w), page + 0xf0);
        assert_eq!(h.w(page + 0xf0), page + 0xc0);
    }

    #[test]
    fn class_pool_large_class_takes_a_whole_page_and_exhaustion_counts_the_call() {
        let mut h = Heap::default();
        vtables(&mut h);
        classes(&mut h, CLS);
        let w = 4 * 16;
        assert_eq!(h.run(|j| class_allocate(j, CLS, 0x2000)), Some(CLS + l::CLASS_PAGES));
        assert_eq!(h.w(CLS + l::CLASS_CHARGED + w), 1);
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, l::CLASS_PAGE_MAX);
        assert_eq!(h.run(|j| class_allocate(j, CLS, 0x1800)), Some(0));
        assert_eq!(h.w(CLS + l::CLASS_ALLOCATIONS + w), 2);
        assert_eq!(h.run(|j| class_allocate(j, CLS, 0x2001)), Some(0));
        assert_eq!(h.run(|j| class_free(j, CLS, CLS + 0x5000, 0x2001)), None);
    }

    fn system(h: &mut Heap, mode: u32) -> System {
        vtables(h);
        directory(h, DIR);
        classes(h, CLS);
        h.0.insert(l::POOL_MODE, mode);
        h.0.insert(l::DIRECTORY_POOL, DIR);
        h.0.insert(l::CLASS_POOL, CLS);
        h.run(|j| System::read(j)).unwrap()
    }

    #[test]
    fn lifo_pushes_an_overflow_block_and_pops_it() {
        let mut h = Heap::default();
        let sys = system(&mut h, 1);
        let this = 0x3000_0000;
        for (i, v) in [0xaaa0, 0xbbb0, 0xccc0, 0xddd0].into_iter().enumerate() {
            h.0.insert(this + l::POOL_LIFO_CURSOR + 4 * i as u32, v);
        }
        let payload = h.run(|j| lifo_allocate(&sys, j, this, 0x20)).unwrap();
        let block = DIR + 0x30;
        assert_eq!(payload, block + 16);
        // The old descriptor sits in the block header.
        assert_eq!([h.w(block), h.w(block + 4), h.w(block + 8), h.w(block + 12)], [0xaaa0, 0xbbb0, 0xccc0, 0xddd0]);
        assert_eq!(h.w(this + l::POOL_LIFO_CURSOR), payload + 0x20);
        assert_eq!(h.w(this + l::POOL_LIFO_REMAINING), 0x1000 - 0x20);
        assert_eq!(h.w(this + l::POOL_LIFO_BLOCK), block);
        assert_eq!(h.w(this + l::POOL_LIFO_PAYLOAD), payload);
        assert_eq!(directory_blocks(&h, DIR), [(0, 0x1010)]);
        // A request over the minimum sizes the block by the request.
        let big = h.run(|j| lifo_allocate(&sys, j, this, 0x2000)).unwrap();
        assert_eq!(directory_blocks(&h, DIR), [(0, 0x1010), (0x1010, 0x2010)]);
        assert_eq!(h.w(this + l::POOL_LIFO_REMAINING), 0);
        assert_eq!(big, DIR + 0x30 + 0x1010 + 16);
        h.run(|j| lifo_free(&sys, j, this, 0x2000)).unwrap();
        assert_eq!(h.w(this + l::POOL_LIFO_CURSOR), payload + 0x20);
        h.run(|j| lifo_free(&sys, j, this, 0x20)).unwrap();
        assert_eq!(h.w(this + l::POOL_LIFO_CURSOR), 0xaaa0);
        assert_eq!(h.w(this + l::POOL_LIFO_PAYLOAD), 0xddd0);
        assert_eq!(directory_blocks(&h, DIR), Vec::<(u32, u32)>::new());
    }

    #[test]
    fn a_call_decodes_by_its_entry_and_pops_its_frame() {
        let this = 0x3000_0000;
        assert_eq!(Call::decode(0x22c300, DIR, &[40, 7]), Some(Call::DirectoryAllocate { pool: DIR, size: 40 }));
        assert_eq!(Call::decode(0x22c320, DIR, &[DIR + 0x30, 40, 7]), Some(Call::DirectoryFree { pool: DIR, block: DIR + 0x30 }));
        assert_eq!(Call::decode(DISPATCH_ALLOCATE, this, &[0x40, 0x12]), Some(Call::Allocate { size: 0x40 }));
        assert_eq!(Call::decode(DISPATCH_FREE, this, &[0x1234, 0x40, 0x12]), Some(Call::Free { block: 0x1234, size: 0x40 }));
        assert_eq!(Call::decode(LIFO_ALLOCATE, this, &[0x20]), Some(Call::LifoAllocate { this, request: 0x20 }));
        assert_eq!(Call::decode(LIFO_FREE, this, &[0x5678, 0x20]), Some(Call::LifoFree { this, request: 0x20 }));
        // Another function in the slot, or a frame short of the words it reads, is no call.
        assert_eq!(Call::decode(0x0070_0100, this, &[0x40, 0x12]), None);
        assert_eq!(Call::decode(DISPATCH_FREE, this, &[0x1234]), None);
        let pops = [(0x22c300, 8), (0x22c320, 12), (DISPATCH_ALLOCATE, 8), (DISPATCH_FREE, 12), (LIFO_ALLOCATE, 4), (LIFO_FREE, 8)];
        for (entry, pop) in pops {
            assert_eq!(Call::decode(entry, this, &[0; 3]).unwrap().pop(), pop, "{entry:#x}");
        }
    }

    /// Each call runs the function its entry names: the same words as the
    /// function itself on the same heap, and a declined route writes nothing.
    #[test]
    fn a_call_runs_what_its_entry_runs() {
        let mut direct = Heap::default();
        let sys = system(&mut direct, 1);
        let mut called = Heap::default();
        system(&mut called, 1);
        let this = 0x3000_0000;
        let block = direct.run(|j| sys.allocate(j, 0x40)).unwrap();
        assert_eq!(called.run(|j| Call::Allocate { size: 0x40 }.run(j)), Some(Returned::Eax(block)));
        let payload = direct.run(|j| lifo_allocate(&sys, j, this, 0x20)).unwrap();
        assert_eq!(called.run(|j| Call::LifoAllocate { this, request: 0x20 }.run(j)), Some(Returned::Eax(payload)));
        direct.run(|j| lifo_free(&sys, j, this, 0x20)).unwrap();
        assert_eq!(called.run(|j| Call::LifoFree { this, request: 0x20 }.run(j)), Some(Returned::Unread));
        direct.run(|j| sys.free(j, block, 0x40)).unwrap();
        assert_eq!(called.run(|j| Call::Free { block, size: 0x40 }.run(j)), Some(Returned::Unread));
        assert_eq!(called.0, direct.0);
        // The directory's own entries answer its count on a free.
        let at = called.run(|j| Call::DirectoryAllocate { pool: DIR, size: 8 }.run(j));
        assert_eq!(at, Some(Returned::Eax(DIR + 0x30)));
        assert_eq!(called.run(|j| Call::DirectoryFree { pool: DIR, block: DIR + 0x30 }.run(j)), Some(Returned::Eax(0)));
        // A block no pool's range holds is the overflow pool's, not built here: declined, nothing written.
        let before = called.0.clone();
        assert_eq!(called.run(|j| Call::Free { block: 0x0800_0000, size: 0x40 }.run(j)), None);
        assert_eq!(called.0, before);
    }

    #[test]
    fn class_mode_routes_the_lifo_block_to_its_free_list() {
        let mut h = Heap::default();
        let sys = system(&mut h, 2);
        let this = 0x3000_0000;
        let payload = h.run(|j| lifo_allocate(&sys, j, this, 0x100)).unwrap();
        // 0x1010 bytes is class 16, whose block is a whole page.
        let w = 4 * 16;
        assert_eq!(h.w(CLS + l::CLASS_CHARGED + w), 1);
        assert_eq!(payload, CLS + l::CLASS_PAGES + 16);
        h.run(|j| lifo_free(&sys, j, this, 0x100)).unwrap();
        assert_eq!(h.w(CLS + l::CLASS_FREE_HEADS + w), CLS + l::CLASS_PAGES);
        assert_eq!(h.w(CLS + l::CLASS_FREE + w), 1);
    }

    #[test]
    fn a_failed_class_and_borrowed_route_declines_without_writes() {
        let mut h = Heap::default();
        let sys = system(&mut h, 2);
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, l::CLASS_PAGE_MAX);
        let before = h.0.clone();
        let this = 0x3000_0000;
        assert_eq!(h.run(|j| lifo_allocate(&sys, j, this, 0x100)), None);
        assert_eq!(h.0, before);
    }

    /// With the class pool full and the borrowed pool without room, the
    /// dispatcher asks the overflow object (`0x00146e30`) for its pool:
    /// the model declines until `[0x004798a0]` holds one, then allocates
    /// from it and takes a block back by address when no other range
    /// holds it.
    #[test]
    fn the_overflow_pool_takes_what_the_other_pools_cannot_once_it_is_built() {
        const BORROWED: u32 = 0x3000_0000;
        const OVERFLOW: u32 = 0x3100_0000;
        let mut h = Heap::default();
        system(&mut h, 2);
        directory(&mut h, BORROWED);
        h.0.insert(BORROWED + l::DIR_BYTES, 0x10);
        h.0.insert(l::BORROWED_POOL, BORROWED);
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, l::CLASS_PAGE_MAX);
        let sys = h.run(|j| System::read(j)).unwrap();

        let before = h.0.clone();
        assert_eq!(h.run(|j| sys.allocate(j, 0x40)), None, "no overflow pool built yet");
        assert_eq!(h.run(|j| sys.free(j, OVERFLOW + 0x30, 0x40)), None);
        assert_eq!(h.0, before);

        directory(&mut h, OVERFLOW);
        h.0.insert(l::OVERFLOW_POOL, OVERFLOW);
        let block = h.run(|j| sys.allocate(j, 0x40));
        assert_eq!(block, Some(OVERFLOW + 0x30));
        assert_eq!(h.w(OVERFLOW + l::DIR_COUNT), 1);
        assert_eq!(h.run(|j| sys.free(j, OVERFLOW + 0x30, 0x40)), Some(()));
        assert_eq!(h.w(OVERFLOW + l::DIR_COUNT), 0);
        assert_eq!(h.w(BORROWED + l::DIR_COUNT), 0, "the borrowed pool kept nothing");

        // `0x00146e30` builds the object with the directory pool's vtable;
        // an object of any other class is the guest's, nothing written.
        h.0.insert(OVERFLOW, 0x0045_0000);
        let before = h.0.clone();
        assert_eq!(h.run(|j| sys.allocate(j, 0x40)), None);
        assert_eq!(h.run(|j| sys.free(j, OVERFLOW + 0x30, 0x40)), None);
        assert_eq!(h.0, before);
    }

    /// A caller reads the pools through the table, so a table that holds
    /// another function, or lacks the LIFO's push and pop, is no system.
    #[test]
    fn the_tables_slots_decide_whether_the_model_answers() {
        const OBJECT: u32 = 0x0047_98b0;
        const TABLE: u32 = 0x0045_378c;
        let mut h = Heap::default();
        system(&mut h, 1);
        h.0.insert(l::MEMORY_SYSTEM, OBJECT);
        h.0.insert(OBJECT, TABLE);
        assert!(h.run(|j| System::read_dispatched(j)).is_none(), "an empty table");
        h.0.insert(TABLE + ALLOC_SLOT, DISPATCH_ALLOCATE);
        h.0.insert(TABLE + FREE_SLOT, DISPATCH_FREE);
        assert!(h.run(|j| System::read_dispatched(j)).is_some());
        assert!(h.run(|j| System::read_lifo(j)).is_none(), "no push and pop");
        h.0.insert(TABLE + LIFO_PUSH_SLOT, LIFO_ALLOCATE);
        h.0.insert(TABLE + LIFO_POP_SLOT, LIFO_FREE);
        assert_eq!(h.run(|j| System::read_lifo(j)).map(|(object, _)| object), Some(OBJECT));
        h.0.insert(TABLE + FREE_SLOT, 0x0070_0100);
        assert!(h.run(|j| System::read_dispatched(j)).is_none());
        assert!(h.run(|j| System::read_lifo(j)).is_none());
    }

    #[test]
    fn init_builds_both_pools_and_quit_takes_them_down() {
        let mut h = Heap::default();
        let base = 0x0100_0000;
        h.0.insert(crate::heap::BASE_GLOBAL, base);
        h.0.insert(l::DIRECTORY_VTABLE + l::POOL_RELEASE_SLOT, l::POOL_RELEASE);
        h.0.insert(l::CLASS_VTABLE + l::POOL_RELEASE_SLOT, l::POOL_RELEASE);
        h.run(init).unwrap();
        h.run(init).unwrap();
        assert_eq!(h.w(l::MEM_INITS), 2);
        assert_eq!((h.w(l::POOL_MODE), h.w(l::MEM_MINUS_ONE)), (1, u32::MAX));
        assert_eq!((h.w(l::DIRECTORY_POOL), h.w(l::CLASS_POOL)), (base, base + l::CLASS_POOL_AT));
        assert_eq!(h.w(base + l::DIR_BASE), base + l::DIRECTORY_AT);
        // The class pool equals the tables the other tests lay by hand.
        let mut by_hand = Heap::default();
        classes(&mut by_hand, base + l::CLASS_POOL_AT);
        for (a, v) in &by_hand.0 {
            assert_eq!(h.w(*a), *v, "word {a:#x}");
        }
        let at = base + l::CLASS_POOL_AT;
        assert_eq!(h.w(at + l::POOL_LIFO_CURSOR), (at + l::CLASS_LIFO_AT) & !0xf);
        assert_eq!(h.w(at + l::POOL_LIFO_REMAINING), l::CLASS_LIFO_BYTES);

        // An overflow pool is not modelled: nothing is written.
        h.0.insert(l::OVERFLOW_POOL, 0x2222_0000);
        let before = h.0.clone();
        assert_eq!(h.run(quit), None);
        assert_eq!(h.0, before);
        h.0.insert(l::OVERFLOW_POOL, 0);

        h.run(quit).unwrap();
        for g in [l::DIRECTORY_POOL, l::CLASS_POOL, l::POOL_MODE, l::BORROWED_POOL, l::OVERFLOW_POOL] {
            assert_eq!(h.w(g), 0, "global {g:#x}");
        }
        assert_eq!(h.w(base), l::POOL_BASE_VTABLE);
        assert_eq!(h.w(base + l::CLASS_POOL_AT), l::POOL_BASE_VTABLE);
        // The base and the count stay.
        assert_eq!((h.w(crate::heap::BASE_GLOBAL), h.w(l::MEM_INITS)), (base, 2));
    }

    #[test]
    fn retail_pages_are_retails_heap_and_addresses() {
        let r = ClassPages::RETAIL;
        assert!(r.is_retail());
        assert_eq!((r.heap_bytes(), r.reservation()), (0x105470, 0x106470));
        assert_eq!(r.page(CLS, 0), CLS + 0x4340);
        assert_eq!(r.page(CLS, 0x75), CLS + 0x4340 + 0x75 * 0x2000);
        assert_eq!(r.page(CLS, 0x75) + 0x2000, CLS + l::CLASS_PAGE_COUNT, "the last page ends at the counters");
        assert_eq!(ClassPages::of_heap(0x105470), Some(r));
    }

    #[test]
    fn a_raised_limit_skips_the_counter_page_and_grows_the_heap() {
        let p = ClassPages::new(0xf0);
        // Page 0x76 starts one page past the counters.
        assert_eq!(p.page(CLS, 0x76), CLS + l::CLASS_PAGE_COUNT + 0x2000);
        assert_eq!(p.page(CLS, 0x75), ClassPages::RETAIL.page(CLS, 0x75));
        // The last page ends at the heap's end: base + 0x15040 is the pool.
        let base = CLS - l::CLASS_POOL_AT;
        assert_eq!(p.page(CLS, 0xef) + 0x2000, base + p.heap_bytes());
        assert_eq!(p.heap_bytes(), 0x1f_b380);
        assert_eq!(p.reservation(), 0x1f_c380);
        assert_eq!(ClassPages::of_heap(p.heap_bytes()), Some(p));
        assert_eq!(ClassPages::of_heap(p.heap_bytes() + 4), None);
        // The borrowed pool object stays under the skipped page.
        assert!(base + 0x105410 < p.page(CLS, 0x76));
    }

    /// `System::read` takes the limit from the heap's header: a raised
    /// size gives its pages, retail's size, no heap or a size no limit
    /// gives reads retail's.
    #[test]
    fn the_system_reads_the_limit_its_heap_names() {
        let mut h = Heap::default();
        let pages = |h: &mut Heap| system(h, 2).pages;
        assert_eq!(pages(&mut h), ClassPages::RETAIL, "no heap");
        let base = CLS - l::CLASS_POOL_AT;
        let raised = ClassPages::new(0x90);
        h.0.insert(crate::heap::BASE_GLOBAL, base);
        h.0.insert(base - crate::heap::HEADER, raised.heap_bytes());
        assert_eq!(pages(&mut h), raised);
        h.0.insert(base - crate::heap::HEADER, crate::heap::HEAP_SIZE);
        assert_eq!(pages(&mut h), ClassPages::RETAIL);
        h.0.insert(base - crate::heap::HEADER, raised.heap_bytes() + 4);
        assert_eq!(pages(&mut h), ClassPages::RETAIL, "a size no limit gives");
    }

    /// Every word an allocation changed between the counters and the
    /// first page past them: only the page count and the class's counters.
    fn counter_page_writes(before: &HashMap<u32, u32>, h: &Heap) -> Vec<u32> {
        let (lo, hi) = (CLS + l::CLASS_PAGE_COUNT, CLS + l::CLASS_PAGE_COUNT + 0x2000);
        let mut changed: Vec<u32> = h.0.keys().copied()
            .filter(|&a| (lo..hi).contains(&a) && before.get(&a).copied().unwrap_or(0) != h.w(a))
            .collect();
        changed.sort();
        changed
    }

    #[test]
    fn an_allocation_past_page_0x75_skips_the_counters() {
        let mut h = Heap::default();
        vtables(&mut h);
        classes(&mut h, CLS);
        let pages = ClassPages::new(0x78);
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, 0x76);
        let before = h.0.clone();
        // A small class: a fresh page, carved into free blocks.
        let page = h.run(|j| class_allocate_in(j, CLS, 40, pages)).unwrap();
        assert_eq!(page, CLS + l::CLASS_PAGE_COUNT + 0x2000);
        assert_eq!(h.w(CLS + l::CLASS_PAGE_COUNT), 0x77);
        assert_eq!(h.w(CLS + l::CLASS_PAGE_LIMIT), page + 0x1fc0);
        let w = 4 * 4;
        assert_eq!(h.w(CLS + l::CLASS_FREE_HEADS + w), page + 0xf0);
        assert_eq!(
            counter_page_writes(&before, &h),
            [CLS + l::CLASS_PAGE_COUNT, CLS + l::CLASS_CHARGED + w, CLS + l::CLASS_FREE + w]
        );
        // A whole page: the next one up.
        let big = h.run(|j| class_allocate_in(j, CLS, 0x2000, pages)).unwrap();
        assert_eq!(big, page + 0x2000);
        // The limit holds: no page 0x78.
        assert_eq!(h.run(|j| class_allocate_in(j, CLS, 0x2000, pages)), Some(0));
        // Retail's limit gives no page past 0x75, whatever the heap.
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, 0x76);
        assert_eq!(h.run(|j| class_allocate(j, CLS, 0x2000)), Some(0));
    }

    #[test]
    fn a_block_past_the_counters_frees_into_the_class_pool_only_under_its_limit() {
        let mut h = Heap::default();
        let sys = system(&mut h, 2);
        let pages = ClassPages::new(0x78);
        h.0.insert(CLS + l::CLASS_PAGE_COUNT, 0x76);
        let block = h.run(|j| sys.allocate_in(j, 0x2000, pages)).unwrap();
        assert_eq!(block, pages.page(CLS, 0x76));
        let w = 4 * 16;
        // Retail's ranges miss it: no pool takes it back.
        let before = h.0.clone();
        assert_eq!(h.run(|j| sys.free(j, block, 0x2000)), None);
        assert_eq!(h.0, before);
        h.run(|j| sys.free_in(j, block, 0x2000, pages)).unwrap();
        assert_eq!(h.w(CLS + l::CLASS_FREE_HEADS + w), block);
        assert_eq!(h.w(CLS + l::CLASS_FREE + w), 1);
        // And the free list hands it out again.
        assert_eq!(h.run(|j| sys.allocate_in(j, 0x2000, pages)), Some(block));
    }
}
