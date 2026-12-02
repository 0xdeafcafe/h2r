//! What a reader of the guest knows about the guest's writes since a table
//! last read it (docs/rewrites/sim-objects/sim-rewrite-objects.md, "Reading
//! the guest again"): a resync in place ([`crate::ObjectTable::resync_with`],
//! [`crate::BlockPool::resync`]) skips a body or a block header the guest
//! provably did not write, and reads and compares the rest.
//!
//! The answer may only err one way: `true` means not written, for certain.
//! A source that does not know answers `false` ([`AnyWritten`]), and the
//! resync then reads every byte, as a whole import would.

/// Bytes of a page [`WrittenPages`] names.
pub const PAGE_SIZE: u32 = 0x1000;
const PAGE_SHIFT: u32 = 12;

/// The guest's writes since a table last read it.
pub trait Unwritten {
    /// `true` only when the guest wrote no byte of `[addr, addr + len)`
    /// since the table last read the guest.
    fn unwritten(&self, addr: u32, len: u32) -> bool;

    /// The pages the guest may have written inside a span, when the source
    /// can list them: every byte of the span off those pages is unwritten.
    /// `None` when it cannot, and a resync asks range by range.
    fn written_pages(&self) -> Option<WrittenPages<'_>> {
        None
    }
}

/// A span (`[lo, hi)`) and the virtual pages in it (`addr >> 12`, sorted,
/// each once) the guest may have written; every other byte of the span is
/// unwritten.
#[derive(Clone, Copy, Debug)]
pub struct WrittenPages<'a> {
    pub span: (u32, u32),
    pub pages: &'a [u32],
}

impl WrittenPages<'_> {
    /// Whether `[addr, addr + len)` lies inside the span.
    pub fn covers(&self, addr: u32, len: u32) -> bool {
        addr.checked_add(len).is_some_and(|end| self.span.0 <= addr && end <= self.span.1)
    }

    /// Whether a page of `[addr, addr + len)` is one listed. An empty range
    /// touches none.
    pub fn touches(&self, addr: u32, len: u32) -> bool {
        if len == 0 {
            return false;
        }
        let (first, last) = (addr >> PAGE_SHIFT, addr.saturating_add(len - 1) >> PAGE_SHIFT);
        let at = self.pages.partition_point(|&p| p < first);
        self.pages.get(at).is_some_and(|&p| p <= last)
    }

    /// The listed pages, as `[start, end)` byte ranges.
    pub fn ranges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.pages.iter().map(|&p| (p << PAGE_SHIFT, (p << PAGE_SHIFT).saturating_add(PAGE_SIZE)))
    }
}

/// No knowledge: every range may have been written.
pub struct AnyWritten;

impl Unwritten for AnyWritten {
    fn unwritten(&self, _addr: u32, _len: u32) -> bool {
        false
    }
}

/// The pages listed, as an [`Unwritten`], for the tests: the span and the
/// pages given.
pub struct ListedPages {
    pub span: (u32, u32),
    pub pages: Vec<u32>,
}

impl Unwritten for ListedPages {
    fn unwritten(&self, addr: u32, len: u32) -> bool {
        let w = self.written_pages().expect("listed");
        len != 0 && w.covers(addr, len) && !w.touches(addr, len)
    }
    fn written_pages(&self) -> Option<WrittenPages<'_>> {
        Some(WrittenPages { span: self.span, pages: &self.pages })
    }
}
