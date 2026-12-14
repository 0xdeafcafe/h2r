//! Preflight the memory the original overwrites, including its stack. A
//! lifted caller can point into that stack through another virtual mapping.
use sim_collision::clusters::structure::{LeafTable, TableVersion};
use crate::glue::Memory;
use sim_collision::{Bail, Bsp, TopologyKey, layout};
use runtime::{
    Guest,
    guest::Access,
};

pub trait CollisionMemory: Memory {
    /// An access trap is installed. The native bodies answer under a trap
    /// (their reads are the trap's like any other `Guest` access); only the
    /// parity comparisons, which read the guest's own record, decline.
    fn trapped(&self) -> bool {
        false
    }

    /// Establish a version for this BSP and its decode constants. The
    /// default is for immutable bytes and a world dedicated to one fixture.
    fn bsp_revision(&mut self, _addr: u32) -> Result<(u64, u64), Bail> {
        Ok((0, 0))
    }

    /// A version of the bytes under the MOPP program at `code` (header and
    /// bytecode): it moves whenever any of them may have been written. The
    /// default is for immutable bytes.
    fn mopp_revision(&mut self, _code: u32) -> Result<u64, Bail> {
        Ok(0)
    }

    /// A version for all bytes of this leaf table, when the memory provider
    /// can detect every change. Other providers read the selected word live.
    fn leaf_table(&mut self, _count_addr: u32, _leaves: u32, _leaf: u32) -> Option<LeafTable> {
        None
    }

    /// A version for every byte a portal graph was decoded from, when the
    /// provider can detect every change. With `sources` (after a decode)
    /// it arms a new version over those spans; with `None` it returns the
    /// armed version for `key` while no source has changed. Other
    /// providers decode the graph on every call.
    fn topology_version(
        &mut self,
        _key: TopologyKey,
        _sources: Option<&[(u32, u32)]>,
    ) -> Option<TableVersion> {
        None
    }

    /// Physical spans behind the possibly mapped portion of a recursive
    /// frame below the entry. Flat providers require it to be contiguous.
    fn frame_spans(&self, lo: u32, hi: u32) -> Result<Vec<(u32, u32)>, Bail> {
        let len = hi.checked_sub(lo).ok_or(Bail::Alias)?;
        Ok(vec![(
            self.physical_range(lo, len).ok_or(Bail::Alias)?,
            len,
        )])
    }

    /// Physical address of the first byte of a contiguous, readable range.
    fn physical_range(&self, addr: u32, len: u32) -> Option<u32>;
    /// Every physical piece of a readable range, half-open, page by page:
    /// the loader and the kernel map page by page onto unrelated storage, so
    /// a range that crosses a page need not be contiguous. Providers whose
    /// ranges are contiguous by construction keep this default.
    fn spans(&self, addr: u32, len: u32) -> Option<crate::preflight::Spans> {
        let p = u64::from(self.physical_range(addr, len)?);
        Some(crate::preflight::Spans::from_slice(&[(p, p + u64::from(len))]))
    }
    /// Every byte in this range can be written during this call.
    fn writable(&self, addr: u32, len: u32) -> bool;
}

