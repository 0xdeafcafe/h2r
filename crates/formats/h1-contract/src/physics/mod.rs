//! Halo 1's movement data, kept as Halo 1 wrote it, for the Halo 1 physics
//! system (docs/rewrites/h1-physics.md, "Data kept from Halo 1").
//!
//! One reader per part of an `h1mv` store entry ([`entry`]):
//!
//! | Part | Module | Halo 1 source |
//! |---|---|---|
//! | `phys` | [`phys`] | the vehicle's `phys` tag: root `0x80`, then its three blocks' elements |
//! | `vehicle` | [`vehicle`] | `vehi +0x2f0..+0x3b0`, the type and movement words |
//! | `biped` | [`biped`] | `bipd +0x2f0` to the end of the root, then the contact points |
//! | `unit` | [`unit`] | `+0x17c..+0x2f0`, the unit block |
//! | `materials` | [`materials`] | each `matg` material row's vehicle terrain words |
//! | `nodes` | [`nodes`] | the model's (`mod2`) node names, in Halo 1's order |
//!
//! A part is bytes in Halo 1's layout. Two kinds of word are the map's and
//! not the tag's, so a part clears them and keeps every other byte: a block
//! field's address (its count stays), and a reference's name address,
//! name length and tag id (its group stays; the id becomes
//! [`NULL_ID`]). A block whose elements a part keeps follows the root in
//! field order, the convention of [`crate::shaders`].
//!
//! The converter (`crates/tools/h1objects/src/to_store.rs`), the system
//! (`crates/rewrites/sim-h1`) and Studio read the parts here and nowhere
//! else. No game data is here: offsets and sizes only.

use std::fmt;

pub mod biped;
pub mod entry;
pub mod h2_materials;
pub mod materials;
pub mod nodes;
pub mod phys;
pub mod unit;
pub mod vehicle;

#[cfg(test)]
mod tests;

pub use crate::shaders::{BLOCK_LEN, BlockField, NULL_ID, REF_LEN, Resolve};

/// Why bytes are not the part they are read as, or a tag the Halo 1 step
/// cannot run.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Fewer bytes than the layout reads.
    TooShort {
        /// The part.
        part: &'static str,
        /// What there is.
        len: usize,
        /// What the layout needs.
        need: usize,
    },
    /// More bytes than the layout and its block counts account for.
    TooLong {
        /// The part.
        part: &'static str,
        /// What there is.
        len: usize,
        /// What the layout accounts for.
        need: usize,
    },
    /// A block's elements are not where its field says.
    Block {
        /// The part.
        part: &'static str,
        /// The block field's offset in the part.
        at: usize,
        /// What is wrong.
        why: &'static str,
    },
    /// The `phys` radius word is positive: Halo 1 runs such a tag through
    /// its single-routine solver (`0x824b0`), which is not ported
    /// (docs/rewrites/h1-physics.md, "Rules and limits").
    PositiveRadius {
        /// The word.
        radius: f32,
    },
    /// The `vehi` type word is none of the seven types `0x39450`'s jump
    /// table (`0x39cf8`) dispatches.
    UnknownType {
        /// The word.
        word: u16,
    },
    /// An `h1mv` entry's own root is malformed.
    Entry(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooShort { part, len, need } => {
                write!(f, "the {part} part has {len:#x} bytes; its layout needs {need:#x}")
            }
            Error::TooLong { part, len, need } => {
                write!(f, "the {part} part has {len:#x} bytes; its layout and counts account for {need:#x}")
            }
            Error::Block { part, at, why } => write!(f, "the {part} part: the block at +{at:#x}: {why}"),
            Error::PositiveRadius { radius } => write!(
                f,
                "the phys radius is positive ({radius}): Halo 1's single-routine solver (0x824b0) is not ported"
            ),
            Error::UnknownType { word } => {
                write!(f, "vehicle type {word} is not one of Halo 1's seven (0x39450's table at 0x39cf8)")
            }
            Error::Entry(why) => write!(f, "h1mv entry: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias.
pub type Result<T> = std::result::Result<T, Error>;

/// Little-endian reads over a part whose length the caller has checked.
pub(crate) struct Words<'a>(pub &'a [u8]);

impl Words<'_> {
    pub fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }
    pub fn i16(&self, at: usize) -> i16 {
        self.u16(at) as i16
    }
    pub fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at..at + 4].try_into().expect("4 bytes"))
    }
    pub fn f32(&self, at: usize) -> f32 {
        f32::from_bits(self.u32(at))
    }
    pub fn vec3(&self, at: usize) -> [f32; 3] {
        [self.f32(at), self.f32(at + 4), self.f32(at + 8)]
    }
    /// A 32-byte name, up to its first NUL.
    pub fn name(&self, at: usize) -> String {
        let b = &self.0[at..at + 32];
        let end = b.iter().position(|&c| c == 0).unwrap_or(32);
        String::from_utf8_lossy(&b[..end]).into_owned()
    }
}

