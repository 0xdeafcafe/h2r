//! `Session::budget_for` (docs/extensions/forge/forge-map-variants-ui.md, "The budget").

use forge_doc::{BlockKind, Edit, ForgeDoc, Limits, Placement};
use map::scenario_layout as layout;

use super::Session;
use crate::{Binds, Budget};

/// The entries of `block` as `doc` leaves them over a map whose blocks hold
/// `limits.base_counts`: the map's, less the removed, plus the added.
pub fn block_count(doc: &ForgeDoc, limits: &Limits, block: BlockKind) -> u32 {
    let base = limits.base_counts.get(&block).copied().unwrap_or(0);
    let mut added = 0u32;
    let mut removed = 0u32;
    for op in &doc.ops {
        if let Edit::Placement(p) = &op.edit
            && p.block() == block
        {
            match p {
                Placement::Add { .. } => added += 1,
                Placement::Remove { .. } => removed += 1,
                Placement::Set { .. } => {}
            }
        }
    }
    if let Ok(resolved) = forge_doc::resolve(&doc.ops, &limits.base_counts) {
        removed += resolved
            .lowered
            .values()
            .filter(|p| matches!(p, Placement::Remove { .. }) && p.block() == block)
            .count() as u32;
    }
    (base + added).saturating_sub(removed)
}

/// What is left to add to `block` of `doc`, and the limit that binds: the
/// object budget `pool` (its size, and the objects the document makes) for
/// a block whose entries make objects, or the engine's count for the
/// block, whichever has less left; a tie binds the block, whose name is
/// the more exact. `pool` is `None` where the object pool is not known (the
/// game's pool is read from the running game). [`Session::budget_for`] and
/// Studio's readout are this one function.
pub fn budget_of(
    doc: &ForgeDoc,
    limits: &Limits,
    block: BlockKind,
    pool: Option<(usize, usize)>,
) -> Option<Budget> {
    let def = layout::block(block);
    let engine = def.max_count.map(|max| {
        let max = max as u32;
        Budget {
            left: max.saturating_sub(block_count(doc, limits, block)),
            limit: max,
            binds: Binds::Block(block),
        }
    });
    let session = pool.filter(|_| def.palette.is_some()).map(|(budget, objects)| {
        let limit = budget as u32;
        Budget {
            left: limit.saturating_sub(objects as u32),
            limit,
            binds: Binds::Session,
        }
    });
    match (engine, session) {
        (Some(e), Some(s)) => Some(if s.left < e.left { s } else { e }),
        (e, s) => e.or(s),
    }
}

impl Session {
    /// What is left to add to `block`, and the limit that binds. Moving,
    /// turning and setting a field of an own entry costs nothing; removing
    /// one gives its row back.
    pub fn budget_for(&self, block: BlockKind) -> Option<Budget> {
        budget_of(&self.doc, &self.limits, block, Some((self.budget, self.objects.len())))
    }
}
