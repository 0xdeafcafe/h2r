//! Leaving replaced guest code out of the lift (docs/recompiler/emit/lift-pruning.md):
//! the replaced list the composition root registers, the keep set both
//! tiers' builds lift, and the pruned table a loaded module carries.

use std::sync::OnceLock;

use anyhow::Result;
use emit::pruned::{Replaced, Table};

/// What the composition root says the lift may leave out.
pub type ReplacedFn = fn() -> Replaced;

static REPLACED: OnceLock<ReplacedFn> = OnceLock::new();
static DECLARED: OnceLock<Replaced> = OnceLock::new();

/// Register the replaced list (`boot::registration::lift_replaced`), as
/// [`crate::register_retail_entries`] registers the instruction entries.
/// Idempotent; with none registered the build lifts everything.
pub fn register_lift_replaced(f: ReplacedFn) {
    let _ = REPLACED.set(f);
}

fn declared() -> Option<&'static Replaced> {
    let f = *REPLACED.get()?;
    Some(DECLARED.get_or_init(f))
}

/// Hash the effective pruning switch and the declared inputs for a module
/// stamp. The build filters the candidates against the image later.
pub(super) fn stamp_digest() -> u64 {
    match emit::pruned::enabled() {
        Ok(false) => crate::fallback::fnv64(&[0]),
        Ok(true) => declared().map_or_else(|| crate::fallback::fnv64(&[1]), declared_digest),
        Err(error) => crate::fallback::fnv64(error.as_bytes()),
    }
}

pub(super) fn declared_digest(replaced: &Replaced) -> u64 {
    let mut bytes = vec![1];
    // Frame the two sorted address lists so moving an address between them changes the hash.
    bytes.extend((replaced.entries.len() as u64).to_le_bytes());
    bytes.extend((replaced.calls.len() as u64).to_le_bytes());
    for addr in replaced.entries.keys().chain(&replaced.calls) {
        bytes.extend(addr.to_le_bytes());
    }
    bytes.extend((replaced.declared.len() as u64).to_le_bytes());
    for addr in replaced.declared.keys() {
        bytes.extend(addr.to_le_bytes());
    }
    crate::fallback::fnv64(&bytes)
}

/// A pruned lift's plan: the keep set and what it was cut by.
pub struct Plan {
    pub keep: analyze::prune::Keep,
    pub replaced: Replaced,
}

/// The plan for `analysis`, or `None` to lift everything: `H2_LIFT_PRUNE=0`,
/// no list registered, or nothing replaced.
pub fn plan(x: &xbe::Xbe, analysis: &analyze::Analysis) -> Result<Option<Plan>> {
    if !emit::pruned::enabled().map_err(anyhow::Error::msg)? {
        return Ok(None);
    }
    let Some(mut replaced) = declared().cloned() else {
        return Ok(None);
    };
    replaced
        .entries
        .retain(|addr, _| analysis.functions.contains_key(addr));
    replaced.declared.retain(|addr, _| analysis.functions.contains_key(addr));
    if replaced.entries.is_empty() {
        return Ok(None);
    }
    let keep = replaced.keep(x, analysis);
    Ok(Some(Plan { keep, replaced }))
}

impl Plan {
    /// The module's table, once `owners` are planned from the kept entries.
    pub fn table(&self, x: &xbe::Xbe, analysis: &analyze::Analysis, owners: &[emit::Owner]) -> Table {
        Table::new(x, analysis, &self.keep, &self.replaced, owners)
    }

    /// One line for the build log.
    pub fn summary(&self, table: &Table) -> String {
        let bytes: u64 = self.keep.dropped.values().map(|d| u64::from(d.bytes)).sum();
        format!(
            "lift pruning: {} replaced, {} functions ({:.1} KB) left out in {} ranges, digest {:016x}",
            table.roots.len(),
            self.keep.dropped.len(),
            bytes as f64 / 1e3,
            table.ranges.len(),
            self.keep.digest
        )
    }
}

/// The runtime's form of a module's table.
pub fn runtime_table(table: &Table) -> runtime::pruned::Pruned {
    runtime::pruned::Pruned::new(
        table
            .ranges
            .iter()
            .map(|r| runtime::pruned::Range { start: r.start, end: r.end, root: r.root })
            .collect(),
        table.roots.iter().map(|r| (r.entry, r.point.clone())),
    )
}
