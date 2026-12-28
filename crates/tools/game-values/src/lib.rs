//! The game's own values, in plain words, and what a level can hold
//! (docs/apps/studio/globals-editor.md). It has no window, no tag file and
//! no thread: a page reads the tags and draws, this says what is where.
//!
//! | Module | What it answers |
//! |---|---|
//! | [`areas`] | the areas of the globals, a row for each value: its name, its unit, what it does, and the tag and field it is kept in |
//! | [`difficulty`] | the table of the four difficulties |
//! | [`motion`] | what a jump, a fall and a shield come to, as numbers and as points of a graph |
//! | [`limits`] | the one list of what a level can hold, on the original Xbox and in this game |

pub mod areas;
pub mod difficulty;
pub mod limits;
pub mod motion;

#[cfg(test)]
tag_defs_data::install_for_tests!();
