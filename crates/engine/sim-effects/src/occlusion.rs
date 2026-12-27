//! Release a lens flare's visibility tests and reset its query record.

/// A query participates in three consecutive frames of visibility data.
pub const SETS: u32 = 3;

/// The bitmap word and the byte offset in the entry array.
pub struct Query {
    pub bitmap_word: i32,
    pub keep: u32,
    pub entry_offset: u32,
}

/// The live record is cleared before the free flags are applied. A private
/// copy can install the finished words in one pass.
pub struct Reset {
    flags: u32,
}

impl Reset {
    pub fn apply(&self, flags: u32) -> u32 {
        flags | self.flags
    }

    pub fn words(&self) -> [u32; 8] {
        [0, self.apply(0), 0, 0, 0, 0, 0, 0]
    }
}

pub trait Store {
    type Error;

    fn ended(&mut self, offset: u32) -> Result<u32, Self::Error>;
    fn set_ended(&mut self, set: u32, offset: u32, bits: u32) -> Result<(), Self::Error>;
    fn reset(&mut self, offset: u32, reset: Reset) -> Result<(), Self::Error>;
}

impl Query {
    pub fn new(index: i32) -> Self {
        Self {
            bitmap_word: index >> 5,
            keep: !(1u32 << (index & 31)),
            entry_offset: (index as u32) << 5,
        }
    }

    /// Retire each frame's result before returning the entry to the free list.
    pub fn clear<S: Store>(&self, store: &mut S) -> Result<(), S::Error> {
        for set in 0..SETS {
            let offset = (self.bitmap_word as u32).wrapping_mul(4).wrapping_add(64 * set);
            let bits = store.ended(offset)?;
            store.set_ended(set, offset, bits & self.keep)?;
        }
        store.reset(self.entry_offset, Reset { flags: 0xff80 })
    }
}
