//! Leaving replaced guest code out of the lift (docs/recompiler/emit/lift-pruning.md):
//! the replaced list the composition root registers, the keep set both
//! tiers' builds lift, and the pruned table a loaded module carries.

use std::sync::OnceLock;

use anyhow::Result;
use emit::pruned::{Replaced, Table};

/// What the composition root says the lift may leave out.
pub type ReplacedFn = fn() -> Replaced;

static REPLACED: OnceLock<Option<ReplacedFn>> = OnceLock::new();
static DECLARED: OnceLock<Replaced> = OnceLock::new();

/// Register the replaced list (`boot::registration::lift_replaced`), as
/// [`crate::register_retail_entries`] registers the instruction entries.
/// Idempotent; with none registered the build lifts everything.
pub fn register_lift_replaced(f: ReplacedFn) {
    let _ = REPLACED.set(Some(f));
}

/// Device packages carry the whole image. Select this before validating
/// the bundle so later boot registration cannot change its stamp. A process
/// uses one policy for its lifetime, just as it uses one retail entry list.
pub fn register_full_image() {
    assert!(
        REPLACED.get_or_init(|| None).is_none(),
        "recomp: a pruning registry was already selected for this process"
    );
}

fn declared() -> Option<&'static Replaced> {
    let f = (*REPLACED.get()?)?;
    Some(DECLARED.get_or_init(f))
}

/// Hash the effective pruning switch and the declared inputs for a module
/// stamp. The build filters the candidates against the image later.
pub(super) fn stamp_digest() -> u64 {
    match emit::pruned::enabled() {
        Ok(false) => crate::fallback::fnv64(&[0]),
        Ok(true) => {
            if REPLACED.get().is_none_or(Option::is_none) {
                return crate::fallback::fnv64(&[1]);
            }
            kept_digest().unwrap_or_else(|| declared().map_or(0, declared_digest))
        }
        Err(error) => crate::fallback::fnv64(error.as_bytes()),
    }
}

/// Where the declared list's digest is kept for this executable: the boot
/// cache directory, keyed on the running executable's size and
/// modification time and on the registered retail entries. The list is
/// what the binary's registrations declare, so one binary has one digest;
/// a boot then validates the module's stamp without building the three
/// boot profiles' registries (`boot::registration::lift_replaced`).
fn digest_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let meta = std::fs::metadata(&exe).ok()?;
    let nanos = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(crate::fallback::boot_cache_dir()?.join(format!(
        "replaced-{:016x}-{:x}-{nanos:x}-{:016x}.digest",
        crate::fallback::fnv64(exe.as_os_str().as_encoded_bytes()),
        meta.len(),
        crate::render_entries::entries_hash(),
    )))
}

/// The declared list's digest: from its cache file when this executable
/// has written one, else built from the registrations and written.
fn kept_digest() -> Option<u64> {
    let path = digest_path()?;
    if let Some(d) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| u64::from_str_radix(t.trim(), 16).ok())
    {
        return Some(d);
    }
    let digest = declared_digest(declared()?);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = emit::output::replace(&path, format!("{digest:016x}\n").as_bytes());
    Some(digest)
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
    if let Some(audit) = replaced.gap_audit {
        bytes.extend(audit.image.to_le_bytes());
        for addr in audit.entries {
            bytes.extend(addr.to_le_bytes());
        }
    }
    crate::fallback::fnv64(&bytes)
}

#[test]
fn an_audited_image_or_entry_change_invalidates_the_pruning_stamp() {
    let mut replaced = Replaced::default();
    let original = declared_digest(&replaced);
    let audit = emit::pruned::GapAudit { image: 1, entries: &[0x1100] };
    replaced.gap_audit = Some(audit);
    let first = declared_digest(&replaced);
    assert_ne!(first, original);
    replaced.gap_audit = Some(emit::pruned::GapAudit { image: 2, ..audit });
    assert_ne!(declared_digest(&replaced), first);
    replaced.gap_audit = Some(emit::pruned::GapAudit { entries: &[0x1200], ..audit });
    assert_ne!(declared_digest(&replaced), first);
}

/// A pruned lift's plan: the keep set and what it was cut by.
pub struct Plan {
    pub keep: analyze::prune::Keep,
    pub replaced: Replaced,
}

/// The plan for `analysis`, or `None` to lift everything: `H2_LIFT_PRUNE=0`,
/// no list registered, or nothing replaced.
pub fn plan(x: &xbe::Xbe, analysis: &analyze::Analysis) -> Result<Option<Plan>> {
    let Some(replaced) = replacements(analysis)? else {
        return Ok(None);
    };
    let keep = replaced.keep(x, analysis);
    Ok(Some(Plan { keep, replaced }))
}

/// The active plan's inputs, filtered to functions present in the image.
/// Offline tools can reuse the same reachability graph for alternative plans.
pub fn replacements(analysis: &analyze::Analysis) -> Result<Option<Replaced>> {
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
    Ok((!replaced.entries.is_empty()).then_some(replaced))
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
