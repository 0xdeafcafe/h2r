//! The physics address space (docs/engine/havok-world-design.md, "Data
//! ownership"): the bytes the Havok step reads and writes that are not an
//! object, a tag or the stack, as regions at their retail addresses. The
//! port is bit for bit, so a region keeps retail's layout and a pointer in
//! one is a guest address.
//!
//! A [`Space`] is [`Words`], so every kernel's [`Journal`](crate::mem::Journal)
//! runs over it as it runs over guest memory, and [`Space::apply`] stores
//! a finished journal. While lifted code still writes the heap the guest
//! holds the bytes and a `Space` is built from a copy; when none does, the
//! `World`'s `Space` is the truth.
use crate::heap::{GLOBALS, HEADER, Heap};
use crate::mem::Words;

/// The heap block's region: `[base - 8, base + HEAP_SIZE)`.
pub const HEAP: &str = "heap";
/// The memory system's globals from [`GLOBALS`].
pub const HEAP_GLOBALS: &str = "globals";

/// One range of guest addresses over owned bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub name: &'static str,
    pub base: u32,
    pub bytes: Vec<u8>,
}

impl Region {
    /// One past the last address, as a `u64`: a region may end at 4 GiB.
    fn end(&self) -> u64 {
        u64::from(self.base) + self.bytes.len() as u64
    }
}

/// Why a region or a write was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceError {
    /// The region is empty or runs past the end of the address space.
    Extent { name: &'static str },
    /// The region shares an address or its name with a mapped one.
    Overlap {
        name: &'static str,
        with: &'static str,
    },
    /// No region holds every byte of the access at this address.
    Outside(u32),
}

/// Disjoint regions in address order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Space {
    regions: Vec<Region>,
}

impl Space {
    pub fn new() -> Self {
        Self::default()
    }

    /// The heap's two regions: the globals, and the block when a heap is
    /// reserved. `None` when the block would wrap or the two overlap,
    /// which a decoded [`Heap`] never does.
    pub fn from_heap(heap: &Heap) -> Option<Self> {
        let mut space = Self::new();
        let globals = heap.globals.iter().flat_map(|g| g.to_le_bytes()).collect();
        space.map(HEAP_GLOBALS, GLOBALS, globals).ok()?;
        if heap.base() != 0 {
            space
                .map(HEAP, heap.base().checked_sub(HEADER)?, heap.bytes.clone())
                .ok()?;
        }
        Some(space)
    }

    /// The heap these regions hold: the inverse of [`Space::from_heap`].
    /// `None` when the globals region is missing or is not the heap's
    /// size.
    pub fn heap(&self) -> Option<Heap> {
        let raw = &self.region(HEAP_GLOBALS)?.bytes;
        let mut heap = Heap::default();
        if raw.len() != 4 * heap.globals.len() {
            return None;
        }
        for (g, w) in heap.globals.iter_mut().zip(raw.chunks_exact(4)) {
            *g = u32::from_le_bytes(w.try_into().ok()?);
        }
        if let Some(block) = self.region(HEAP) {
            heap.bytes = block.bytes.clone();
        }
        Some(heap)
    }

    /// Add a region. Regions never overlap and never share a name.
    pub fn map(&mut self, name: &'static str, base: u32, bytes: Vec<u8>) -> Result<(), SpaceError> {
        let region = Region { name, base, bytes };
        if region.bytes.is_empty() || region.end() > 1 << 32 {
            return Err(SpaceError::Extent { name });
        }
        for other in &self.regions {
            let apart =
                region.end() <= u64::from(other.base) || other.end() <= u64::from(region.base);
            if other.name == name || !apart {
                return Err(SpaceError::Overlap {
                    name,
                    with: other.name,
                });
            }
        }
        let at = self.regions.partition_point(|r| r.base < base);
        self.regions.insert(at, region);
        Ok(())
    }

    /// Remove a region and return it (the borrowed block when it goes
    /// back to its owner).
    pub fn unmap(&mut self, name: &str) -> Option<Region> {
        let at = self.regions.iter().position(|r| r.name == name)?;
        Some(self.regions.remove(at))
    }

    pub fn region(&self, name: &str) -> Option<&Region> {
        self.regions.iter().find(|r| r.name == name)
    }

    /// Every region, in address order.
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The region index and the offset in it of `len` bytes at `addr`.
    /// An access never spans two regions, even two that touch: retail's
    /// blocks are separate allocations.
    fn find(&self, addr: u32, len: usize) -> Option<(usize, usize)> {
        let next = self.regions.partition_point(|r| r.base <= addr);
        let index = next.checked_sub(1)?;
        let region = &self.regions[index];
        let offset = (addr - region.base) as usize;
        (offset.checked_add(len)? <= region.bytes.len()).then_some((index, offset))
    }

    /// `len` bytes at `addr`, or `None` outside every region.
    pub fn bytes(&self, addr: u32, len: usize) -> Option<&[u8]> {
        let (index, offset) = self.find(addr, len)?;
        Some(&self.regions[index].bytes[offset..offset + len])
    }

    /// Store `data` at `addr`. Nothing is written when any byte is
    /// outside.
    pub fn put(&mut self, addr: u32, data: &[u8]) -> Result<(), SpaceError> {
        let (index, offset) = self
            .find(addr, data.len())
            .ok_or(SpaceError::Outside(addr))?;
        self.regions[index].bytes[offset..offset + data.len()].copy_from_slice(data);
        Ok(())
    }

    pub fn put_u32(&mut self, addr: u32, value: u32) -> Result<(), SpaceError> {
        self.put(addr, &value.to_le_bytes())
    }

