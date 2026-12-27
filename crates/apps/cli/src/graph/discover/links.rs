//! Project the current keep walk onto function entries. Keep the original
//! addresses for review, including transfers into the middle of a body.
use std::collections::{BTreeMap, BTreeSet};

use analyze::prune::{Graph, Keep};

use super::super::islands::Doms;

#[derive(Default)]
pub(super) struct Incoming {
    pub callers: BTreeSet<u32>,
    pub slots: BTreeSet<u32>,
    pub interior: BTreeSet<u32>,
    pub rust: BTreeSet<u32>,
    pub referenced: bool,
}

impl Incoming {
    pub fn pinned(&self) -> bool {
        !self.interior.is_empty() || !self.rust.is_empty()
    }
}

pub(super) struct Links {
    pub incoming: BTreeMap<u32, Incoming>,
    pub edges: BTreeSet<(u32, &'static str, u32, u32)>,
    pub doms: Doms,
}

impl Links {
    pub fn build(g: &Graph, keep: &Keep, calls: &BTreeSet<u32>) -> Self {
        let owner = |at: u32| {
            if g.functions.contains_key(&at) {
                Some(at)
            } else {
                g.interior.get(&at).copied()
            }
        };
        let mut incoming: BTreeMap<_, _> = keep.kept.iter().map(|&a| (a, Incoming::default())).collect();
        let mut edges = BTreeSet::new();
        // A primary entry replacement cannot service an alternate dispatcher
        // entry, even when no retained caller or stored_at edge names it.
        for &at in &g.jump_targets {
            if let Some(row) = owner(at).filter(|&to| to != at).and_then(|to| incoming.get_mut(&to)) {
                row.interior.insert(at);
            }
        }
        for (&slot, &at) in &g.stored_at {
            // The keep walk excludes numeric data in the audited DSP image.
            // Retaining the function for a real caller does not make the word a slot.
            if g.dolby_only.contains(&at) {
                continue;
            }
            if let Some(to) = owner(at).filter(|to| keep.kept.contains(to)) {
                let row = incoming.get_mut(&to).unwrap();
                row.slots.insert(slot);
                if to != at {
                    row.interior.insert(at);
                }
                edges.insert((slot, "stored", at, to));
            }
        }
        // Like prune::walk, a resume can lie at an instruction that is
        // neither an entry nor a discovered branch target.
        for &at in calls {
            let Some(to) = owner(at).or_else(|| g.functions.range(..=at).next_back().map(|(&a, _)| a)) else {
                continue;
            };
            if let Some(row) = incoming.get_mut(&to) {
                row.rust.insert(at);
                if to != at {
                    row.interior.insert(at);
                }
                edges.insert((0, "rust", at, to));
            }
        }

        let mut add = |from, kind, at, to| {
            let Some(row) = incoming.get_mut(&to) else { return };
            row.referenced = true;
            if !keep.kept.contains(&from) {
                return;
            }
            edges.insert((from, kind, at, to));
            if from != to {
                row.callers.insert(from);
                if to != at {
                    row.interior.insert(at);
                }
            }
        };
        for (&from, n) in &g.functions {
            for (kind, targets) in [("transfer", &n.targets), ("held", &n.refs)] {
                for &at in targets {
                    if let Some(to) = owner(at) {
                        add(from, kind, at, to);
                    }
                }
            }
            // The first keep reason only names one reader. Preserve every
            // potential dispatch via an address held in code, including
            // readers of private library tables.
            for &slot in &n.data_refs {
                let mut loc = slot;
                while let Some(&at) = g.stored_at.get(&loc) {
                    if let Some(to) = owner(at) {
                        add(from, "table", at, to);
                    }
                    let Some(next) = loc.checked_add(4) else { break };
                    loc = next;
                }
            }
        }
        let mut addrs: Vec<_> = keep.kept.iter().copied().collect();
        let index: BTreeMap<_, _> = addrs.iter().enumerate().map(|(i, &a)| (a, i)).collect();
        addrs.push(0);
        let mut succ = vec![BTreeSet::new(); addrs.len()];
        let mut roots = BTreeSet::new();
        for (&a, row) in &incoming {
            if keep.why[&a].is_root() || row.pinned() || !row.slots.is_empty() {
                roots.insert(index[&a]);
            }
            for from in &row.callers {
                succ[index[from]].insert(index[&a]);
            }
        }
        let doms = Doms::from_edges(addrs, index, succ, roots);
        Self { incoming, edges, doms }
    }
}
