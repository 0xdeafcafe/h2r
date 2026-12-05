//! Xbox 360 Xenos shader microcode: a decoder and disassembler to text.
//!
//! A Xenos shader is a run of 32-bit words. It opens with control-flow
//! instructions, two to every three words ([`cf`]); `exec` clauses among them
//! name runs of three-word ALU ([`alu`]) or fetch ([`fetch`]) instructions
//! further on. [`Program::decode`] reads the words, follows each clause and
//! keeps every encoding it does not know as an [`Unknown`], never a panic.
//! [`Program`]'s `Display` is the readable text. [`container`] reads the XDK's
//! compiled-shader header that sits beside the microcode in a game's data.
//!
//! The bit layouts follow the field names and layouts of Xenia's
//! `src/xenia/gpu/ucode.h` (BSD licence, Ben Vanik and the Xenia authors,
//! after Rob Clark's freedreno work, MIT licence), read as reference; the code
//! here is our own. See `docs/formats/xenos-ucode/xenos-ucode.md`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod alu;
pub mod cf;
pub mod container;
pub mod fetch;
mod program;
#[cfg(test)]
mod tests;

pub use program::{Clause, Instruction, Program, Unknown};

/// Which stage a shader runs in. Export registers and `alloc` read
/// differently in each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderKind {
    /// A vertex shader: exports `o0..o15`, `oPos`, `oPts`.
    Vertex,
    /// A pixel shader: exports `oC0..oC3`, `oDepth`.
    Pixel,
}

/// A malformed shader.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The word count is not a whole number of three-word slots, or is zero.
    #[error("{0} words is not a whole number of instruction slots")]
    Length(usize),
    /// An `exec` clause names instructions past the end of the shader.
    #[error("exec at cf {cf} runs to slot {end}, past the {slots} slots")]
    ExecRange {
        /// Control-flow index of the clause.
        cf: u32,
        /// One past its last slot.
        end: u32,
        /// Slots in the shader.
        slots: u32,
    },
    /// A compiled-shader container is malformed.
    #[error("container: {0}")]
    Container(String),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// The swizzle letter for component `i` (0 to 3).
pub(crate) fn comp(i: u32) -> char {
    ['x', 'y', 'z', 'w'][(i & 3) as usize]
}

/// Bits `lo..lo + n` of `w`.
pub(crate) fn bits(w: u32, lo: u32, n: u32) -> u32 {
    (w >> lo) & ((1u32 << n) - 1)
}

/// Sign-extends the low `n` bits of `v`.
pub(crate) fn sext(v: u32, n: u32) -> i32 {
    ((v << (32 - n)) as i32) >> (32 - n)
}
