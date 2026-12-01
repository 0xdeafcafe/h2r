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

pub mod bind;
pub mod closure;
pub mod domain;
pub mod effect;
pub mod pin;
pub mod report;
pub mod summary;
pub mod walk;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

pub use closure::{Closure, Edges, edges};
pub use domain::{Base, Deps, Reason, Root, Si, Val};
pub use summary::{Analysis, Passes, Summary, analyse, analyse_keeping, analyse_with};
pub use walk::{FnResult, Image, NoImage, Op, Relation, Site};

/// An XBE's sections as the loader maps them: the ones the guest cannot
/// write (constants), the writable ones the loader fills before the game
/// runs (each global's starting value), and every byte, for finding which
/// code addresses the image holds.
pub struct XbeImage {
    sections: Vec<Section>,
    /// Words the loader itself writes: kernel import slots, the TLS index.
    loader: BTreeSet<u32>,
}

struct Section {
    va: u32,
    bytes: Vec<u8>,
    writable: bool,
    executable: bool,
}

impl Section {
    fn word(&self, addr: u32, bytes: u32) -> Option<u32> {
        let off = addr.checked_sub(self.va)? as usize;
        if off + bytes as usize > self.bytes.len() {
            return None;
        }
        let mut v = 0u32;
        for i in (0..bytes as usize).rev() {
            v = (v << 8) | u32::from(self.bytes[off + i]);
        }
        Some(v)
    }
}

impl XbeImage {
    pub fn new(x: &xbe::Xbe) -> XbeImage {
        let mut sections = Vec::new();
        for s in &x.sections {
            let raw = x.section_bytes(s).unwrap_or(&[]);
            let mut bytes = raw[..raw.len().min(s.vsize as usize)].to_vec();
            bytes.resize(s.vsize as usize, 0);
            sections.push(Section { va: s.va, bytes, writable: s.flags.writable(), executable: s.flags.executable() });
        }
        let mut loader: BTreeSet<u32> = x.kernel_imports().unwrap_or_default().iter().map(|k| k.slot_va).collect();
        if let Some(t) = &x.tls {
            loader.insert(t.index_addr);
        }
        XbeImage { sections, loader }
    }
}

impl Image for XbeImage {
    fn read_only(&self, addr: u32, bytes: u32) -> Option<u32> {
        self.sections.iter().filter(|s| !s.writable).find_map(|s| s.word(addr, bytes))
    }

    fn initial(&self, addr: u32) -> Option<u32> {
        // Two sections at one address replace each other's bytes: no
        // starting value. A section loaded later (not preloaded) starts
        // from its image bytes when it loads, and loading it again resets
        // them, so they are among its values either way.
        let mut hits = self.sections.iter().filter(|s| addr >= s.va && ((addr - s.va) as usize) < s.bytes.len());
        let s = hits.next()?;
        if hits.next().is_some() || !s.writable || (0..4).any(|i| self.loader.contains(&addr.wrapping_sub(i))) {
            return None;
        }
        s.word(addr, 4)
    }

    fn holds(&self, words: &BTreeSet<u32>) -> BTreeSet<u32> {
        let want: std::collections::HashSet<u32> = words.iter().copied().collect();
        let mut out = BTreeSet::new();
        for s in &self.sections {
            for w in s.bytes.windows(4) {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if want.contains(&v) {
                    out.insert(v);
                }
            }
        }
        out
    }

    fn data_holds(&self, words: &BTreeSet<u32>) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        for s in self.sections.iter().filter(|s| !s.executable) {
            for w in s.bytes.chunks_exact(4) {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if words.contains(&v) {
                    out.insert(v);
                }
            }
        }
        out
    }

    fn data_pointers(&self) -> Vec<u32> {
        let writable: Vec<(u32, u32)> = self.sections.iter().filter(|s| s.writable).map(|s| (s.va, s.va + s.bytes.len() as u32)).collect();
        let mut out = Vec::new();
        for s in self.sections.iter().filter(|s| !s.executable) {
            for w in s.bytes.chunks_exact(4) {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                if writable.iter().any(|(lo, hi)| (*lo..*hi).contains(&v)) {
                    out.push(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Kernel ordinal to stack cleanup, from `(ordinal, cleanup bytes)` pairs
/// (the runtime's `kernel::EXPORTS`).
pub fn kernel_cleanup(pairs: impl IntoIterator<Item = (u32, u32)>) -> BTreeMap<u32, u32> {
    pairs.into_iter().collect()
}