    /// Store a finished journal's words (`Journal::finish`). Every word is
    /// checked before the first is stored, so a refused journal leaves the
    /// space as it was.
    pub fn apply(
        &mut self,
        writes: impl IntoIterator<Item = (u32, u32)>,
    ) -> Result<(), SpaceError> {
        let writes: Vec<(u32, u32)> = writes.into_iter().collect();
        if let Some(&(addr, _)) = writes
            .iter()
            .find(|(addr, _)| self.find(*addr, 4).is_none())
        {
            return Err(SpaceError::Outside(addr));
        }
        for (addr, value) in writes {
            self.put_u32(addr, value)?;
        }
        Ok(())
    }
}

impl Words for Space {
    fn get(&self, addr: u32) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(addr, 4)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::HEAP_SIZE;
    use crate::mem::Journal;

    fn two() -> Space {
        let mut s = Space::new();
        s.map("b", 0x2000, vec![0; 0x10]).unwrap();
        s.map("a", 0x1000, vec![0; 0x10]).unwrap();
        s
    }

    #[test]
    fn regions_are_kept_in_address_order_and_read_as_little_endian_words() {
        let mut s = two();
        assert_eq!(
            s.regions().iter().map(|r| r.name).collect::<Vec<_>>(),
            ["a", "b"]
        );
        s.put(0x1004, &[0x44, 0x33, 0x22, 0x11]).unwrap();
        assert_eq!(s.get(0x1004), Some(0x1122_3344));
        assert_eq!(s.get(0x2000), Some(0));
        assert_eq!(s.bytes(0x1005, 2), Some(&[0x33, 0x22][..]));
    }

    #[test]
    fn an_access_outside_every_region_or_across_an_end_is_refused() {
        let mut s = two();
        for addr in [0xffc, 0x100d, 0x1010, 0x1ffc, 0x200d, 0xffff_fffc] {
            assert_eq!(s.get(addr), None, "{addr:#x}");
            assert_eq!(
                s.put_u32(addr, 1),
                Err(SpaceError::Outside(addr)),
                "{addr:#x}"
            );
        }
        assert_eq!(s.get(0x100c), Some(0));
        assert_eq!(s, two(), "a refused write stores nothing");
    }

    #[test]
    fn touching_regions_do_not_join() {
        let mut s = Space::new();
        s.map("low", 0x1000, vec![1; 0x10]).unwrap();
        s.map("high", 0x1010, vec![2; 0x10]).unwrap();
        assert_eq!(s.get(0x100c), Some(0x0101_0101));
        assert_eq!(s.get(0x1010), Some(0x0202_0202));
        assert_eq!(s.get(0x100e), None);
    }

    #[test]
    fn overlapping_empty_wrapping_and_renamed_regions_are_refused() {
        let mut s = two();
        assert_eq!(
            s.map("c", 0x100f, vec![0; 4]),
            Err(SpaceError::Overlap {
                name: "c",
                with: "a"
            })
        );
        assert_eq!(
            s.map("c", 0x1ff0, vec![0; 0x11]),
            Err(SpaceError::Overlap {
                name: "c",
                with: "b"
            })
        );
        assert_eq!(
            s.map("a", 0x3000, vec![0; 4]),
            Err(SpaceError::Overlap {
                name: "a",
                with: "a"
            })
        );
        assert_eq!(
            s.map("c", 0x3000, Vec::new()),
            Err(SpaceError::Extent { name: "c" })
        );
        assert_eq!(
            s.map("c", 0xffff_fff0, vec![0; 0x11]),
            Err(SpaceError::Extent { name: "c" })
        );
        assert_eq!(s.map("c", 0xffff_fff0, vec![0; 0x10]), Ok(()));
        assert_eq!(s.get(0xffff_fffc), Some(0));
        assert_eq!(s.unmap("c").map(|r| r.base), Some(0xffff_fff0));
        assert_eq!(s, two());
    }

    #[test]
    fn a_journal_runs_over_a_space_and_applies_whole_or_not_at_all() {
        let mut s = two();
        s.put_u32(0x1000, 7).unwrap();
        let before = s.clone();
        let writes = {
            let mut j = Journal::new(&s);
            let v = j.get(0x1000).unwrap();
            j.put(0x2008, v + 1).unwrap();
            j.put(0x1000, 0).unwrap();
            j.finish()
        };
        s.apply(writes).unwrap();
        assert_eq!((s.get(0x1000), s.get(0x2008)), (Some(0), Some(8)));

        let mut refused = before.clone();
        assert_eq!(
            refused.apply([(0x1000, 1), (0x3000, 2)]),
            Err(SpaceError::Outside(0x3000))
        );
        assert_eq!(refused, before);
    }

    #[test]
    fn a_heap_becomes_two_regions_and_comes_back_byte_for_byte() {
        const BASE: u32 = 0x0080_0000;
        let mut bytes = vec![0u8; (HEADER + HEAP_SIZE) as usize];
        bytes[..4].copy_from_slice(&HEAP_SIZE.to_le_bytes());
        bytes[HEADER as usize + 0x40] = 0x5a;
        let heap = Heap {
            globals: [BASE, 0, 2, BASE + 0x100, BASE + 0x200, 0, 0],
            bytes,
        };
        let space = Space::from_heap(&heap).unwrap();
        assert_eq!(space.get(GLOBALS), Some(BASE));
        assert_eq!(space.get(GLOBALS + 8), Some(2));
        assert_eq!(space.get(BASE - HEADER), Some(HEAP_SIZE));
        assert_eq!(space.get(BASE + 0x40), Some(0x5a));
        assert_eq!(space.get(BASE + HEAP_SIZE), None);
        assert_eq!(space.heap(), Some(heap));

        let none = Heap::default();
        let space = Space::from_heap(&none).unwrap();
        assert!(space.region(HEAP).is_none());
        assert_eq!(space.heap(), Some(none));
    }
}
