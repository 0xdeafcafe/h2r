//! Shared writes during a recursive setup. Later children read the
//! palette cursor, caches and records the earlier entries would publish.

use super::*;

pub(super) struct Staged<'a> {
    base: &'a dyn GuestMemory,
    /// The frame path's lighting records, in their window
    /// ([`super::cache_store`]): reads and writes there go to them, never
    /// to the base or the pages.
    records: Option<super::cache_store::Records<'a>>,
    /// The 4 KiB pages any edit touched, by page number: a setup writes a
    /// few (the records, the palette, a cursor) and reads many more
    /// (object bodies, node matrices, tags). A read in none of them takes
    /// the base's bytes alone; one in a written page overlays the bytes
    /// its mask marks written, the latest write of each. A read whose
    /// every byte is written (a record, a palette row the walk wrote)
    /// takes the pages' bytes and does not read the base.
    pages: Vec<Page>,
    /// Reads that overlaid a written page.
    #[cfg(test)]
    walks: std::cell::Cell<u32>,
    /// Reads the pages answered whole, without the base.
    #[cfg(test)]
    whole: std::cell::Cell<u32>,
}

const PAGE_SHIFT: u32 = 12;
const PAGE: usize = 1 << PAGE_SHIFT;

/// A written page: its bytes, and which of them a write set.
struct Page {
    number: u32,
    bytes: Box<[u8; PAGE]>,
    written: Box<[u64; PAGE / 64]>,
}

/// The mask of bits `from..to` of a mask word (`from < to <= 64`).
fn bits(from: usize, to: usize) -> u64 {
    let high = if to == 64 { u64::MAX } else { (1u64 << to) - 1 };
    high & !((1u64 << from) - 1)
}

/// The mask words under page offsets `from..to`: each word's index and
/// the bits of it the range covers.
fn mask_words(from: usize, to: usize) -> impl Iterator<Item = (usize, usize, usize, u64)> {
    let mut at = from;
    std::iter::from_fn(move || {
        if at >= to {
            return None;
        }
        let word = at / 64;
        let stop = to.min((word + 1) * 64);
        let out = (word, at, stop, bits(at % 64, stop - word * 64));
        at = stop;
        Some(out)
    })
}

impl Page {
    fn new(number: u32) -> Self {
        Self { number, bytes: Box::new([0; PAGE]), written: Box::new([0; PAGE / 64]) }
    }

    /// Whether a write set every byte of offsets `from..to`.
    fn all_written(&self, from: usize, to: usize) -> bool {
        mask_words(from, to).all(|(word, _, _, mask)| self.written[word] & mask == mask)
    }

    /// The written bytes of offsets `from..to` over `out` (`to - from`
    /// long); the rest of `out` is left as it is.
    fn overlay(&self, from: usize, to: usize, out: &mut [u8]) {
        for (word, at, stop, mask) in mask_words(from, to) {
            let set = self.written[word] & mask;
            if set == mask {
                out[at - from..stop - from].copy_from_slice(&self.bytes[at..stop]);
            } else if set != 0 {
                for a in at..stop {
                    if set >> (a % 64) & 1 != 0 {
                        out[a - from] = self.bytes[a];
                    }
                }
            }
        }
    }

    /// Writes `bytes` at offset `from`, marking them written.
    fn store(&mut self, from: usize, bytes: &[u8]) {
        let to = from + bytes.len();
        self.bytes[from..to].copy_from_slice(bytes);
        for (word, _, _, mask) in mask_words(from, to) {
            self.written[word] |= mask;
        }
    }
}

impl<'a> Staged<'a> {
    pub(super) fn new(base: &'a dyn GuestMemory) -> Self {
        Self {
            base,
            records: None,
            pages: Vec::new(),
            #[cfg(test)]
            walks: Default::default(),
            #[cfg(test)]
            whole: Default::default(),
        }
    }

    /// The overlay, holding the walk's lighting records itself.
    pub(super) fn holding(mut self, records: super::cache_store::Records<'a>) -> Self {
        self.records = Some(records);
        self
    }

    pub(super) fn records(&self) -> Option<&super::cache_store::Records<'a>> {
        self.records.as_ref()
    }

    pub(super) fn records_mut(&mut self) -> Option<&mut super::cache_store::Records<'a>> {
        self.records.as_mut()
    }

    fn page(&self, number: u32) -> Option<&Page> {
        self.pages.binary_search_by_key(&number, |p| p.number).ok().map(|i| &self.pages[i])
    }

    pub(super) fn apply(&mut self, output: Output) -> Result<()> {
        for write in output.writes {
            self.write(write.addr, write.bytes.slice())?;
        }
        Ok(())
    }

    /// Every written byte, as runs in address order: adjacent written
    /// bytes join a run, across pages too.
    pub(super) fn finish(self) -> Output {
        let mut out = Output::default();
        let mut run = None::<(u32, Vec<u8>)>;
        for page in &self.pages {
            let base = page.number << PAGE_SHIFT;
            for (word, &set) in page.written.iter().enumerate() {
                if set == 0 {
                    continue;
                }
                for bit in 0..64 {
                    if set >> bit & 1 == 0 {
                        continue;
                    }
                    let at = word * 64 + bit;
                    let addr = base + at as u32;
                    if let Some((start, span)) = &mut run
                        && u64::from(*start) + span.len() as u64 == u64::from(addr)
                    {
                        span.push(page.bytes[at]);
                        continue;
                    }
                    if let Some((start, span)) = run.replace((addr, vec![page.bytes[at]])) {
                        out.array(start, span);
                    }
                }
            }
        }
        if let Some((addr, bytes)) = run {
            out.array(addr, bytes);
        }
        out
    }
}

