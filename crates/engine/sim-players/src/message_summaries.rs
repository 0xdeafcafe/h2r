//! The message summaries behind the friends and clanmates lists.

/// Each step from the list to its message block is through this field.
const LINK: u32 = 0x10;
/// Where the summaries start in the message block.
pub const SUMMARIES: u32 = 0x3668;
/// Where the message block counts them.
const SUMMARY_COUNT: u32 = 0x55a8;

/// Reads the list's memory, one word at a time.
pub trait ListWords {
    type Error;

    /// A field pointing to the next object on the way to the block.
    fn link(&mut self, at: u32) -> Result<u32, Self::Error>;
    /// The block's summary count.
    fn count(&mut self, at: u32) -> Result<u32, Self::Error>;
}

pub struct MessageSummaries {
    /// The first summary.
    pub first: u32,
    pub count: u32,
}

/// The summaries of the message block three links from `list`.
pub fn message_summaries<W: ListWords>(
    words: &mut W,
    list: u32,
) -> Result<MessageSummaries, W::Error> {
    let mut block = list;
    for _ in 0..3 {
        block = words.link(block.wrapping_add(LINK))?;
    }
    let count = words.count(block.wrapping_add(SUMMARY_COUNT))?;
    Ok(MessageSummaries {
        first: block.wrapping_add(SUMMARIES),
        count,
    })
}
