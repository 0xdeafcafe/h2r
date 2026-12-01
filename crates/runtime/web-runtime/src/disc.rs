//! The visitor's disc as random-access bytes ([`DiscSource`]):
//! `storage::open_disc` shares it between the guest's D: backend and the
//! host-side readers (`storage::SharedDisc`). The page keeps the `File`;
//! each read that reaches it is a synchronous `h2rt.read_at` into this
//! module's memory, so a 7 GB image is never loaded whole ([`PageDisc`],
//! as `h2-web`'s `PageFile`), and [`BlockCache`] makes the many small
//! reads few large ones.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

/// Random-access bytes of a known size.
pub trait DiscSource {
    /// Size in bytes.
    fn size(&self) -> u64;
    /// Copy up to `buf.len()` bytes at `offset`; 0 at the end.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// A disc held in memory: tests, and images small enough to fetch whole.
pub struct BytesDisc(pub Vec<u8>);

impl DiscSource for BytesDisc {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Some(rest) = usize::try_from(offset).ok().and_then(|o| self.0.get(o..)) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// A file the page holds under `handle`.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug, Clone, Copy)]
pub struct PageDisc {
    handle: u32,
    size: u64,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl PageDisc {
    pub fn new(handle: u32) -> Self {
        // SAFETY: a plain import with no pointers.
        let size = unsafe { crate::host::file_size(handle) } as u64;
        Self { handle, size }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl DiscSource for PageDisc {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        // SAFETY: `buf` is this module's writable memory, at least `len` bytes.
        Ok(unsafe { crate::host::read_at(self.handle, offset as f64, buf.as_mut_ptr(), len) } as usize)
    }
}

/// The disc is cached in blocks this large, block-aligned.
pub const BLOCK: usize = 64 * 1024;
/// Blocks kept, the least recently used dropped first: 8 MiB.
pub const BLOCKS_KEPT: usize = 128;
/// A miss on the block after one the cache has is a stream reading on: it
/// fetches this many blocks (512 KiB) in one source read.
pub const READ_AHEAD: usize = 8;
/// A read this large or larger skips the cache: one source read into the
/// caller's buffer.
pub const DIRECT: usize = READ_AHEAD * BLOCK;

/// What a [`BlockCache`] was asked for and what it read from its source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscStats {
    /// Reads asked of the cache, and their bytes.
    pub asked: u64,
    pub asked_bytes: u64,
    /// Reads of the source (the page's `read_at`), and their bytes.
    pub reads: u64,
    pub read_bytes: u64,
}

/// Every [`BlockCache`]'s counts together, in [`DiscStats`] order, for
/// the page (`h2rt_disc_stats`): a worker has one disc.
static TOTALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The counts of every [`BlockCache`] so far: 0 reads asked, 1 their
/// bytes, 2 source reads, 3 their bytes; `None` for another `which`.
pub fn totals(which: usize) -> Option<u64> {
    TOTALS.get(which).map(|t| t.load(Ordering::Relaxed))
}

struct Block {
    index: u64,
    /// The cache's clock at its last use.
    used: u64,
    /// [`BLOCK`] bytes; fewer only in the disc's last block.
    bytes: Box<[u8]>,
}

/// A [`DiscSource`] read in blocks. Each source read in the browser is a
/// synchronous call into the page (`FileReaderSync` over a `Blob` slice),
/// whose cost is the call more than the bytes, so many small reads (a
/// movie's frame index and packets, the guest's sectors, the native
/// loaders' tag reads) become one source read a block, and a stream
/// reading on fetches [`READ_AHEAD`] blocks at a time. The disc never
/// changes, so a block is never stale. It holds at most [`BLOCKS_KEPT`]
/// blocks (8 MiB) and one fetch's scratch.
pub struct BlockCache<S> {
    source: S,
    size: u64,
    blocks: Vec<Block>,
    clock: u64,
    scratch: Vec<u8>,
    stats: DiscStats,
}

impl<S: DiscSource> BlockCache<S> {
    pub fn new(source: S) -> Self {
        Self { size: source.size(), source, blocks: Vec::new(), clock: 0, scratch: Vec::new(), stats: DiscStats::default() }
    }

    /// This cache's counts.
    pub fn stats(&self) -> DiscStats {
        self.stats
    }

    /// Add `n` to count `which` ([`totals`]'s order), here and in the totals.
    fn count(&mut self, which: usize, n: u64) {
        let s = &mut self.stats;
        *[&mut s.asked, &mut s.asked_bytes, &mut s.reads, &mut s.read_bytes][which] += n;
        TOTALS[which].fetch_add(n, Ordering::Relaxed);
    }

    /// One source read, counted.
    fn source_read(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read_at(offset, buf)?;
        self.count(2, 1);
        self.count(3, n as u64);
        Ok(n)
    }

    fn find(&self, index: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.index == index)
    }