/// Clears the map's words of the reference fields at `refs` of `d`: the
/// name address and length, and the id (to [`NULL_ID`]). The group stays.
pub(crate) fn clear_refs(d: &mut [u8], refs: &[usize]) {
    for &at in refs {
        d[at + 4..at + 12].fill(0);
        d[at + 12..at + 16].copy_from_slice(&NULL_ID.to_le_bytes());
    }
}

/// Clears the address and the third word of the block fields at `blocks`
/// of `d`; the count stays.
pub(crate) fn clear_blocks(d: &mut [u8], blocks: &[usize]) {
    for &at in blocks {
        d[at + 4..at + BLOCK_LEN].fill(0);
    }
}

/// The count of the block field at `at` of `d`.
pub(crate) fn count(d: &[u8], at: usize) -> usize {
    u32::from_le_bytes(d[at..at + 4].try_into().expect("4 bytes")) as usize
}

/// `root` (the part's root bytes, block fields part-relative), cleared at `refs` and `blocks`,
/// then the elements of each block in `kept` (`(field offset, stride)`, in
/// field order) from `resolve`: one part.
pub(crate) fn lay(
    part: &'static str,
    mut root: Vec<u8>,
    refs: &[usize],
    blocks: &[usize],
    kept: &[(usize, usize)],
    resolve: &Resolve<'_>,
) -> Result<Vec<u8>> {
    let mut tail = Vec::new();
    for &(at, stride) in kept {
        let field = BlockField::read(&root, at).ok_or(Error::TooShort {
            part,
            len: root.len(),
            need: at + BLOCK_LEN,
        })?;
        if field.count == 0 {
            continue;
        }
        let elements = resolve(field, stride).ok_or(Error::Block { part, at, why: "its elements do not resolve" })?;
        if elements.len() != field.count as usize * stride {
            return Err(Error::Block { part, at, why: "its elements are not count times the stride" });
        }
        tail.extend_from_slice(elements);
    }
    clear_refs(&mut root, refs);
    clear_blocks(&mut root, blocks);
    root.extend(tail);
    Ok(root)
}

/// Checks that `d` is a root of `root_len` and the elements of `kept`
/// blocks, by their counts, and nothing more; returns each kept block's
/// elements.
pub(crate) fn split<'a>(
    part: &'static str,
    d: &'a [u8],
    root_len: usize,
    kept: &[(usize, usize)],
) -> Result<Vec<&'a [u8]>> {
    if d.len() < root_len {
        return Err(Error::TooShort { part, len: d.len(), need: root_len });
    }
    let mut at = root_len;
    let mut out = Vec::new();
    for &(field, stride) in kept {
        let n = count(d, field).checked_mul(stride).ok_or(Error::Block { part, at: field, why: "its count overflows" })?;
        let end = at.checked_add(n).ok_or(Error::Block { part, at: field, why: "its count overflows" })?;
        if end > d.len() {
            return Err(Error::TooShort { part, len: d.len(), need: end });
        }
        out.push(&d[at..end]);
        at = end;
    }
    if at != d.len() {
        return Err(Error::TooLong { part, len: d.len(), need: at });
    }
    Ok(out)
}