static CACHE_SPANS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Lab control for repeated validation of large collision source ranges.
pub fn set_cache_spans(enabled: bool) {
    CACHE_SPANS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// BSP blocks can cover hundreds of pages. Cache address translations
/// only, never bytes or the result of an overlap test. A layout ID changes
/// on remap or protection change. Traps always take the checked path.
fn large_spans(g: &Guest, addr: u32, len: u32) -> Option<Spans> {
    type Entry = ((u64, u32, u32), Spans);
    thread_local! {
        static CACHE: std::cell::RefCell<[Option<Entry>; 64]> =
            const { std::cell::RefCell::new([const { None }; 64]) };
    }
    let key = (g.write_watch_epoch().0, addr, len);
    let slot = ((addr ^ len.rotate_left(13)).wrapping_mul(0x9e37_79b9) >> 26) as usize;
    CACHE.with(|cache| {
        let mut entries = cache.borrow_mut();
        if let Some((cached, spans)) = &entries[slot]
            && *cached == key
        {
            return Some(spans.clone());
        }
        g.check(addr, len as usize, Access::Read, 1).ok()?;
        let spans = crate::glue::physical_spans(g, addr, len as usize)?;
        // Keep the cache bounded even for a fragmented guest mapping.
        if !spans.spilled() {
            entries[slot] = Some((key, spans.clone()));
        }
        Some(spans)
    })
}

impl CollisionMemory for Guest {
    fn spans(&self, addr: u32, len: u32) -> Option<Spans> {
        if !self.has_trap() && CACHE_SPANS.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(at) = self.fast_physical(addr, len as usize, Access::Read, 1) {
                let lo = u64::from(at);
                return Some(Spans::from_slice(&[(lo, lo + u64::from(len))]));
            }
            if len > runtime::guest::PAGE_SIZE {
                return large_spans(self, addr, len);
            }
        }
        self.check(addr, len.max(1) as usize, Access::Read, 1).ok()?;
        crate::glue::physical_spans(self, addr, len as usize)
    }

    fn frame_spans(&self, lo: u32, hi: u32) -> Result<Vec<(u32, u32)>, Bail> {
        let mut spans = Vec::new();
        let maps = self.mappings();
        let first = maps.partition_point(|m| u64::from(m.virtual_start) + u64::from(m.len) <= u64::from(lo));
        for m in maps[first..].iter().take_while(|m| m.virtual_start < hi) {
            let start = lo.max(m.virtual_start);
            let end = u64::from(hi).min(u64::from(m.virtual_start) + u64::from(m.len));
            if u64::from(start) < end {
                spans.push((
                    m.physical_start + (start - m.virtual_start),
                    (end - u64::from(start)) as u32,
                ));
            }
        }
        Ok(spans)
    }

    fn trapped(&self) -> bool {
        self.has_trap()
    }

    fn bsp_revision(&mut self, addr: u32) -> Result<(u64, u64), Bail> {
        crate::sources::revision(self, addr)
    }

    fn leaf_table(&mut self, count_addr: u32, leaves: u32, leaf: u32) -> Option<LeafTable> {
        crate::clusters::cluster::table(self, count_addr, leaves, leaf)
    }

    fn topology_version(
        &mut self,
        key: TopologyKey,
        sources: Option<&[(u32, u32)]>,
    ) -> Option<TableVersion> {
        crate::clusters::topology::version(self, key, sources)
    }

    fn mopp_revision(&mut self, code: u32) -> Result<u64, Bail> {
        crate::sources::mopp_revision(self, code)
    }

    fn physical_range(&self, addr: u32, len: u32) -> Option<u32> {
        // Readable, and physically contiguous across any page mappings it
        // crosses (the loader and the kernel map page by page).
        self.check(addr, len.max(1) as usize, Access::Read, 1).ok()?;
        crate::glue::contiguous(self, addr, len as usize)
    }

    fn writable(&self, addr: u32, len: u32) -> bool {
        self.check(addr, len as usize, Access::Write, 1).is_ok()
    }
}

/// Whether any piece of `a` shares a physical byte with a piece of `b`.
pub(crate) fn spans_overlap(a: &[(u64, u64)], b: &[(u64, u64)]) -> bool {
    a.iter().any(|&(lo, hi)| b.iter().any(|&(l, h)| lo < h && l < hi))
}

/// The physical pieces of one range: a few at most, so no allocation.
pub type Spans = smallvec::SmallVec<[(u64, u64); 4]>;

/// The physical frame below ESP and every other physical output span.
/// The gathered return target lies outside all of them.
pub(super) struct Outputs<const N: usize> {
    frame: Spans,
    ranges: [Spans; N],
    pub(super) target: u32,
}

impl<const N: usize> Outputs<N> {
    pub(super) fn new(
        g: &impl CollisionMemory,
        sp: u32,
        depth: u32,
        ranges: [(u32, u32); N],
    ) -> Result<Self, Bail> {
        let writable = |at, len| {
            if !g.writable(at, len) {
                return Err(Bail::Fault);
            }
            g.spans(at, len).ok_or(Bail::Alias)
        };
        let mut writes = Self {
            frame: writable(sp.checked_sub(depth).ok_or(Bail::Fault)?, depth)?,
            ranges: std::array::from_fn(|_| Spans::new()),
            target: g.u32(sp).map_err(|_| Bail::Fault)?,
        };
        for (i, (addr, len)) in ranges.into_iter().enumerate() {
            let span = writable(addr, len)?;
            writes.check_span(&span)?;
            writes.ranges[i] = span;
        }
        writes.separate(g, sp, 4)?;
        Ok(writes)
    }

    fn check_span(&self, span: &[(u64, u64)]) -> Result<(), Bail> {
        if spans_overlap(span, &self.frame) || self.ranges.iter().any(|r| spans_overlap(span, r)) {
            return Err(Bail::Alias);
        }
        Ok(())
    }