    /// The bytes block `index` holds.
    fn block_len(&self, index: u64) -> usize {
        (self.size - index * BLOCK as u64).min(BLOCK as u64) as usize
    }

    /// Fetch blocks `first..=last`, and when `first` follows a block the
    /// cache has, the blocks after them up to [`READ_AHEAD`] from `first`
    /// or the first one the cache has, in one source read (more only when
    /// the source gives less than asked). The slot of `first`, or `None`
    /// when the source ended before it was whole.
    fn fill(&mut self, first: u64, last: u64) -> io::Result<Option<usize>> {
        let blocks = self.size.div_ceil(BLOCK as u64);
        let mut end = (last + 1).min(blocks);
        if first > 0 && self.find(first - 1).is_some() {
            let ahead = (first + READ_AHEAD as u64).min(blocks);
            while end < ahead && self.find(end).is_none() {
                end += 1;
            }
        }
        let start = first * BLOCK as u64;
        let len = ((end * BLOCK as u64).min(self.size) - start) as usize;
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.resize(len, 0);
        let mut got = 0;
        let mut result = Ok(());
        while got < len {
            match self.source_read(start + got as u64, &mut scratch[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        let mut slot = None;
        for (k, index) in (first..end).enumerate() {
            let at = k * BLOCK;
            let want = self.block_len(index);
            if at + want > got {
                break;
            }
            let i = self.keep(index, &scratch[at..at + want]);
            if index == first {
                slot = Some(i);
            }
        }
        self.scratch = scratch;
        result.map(|()| slot)
    }

    /// Keep `bytes` as block `index`, in place of the least recently used
    /// block when the cache is full; its slot.
    fn keep(&mut self, index: u64, bytes: &[u8]) -> usize {
        self.clock += 1;
        let used = self.clock;
        let slot = match self.find(index) {
            Some(i) => i,
            None if self.blocks.len() < BLOCKS_KEPT => {
                self.blocks.push(Block { index, used, bytes: bytes.into() });
                return self.blocks.len() - 1;
            }
            None => (0..self.blocks.len()).min_by_key(|&i| self.blocks[i].used).unwrap_or(0),
        };
        let b = &mut self.blocks[slot];
        if b.bytes.len() == bytes.len() {
            b.bytes.copy_from_slice(bytes);
        } else {
            b.bytes = bytes.into();
        }
        b.index = index;
        b.used = used;
        slot
    }
}

impl<S: DiscSource> DiscSource for BlockCache<S> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let n = (self.size - offset).min(buf.len() as u64) as usize;
        self.count(0, 1);
        self.count(1, n as u64);
        if n >= DIRECT {
            return self.source_read(offset, &mut buf[..n]);
        }
        let last = (offset + n as u64 - 1) / BLOCK as u64;
        let mut done = 0;
        while done < n {
            let at = offset + done as u64;
            let index = at / BLOCK as u64;
            let slot = match self.find(index) {
                Some(i) => i,
                None => match self.fill(index, last)? {
                    Some(i) => i,
                    // The source ended early: what it gives, uncached.
                    None => return self.source_read(at, &mut buf[done..n]).map(|m| done + m),
                },
            };
            self.clock += 1;
            let b = &mut self.blocks[slot];
            b.used = self.clock;
            let within = (at - index * BLOCK as u64) as usize;
            let take = (n - done).min(b.bytes.len() - within);
            buf[done..done + take].copy_from_slice(&b.bytes[within..within + take]);
            done += take;
        }
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc of `len` patterned bytes that lists the reads reaching it.
    struct Listed {
        disc: BytesDisc,
        reads: Vec<(u64, usize)>,
    }

    impl DiscSource for Listed {
        fn size(&self) -> u64 {
            self.disc.size()
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.push((offset, buf.len()));
            self.disc.read_at(offset, buf)
        }
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i ^ (i >> 8) ^ (i >> 16)) as u8).collect()
    }

    fn cached(len: usize) -> BlockCache<Listed> {
        BlockCache::new(Listed { disc: BytesDisc(pattern(len)), reads: Vec::new() })
    }

    fn read(c: &mut BlockCache<Listed>, offset: u64, len: usize) -> Vec<u8> {
        let mut buf = vec![0xee; len];
        let n = c.read_at(offset, &mut buf).unwrap();
        buf.truncate(n);
        buf
    }

    const B: u64 = BLOCK as u64;

    #[test]
    fn small_reads_in_one_block_reach_the_source_once() {
        let bytes = pattern(3 * BLOCK);
        let mut c = cached(3 * BLOCK);
        for (at, len) in [(10, 4), (14, 100), (B - 4, 4), (0, 1)] {
            assert_eq!(read(&mut c, at, len), bytes[at as usize..at as usize + len]);
        }
        assert_eq!(c.source.reads, [(0, BLOCK)]);
        assert_eq!(c.stats(), DiscStats { asked: 4, asked_bytes: 109, reads: 1, read_bytes: B });
    }

