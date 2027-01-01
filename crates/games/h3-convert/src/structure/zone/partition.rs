//! Overlapping H2 collision slots for a zone too large for one tree.
//! Each original member is whole in a home slot. Every slot also owns
//! both sides of each paired seam. Prefer whole crossing clusters and
//! keep complete cells in a shared corridor if a home would overflow.
//! A switch on entry to a member therefore lands in the same open cells.
//! Render clusters, lighting, placement and navigation IDs stay zone-wide.

mod cut;
#[cfg(test)]
mod tests;

use super::{Converted, check, seam::Seam};
use crate::{Result, invalid};
use tags::collision::{Bsp, LEAF_FIRST_LIMIT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Slot {
    /// Source members entirely resident here, in scenario order.
    pub(super) full: Vec<bool>,
    /// Resident source clusters in the same order. A member in a corridor
    /// can have some of every cluster and still not be whole.
    pub(super) clusters: Vec<Vec<bool>>,
    /// Whole cells within this many world units of each seam. A slot
    /// without a margin retains complete crossing clusters instead.
    pub(super) corridor: Option<u8>,
}

// Same budgets as collision::append. Seam faces disappear in append,
// but the pre-removal 2D nodes and references must still fit its checks.
const LIMIT: [usize; 7] = [
    0x8000,
    0x8000,
    0x7fff,
    0x10000,
    0x10000,
    0x7fffff,
    LEAF_FIRST_LIMIT as usize,
];
type Cost = [usize; LIMIT.len()];

fn cost(bsp: &Bsp, seams: usize) -> Cost {
    [
        bsp.planes.len(),
        bsp.nodes_2d.len(),
        bsp.surfaces.len() - seams,
        bsp.edges.len(),
        bsp.vertices.len(),
        bsp.leaves.len(),
        bsp.refs.len(),
    ]
}

fn fits(costs: impl Iterator<Item = Cost>) -> bool {
    let mut remaining = LIMIT;
    for cost in costs {
        for (n, budget) in cost.into_iter().zip(&mut remaining) {
            if n > *budget {
                return false;
            }
            *budget -= n;
        }
    }
    true
}

fn overlap(structures: &[Converted], seam: &Seam) -> Result<Vec<Vec<bool>>> {
    if structures.is_empty() || structures.len() != seam.removed.len() {
        return Err(invalid("partition requires a seam mask per member"));
    }
    let mut selected = vec![false; structures.iter().map(|c| c.source_clusters).sum()];
    for portal in &seam.portals {
        for i in portal.clusters {
            *selected
                .get_mut(i as usize)
                .ok_or_else(|| invalid("partition seam cluster"))? = true;
        }
    }
    let mut out = Vec::new();
    for (c, removed) in structures.iter().zip(&seam.removed) {
        check(c)?;
        if removed.len() != c.collision.surfaces.len()
            || c.leaf_clusters
                .iter()
                .any(|&i| i as usize >= c.source_clusters)
        {
            return Err(invalid("partition source surface or cluster count"));
        }
        let mut keep: Vec<_> = selected.drain(..c.source_clusters).collect();
        // A seam face can touch several leaves, including a cluster other
        // than the one containing the centroid used to create the portal.
        for (i, touching) in cut::seam_leaves(c, removed)?.into_iter().enumerate() {
            if touching {
                keep[c.leaf_clusters[i] as usize] = true;
            }
        }
        // Without an authored crossing there is no safe switch point.
        if !keep.contains(&true) {
            keep.fill(true);
        }
        out.push(keep);
    }
    Ok(out)
}

#[cfg(test)]
pub(super) fn plan(structures: &[Converted], seam: &Seam) -> Result<Vec<Slot>> {
    plan_with_navigation(structures, seam, false)
}

pub(super) fn plan_with_navigation(
    structures: &[Converted],
    seam: &Seam,
    split_navigation: bool,
) -> Result<Vec<Slot>> {
    let common = overlap(structures, seam)?;
    let all: Vec<_> = structures
        .iter()
        .zip(&seam.removed)
        .map(|(c, mask)| cost(&c.collision, mask.iter().filter(|&&r| r).count()))
        .collect();
    if !split_navigation && fits(all.iter().copied()) {
        return Ok(vec![Slot {
            full: vec![true; structures.len()],
            corridor: None,
            clusters: structures
                .iter()
                .map(|c| vec![true; c.source_clusters])
                .collect(),
        }]);
    }
    let mandatory: Vec<_> = common.iter().map(|mask| !mask.contains(&false)).collect();
    let found = homes(structures, seam, &common, &all, &mandatory, split_navigation);
    if found.is_ok() {
        return found;
    }
    // A member whose every cluster is at a seam is whole in every slot while
    // that fits, and has a home of its own like the others when it does not.
    // So has one with no seam: nobody walks out of it, so of the others'
    // slots it needs no more than a place to stand for.
    let common: Vec<_> = common
        .into_iter()
        .zip(structures)
        .zip(&seam.removed)
        .map(|((mask, c), removed)| {
            let token = c.leaf_clusters.first().filter(|_| !removed.contains(&true));
            token.map_or(mask, |&own| (0..c.source_clusters).map(|i| i == usize::from(own)).collect())
        })
        .collect();
    let mandatory: Vec<_> = common
        .iter()
        .zip(&seam.removed)
        .map(|(mask, removed)| !removed.contains(&true) && !mask.contains(&false))
        .collect();
    homes(structures, seam, &common, &all, &mandatory, split_navigation)
}

/// How a member that is not whole in a slot is cut: at the slot's corridor,
/// or by whole clusters when it has no seam for one to follow.
fn margin(corridor: Option<u8>, removed: &[bool]) -> Option<u8> {
    corridor.filter(|_| removed.contains(&true))
}

fn homes(
    structures: &[Converted],
    seam: &Seam,
    common: &[Vec<bool>],
    all: &[Cost],
    mandatory: &[bool],
    split_navigation: bool,
) -> Result<Vec<Slot>> {
    let mut partial = all.to_vec();
    for (i, c) in structures.iter().enumerate() {
        if !mandatory[i] {
            let subset = cut::select(c, &common[i], &seam.removed[i], None)?;
            partial[i] = cost(&subset.bsp, seam.removed[i].iter().filter(|&&r| r).count());
        }
    }
    // Start with the first unassigned member. Include later whole members
    // when possible, without losing any other member's staging clusters.
    let mut covered = mandatory.to_vec();
    let mut slots = Vec::new();
    while let Some(first) = covered.iter().position(|&v| !v) {
        let mut full = mandatory.to_vec();
        let mut staged = partial.clone();
        let mut clusters = common.to_vec();
        let mut corridor = None;
        let room = |home: &[bool], staged: &[Cost]| {
            fits(
                home.iter()
                    .enumerate()
                    .map(|(j, &whole)| if whole { all[j] } else { staged[j] }),
            )
        };
        for i in first..structures.len() {
            // Under link pressure each switchable member owns its full
            // graph once. All other slots keep its shared components.
            if split_navigation && i != first {
                break;
            }
            if covered[i] {
                continue;
            }
            full[i] = true;
            // Narrow the overlap only when this member cannot have any
            // home at all. An extra slot is preferable to a narrower seam.
            if i == first && !room(&full, &staged) {
                // Use the widest whole-unit overlap that fits. Keep at
                // least two world units on both sides for the crossing.
                // Start each trial from the authored cluster mask, since
                // a wider cut may have included neighbouring clusters.
                for width in (2..=5).rev() {
                    clusters.clone_from_slice(common);
                    for (j, c) in structures.iter().enumerate() {
                        if !full[j] {
                            let removed = &seam.removed[j];
                            let cut = cut::select(c, &common[j], removed, margin(Some(width), removed))?;
                            for &cluster in &cut.clusters {
                                clusters[j][cluster as usize] = true;
                            }
                            staged[j] = cost(&cut.bsp, removed.iter().filter(|&&r| r).count());
                        }
                    }
                    if room(&full, &staged) {
                        corridor = Some(width);
                        break;
                    }
                }
            }
            if !room(&full, &staged) {
                full[i] = false;
                if i == first {
                    return Err(invalid(format!(
                        "member {i} and its seam overlap exceed the H2 collision limits"
                    )));
                }
            } else {
                covered[i] = true;
            }
        }
        for (mask, &whole) in clusters.iter_mut().zip(&full) {
            if whole {
                mask.fill(true);
            }
        }
        slots.push(Slot {
            full,
            clusters,
            corridor,
        });
    }
    if slots.is_empty() {
        return Err(invalid(format!(
            "mandatory collision overlap exceeds the H2 limits: {all:?} of {LIMIT:?}, seam faces {:?}",
            seam.removed.iter().map(|m| m.iter().filter(|&&r| r).count()).collect::<Vec<_>>()
        )));
    }
    Ok(slots)
}

/// Before combine, remap the collision indices the seam reader produced
/// against the unpartitioned members. Return original -> local surface IDs
/// so the caller can expand the final surface maps before reading navigation.
pub(super) fn apply(
    slot: &Slot,
    structures: &mut [Converted],
    seam: &mut Seam,
) -> Result<Vec<Vec<Option<usize>>>> {
    let common = overlap(structures, seam)?;
    if slot.full.len() != structures.len() || slot.clusters.len() != structures.len() {
        return Err(invalid("partition slot member count"));
    }
    let mut plane_ids = Vec::new();
    let mut maps = Vec::new();
    let mut base = 0;
    for (i, c) in structures.iter_mut().enumerate() {
        let mask = &slot.clusters[i];
        if mask.len() != c.source_clusters
            || slot.full[i] && mask.contains(&false)
            || seam.removed[i].contains(&true)
                && mask
                    .iter()
                    .zip(&common[i])
                    .any(|(&kept, &required)| required && !kept)
        {
            return Err(invalid("partition slot omits a required cluster"));
        }
        if slot.full[i] {
            plane_ids.extend((0..c.collision.planes.len()).map(|j| Some(base + j)));
            maps.push((0..c.collision.surfaces.len()).map(Some).collect());
        } else {
            let cut = cut::select(c, mask, &seam.removed[i], margin(slot.corridor, &seam.removed[i]))?;
            if cut.clusters.iter().any(|&cluster| !mask[cluster as usize]) {
                return Err(invalid("partition slot omits a resident cluster"));
            }
            for portal in &mut c.visibility.portals {
                portal.plane = cut.planes[portal.plane as usize]
                    .ok_or_else(|| invalid("partition dropped a visibility plane"))?
                    as u32;
            }
            plane_ids.extend(cut.planes.into_iter().map(|p| p.map(|j| base + j)));
            let mut surfaces = cut.surfaces.iter();
            seam.removed[i].retain(|_| surfaces.next().unwrap().is_some());
            maps.push(cut.surfaces);
            c.collision = cut.bsp;
            c.leaf_clusters = cut.clusters;
            check(c)?;
        }
        base += c.collision.planes.len();
    }
    for portal in &mut seam.portals {
        portal.plane = plane_ids
            .get(portal.plane as usize)
            .copied()
            .flatten()
            .ok_or_else(|| invalid("partition dropped a seam plane"))?
            as u32;
    }
    Ok(maps)
}