impl GuestMemory for Staged<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> std::result::Result<(), MemFault> {
        if let Some(read) = self.records.as_ref().and_then(|r| r.read(addr, buf)) {
            return read;
        }
        let end = u64::from(addr) + buf.len() as u64;
        if buf.is_empty() || self.pages.is_empty() || end > 1 << 32 {
            return self.base.read(addr, buf);
        }
        let (first, last) = (addr >> PAGE_SHIFT, ((end - 1) >> PAGE_SHIFT) as u32);
        // Page `number`'s offsets the read covers, and where they start in
        // `buf`.
        let span = |number: u32| {
            let base = u64::from(number) << PAGE_SHIFT;
            let from = u64::from(addr).max(base);
            let to = end.min(base + PAGE as u64);
            ((from - base) as usize, (to - base) as usize, (from - u64::from(addr)) as usize)
        };
        let whole = (first..=last).all(|number| {
            self.page(number).is_some_and(|page| {
                let (from, to, _) = span(number);
                page.all_written(from, to)
            })
        });
        if !whole {
            self.base.read(addr, buf)?;
        }
        #[cfg(test)]
        self.whole.set(self.whole.get() + u32::from(whole));
        for number in first..=last {
            let Some(page) = self.page(number) else { continue };
            #[cfg(test)]
            self.walks.set(self.walks.get() + 1);
            let (from, to, into) = span(number);
            page.overlay(from, to, &mut buf[into..into + (to - from)]);
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, buf: &[u8]) -> std::result::Result<(), MemFault> {
        if buf.is_empty() {
            return Ok(());
        }
        if let Some(write) = self.records.as_mut().and_then(|r| r.write(addr, buf)) {
            return write;
        }
        let end = u64::from(addr) + buf.len() as u64;
        if end > 1 << 32 {
            return Err(MemFault {
                addr,
                len: buf.len() as u32,
                write: true,
            });
        }
        let mut a = u64::from(addr);
        while a < end {
            let number = (a >> PAGE_SHIFT) as u32;
            let index = match self.pages.binary_search_by_key(&number, |p| p.number) {
                Ok(i) => i,
                Err(i) => {
                    self.pages.insert(i, Page::new(number));
                    i
                }
            };
            let base = u64::from(number) << PAGE_SHIFT;
            let to = end.min(base + PAGE as u64);
            let from = (a - u64::from(addr)) as usize;
            self.pages[index].store((a - base) as usize, &buf[from..from + (to - a) as usize]);
            a = to;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    #[test]
    fn recursive_setup_observes_only_latest_staged_writes() {
        let m = FlatMemory::new(0x1000, 32);
        let mut plan = Staged::new(&m);
        plan.write(0x1004, &[1, 2, 3, 4, 5, 6]).unwrap();
        plan.write(0x1006, &[7, 8]).unwrap();
        plan.write(0x1002, &[9, 10, 11, 12, 13]).unwrap();
        assert_eq!(plan.bytes(0x1002, 8).unwrap(), [9, 10, 11, 12, 13, 8, 5, 6]);
        assert_eq!(m.u32(0x1004).unwrap(), 0);
        let writes = plan.finish().writes;
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].addr, 0x1002);
        assert_eq!(writes[0].bytes.slice(), [9, 10, 11, 12, 13, 8, 5, 6]);
    }

    /// A setup writes a few pages and reads many: object bodies and node
    /// matrices, tags. A read in no written page takes the base's
    /// bytes without walking the edits; one that reaches a written page,
    /// even by a byte, still sees the edit.
    #[test]
    fn a_read_in_no_written_page_skips_the_edits() {
        let m = FlatMemory::new(0x1000, 0x3000);
        let mut plan = Staged::new(&m);
        plan.write(0x2ffe, &[1, 2, 3, 4]).unwrap();
        assert_eq!(plan.bytes(0x1000, 4).unwrap(), [0; 4]);
        assert_eq!(plan.bytes(0x1ffc, 4).unwrap(), [0; 4]);
        assert_eq!(plan.walks.get(), 0, "reads in unwritten pages walked the edits");
        assert_eq!(plan.bytes(0x2ffc, 4).unwrap(), [0, 0, 1, 2]);
        assert_eq!(plan.bytes(0x3000, 4).unwrap(), [3, 4, 0, 0]);
        assert_eq!(plan.bytes(0x1fff, 0x1000).unwrap()[0xfff..], [1]);
        assert_eq!(plan.walks.get(), 3);
    }

