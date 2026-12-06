//! The path references block (`[0x4f93a0]`, stored at `1dfb70`).

guest_layout::record! {
    /// The path references, `0x640` bytes, no salt. Module `path::refs`.
    ///
    /// [`PathRefs::COUNT`] entries of [`PathRefs::ENTRY`] bytes. An entry says which object carries a frame of
    /// reference: the object (`+0`, none when free), the frame's index in the object's frames (`+6`, a word) and
    /// the two bytes (`+0xa`, `+0xb`) that choose how the frame's axes are permuted (`210d10`, `210d60`).
    pub struct PathRefs: 0x640, storage = bytes {
    }
}

impl PathRefs {
    /// The entries a block holds.
    pub const COUNT: usize = 100;
    /// The bytes of one entry.
    pub const ENTRY: usize = 0x10;

    /// The byte offset of `offset` in entry `entry`: retail indexes by the entry's sign-extended word with no
    /// bound, so an entry outside the block is where it reads whatever follows: a named crash.
    fn at(entry: i32, offset: usize) -> usize {
        assert!(
            (0..Self::COUNT as i32).contains(&entry),
            "sim-ai: path reference {entry} is outside the block of {} entries",
            Self::COUNT
        );
        entry as usize * Self::ENTRY + offset
    }

    /// The object of entry `entry` (`+0`), none when the entry is free.
    pub fn object(&self, entry: i32) -> u32 {
        let at = Self::at(entry, 0);
        u32::from_le_bytes([self.bytes[at], self.bytes[at + 1], self.bytes[at + 2], self.bytes[at + 3]])
    }

    /// Sets the object of entry `entry`.
    pub fn set_object(&mut self, entry: i32, v: u32) {
        let at = Self::at(entry, 0);
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The index of entry `entry`'s frame in its object's frames (`+6`).
    pub fn frame(&self, entry: i32) -> i16 {
        let at = Self::at(entry, 6);
        i16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    /// Sets the frame index of entry `entry`.
    pub fn set_frame(&mut self, entry: i32, v: i16) {
        let at = Self::at(entry, 6);
        self.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// The first axis byte of entry `entry` (`+0xa`, signed).
    pub fn axis_a(&self, entry: i32) -> i8 {
        self.bytes[Self::at(entry, 0xa)] as i8
    }

    /// Sets the first axis byte of entry `entry`.
    pub fn set_axis_a(&mut self, entry: i32, v: i8) {
        let at = Self::at(entry, 0xa);
        self.bytes[at] = v as u8;
    }

    /// The second axis byte of entry `entry` (`+0xb`).
    pub fn axis_b(&self, entry: i32) -> u8 {
        self.bytes[Self::at(entry, 0xb)]
    }

    /// Sets the second axis byte of entry `entry`.
    pub fn set_axis_b(&mut self, entry: i32, v: u8) {
        let at = Self::at(entry, 0xb);
        self.bytes[at] = v;
    }
}
