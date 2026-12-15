//! The Havok heap as the world's physics store (docs/engine/sim-world/sim-world.md,
//! "The physics heap"). Havok is ported bit for bit, so its state is the
//! heap's bytes at their retail addresses, in retail's allocation order:
//! the memory system `0x00146a20` builds there, its pools and every
//! world, island, entity, motion, constraint and agent it hands out.
//!
//! `0x00146b30` reserves `0x106470` bytes, rounds the reservation up past
//! its first page to the next page boundary and stores that base at
//! [`BASE_GLOBAL`]; the two words below the base hold the usable size
//! (`0x105470`) and the base's offset in the reservation. The memory
//! system's globals ([`GLOBALS`], `0x00479888..0x004798a4`: the base,
//! the block `0x0012d520` frees, the pool mode and the four pool
//! objects: directory, class, borrowed, overflow) sit outside the block and
//! are part of the store. Under a raised page limit the reservation and
//! the usable size grow (`crate::mem::ClassPages::heap_bytes`); the store
//! takes retail's size and the limit's ([`Heap::accepts`]).
use sim_world::{Reader, RestoreError, Writer, kind};

use crate::mem::ClassPages;

/// `[0x00479888]`: the heap's base, 0 when the reservation failed.
pub const BASE_GLOBAL: u32 = 0x0047_9888;
/// The memory system's globals the heap carries, from [`BASE_GLOBAL`].
pub const GLOBALS: u32 = BASE_GLOBAL;
pub const GLOBAL_WORDS: usize = 7;
/// The usable size `0x00146b66` stores below the base.
pub const HEAP_SIZE: u32 = 0x0010_5470;
/// The two header words below the base: the size, then the base's offset.
pub const HEADER: u32 = 8;
/// The guest's page, the unit [`Heap::import_in_place`] probes.
const PAGE: u32 = 0x1000;

/// Why [`Heap::import`] refused a heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// A read at this address faulted.
    Unreadable(u32),
    /// The base is below the header or its block runs past 4 GiB.
    Base(u32),
    /// The header names a size neither retail's nor the limit's.
    Size(u32),
}

/// The heap's bytes and the memory system's globals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heap {
    /// The globals from [`GLOBALS`]; `globals[0]` is the base.
    pub globals: [u32; GLOBAL_WORDS],
    /// `[base - 8, base + size)`: the header words, then the heap, at the
    /// size the header names (retail's [`HEAP_SIZE`] or a raised limit's).
    /// Empty when no heap is reserved.
    pub bytes: Vec<u8>,
}

impl Heap {
    pub const VERSION: u16 = 1;

    /// The heap's base address, or 0.
    pub fn base(&self) -> u32 {
        self.globals[0]
    }

    /// Whether a heap of `size` usable bytes is one the game makes under
    /// `limit`: retail's [`HEAP_SIZE`], or the limit's
    /// ([`ClassPages::heap_bytes`]).
    pub fn accepts(size: u32, limit: ClassPages) -> bool {
        size == HEAP_SIZE || size == limit.heap_bytes()
    }

    /// Read the globals and, when a base is set, the header and the heap
    /// through `read` (address, buffer): the header's 8 bytes first, then
    /// the whole block at the size it names, which must be one `limit`
    /// accepts ([`Self::accepts`]).
    pub fn import(limit: ClassPages, read: impl FnMut(u32, &mut [u8]) -> Option<()>) -> Result<Heap, ImportError> {
        let mut heap = Heap::default();
        heap.import_in_place(limit, read)?;
        Ok(heap)
    }

    /// [`Self::import`] into this heap's own buffer: the same heap, without
    /// allocating and zeroing a megabyte for every import. A refused size
    /// or an unreadable page leaves the heap as it was: one byte of every
    /// page of the block is read before the heap changes
    /// ([`ImportError::Unreadable`] names the first that faults). Only a
    /// page unmapped between that probe and the copy leaves it unspecified.
    pub fn import_in_place(
        &mut self,
        limit: ClassPages,
        mut read: impl FnMut(u32, &mut [u8]) -> Option<()>,
    ) -> Result<(), ImportError> {
        let mut raw = [0u8; 4 * GLOBAL_WORDS];
        read(GLOBALS, &mut raw).ok_or(ImportError::Unreadable(GLOBALS))?;
        let mut globals = [0u32; GLOBAL_WORDS];
        for (g, w) in globals.iter_mut().zip(raw.chunks_exact(4)) {
            *g = u32::from_le_bytes(w.try_into().unwrap());
        }
        let base = globals[0];
        if base == 0 {
            self.globals = globals;
            self.bytes.clear();
            return Ok(());
        }
        let start = base.checked_sub(HEADER).ok_or(ImportError::Base(base))?;
        let mut header = [0u8; HEADER as usize];
        read(start, &mut header).ok_or(ImportError::Unreadable(start))?;
        let size = u32::from_le_bytes(header[..4].try_into().unwrap());
        if !Self::accepts(size, limit) {
            return Err(ImportError::Size(size));
        }
        let len = HEADER.checked_add(size).filter(|&n| start.checked_add(n).is_some()).ok_or(ImportError::Base(base))?;
        let mut byte = [0u8; 1];
        let end = start + (len - 1);
        let mut page = start;
        loop {
            read(page, &mut byte).ok_or(ImportError::Unreadable(page))?;
            match (page | (PAGE - 1)).checked_add(1) {
                Some(next) if next <= end => page = next,
                _ => break,
            }
        }
        self.globals = globals;
        self.bytes.resize(len as usize, 0);
        read(start, &mut self.bytes).ok_or(ImportError::Unreadable(start))?;
        // The header is read twice; a size that changed between the two
        // reads is refused as the first would be.
        match self.size() {
            Some(s) if s == size => Ok(()),
            s => Err(ImportError::Size(s.unwrap_or(0))),
        }
    }