    #[test]
    fn a_read_across_blocks_fetches_them_together() {
        let bytes = pattern(4 * BLOCK);
        let mut c = cached(4 * BLOCK);
        assert_eq!(read(&mut c, B - 8, 16), bytes[BLOCK - 8..BLOCK + 8]);
        assert_eq!(c.source.reads, [(0, 2 * BLOCK)]);
        // Both are kept.
        assert_eq!(read(&mut c, 5, 5), bytes[5..10]);
        assert_eq!(read(&mut c, B + 5, 5), bytes[BLOCK + 5..BLOCK + 10]);
        assert_eq!(c.source.reads.len(), 1);
    }

    #[test]
    fn a_stream_reading_on_reads_ahead_and_stops_at_the_end() {
        let len = 20 * BLOCK + 100;
        let bytes = pattern(len);
        let mut c = cached(len);
        // A movie's packets, one after another, each a few KiB.
        let mut at = 0;
        while at < len {
            let n = 30_000.min(len - at);
            assert_eq!(read(&mut c, at as u64, n), bytes[at..at + n], "at {at}");
            at += n;
        }
        // The first block alone, then runs of eight, the last short.
        assert_eq!(c.source.reads, [(0, BLOCK), (B, 8 * BLOCK), (9 * B, 8 * BLOCK), (17 * B, 3 * BLOCK + 100)]);
        assert_eq!(read(&mut c, len as u64 - 10, 64), bytes[len - 10..]);
        assert!(read(&mut c, len as u64, 64).is_empty());
        assert_eq!(c.source.reads.len(), 4);
    }

    #[test]
    fn a_read_ahead_stops_at_a_block_the_cache_has() {
        let mut c = cached(12 * BLOCK);
        read(&mut c, 4 * B, 1);
        read(&mut c, 0, 1);
        read(&mut c, B, 1);
        assert_eq!(c.source.reads, [(4 * B, BLOCK), (0, BLOCK), (B, 3 * BLOCK)]);
    }

    #[test]
    fn large_reads_go_to_the_source_whole() {
        let bytes = pattern(DIRECT * 2);
        let mut c = cached(DIRECT * 2);
        assert_eq!(read(&mut c, 7, DIRECT), bytes[7..7 + DIRECT]);
        assert_eq!(c.source.reads, [(7, DIRECT)]);
        assert!(c.blocks.is_empty());
    }

    #[test]
    fn the_least_recently_used_block_goes_first() {
        let kept = BLOCKS_KEPT as u64;
        let mut c = cached((2 * BLOCKS_KEPT + 2) * BLOCK);
        // Every other block, so none is read ahead.
        for i in 0..kept {
            read(&mut c, 2 * i * B, 1);
        }
        assert_eq!((c.blocks.len(), c.source.reads.len()), (BLOCKS_KEPT, BLOCKS_KEPT));
        // Block 0 used again: block 2 is the oldest, and the next new block
        // takes its place.
        read(&mut c, 0, 1);
        read(&mut c, 2 * kept * B, 1);
        assert_eq!(c.blocks.len(), BLOCKS_KEPT);
        let reads = c.source.reads.len();
        read(&mut c, 0, 1);
        assert_eq!(c.source.reads.len(), reads, "block 0 was kept");
        read(&mut c, 2 * B, 1);
        assert_eq!(c.source.reads.len(), reads + 1, "block 2 was dropped");
    }

    #[test]
    fn a_source_that_gives_less_is_asked_again_and_its_end_is_not_kept() {
        /// Gives at most 1000 bytes a read, and none past `stop`.
        struct Short(BytesDisc, u64, u32);
        impl DiscSource for Short {
            fn size(&self) -> u64 {
                self.0.size()
            }
            fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
                self.2 += 1;
                let n = buf.len().min(1000).min(self.1.saturating_sub(offset) as usize);
                self.0.read_at(offset, &mut buf[..n])
            }
        }
        let bytes = pattern(2 * BLOCK);
        let mut c = BlockCache::new(Short(BytesDisc(bytes.clone()), 2 * B, 0));
        let mut buf = [0u8; 10];
        assert_eq!(c.read_at(B + 3, &mut buf).unwrap(), 10);
        assert_eq!(buf, bytes[BLOCK + 3..BLOCK + 13]);
        assert_eq!(c.source.2, BLOCK.div_ceil(1000) as u32);
        // A disc whose bytes stop short of its size: what it gives.
        let mut c = BlockCache::new(Short(BytesDisc(bytes.clone()), B + 50, 0));
        let mut buf = [0u8; 100];
        assert_eq!(c.read_at(B + 20, &mut buf).unwrap(), 30);
        assert_eq!(buf[..30], bytes[BLOCK + 20..BLOCK + 50]);
        assert!(c.blocks.is_empty());
    }
}
