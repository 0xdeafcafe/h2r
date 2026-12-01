//! Where every memory operand of the lifted image can point.
//!
//! Lanes P0 and P1 of the memory-relation proof
//! (`docs/recompiler/locate/locate.md`): an abstract domain of
//! `(base, strided interval)` sets ([`domain`]) and a value-set analysis
//! of each function over the lifted IR ([`walk`]), with callees' effects
//! from their summaries ([`summary`]), never from a calling convention.
//! Every load, store and indirect transfer becomes a [`Site`] whose
//! [`report::verdict`] is a finite set of locations or a residue
//! [`Reason`].
//!
//! `emit::sim::census` and `h2 graph build` are both clients: one
//! analysis, read two ways.

pub mod closure;
pub mod domain;
pub mod effect;
pub mod report;
pub mod summary;
pub mod walk;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

pub use closure::{Closure, Edges, edges};
pub use domain::{Base, Reason, Root, Si, Val};
pub use summary::{Analysis, Summary, analyse};
pub use walk::{FnResult, Image, NoImage, Op, Relation, Site};

/// The bytes of an XBE's sections the guest cannot write: the
/// non-writable sections, as the loader maps them.
pub struct XbeImage {
    sections: Vec<(u32, Vec<u8>)>,
}

impl XbeImage {
    pub fn new(x: &xbe::Xbe) -> XbeImage {
        let mut sections = Vec::new();
        for s in x.sections.iter().filter(|s| !s.flags.writable()) {
            let raw = x.section_bytes(s).unwrap_or(&[]);
            let mut bytes = raw[..raw.len().min(s.vsize as usize)].to_vec();
            bytes.resize(s.vsize as usize, 0);
            sections.push((s.va, bytes));
        }
        XbeImage { sections }
    }
}

impl Image for XbeImage {
    fn read_only(&self, addr: u32, bytes: u32) -> Option<u32> {
        for (va, data) in &self.sections {
            let Some(off) = addr.checked_sub(*va).map(|o| o as usize) else {
                continue;
            };
            if off + bytes as usize <= data.len() {
                let mut v = 0u32;
                for i in (0..bytes as usize).rev() {
                    v = (v << 8) | u32::from(data[off + i]);
                }
                return Some(v);
            }
        }
        None
    }
}

/// Kernel ordinal to stack cleanup, from `(ordinal, cleanup bytes)` pairs
/// (the runtime's `kernel::EXPORTS`).
pub fn kernel_cleanup(pairs: impl IntoIterator<Item = (u32, u32)>) -> BTreeMap<u32, u32> {
    pairs.into_iter().collect()
}
