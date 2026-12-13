//! Place repeated source sections at the same material and vertex-lighting
//! offsets. The shared map writer can then reuse their identical raw blocks.

use crate::structure::zone::ActiveSlot;
use std::collections::{BTreeMap, BTreeSet};

/// The source member to put first in the render material and stream tables
/// of each zone. Collision homes in a zone all use the same order.
pub struct Packing(BTreeMap<usize, usize>);

impl Packing {
    /// Plan an entire campaign route. A standalone opening BSP 0 already
    /// has its own unshifted sections and participates in reuse.
    pub fn for_route(slots: &[ActiveSlot], direct_opening: bool) -> Self {
        let mut zones = BTreeMap::new();
        let mut weights = BTreeMap::new();
        for slot in slots {
            let zone = &slot.geometry;
            let s = &zone.structure;
            zones.entry(slot.zone).or_insert_with(|| {
                for member in &zone.members {
                    weights.entry(member.source.bsp_index).or_insert_with(|| {
                        // The five vertex streams, indices, parts and subparts
                        // in h1_convert::structure::raw_block. No raw cloning.
                        s.sections
                            .iter()
                            .enumerate()
                            .filter_map(|(i, section)| {
                                let owner = if i < s.source_clusters {
                                    i
                                } else {
                                    *s.spill_parents.get(i - s.source_clusters)? as usize
                                };
                                member.clusters.contains(&owner).then_some(
                                    40 * section.vertices.len()
                                        + 2 * section.indices.len()
                                        + 80 * section.parts.len(),
                                )
                            })
                            .sum::<usize>()
                    });
                }
                zone.members.iter().map(|m| m.source.bsp_index).collect()
            });
        }
        Self(choose(&zones, &weights, direct_opening))
    }

    pub(super) fn first(&self, zone: usize) -> Option<usize> {
        self.0.get(&zone).copied()
    }
}

type Zones = BTreeMap<usize, Vec<usize>>;
type Order = BTreeMap<usize, usize>;

// Equal ordered prefixes have identical material and atlas bases. Compare
// candidate moves against existing prefix reuse, including the opening.
// Only accept a strict improvement. Costs are independent of BSP slot count.
fn choose(zones: &Zones, weights: &Order, direct: bool) -> Order {
    let cost = |order: &Order| {
        let mut prefixes = BTreeSet::new();
        if direct {
            prefixes.insert(vec![0]);
        }
        let mut cost = 0;
        for (z, members) in zones {
            let mut list = members.clone();
            if let Some(&i) = order.get(z) {
                list.rotate_left(i);
            }
            for (i, bsp) in list.iter().enumerate() {
                if prefixes.insert(list[..=i].to_vec()) {
                    cost += weights[bsp];
                }
            }
        }
        cost
    };
    let mut order = Order::new();
    let mut best = cost(&order);
    loop {
        let mut next = None;
        for bsp in weights.keys() {
            let mut candidate = order.clone();
            for (z, members) in zones {
                if let Some(i) = members.iter().position(|k| k == bsp) {
                    candidate.insert(*z, i);
                }
            }
            let bytes = cost(&candidate);
            if bytes < best {
                best = bytes;
                next = Some(candidate);
            }
        }
        let Some(improved) = next else { return order };
        order = improved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_two_disjoint_reuses_and_protect_the_direct_opening() {
        let zones = Zones::from([
            (0, vec![0, 1]),
            (1, vec![1, 2]),
            (2, vec![2, 3]),
            (3, vec![3, 4]),
        ]);
        let weights = Order::from([(0, 8), (1, 18), (2, 37), (3, 39), (4, 53)]);
        let result = choose(&zones, &weights, false);
        assert_eq!(result, Order::from([(0, 1), (1, 0), (2, 1), (3, 0)]));
        let zones = Zones::from([(1, vec![0, 1, 2]), (2, vec![1])]);
        assert!(choose(&zones, &Order::from([(0, 40), (1, 25), (2, 9)]), true).is_empty());
    }
}