    pub(super) fn separate(
        &self,
        g: &impl CollisionMemory,
        addr: u32,
        len: u32,
    ) -> Result<(), Bail> {
        if len != 0 {
            self.check_span(&g.spans(addr, len).ok_or(Bail::Alias)?)?;
        }
        Ok(())
    }

    pub(super) fn check_bsp(&self, g: &impl CollisionMemory, bsp: &Bsp) -> Result<(), Bail> {
        for (addr, len) in bsp.sources() {
            self.separate(g, addr, len)?;
        }
        self.separate(g, layout::ZERO, 4)?;
        self.separate(g, layout::PROJECTION, 36)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bsp::{point_to_leaf, vector_context, vector_test};
    use sim_collision::synth::{Builder, SOLID};
    use sim_collision::{Bail, CollisionWorld, Entry};
    use runtime::CpuAbi;
    use runtime::guest::Permissions;
    use sim_core::Epoch;

    #[test]
    fn span_hits_still_follow_remaps_permissions_and_traps() {
        let mut g = Guest::new();
        g.map(0x10000, 0x1000, 0x3000, Permissions::RW).unwrap();
        g.map(0x11000, 0x1000, 0x6000, Permissions::RW).unwrap();
        g.prepare_fast_pages();
        let spans = |g: &Guest| CollisionMemory::spans(g, 0x10008, 0x1ff0);
        for _ in 0..2 {
            assert_eq!(&spans(&g).unwrap()[..], &[(0x3008, 0x4000), (0x6000, 0x6ff8)]);
        }
        assert_eq!(CollisionMemory::spans(&g, 0x10000, 4).unwrap()[0], (0x3000, 0x3004));
        g.unmap(0x11000, 0x1000).unwrap();
        assert!(spans(&g).is_none());
        g.map(0x11000, 0x1000, 0x4000, Permissions::RW).unwrap();
        assert_eq!(&spans(&g).unwrap()[..], &[(0x3008, 0x4ff8)]);
        g.protect_range(0x11000, 0x1000, Permissions::NONE).unwrap();
        assert!(spans(&g).is_none());
        g.protect_range(0x11000, 0x1000, Permissions::READ).unwrap();
        assert!(spans(&g).is_some());
        g.install_trap(16);
        assert!(spans(&g).is_none());
        assert!(CollisionMemory::spans(&g, 0x10000, 4).is_none());
    }

    #[test]
    fn frame_walk_clips_the_ends_and_skips_holes() {
        let mut g = Guest::new();
        for i in 0..8 {
            g.map(0x10000 + i * 0x2000, 0x1000, i * 0x1000, Permissions::RW).unwrap();
        }
        assert_eq!(g.frame_spans(0x14800, 0x18100).unwrap(),
            vec![(0x2800, 0x800), (0x3000, 0x1000), (0x4000, 0x100)]);
        assert!(g.frame_spans(0x15000, 0x16000).unwrap().is_empty());
    }

    #[test]
    fn inputs_in_guest_stack_frames_decline_before_a_write() {
        const BASE: u32 = 0x10_000;
        const BSP: u32 = BASE;
        const SP: u32 = BASE + 0x8000;
        const RECORD: u32 = BASE + 0x1000;
        const CONTEXT: u32 = BASE + 0x2000;
        const DELTA: u32 = BASE + 0x2100;
        let mut g = Guest::new();
        g.map(BASE, 0x9000, 0, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x9000, Permissions::RW)
            .unwrap();
        g.map(layout::ONE, 0x40, 0xa000, Permissions::RW).unwrap();
        g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
        let mut bsp = Builder::default();
        bsp.planes.push([1.0, 0.0, 0.0, 0.0]);
        bsp.nodes.push((0, SOLID, SOLID));
        bsp.write(BSP, |at, bytes| g.write_bytes(at, bytes, 1).unwrap());
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        for entry in [Entry::VectorTest, Entry::VectorContext] {
            let start = SP - 8;
            let mut cpu = CpuAbi {
                esp: SP,
                mxcsr: 0x1fa0,
                ..CpuAbi::default()
            };
            let call: fn(&mut CpuAbi, &mut Guest, &CollisionWorld) -> _ = match entry {
                Entry::VectorTest => {
                    cpu.eax = RECORD;
                    cpu.edx = BSP;
                    g.set_u32(SP + 12, start).unwrap();
                    g.set_u32(SP + 16, DELTA).unwrap();
                    vector_test
                }
                Entry::VectorContext => {
                    g.set_u32(SP + 4, CONTEXT).unwrap();
                    g.set_u32(CONTEXT + layout::context::BSP, BSP).unwrap();
                    g.set_u32(CONTEXT + layout::context::RECORD, RECORD)
                        .unwrap();
                    g.set_u32(CONTEXT + layout::context::START, start).unwrap();
                    g.set_u32(CONTEXT + layout::context::DELTA, DELTA).unwrap();
                    vector_context
                }
                _ => unreachable!(),
            };
            let before = cpu;
            let mut bytes = vec![0; 0x9000];
            g.read_bytes(BASE, &mut bytes, 1).unwrap();
            let result = call(&mut cpu, &mut g, &world);
            assert!(result.unwrap().is_none(), "{entry:?}");
            assert_eq!(before, cpu, "{entry:?}");
            let mut after = vec![0; bytes.len()];
            g.read_bytes(BASE, &mut after, 1).unwrap();
            assert!(after == bytes, "{entry:?} changed guest RAM");
            assert_eq!(
                world.stats().entries[entry as usize].bails[Bail::Alias as usize],
                1
            );
        }
    }

    /// A BSP plane at x = 0 with distinct leaves either side.
    fn two_leaf_bsp(g: &mut Guest, at: u32) {
        let mut bsp = Builder::default();
        bsp.planes.push([1.0, 0.0, 0.0, 0.0]);
        bsp.nodes.push((0, 0x80_0001, 0x80_0002));
        bsp.write(at, |a, bytes| g.write_bytes(a, bytes, 1).unwrap());
    }

    fn map_constants(g: &mut Guest) {
        g.map(layout::ZERO, 4, 0x9_0000, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x9_1000, Permissions::RW).unwrap();
    }

    fn leaf_at(g: &mut Guest, c: CpuAbi) -> u32 {
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let mut c = c;
        assert!(point_to_leaf(&mut c, g, &world).unwrap().is_some());
        c.eax
    }

    #[test]
    fn point_to_leaf_reads_its_point_through_its_own_pushes() {
        const SP: u32 = 0x1_8000;
        const BSP: u32 = 0x1_0000;
        let mut g = Guest::new();
        g.map(BSP, 0x9000, 0, Permissions::RW).unwrap();
        map_constants(&mut g);
        two_leaf_bsp(&mut g, BSP);
        let cpu = |edx, edi| CpuAbi {
            esp: SP,
            ecx: BSP,
            edx,
            edi,
            mxcsr: 0x1fa0,
            ..CpuAbi::default()
        };
        // The point's x lies in the slot EDI is pushed to.
        g.set_u32(SP - 8, (-1.0f32).to_bits()).unwrap();
        let aliased = leaf_at(&mut g, cpu(SP - 8, 1.0f32.to_bits()));
        assert_eq!(g.u32(SP - 8).unwrap(), 1.0f32.to_bits(), "the push landed");
        g.set_u32(0x1_5000, 1.0f32.to_bits()).unwrap();
        let front = leaf_at(&mut g, cpu(0x1_5000, 0));
        g.set_u32(0x1_5000, (-1.0f32).to_bits()).unwrap();
        let back = leaf_at(&mut g, cpu(0x1_5000, 0));
        assert_ne!(front, back);
        assert_eq!(aliased, front, "x is the pushed EDI, not the old word");
    }

    #[test]
    fn a_bsp_over_scattered_pages_does_not_alias_the_stack() {
        const SP: u32 = 0x1_8000;
        const BSP: u32 = 0x1_0ff0;
        let mut g = Guest::new();
        // Two virtual pages on unrelated physical pages, as the loader maps.
        g.map(0x1_0000, 0x1000, 0x20_000, Permissions::RW).unwrap();
        g.map(0x1_1000, 0x1000, 0x10_000, Permissions::RW).unwrap();
        g.map(0x1_5000, 0x4000, 0x30_000, Permissions::RW).unwrap();
        map_constants(&mut g);
        two_leaf_bsp(&mut g, BSP);
        g.set_u32(0x1_5000, 1.0f32.to_bits()).unwrap();
        let c = CpuAbi { esp: SP, ecx: BSP, edx: 0x1_5000, mxcsr: 0x1fa0, ..CpuAbi::default() };
        assert_ne!(leaf_at(&mut g, c), 0);
    }
}