    /// The size word below the base.
    pub fn size(&self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes.get(..4)?.try_into().ok()?))
    }

    /// The writes that put this heap back in guest memory, in address
    /// order: the globals, then the header and the heap.
    pub fn scatter(&self) -> Vec<(u32, Vec<u8>)> {
        let globals = self.globals.iter().flat_map(|g| g.to_le_bytes()).collect();
        let mut out = vec![(GLOBALS, globals)];
        if self.base() != 0 {
            out.push((self.base() - HEADER, self.bytes.clone()));
        }
        out
    }

    /// `globals | u32 len | bytes`, little-endian.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        for g in self.globals {
            w.u32(g);
        }
        w.u32(self.bytes.len() as u32);
        w.bytes(&self.bytes);
        w.finish()
    }

    /// A section whose length is not its size word's block, or whose size
    /// `limit` does not accept ([`Self::accepts`]), is `Corrupt` "heap size".
    pub fn decode(version: u16, body: &[u8], limit: ClassPages) -> Result<Heap, RestoreError> {
        const KIND: u16 = kind::PHYSICS;
        if version != Self::VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let mut globals = [0u32; GLOBAL_WORDS];
        for g in &mut globals {
            *g = r.u32()?;
        }
        let len = r.u32()?;
        let bytes = r.take(len as usize)?.to_vec();
        r.end(KIND)?;
        let heap = Heap { globals, bytes };
        let fits = |size: u32| Self::accepts(size, limit) && HEADER.checked_add(size) == Some(len);
        let ok = if heap.base() == 0 { len == 0 } else { heap.size().is_some_and(fits) };
        if !ok {
            return Err(RestoreError::Corrupt { kind: KIND, what: "heap size" });
        }
        if heap.base() != 0 && heap.base() < HEADER {
            return Err(RestoreError::Corrupt { kind: KIND, what: "heap base" });
        }
        Ok(heap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const BASE: u32 = 0x0080_0000;

    /// Guest memory as sparse bytes: unwritten bytes read as zero, and an
    /// address at `hole` faults.
    #[derive(Default)]
    struct Memory {
        bytes: BTreeMap<u32, u8>,
        hole: Option<u32>,
    }

    impl Memory {
        fn put(&mut self, at: u32, data: &[u8]) {
            for (i, b) in data.iter().enumerate() {
                self.bytes.insert(at + i as u32, *b);
            }
        }
        fn read(&self, at: u32, buf: &mut [u8]) -> Option<()> {
            let end = at + buf.len() as u32;
            if self.hole.is_some_and(|h| (at..end).contains(&h)) {
                return None;
            }
            for (i, b) in buf.iter_mut().enumerate() {
                *b = self.bytes.get(&(at + i as u32)).copied().unwrap_or(0);
            }
            Some(())
        }
    }

    fn guest() -> Memory {
        let mut m = Memory::default();
        let globals = [BASE, 0x11, 2, BASE + 0x100, BASE + 0x200, 0, 0];
        m.put(GLOBALS, &globals.iter().flat_map(|g| g.to_le_bytes()).collect::<Vec<_>>());
        m.put(BASE - 8, &HEAP_SIZE.to_le_bytes());
        m.put(BASE - 4, &0x0fe0u32.to_le_bytes());
        m.put(BASE + 0x30, &[1, 2, 3, 4]);
        m.put(BASE + HEAP_SIZE - 1, &[0xee]);
        m
    }

    #[test]
    fn the_heap_imports_from_its_base_and_scatters_back_byte_for_byte() {
        let m = guest();
        let heap = Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        assert_eq!(heap.base(), BASE);
        assert_eq!(heap.bytes.len() as u32, HEADER + HEAP_SIZE);
        assert_eq!(&heap.bytes[(HEADER + 0x30) as usize..][..4], &[1, 2, 3, 4]);
        assert_eq!(*heap.bytes.last().unwrap(), 0xee);
        let mut back = Memory::default();
        for (at, data) in heap.scatter() {
            back.put(at, &data);
        }
        assert_eq!(Heap::import(ClassPages::RETAIL, |a, b| back.read(a, b)).unwrap(), heap);
    }

    #[test]
    fn an_import_in_place_is_an_import() {
        let mut m = guest();
        let mut heap = Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        m.put(BASE + 0x30, &[9, 9, 9, 9]);
        m.put(GLOBALS + 4, &0x22u32.to_le_bytes());
        heap.import_in_place(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        assert_eq!(heap, Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap());
        // No base: an empty heap, as an import gives.
        m.put(GLOBALS, &0u32.to_le_bytes());
        heap.import_in_place(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        assert_eq!(heap, Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap());
        assert!(heap.bytes.is_empty());
    }

    #[test]
    fn a_save_restores_the_same_heap_and_a_bad_one_is_refused_by_name() {
        let m = guest();
        let heap = Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        let body = heap.encode();
        assert_eq!(Heap::decode(Heap::VERSION, &body, ClassPages::RETAIL).unwrap(), heap);
        assert_eq!(
            Heap::decode(2, &body, ClassPages::RETAIL),
            Err(RestoreError::SectionVersion { kind: kind::PHYSICS, version: 2 })
        );
        let mut short = body.clone();
        short.truncate(body.len() - 1);
        assert_eq!(Heap::decode(Heap::VERSION, &short, ClassPages::RETAIL), Err(RestoreError::Truncated));
        let mut size = body.clone();
        size[4 * GLOBAL_WORDS + 4] ^= 1;
        assert_eq!(
            Heap::decode(Heap::VERSION, &size, ClassPages::RETAIL),
            Err(RestoreError::Corrupt { kind: kind::PHYSICS, what: "heap size" })
        );
        let empty = Heap::default();
        assert_eq!(Heap::decode(Heap::VERSION, &empty.encode(), ClassPages::RETAIL).unwrap(), empty);
    }

    #[test]
    fn no_base_is_an_empty_heap_and_a_fault_or_a_foreign_size_is_refused() {
        let mut m = Memory::default();
        let heap = Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)).unwrap();
        assert!(heap.bytes.is_empty() && heap.base() == 0);
        assert_eq!(heap.scatter().len(), 1);
        m = guest();
        m.hole = Some(BASE + 0x1000);
        assert_eq!(Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)), Err(ImportError::Unreadable(BASE + 0x1000)));
        // The probe finds it before the heap changes.
        let mut kept = Heap::import(ClassPages::RETAIL, |a, b| guest().read(a, b)).unwrap();
        let before = kept.clone();
        m.put(GLOBALS + 4, &0x99u32.to_le_bytes());
        m.put(BASE + 0x30, &[9; 4]);
        assert_eq!(kept.import_in_place(ClassPages::RETAIL, |a, b| m.read(a, b)), Err(ImportError::Unreadable(BASE + 0x1000)));
        assert_eq!(kept, before);
        m = guest();
        m.put(BASE - 8, &0x1000u32.to_le_bytes());
        assert_eq!(Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)), Err(ImportError::Size(0x1000)));
    }

    /// A heap made under a raised limit imports, saves and restores at its
    /// own size; under retail's limit, or another raised one, the same
    /// heap is refused by name.
    #[test]
    fn a_raised_heap_round_trips_at_its_size_and_other_limits_refuse_it() {
        let raised = ClassPages::new(0x80);
        let size = raised.heap_bytes();
        assert!(size > HEAP_SIZE);
        let mut m = guest();
        m.put(BASE - 8, &size.to_le_bytes());
        m.put(BASE + size - 1, &[0x5a]);
        let heap = Heap::import(raised, |a, b| m.read(a, b)).unwrap();
        assert_eq!(heap.bytes.len() as u32, HEADER + size);
        assert_eq!((heap.size(), *heap.bytes.last().unwrap()), (Some(size), 0x5a));
        let mut back = Memory::default();
        for (at, data) in heap.scatter() {
            back.put(at, &data);
        }
        assert_eq!(Heap::import(raised, |a, b| back.read(a, b)).unwrap(), heap);
        let mut again = Heap::default();
        again.import_in_place(raised, |a, b| back.read(a, b)).unwrap();
        assert_eq!(again, heap);
        let body = heap.encode();
        assert_eq!(Heap::decode(Heap::VERSION, &body, raised).unwrap(), heap);
        // Retail's heap still imports under the raised limit.
        assert_eq!(Heap::import(raised, |a, b| guest().read(a, b)).unwrap().size(), Some(HEAP_SIZE));
        // Another limit refuses it, and a refused import keeps the heap.
        let other = ClassPages::new(0x90);
        assert_eq!(Heap::import(ClassPages::RETAIL, |a, b| m.read(a, b)), Err(ImportError::Size(size)));
        assert_eq!(Heap::import(other, |a, b| m.read(a, b)), Err(ImportError::Size(size)));
        let mut kept = heap.clone();
        m.put(GLOBALS + 4, &0x33u32.to_le_bytes());
        assert_eq!(kept.import_in_place(other, |a, b| m.read(a, b)), Err(ImportError::Size(size)));
        assert_eq!(kept, heap);
        let corrupt = Err(RestoreError::Corrupt { kind: kind::PHYSICS, what: "heap size" });
        assert_eq!(Heap::decode(Heap::VERSION, &body, ClassPages::RETAIL), corrupt);
        assert_eq!(Heap::decode(Heap::VERSION, &body, other), corrupt);
    }
}
