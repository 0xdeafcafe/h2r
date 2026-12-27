//! Individual bits in the game allegiance pair tables.

/// The word and bit selected by a signed bit index.
#[derive(Clone, Copy)]
pub struct FlagBit {
    pub word_index: i32,
    pub mask: u32,
}

#[derive(Clone, Copy)]
pub enum FlagChange {
    Clear,
    Set,
}

impl From<bool> for FlagChange {
    fn from(on: bool) -> Self {
        if on { Self::Set } else { Self::Clear }
    }
}

impl FlagBit {
    pub fn from_index(index: i32) -> Self {
        Self {
            word_index: index >> 5,
            mask: 1 << (index & 31),
        }
    }

    pub fn update(self, word: u32, change: FlagChange) -> u32 {
        match change {
            FlagChange::Clear => word & !self.mask,
            FlagChange::Set => word | self.mask,
        }
    }
}