    /// A read whose every byte the setup wrote (a record, a palette row)
    /// takes the pages' bytes without reading the base, across a page
    /// edge too; one with a byte unwritten reads the base, and its fault.
    #[test]
    fn a_read_written_whole_does_not_read_the_base() {
        let m = FlatMemory::new(0x1000, 0x10);
        let mut plan = Staged::new(&m);
        plan.write(0x5ffc, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(plan.bytes(0x5ffe, 4).unwrap(), [3, 4, 5, 6]);
        assert_eq!(plan.u32(0x6000).unwrap(), u32::from_le_bytes([5, 6, 7, 8]));
        assert_eq!(plan.whole.get(), 2);
        assert!(plan.bytes(0x6002, 4).is_err(), "0x6004 is unwritten and the base has no such byte");
        plan.write(0x1004, &[9]).unwrap();
        assert_eq!(plan.bytes(0x1003, 3).unwrap(), [0, 9, 0]);
        assert_eq!(plan.whole.get(), 2);
    }

    /// Overlapping writes across page edges read back, and finish, as
    /// the latest write of each byte, the same as a plain byte map.
    #[test]
    fn writes_across_pages_read_and_finish_as_the_latest_byte() {
        let m = FlatMemory::new(0x1000, 0x4000);
        let mut plan = Staged::new(&m);
        let mut model = std::collections::BTreeMap::<u32, u8>::new();
        let mut seed = 0x2545_f491_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for i in 0..400u32 {
            let addr = 0x1f00 + next() % 0x2200;
            let len = 1 + next() % 300;
            let bytes: Vec<u8> = (0..len).map(|j| (i + j) as u8 | 1).collect();
            plan.write(addr, &bytes).unwrap();
            for (j, &b) in bytes.iter().enumerate() {
                model.insert(addr + j as u32, b);
            }
        }
        let shown = plan.bytes(0x1000, 0x4000).unwrap();
        for (a, b) in shown.iter().enumerate() {
            let addr = 0x1000 + a as u32;
            assert_eq!(*b, model.get(&addr).copied().unwrap_or(0), "{addr:#x}");
        }
        // Short reads anywhere, written whole, in part or not at all.
        for _ in 0..2000 {
            let addr = 0x1000 + next() % 0x3f00;
            let len = 1 + next() % 0x100;
            let got = plan.bytes(addr, len as usize).unwrap();
            for (j, b) in got.iter().enumerate() {
                let at = addr + j as u32;
                assert_eq!(*b, model.get(&at).copied().unwrap_or(0), "{addr:#x}+{j}");
            }
        }
        assert!(plan.whole.get() > 0, "no read was written whole");
        let mut runs: Vec<(u32, Vec<u8>)> = Vec::new();
        for (&addr, &b) in &model {
            match runs.last_mut() {
                Some((start, span)) if *start + span.len() as u32 == addr => span.push(b),
                _ => runs.push((addr, vec![b])),
            }
        }
        let writes = plan.finish().writes;
        let got: Vec<_> = writes.iter().map(|w| (w.addr, w.bytes.slice().to_vec())).collect();
        assert_eq!(got, runs);
    }

    /// An overlay holding the walk's records serves their window from
    /// them: a write there is no staged write, and the base is not read.
    #[test]
    fn the_records_window_is_the_records_not_the_base_or_the_pages() {
        use super::super::cache_store::{RECORD, Records, WINDOW};
        let m = FlatMemory::new(0x1000, 0x10);
        let published = frame_scene::ObjectRecords::default();
        let mut plan = Staged::new(&m).holding(Records::new(&published));
        let entry = plan.records_mut().unwrap().insert(0x7100_0000, Box::new([0; RECORD as usize])).unwrap();
        assert_eq!(entry, WINDOW);
        plan.set_u32(entry + 0xc, 23).unwrap();
        plan.set_u32(0x1004, 7).unwrap();
        assert_eq!(plan.u32(entry + 0xc).unwrap(), 23);
        assert_eq!(plan.records().unwrap().find(0x7100_0000), Some(entry));
        assert!(plan.u32(entry + RECORD).is_err(), "no second record");
        let writes = plan.finish().writes;
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].addr, 0x1004);
    }

    #[test]
    fn a_write_past_the_top_of_the_space_faults() {
        let m = FlatMemory::new(0x1000, 0x10);
        let mut plan = Staged::new(&m);
        assert!(plan.write(0xffff_fffe, &[1, 2, 3]).is_err());
        plan.write(0xffff_fffe, &[1, 2]).unwrap();
        let writes = plan.finish().writes;
        assert_eq!(writes[0].addr, 0xffff_fffe);
        assert_eq!(writes[0].bytes.slice(), [1, 2]);
    }
}
