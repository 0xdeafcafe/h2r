use super::*;
use guest_layout::Mem;
use std::cell::Cell;

/// Each byte of word `addr` is `addr / 4` (mod 256), below 0x1000;
/// counts the reads.
struct Counted(Cell<u32>);

impl GuestRead for Counted {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        assert_eq!(addr & 3, 0, "an unaligned word read");
        self.0.set(self.0.get() + 1);
        (addr < 0x1000).then_some(((addr / 4) & 0xff) * 0x0101_0101)
    }
}

/// An object view reads a node matrix (52 bytes) through `WordMem`: each
/// word under it once, not once per byte.
#[test]
fn word_memory_reads_each_word_once() {
    let mem = Counted(Cell::new(0));
    let mut node = [0u8; 52];
    WordMem(&mem).read_bytes(0x100, &mut node).unwrap();
    assert_eq!(mem.0.get(), 13);
    assert_eq!(node[..4], [0x40; 4]);
    assert_eq!(node[48..], [0x4c; 4]);
    // Unaligned at both ends: the words under them, and only those bytes.
    let mut odd = [0u8; 6];
    mem.0.set(0);
    WordMem(&mem).read_bytes(0x103, &mut odd).unwrap();
    assert_eq!(mem.0.get(), 3);
    assert_eq!(odd, [0x40, 0x41, 0x41, 0x41, 0x41, 0x42]);
    // A fault in any word under the range is the range's.
    assert!(WordMem(&mem).read_bytes(0xffe, &mut [0; 4]).is_err());
}
