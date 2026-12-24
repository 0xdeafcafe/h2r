//! Selection works on the current graph. Verification replays the full
//! desktop policy, including the library fixed point.
use super::{BTreeMap, Desktop, Entries, Keep, Links, Result};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Kind {
    Gap,
    Island,
    Module,
    Shape,
    Stored,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gap => "gap",
            Self::Island => "island",
            Self::Module => "module",
            Self::Shape => "shape",
            Self::Stored => "stored",
        }
    }
}

pub(super) struct Batch {
    pub kind: Kind,
    pub key: String,
    pub ports: Entries,
    pub estimate: Entries,
}

pub(super) fn candidates(
    keep: &Keep,
    links: &Links,
    eligible: &Entries,
    groups: BTreeMap<(Kind, String), Entries>,
) -> Vec<Batch> {
    let mut batches = Vec::new();
    for &entry in eligible {
        let Some(tree) = links.doms.dominated(entry) else {
            continue;
        };
        if tree.len() > 1 {
            batches.push(Batch {
                kind: Kind::Island,
                key: format!("{entry:08x}"),
                ports: Entries::from([entry]),
                estimate: tree.into_iter().collect(),
            });
        }
    }
    for ((kind, key), members) in groups {
        if members.len() < 2 {
            continue;
        }
        // Port the external interfaces of a module. An interior-only cycle
        // needs no separate replacement once all of its callers disappear.
        let ports: Entries = members
            .intersection(eligible)
            .copied()
            .filter(|a| {
                kind != Kind::Module
                    || keep.why[a].is_root()
                    || links.incoming[a].callers.iter().any(|from| !members.contains(from))
            })
            .collect();
        if ports.is_empty() {
            continue;
        }
        let estimate = links.doms.disconnected(&ports);
        batches.push(Batch {
            kind,
            key,
            ports,
            estimate,
        });
    }
    batches
}

pub(super) struct Step<'a> {
    pub batch: &'a Batch,
    pub added: Entries,
    pub removed: usize,
    pub remaining: usize,
}

pub(super) struct Route<'a> {
    pub target: usize,
    pub ports: Entries,
    pub steps: Vec<Step<'a>>,
    pub removed: Entries,
}

// Prefer large private subtrees before batches requiring one port per
// body. Recompute the joint cut as shared callees stop being reachable.
pub(super) fn toward<'a>(batches: &'a [Batch], links: &Links, target: usize) -> (Entries, Vec<Step<'a>>) {
    let mut ranked: Vec<_> = batches.iter().collect();
    ranked.sort_by_key(|b| Reverse((b.estimate.len().saturating_sub(b.ports.len()), b.estimate.len())));
    let mut ports = Entries::new();
    let mut lost = Entries::new();
    let total = links.incoming.len();
    let mut steps = Vec::new();
    for batch in ranked {
        if total - lost.len() <= target {
            break;
        }
        let added: Entries = batch.ports.difference(&lost).copied().collect();
        if added.is_empty() {
            continue;
        }
        ports.extend(&added);
        let before = lost.len();
        lost = links.doms.disconnected(&ports);
        steps.push(Step {
            batch,
            added,
            removed: lost.len() - before,
            remaining: total - lost.len(),
        });
    }
    (ports, steps)
}

pub(super) struct Trial<'a> {
    pub batch: &'a Batch,
    pub rank: usize,
    pub removed: Option<Entries>,
}

pub(super) struct Trials<'a> {
    pub rows: Vec<Trial<'a>>,
    pub counts: BTreeMap<&'static str, usize>,
    pub ports: Entries,
    pub removed: Entries,
}

pub(super) fn verify<'a>(desktop: &Desktop<'_>, batches: &'a [Batch], limit: usize) -> Result<Trials<'a>> {
    let mut counts = BTreeMap::new();
    let mut ports = Entries::new();
    let mut rows = Vec::with_capacity(batches.len());
    for batch in batches {
        let rank = counts.entry(batch.kind.name()).or_insert(0);
        *rank += 1;
        let removed = if *rank <= limit {
            ports.extend(&batch.ports);
            Some(desktop.replay(&batch.ports)?)
        } else {
            None
        };
        rows.push(Trial {
            batch,
            rank: *rank,
            removed,
        });
    }
    let removed = desktop.replay(&ports)?;
    Ok(Trials {
        rows,
        counts,
        ports,
        removed,
    })
}
