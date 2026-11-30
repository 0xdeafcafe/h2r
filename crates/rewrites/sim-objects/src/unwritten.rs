//! What a reader of the guest knows about the guest's writes since a table
//! last read it (docs/rewrites/sim-objects/sim-rewrite-objects.md, "Reading
//! the guest again"): a resync in place ([`crate::ObjectTable::resync_with`],
//! [`crate::BlockPool::resync`]) skips a body or a block header the guest
//! provably did not write, and reads and compares the rest.
//!
//! The answer may only err one way: `true` means not written, for certain.
//! A source that does not know answers `false` ([`AnyWritten`]), and the
//! resync then reads every byte, as a whole import would.

/// The guest's writes since a table last read it.
pub trait Unwritten {
    /// `true` only when the guest wrote no byte of `[addr, addr + len)`
    /// since the table last read the guest.
    fn unwritten(&self, addr: u32, len: u32) -> bool;
}

/// No knowledge: every range may have been written.
pub struct AnyWritten;

impl Unwritten for AnyWritten {
    fn unwritten(&self, _addr: u32, _len: u32) -> bool {
        false
    }
}
