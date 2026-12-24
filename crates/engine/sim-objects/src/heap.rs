//! The object memory pool's header and block headers as store state
//! (docs/engine/sim-world/sim-world.md, "The object table"): the pool at `[4de2ec]`
//! ([`crate::pool::field`]) and the block header `0x10` bytes before each
//! body. [`crate::pool`] is the guest-memory form of the allocator, the
//! reference this one is tested against; this form runs on the store, so
//! the writers (`bc280`, `bc300`, `18e470`) touch no guest memory.
//! [`BlockPool::scatter`] writes the changed headers back for the guest
//! readers that remain.
//!
//! The block list is the blocks in address order (an allocation places a
//! block between two neighbours, below the lowest or above the highest, and
//! compaction keeps the order), so a block's `+8` (next up) and `+c` (next
//! down) are derived from the map, not stored. A block's state is its size
//! and its owner, the address of the datum body pointer that holds the
//! body's address. Stamps (a debug pool's `"head"` words) are not state
//! the store keeps: a stamped pool panics by name when an allocator would
//! move or place a block.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use guest_layout::{Fault, Mem, MemMut};
use sim_world::{Reader, RestoreError, Writer, kind};

use crate::pool::field;
use crate::writers::HEAP;

/// Bytes of a block's header, before its body.
pub const BLOCK_HEADER: u32 = 0x10;

/// Why the guest's pool could not be read in.
#[derive(Debug, PartialEq, Eq)]
pub enum HeapError {
    Fault(Fault),
    /// The pool's own state disagrees with itself.
    Corrupt(&'static str),
}

impl From<Fault> for HeapError {
    fn from(f: Fault) -> Self {
        HeapError::Fault(f)
    }
}

/// One block: its size (header included, a multiple of 16 for a block the
/// allocator placed) and the owner word it keeps (0 in a fixed pool).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub size: u32,
    pub owner: u32,
}

/// A body the allocator moved: its owner word is the address to rewrite
/// with `body`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub owner: u32,
    pub body: u32,
}

/// What the guest has yet to be told.
#[derive(Debug)]
enum Dirty {
    /// The header and every block the pool holds, whatever it does next.
    All,
    Changed { header: bool, blocks: BTreeSet<u32> },
}

impl Default for Dirty {
    fn default() -> Self {
        Dirty::Changed { header: false, blocks: BTreeSet::new() }
    }
}

/// The pool's header and its blocks.
#[derive(Debug, Default)]
pub struct BlockPool {
    /// The pool header's address (`[4de2ec]`); 0 while none is loaded.
    addr: u32,
    base: u32,
    region: u32,
    free: u32,
    fixed: bool,
    fill_gaps: bool,
    stamped: bool,
    /// Blocks by the address of their header, in address order.
    blocks: BTreeMap<u32, Block>,
    /// What changed since the guest last agreed ([`Self::clear_dirty`]).
    dirty: Mutex<Dirty>,
}

impl PartialEq for BlockPool {
    /// State only: the dirty marks are not state.
    fn eq(&self, o: &Self) -> bool {
        self.same_header(o) && self.blocks == o.blocks
    }
}

impl BlockPool {
    fn same_header(&self, o: &Self) -> bool {
        (self.addr, self.base, self.region, self.free, self.fixed, self.fill_gaps, self.stamped)
            == (o.addr, o.base, o.region, o.free, o.fixed, o.fill_gaps, o.stamped)
    }
}

fn rd<M: Mem + ?Sized>(m: &M, at: u32) -> Result<u32, Fault> {
    let mut b = [0u8; 4];
    m.read_bytes(at, &mut b)?;
    Ok(u32::from_le_bytes(b))
}

#[cfg(test)]
fn wr<M: MemMut + ?Sized>(m: &mut M, at: u32, v: u32) -> Result<(), Fault> {
    m.write_bytes(at, &v.to_le_bytes())
}

/// A block header's four words (size, owner, next up, next down), in one read.
fn block_words<M: Mem + ?Sized>(m: &M, at: u32) -> Result<[u32; 4], Fault> {
    let mut b = [0u8; BLOCK_HEADER as usize];
    m.read_bytes(at, &mut b)?;
    let w = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    Ok([w(0), w(4), w(8), w(12)])
}

