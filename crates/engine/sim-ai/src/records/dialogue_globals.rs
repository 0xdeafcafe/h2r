//! The dialogue globals block (`[0x4f939c]`, stored at `20b973`).

guest_layout::record! {
    /// The dialogue globals, `0xfb8` bytes, no salt. Module `dialogue`.
    ///
    /// Two entries of [`DialogueGlobals::ENTRY`] bytes. Each ends with a list head (`+0x7d0`, the first
    /// vocalisation, none when empty), a count (`+0x7d4`, a word) and a word (`+0x7d8`) that `210180` sets.
    pub struct DialogueGlobals: 0xfb8, storage = bytes {
    }
}

impl DialogueGlobals {
    /// The entries a block holds.
    pub const ENTRIES: usize = 2;
    /// The bytes of one entry.
    pub const ENTRY: usize = 0x7dc;
    /// An entry's list head.
    pub const HEAD: usize = 0x7d0;
    /// An entry's list count.
    pub const COUNT: usize = 0x7d4;
    /// The word `210180` sets.
    pub const WORD: usize = 0x7d8;

    fn at(entry: usize, offset: usize) -> usize {
        assert!(entry < Self::ENTRIES, "sim-ai: dialogue entry {entry} is past the block");
        entry * Self::ENTRY + offset
    }

    fn word(&self, entry: usize, offset: usize) -> u32 {
        let at = Self::at(entry, offset);
        u32::from_le_bytes([self.bytes[at], self.bytes[at + 1], self.bytes[at + 2], self.bytes[at + 3]])
    }

    fn set_word(&mut self, entry: usize, offset: usize, v: u32) {
        let at = Self::at(entry, offset);
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The first vocalisation of entry `entry`'s list (`+0x7d0`), none when the list is empty.
    pub fn head(&self, entry: usize) -> u32 {
        self.word(entry, Self::HEAD)
    }

    /// Sets entry `entry`'s list head.
    pub fn set_head(&mut self, entry: usize, v: u32) {
        self.set_word(entry, Self::HEAD, v);
    }

    pub fn count(&self, entry: usize) -> u16 {
        let at = Self::at(entry, Self::COUNT);
        u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    pub fn set_count(&mut self, entry: usize, count: u16) {
        let at = Self::at(entry, Self::COUNT);
        self.bytes[at..at + 2].copy_from_slice(&count.to_le_bytes());
    }

    /// The word of entry `entry` that `210180` sets (`+0x7d8`).
    pub fn o7d8(&self, entry: usize) -> u32 {
        self.word(entry, Self::WORD)
    }

    /// Sets the word of entry `entry` that `210180` sets.
    pub fn set_o7d8(&mut self, entry: usize, v: u32) {
        self.set_word(entry, Self::WORD, v);
    }
}
