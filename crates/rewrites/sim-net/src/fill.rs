//! The entities client's candidate fill (`0x98150`; the packet builder
//! `0x97ab0` calls it for each client with rows pending): which rows become
//! candidates, with which tag, priority and expected bits. Proved against
//! the lifted body in `sim_bridge::net_diff`, the manager's four calls
//! answered by stubs.
//!
//! ```text
//!  for each row in the list (head [client+0x5024], next at row+0x2e), until `max` candidates:
//!    state 1  (creation wanted)
//!       entity has parents (table flag 8):  tag 3   chain = 0x89d20; each member's create call
//!       else, unless suppressed (flag 0x10): tag 1   one create call
//!    state 3  (live)
//!       the machine is in the entity's delete word (table +0x46):
//!           parents: tag 4, each chain member's delete call
//!           else, unless suppressed: tag 2, one delete call, no body
//!       else, a dirty mask not 0: tag 5, one update call
//!    other states (2, 4): nothing
//!    a candidate stands only if its priority is over 0 (a chain: every member's)
//!    bits = 14 n + (2 if n > 1) + the calls' bits + 3
//! ```
//!
//! The manager is the entity type's priority and size estimate (slots 3, 8
//! and 9 of the entity manager, which reach `0xabac0`); the layer answers it
//! with [`crate::priority`], the differential with a script.

use crate::candidate::{Candidate, Tag};
use crate::priority::Priority;

/// One row of the client (`client + 0x24 + 20 * row`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowFacts {
    /// `+0x00`: the entity's id (`row + 0x24` from the client).
    pub id: u32,
    /// `+0x08`: 0 free, 1 creation wanted, 2 creation sent, 3 live, 4 deletion sent.
    pub state: u16,
    /// `+0x04`: the fields not yet sent.
    pub dirty: u32,
    /// `+0x0c`: the fields on a packet not yet acknowledged.
    pub in_flight: u32,
}

/// The entity table's flags for one entity (`table + 0x44 + 8 * index`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableFlags {
    /// Bit 3: it has parents, so it is created and deleted in a chain.
    pub multi: bool,
    /// Bit 4: left out of the fill.
    pub suppressed: bool,
    /// The word at `+0x46` has the viewing machine's bit.
    pub delete_here: bool,
}

/// The entity manager's calls the fill makes.
pub trait Manager {
    /// Slot 3 (`+0x0c`): the creation priority and body bits of a row.
    fn create(&mut self, row: usize, dirty: u32) -> (f32, u32);
    /// Slot 8 (`+0x20`): the update's, for a row with a dirty mask not 0.
    fn update(&mut self, row: usize, dirty: u32, in_flight: u32) -> (f32, u32);
    /// Slot 9 (`+0x24`): the deletion's priority.
    fn delete(&mut self, row: usize) -> f32;
    /// `0x89d20`: the rows of the entity's chain, its own first.
    fn chain(&mut self, row: usize) -> Vec<usize>;
    /// Bits of one id on the wire: retail's 14 (10 of row, 4 of salt).
    fn id_bits(&self) -> u32 {
        14
    }
}

fn slot_of(id: u32) -> usize {
    crate::tags::slot_of(id)
}

/// The expected bits: `n` ids of `id_bits`, the count field's 2 for a chain,
/// the bodies' and the 3-bit tag.
fn bits_of(id_bits: u32, n: u32, bodies: u32) -> u32 {
    n * id_bits + if n > 1 { 2 } else { 0 } + bodies + 3
}