impl BlockPool {
    /// An independent pool with the same saved state. As with `decode`,
    /// derived dirty marks start fresh and cover the whole pool.
    pub(crate) fn frame_copy(&self) -> Self {
        let copy = Self {
            addr: self.addr,
            base: self.base,
            region: self.region,
            free: self.free,
            fixed: self.fixed,
            fill_gaps: self.fill_gaps,
            stamped: self.stamped,
            blocks: self.blocks.clone(),
            dirty: Mutex::default(),
        };
        copy.mark_all_dirty();
        copy
    }

    /// Whether a pool is loaded (the global names a header).
    pub fn is_loaded(&self) -> bool {
        self.addr != 0
    }
    /// The pool header's address.
    pub fn addr(&self) -> u32 {
        self.addr
    }
    /// The region's first byte and its size: where the blocks and the
    /// bodies they hold sit.
    pub fn region(&self) -> (u32, u32) {
        (self.base, self.region)
    }
    /// Free bytes.
    pub fn free(&self) -> u32 {
        self.free
    }
    /// Blocks in the list.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
    /// The lowest block's address, 0 when there is none.
    pub fn lowest(&self) -> u32 {
        self.blocks.keys().next().copied().unwrap_or(0)
    }
    /// The highest block's address, 0 when there is none.
    pub fn highest(&self) -> u32 {
        self.blocks.keys().next_back().copied().unwrap_or(0)
    }
    /// The block whose header is at `at`.
    pub fn block(&self, at: u32) -> Option<&Block> {
        self.blocks.get(&at)
    }
    /// Blocks in address order, with their header addresses.
    pub fn blocks(&self) -> impl Iterator<Item = (u32, &Block)> {
        self.blocks.iter().map(|(a, b)| (*a, b))
    }
    fn above(&self, at: u32) -> u32 {
        self.blocks.range(at.wrapping_add(1)..).next().map_or(0, |(a, _)| *a)
    }
    fn below(&self, at: u32) -> u32 {
        self.blocks.range(..at).next_back().map_or(0, |(a, _)| *a)
    }

    /// The pool the guest holds now (`[4de2ec]`): the header, then the
    /// blocks from the lowest up. No global, or a zero one, is no pool.
    pub fn import<M: Mem + ?Sized>(m: &M) -> Result<Self, HeapError> {
        let mut pool = Self::default();
        pool.resync(m, &crate::AnyWritten)?;
        Ok(pool)
    }

    /// Compare a fresh guest walk with the stored blocks in address order.
    /// Keep reading after a mismatch: a later fault or corrupt link changes
    /// the result of an import. Never use the dirty-page hints here.
    pub(super) fn matches_import<M: Mem + ?Sized>(&self, m: &M) -> Result<bool, HeapError> {
        let mut header = Self::default();
        let (lowest, highest) = header.read_header(m)?;
        let mut same = self.same_header(&header);
        let mut expected = self.blocks.iter();
        Self::walk(m, lowest, highest, |at, block| {
            same &= expected.next() == Some((&at, &block));
        })?;
        Ok(same && expected.next().is_none())
    }

    /// [`Self::import`] done in place, for a pool read at an earlier time:
    /// the header in one read, then each block checked against the list the
    /// pool holds. A block header `unwritten` vouches for is not read; any
    /// other is read in one 16-byte read and compared. Only a list whose
    /// shape changed (a block placed, freed or moved, another lowest or
    /// highest) is walked again from the lowest block, into the same map.
    /// The result is what an import would give; the pool is clean after.
    /// An `Err` leaves it in an unspecified state, to be replaced.
    pub fn resync<M: Mem + ?Sized>(&mut self, m: &M, unwritten: &dyn crate::Unwritten) -> Result<(), HeapError> {
        let previous = self.addr;
        let (lowest, highest) = self.read_header(m)?;
        self.clear_dirty();
        if self.addr == 0 {
            self.blocks.clear();
            return Ok(());
        }
        if previous == self.addr && lowest == self.lowest() && highest == self.highest() {
            let listed = unwritten.written_pages().filter(|w| lowest == 0 || w.covers(lowest, highest - lowest + BLOCK_HEADER));
            let same = match listed {
                Some(w) => self.check_listed(m, &w)?,
                None => self.check_blocks(m, unwritten)?,
            };
            if same {
                return Ok(());
            }
        }
        self.blocks.clear();
        Self::walk(m, lowest, highest, |at, block| {
            self.blocks.insert(at, block);
        })
    }

