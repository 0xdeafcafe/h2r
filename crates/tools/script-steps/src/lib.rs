//! A level script as a person reads it
//! (docs/tools/script-steps/script-steps.md): its steps, when, wait, do and
//! then; where a name is used across a level's scripts; what a waiting script
//! waits for; and what its calls last answered.
//!
//! Everything reads the text as it is being typed and answers with byte
//! ranges and edits of that text. Nothing here is kept beside the text, so
//! the two views of a script cannot disagree.

mod phrase;
mod place;
mod says;
mod steps;
mod uses;
mod wait;

pub use phrase::{Piece, Slot, SlotKind};
pub use place::{call_on_line, moved, passed, token_at, token_place, word_moved};
pub use says::does;
pub use steps::{Edit, New, Row, Script, Step, Verb, gaps, put, read};
pub use uses::{Find, Use, call_at, example, find, line_starts, places};
pub use wait::{Call, answer_words, calls, waits_for};

/// Script ticks in a second.
pub const TICKS: u32 = 30;

/// A length in ticks, in words: `2 s`, `0.5 s`.
pub fn seconds(ticks: u32) -> String {
    let tenths = (ticks * 10 + TICKS / 2) / TICKS;
    if tenths.is_multiple_of(10) { format!("{} s", tenths / 10) } else { format!("{}.{} s", tenths / 10, tenths % 10) }
}