/// `0x98150`: candidates for the rows in `order`, at most `max`. `flags` is
/// by entity index (`id & 0x3ff`). `client` is the candidate's client id.
// A priority that is not over 0 is skipped, NaN included, as retail's `jbe`.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn fill<M: Manager>(rows: &[RowFacts], flags: &[TableFlags], order: &[usize], client: u32, max: usize, mgr: &mut M) -> Vec<Candidate> {
    let mut out = Vec::new();
    for &row in order {
        if out.len() >= max {
            break;
        }
        let r = rows[row];
        let f = flags[slot_of(r.id)];
        let candidate = |value: f32, bits: u32, tag: Tag| Candidate {
            client,
            priority: Priority { value, relevance: -1.0, period: -1 },
            bits,
            tag,
            slot: row,
        };
        match r.state {
            1 if f.multi => {
                let chain = mgr.chain(row);
                if chain.is_empty() {
                    continue;
                }
                let (mut top, mut sum, mut stop) = (0.0f32, 0u32, false);
                for &member in &chain {
                    let (p, b) = mgr.create(member, rows[member].dirty);
                    if p > 0.0 {
                        if !(top > p) {
                            top = p;
                        }
                    } else {
                        stop = true;
                    }
                    sum += b;
                }
                if !stop && top > 0.0 {
                    out.push(candidate(top, bits_of(mgr.id_bits(), chain.len() as u32, sum), Tag::CreateWithParents));
                }
            }
            1 => {
                if f.suppressed {
                    continue;
                }
                let (p, b) = mgr.create(row, r.dirty);
                if p > 0.0 {
                    out.push(candidate(p, bits_of(mgr.id_bits(), 1, b), Tag::Create));
                }
            }
            3 if f.delete_here && f.multi => {
                let chain = mgr.chain(row);
                if chain.is_empty() {
                    continue;
                }
                let (mut top, mut stop) = (0.0f32, false);
                for &member in &chain {
                    let p = mgr.delete(member);
                    if p > 0.0 {
                        if !(top > p) {
                            top = p;
                        }
                    } else {
                        stop = true;
                    }
                }
                if !stop && top > 0.0 {
                    out.push(candidate(top, bits_of(mgr.id_bits(), chain.len() as u32, 0), Tag::DeleteWithParents));
                }
            }
            3 if f.delete_here => {
                if f.suppressed {
                    continue;
                }
                let p = mgr.delete(row);
                if p > 0.0 {
                    out.push(candidate(p, bits_of(mgr.id_bits(), 1, 0), Tag::Delete));
                }
            }
            3 => {
                if r.dirty == 0 {
                    continue;
                }
                let (p, b) = mgr.update(row, r.dirty, r.in_flight);
                if p > 0.0 {
                    out.push(candidate(p, bits_of(mgr.id_bits(), 1, b), Tag::Update));
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every call answers (priority = 1 + row, bits = 8).
    struct Script {
        refuse: Option<usize>,
    }

    impl Manager for Script {
        fn create(&mut self, row: usize, _dirty: u32) -> (f32, u32) {
            (if self.refuse == Some(row) { 0.0 } else { 1.0 + row as f32 }, 8)
        }
        fn update(&mut self, row: usize, _dirty: u32, _in_flight: u32) -> (f32, u32) {
            (1.0 + row as f32, 8)
        }
        fn delete(&mut self, row: usize) -> f32 {
            1.0 + row as f32
        }
        fn chain(&mut self, row: usize) -> Vec<usize> {
            vec![row, row + 1]
        }
    }

    fn rows(states: &[u16]) -> (Vec<RowFacts>, Vec<TableFlags>, Vec<usize>) {
        let r: Vec<RowFacts> = states
            .iter()
            .enumerate()
            .map(|(i, &s)| RowFacts { id: 0xe000_0000 | i as u32, state: s, dirty: 1, in_flight: 0 })
            .collect();
        let n = r.len();
        (r, vec![TableFlags::default(); 1024], (0..n).collect())
    }

    #[test]
    fn each_state_makes_its_tag_and_bits() {
        let (r, mut f, order) = rows(&[1, 3, 2, 0]);
        f[1].delete_here = false;
        let got = fill(&r, &f, &order, 1, 2000, &mut Script { refuse: None });
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].tag, got[0].bits, got[0].slot), (Tag::Create, 14 + 8 + 3, 0));
        assert_eq!((got[1].tag, got[1].bits, got[1].slot), (Tag::Update, 14 + 8 + 3, 1));
    }

    #[test]
    fn a_deletion_has_no_body_and_a_chain_counts_its_members() {
        let (r, mut f, order) = rows(&[3, 1, 0]);
        f[0].delete_here = true;
        f[1].multi = true;
        let got = fill(&r, &f, &order, 1, 2000, &mut Script { refuse: None });
        assert_eq!((got[0].tag, got[0].bits), (Tag::Delete, 17));
        assert_eq!(got[1].tag, Tag::CreateWithParents);
        assert_eq!(got[1].bits, 2 * 14 + 2 + 16 + 3);
        assert_eq!(got[1].priority.value, 3.0, "the largest over the chain");
    }

    #[test]
    fn a_member_not_over_zero_drops_the_whole_chain() {
        let (r, mut f, order) = rows(&[1, 0, 0]);
        f[0].multi = true;
        assert!(fill(&r, &f, &order, 1, 2000, &mut Script { refuse: Some(1) }).is_empty());
    }

    #[test]
    fn a_suppressed_row_and_a_full_array_make_nothing() {
        let (r, mut f, order) = rows(&[1, 1, 1]);
        f[0].suppressed = true;
        assert_eq!(fill(&r, &f, &order, 1, 2000, &mut Script { refuse: None }).len(), 2);
        assert_eq!(fill(&r, &f, &order, 1, 1, &mut Script { refuse: None }).len(), 1);
    }
}