    fn read_header<M: Mem + ?Sized>(&mut self, m: &M) -> Result<(u32, u32), HeapError> {
        let addr = rd(m, HEAP)?;
        if addr == 0 {
            (self.addr, self.base, self.region, self.free) = (0, 0, 0, 0);
            (self.fixed, self.fill_gaps, self.stamped) = (false, false, false);
            return Ok((0, 0));
        }
        let mut head = [0u8; 0x40];
        m.read_bytes(addr, &mut head)?;
        let word = |off: u32| u32::from_le_bytes(head[off as usize..off as usize + 4].try_into().unwrap());
        let flag = |off: u32| head[off as usize] != 0;
        (self.addr, self.base, self.region, self.free) = (addr, word(field::BASE), word(field::SIZE), word(field::FREE));
        (self.fixed, self.fill_gaps, self.stamped) = (flag(field::FIXED), flag(field::FILL_GAPS), flag(field::STAMPED));
        Ok((word(field::LOWEST), word(field::HIGHEST)))
    }

    fn walk<M: Mem + ?Sized>(
        m: &M, lowest: u32, highest: u32, mut visit: impl FnMut(u32, Block),
    ) -> Result<(), HeapError> {
        let (mut below, mut block) = (0u32, lowest);
        while block != 0 {
            if block <= below {
                return Err(HeapError::Corrupt("the pool's blocks are not in address order"));
            }
            let [size, owner, above, down] = block_words(m, block)?;
            if down != below {
                return Err(HeapError::Corrupt("a block's down link is not the block below it"));
            }
            visit(block, Block { size, owner });
            (below, block) = (block, above);
        }
        if below != highest {
            return Err(HeapError::Corrupt("the highest block is not the end of the list"));
        }
        Ok(())
    }

    /// Each block the pool holds as the guest holds it, links included: a
    /// changed size or owner is taken in place; a link that is not the
    /// map's neighbour is `false` (the list changed shape). Its lowest and
    /// highest were checked against the header already, so a list whose
    /// every link matches is the map's.
    fn check_blocks<M: Mem + ?Sized>(&mut self, m: &M, unwritten: &dyn crate::Unwritten) -> Result<bool, Fault> {
        let mut below = 0u32;
        let mut iter = self.blocks.iter_mut().peekable();
        while let Some((&at, b)) = iter.next() {
            let above = iter.peek().map_or(0, |(a, _)| **a);
            if !unwritten.unwritten(at, BLOCK_HEADER) {
                let [size, owner, up, down] = block_words(m, at)?;
                if up != above || down != below {
                    return Ok(false);
                }
                (b.size, b.owner) = (size, owner);
            }
            below = at;
        }
        Ok(true)
    }

    /// [`Self::check_blocks`] for the block headers on `w`'s pages alone:
    /// every other block header lies in the span, on a page the guest did
    /// not write since the last read. The listed pages ascend, so the
    /// blocks are checked in address order, each once: one walk of the map
    /// per page, a block's neighbours read off the walk.
    fn check_listed<M: Mem + ?Sized>(&mut self, m: &M, w: &crate::WrittenPages<'_>) -> Result<bool, Fault> {
        debug_assert!(w.pages.is_sorted(), "written pages ascend");
        // The last block checked: a header on two listed pages is one block.
        let mut done: Option<u32> = None;
        for (a, b) in w.ranges() {
            let mut lo = a.saturating_sub(BLOCK_HEADER - 1);
            if let Some(d) = done {
                let Some(next) = d.checked_add(1) else { break };
                lo = lo.max(next);
            }
            if lo >= b {
                continue;
            }
            let mut below = self.blocks.range(..lo).next_back().map_or(0, |(k, _)| *k);
            let mut walk = self.blocks.range_mut(lo..).peekable();
            while let Some((&at, block)) = walk.next() {
                if at >= b {
                    break;
                }
                let above = walk.peek().map_or(0, |(k, _)| **k);
                let [size, owner, up, down] = block_words(m, at)?;
                if up != above || down != below {
                    return Ok(false);
                }
                (block.size, block.owner) = (size, owner);
                (below, done) = (at, Some(at));
            }
        }
        Ok(true)
    }

