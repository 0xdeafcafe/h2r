//! Shared writes during a recursive setup. Later children read the
//! palette cursor, caches and records the earlier entries would publish.

use super::*;

pub(super) struct Staged<'a> {
    base: &'a dyn GuestMemory,
    /// The frame path's lighting records, in their window
    /// ([`super::cache_store`]): reads and writes there go to them, never
    /// to the base or the pages.
    records: Option<super::cache_store::Records<'a>>,
    /// The 4 KiB pages any edit touched, unordered: a setup writes a few
    /// (the records, the palette, a cursor) and reads many more (object
    /// bodies, node matrices, tags). A read in none of them takes the
    /// base's bytes alone; one in a written page overlays the bytes its
    /// mask marks written, the latest write of each.
    pages: Vec<Page>,
    /// Reads that overlaid a written page.
    #[cfg(test)]
    walks: std::cell::Cell<u32>,
}

const PAGE_SHIFT: u32 = 12;
const PAGE: usize = 1 << PAGE_SHIFT;

/// A written page: its bytes, and which of them a write set.
struct Page {
    number: u32,
    bytes: Box<[u8; PAGE]>,
    written: Box<[u64; PAGE / 64]>,
}

impl Page {
    fn new(number: u32) -> Self {
        Self { number, bytes: Box::new([0; PAGE]), written: Box::new([0; PAGE / 64]) }
    }

    fn is_written(&self, at: usize) -> bool {
        self.written[at / 64] >> (at % 64) & 1 != 0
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
        self.pages.iter().find(|p| p.number == number)
    }

    pub(super) fn apply(&mut self, output: Output) -> Result<()> {
        for write in output.writes {
            self.write(write.addr, write.bytes.slice())?;
        }
        Ok(())
    }

    /// Every written byte, as runs in address order: adjacent written
    /// bytes join a run, across pages too.
    pub(super) fn finish(mut self) -> Output {
        self.pages.sort_unstable_by_key(|p| p.number);
        let mut out = Output::default();
        let mut run = None::<(u32, Vec<u8>)>;
        for page in &self.pages {
            let base = page.number << PAGE_SHIFT;
            for at in 0..PAGE {
                if !page.is_written(at) {
                    continue;
                }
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
        self.base.read(addr, buf)?;
        if buf.is_empty() || self.pages.is_empty() {
            return Ok(());
        }
        let end = u64::from(addr) + buf.len() as u64;
        let (first, last) = (addr >> PAGE_SHIFT, ((end - 1) >> PAGE_SHIFT) as u32);
        for number in first..=last {
            let Some(page) = self.page(number) else { continue };
            #[cfg(test)]
            self.walks.set(self.walks.get() + 1);
            let base = u64::from(number) << PAGE_SHIFT;
            let from = u64::from(addr).max(base);
            let to = end.min(base + PAGE as u64);
            for a in from..to {
                let at = (a - base) as usize;
                if page.is_written(at) {
                    buf[(a - u64::from(addr)) as usize] = page.bytes[at];
                }
            }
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
            let index = match self.pages.iter().position(|p| p.number == number) {
                Some(i) => i,
                None => {
                    self.pages.push(Page::new(number));
                    self.pages.len() - 1
                }
            };
            let page = &mut self.pages[index];
            let base = u64::from(number) << PAGE_SHIFT;
            let to = end.min(base + PAGE as u64);
            for b in a..to {
                let at = (b - base) as usize;
                page.bytes[at] = buf[(b - u64::from(addr)) as usize];
                page.written[at / 64] |= 1 << (at % 64);
            }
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
    /// matrices word by word. A read in no written page takes the base's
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