    /// Whether the guest's pool holds this one's allocation state: the
    /// header's free count, lowest and highest. An unreadable global is no
    /// pool.
    pub fn agrees_with<M: Mem + ?Sized>(&self, m: &M) -> Result<bool, Fault> {
        let addr = rd(m, HEAP).unwrap_or(0);
        if addr != self.addr {
            return Ok(false);
        }
        if addr == 0 {
            return Ok(true);
        }
        // The header in one read when the memory allows it, else a read
        // per word in this order (`guest_layout::Span`).
        let head = guest_layout::Span::<M, 0x40>::read(m, addr);
        let word = |off: u32| head.get(guest_layout::Off::<u32>::new(off));
        Ok(word(field::FREE)? == self.free && word(field::LOWEST)? == self.lowest() && word(field::HIGHEST)? == self.highest())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Dirty> {
        self.dirty.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A block's header and its two neighbours' links changed.
    fn touch(&self, at: u32) {
        if let Dirty::Changed { blocks, .. } = &mut *self.lock() {
            blocks.extend([at, self.above(at), self.below(at)].into_iter().filter(|&a| a != 0));
        }
    }

    /// Whether anything changed since the last [`Self::clear_dirty`].
    pub fn is_dirty(&self) -> bool {
        match &*self.lock() {
            Dirty::All => true,
            Dirty::Changed { header, blocks } => *header || !blocks.is_empty(),
        }
    }

    /// The pool and the guest agree: after a scatter, or an import.
    pub fn clear_dirty(&self) {
        *self.lock() = Dirty::default();
    }

    /// Everything counts as changed, for a pool whose guest copy is not
    /// known to agree (a restore).
    pub fn mark_all_dirty(&self) {
        *self.lock() = Dirty::All;
    }

    /// The block header's four words, in one store when the memory allows
    /// it (they are adjacent), else a store each in this order.
    fn write_block<M: MemMut + ?Sized>(&self, m: &mut M, at: u32, b: &Block) -> Result<(), Fault> {
        let mut image = [0u8; BLOCK_HEADER as usize];
        for (i, v) in [b.size, b.owner, self.above(at), self.below(at)].into_iter().enumerate() {
            image[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        m.write_fields(at, &image, &[(0, 4), (4, 4), (8, 4), (0x0c, 4)])
    }

    /// The header's words and flags, in this order: the adjacent ones
    /// (`BASE` to `FILL_GAPS`) in one store when the memory allows it,
    /// `STAMPED` after the byte between left alone.
    fn write_header<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        let mut image = [0u8; 0x40];
        let words = [
            (field::BASE, self.base),
            (field::SIZE, self.region),
            (field::FREE, self.free),
            (field::LOWEST, self.lowest()),
            (field::HIGHEST, self.highest()),
        ];
        for (off, v) in words {
            image[off as usize..off as usize + 4].copy_from_slice(&v.to_le_bytes());
        }
        let flags = [(field::FIXED, self.fixed), (field::FILL_GAPS, self.fill_gaps), (field::STAMPED, self.stamped)];
        for (off, on) in flags {
            image[off as usize] = u8::from(on);
        }
        let fields = [
            (field::BASE, 4),
            (field::SIZE, 4),
            (field::FREE, 4),
            (field::LOWEST, 4),
            (field::HIGHEST, 4),
            (field::FIXED, 1),
            (field::FILL_GAPS, 1),
            (field::STAMPED, 1),
        ];
        m.write_fields(self.addr, &image, &fields)
    }

    /// Write what changed to the guest: the header when it did, and each
    /// changed block's header (size, owner, links). A block a free removed
    /// is not written; the guest's copy of it is never read again.
    pub fn scatter_dirty<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        if self.addr == 0 {
            return Ok(());
        }
        match &*self.lock() {
            Dirty::All => return self.scatter(m),
            Dirty::Changed { header, blocks } => {
                if *header {
                    self.write_header(m)?;
                }
                for at in blocks {
                    if let Some(b) = self.blocks.get(at) {
                        self.write_block(m, *at, b)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Write the header and every block.
    pub fn scatter<M: MemMut + ?Sized>(&self, m: &mut M) -> Result<(), Fault> {
        if self.addr == 0 {
            return Ok(());
        }
        self.write_header(m)?;
        for (at, b) in &self.blocks {
            self.write_block(m, *at, b)?;
        }
        Ok(())
    }

    /// The bytes of the pool header or of one block's header at `addr`, as
    /// the guest holds them; `false` when `buf` is in neither.
    pub fn read(&self, addr: u32, buf: &mut [u8]) -> bool {
        let len = buf.len() as u32;
        let mut put = |from: u32, image: &[u8]| -> bool {
            let Some(off) = addr.checked_sub(from) else { return false };
            let Some(bytes) = image.get(off as usize..off as usize + len as usize) else { return false };
            buf.copy_from_slice(bytes);
            true
        };
        if self.addr != 0 && addr >= self.addr && addr < self.addr + 0x40 {
            let mut image = [0u8; 0x40];
            let word = |image: &mut [u8; 0x40], off: u32, v: u32| {
                image[off as usize..off as usize + 4].copy_from_slice(&v.to_le_bytes())
            };
            word(&mut image, field::BASE, self.base);
            word(&mut image, field::SIZE, self.region);
            word(&mut image, field::FREE, self.free);
            word(&mut image, field::LOWEST, self.lowest());
            word(&mut image, field::HIGHEST, self.highest());
            image[field::FIXED as usize] = u8::from(self.fixed);
            image[field::FILL_GAPS as usize] = u8::from(self.fill_gaps);
            image[field::STAMPED as usize] = u8::from(self.stamped);
            return put(self.addr, &image);
        }
        let Some((at, b)) = self.blocks.range(..=addr).next_back() else { return false };
        let mut image = [0u8; BLOCK_HEADER as usize];
        image[0..4].copy_from_slice(&b.size.to_le_bytes());
        image[4..8].copy_from_slice(&b.owner.to_le_bytes());
        image[8..12].copy_from_slice(&self.above(*at).to_le_bytes());
        image[12..16].copy_from_slice(&self.below(*at).to_le_bytes());
        put(*at, &image)
    }

    fn refuse_stamped(&self, what: &str) {
        if self.stamped {
            unimplemented!("objects: {what}: the object memory pool is stamped, and the store keeps no stamps");
        }
    }

    /// `18e690`: the first gap, walking up from the lowest block, that
    /// holds `size` bytes between a block's end and the next block.
    fn fill_gap(&self, size: u32) -> Option<u32> {
        let mut blocks = self.blocks.iter();
        let (mut below, mut b) = blocks.next().map(|(a, b)| (*a, *b))?;
        for (above, next) in blocks {
            let end = below.wrapping_add(b.size);
            if end.wrapping_add(size) <= *above {
                return Some(end);
            }
            (below, b) = (*above, *next);
        }
        None
    }

    /// `18e600`: below the lowest block, from the region's base.
    fn place_low(&self, size: u32) -> Option<u32> {
        let limit = match self.blocks.keys().next() {
            None => self.region.wrapping_add(self.base),
            Some(lowest) => *lowest,
        };
        (size.wrapping_add(self.base) <= limit).then_some(self.base)
    }

    /// `18e560`: above the highest block, to the region's end.
    fn place_high(&self, size: u32) -> Option<u32> {
        let block = match self.blocks.iter().next_back() {
            None => self.base,
            Some((at, b)) => at.wrapping_add(b.size),
        };
        (size.wrapping_add(block) <= self.region.wrapping_add(self.base)).then_some(block)
    }

    /// `18e2b0`: a block for a body of `size` bytes, with the owner word
    /// `owner` (kept unless the pool is fixed). Answers the body's address
    /// (past the block header), or `None` when the pool has no room.
    pub fn alloc(&mut self, owner: u32, size: u32) -> Option<u32> {
        self.refuse_stamped("alloc");
        let mut block_size = size.wrapping_add(BLOCK_HEADER);
        if block_size & 0x0f != 0 {
            block_size = (block_size | 0x0f).wrapping_add(1);
        }
        let mut at = None;
        if self.fill_gaps {
            at = self.fill_gap(block_size).or_else(|| self.place_low(block_size));
        }
        let at = at.or_else(|| self.place_high(block_size))?;
        let kept = if self.fixed { 0 } else { owner };
        self.blocks.insert(at, Block { size: block_size, owner: kept });
        self.free = self.free.wrapping_sub(block_size);
        if let Dirty::Changed { header, .. } = &mut *self.lock() {
            *header = true;
        }
        self.touch(at);
        Some(at.wrapping_add(BLOCK_HEADER))
    }

    /// `bc300`'s cut: the block of the body at `body` leaves the list and
    /// its size returns to the free count. The body's address is not in
    /// the list when it was never allocated here.
    pub fn free_body(&mut self, body: u32) -> Result<(), u32> {
        let at = body.wrapping_sub(BLOCK_HEADER);
        let (above, below) = (self.above(at), self.below(at));
        let Some(b) = self.blocks.remove(&at) else { return Err(body) };
        self.free = self.free.wrapping_add(b.size);
        if let Dirty::Changed { header, blocks } = &mut *self.lock() {
            *header = true;
            blocks.remove(&at);
            blocks.extend([above, below].into_iter().filter(|&a| a != 0));
        }
        Ok(())
    }

    /// `18e470`: slide every block down to the region's base in address
    /// order. Answers the bodies that moved with the owner word to rewrite.
    /// A fixed pool and an empty one are left alone.
    pub fn compact(&mut self) -> Vec<Moved> {
        if self.fixed || self.blocks.is_empty() {
            return Vec::new();
        }
        self.refuse_stamped("compact");
        let mut moved = Vec::new();
        let mut at = self.base;
        let old = std::mem::take(&mut self.blocks);
        for (from, b) in old {
            let placed = if from > at {
                moved.push(Moved { owner: b.owner, body: at.wrapping_add(BLOCK_HEADER) });
                at
            } else {
                from
            };
            self.blocks.insert(placed, b);
            at = placed.wrapping_add(b.size);
        }
        if !moved.is_empty() {
            self.mark_all_dirty();
        }
        moved
    }

    /// The canonical bytes: the header's state, then each block.
    pub fn encode(&self, w: &mut Writer) {
        w.u32(self.addr);
        w.u32(self.base);
        w.u32(self.region);
        w.u32(self.free);
        w.u8(u8::from(self.fixed) | u8::from(self.fill_gaps) << 1 | u8::from(self.stamped) << 2);
        w.u32(self.blocks.len() as u32);
        for (at, b) in &self.blocks {
            w.u32(*at);
            w.u32(b.size);
            w.u32(b.owner);
        }
    }

    /// A saved pool, every part marked changed (the arena returns with its
    /// own snapshot, and the next scatter writes the whole pool).
    pub fn decode(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let bad = |what| RestoreError::Corrupt { kind: kind::OBJECTS, what };
        let (addr, base, region, free) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
        let flags = r.u8()?;
        let count = r.u32()?;
        let mut pool = Self {
            addr,
            base,
            region,
            free,
            fixed: flags & 1 != 0,
            fill_gaps: flags & 2 != 0,
            stamped: flags & 4 != 0,
            ..Self::default()
        };
        let mut last = 0u32;
        for _ in 0..count {
            let (at, size, owner) = (r.u32()?, r.u32()?, r.u32()?);
            if at <= last {
                return Err(bad("the pool's blocks are not in address order"));
            }
            last = at;
            pool.blocks.insert(at, Block { size, owner });
        }
        pool.mark_all_dirty();
        Ok(pool)
    }
}

#[cfg(test)]
mod tests;
