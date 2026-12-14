//! Area choices for a single actor. The squad keeps its order and its primary
//! area set. The chooser can read another native set from the end of the
//! order block without changing any indices used by squads or scripts.

use std::collections::BTreeMap;

use map::build::Block;
use tags::order_areas::{DESCRIPTOR, FIRST, GUARD, MARKER, PURSUIT, SEARCH};

use super::convert::Options;
use super::h1::Squad;
use super::h2::{AreaRef, Order, Zone};
use super::{Error, Result};

/// Primary, search, guard and pursuit. Pursuit is common to both postures.
pub(super) fn masks(squad: &Squad, defending: bool) -> [u32; 4] {
    let first = if defending { 3 } else { 0 };
    let g = &squad.groups;
    [g[first], g[first + 1], g[first + 2], g[6]]
}

#[derive(Default, Debug, Clone, PartialEq)]
pub(super) struct Choices {
    // Reference offsets stay relative until all scripted orders have been added.
    links: BTreeMap<usize, (u16, usize)>,
    sequences: BTreeMap<[Vec<AreaRef>; 3], usize>,
    pub(super) rows: Vec<Order>,
}

impl Choices {
    pub(super) fn order(
        &mut self,
        name: String,
        index: usize,
        zone: i16,
        data: &Zone,
        opts: &Options,
        [main, search, guard, pursuit]: [u32; 4],
    ) -> Order {
        // Area indices are dense even if the source uses e.g. just A and Z.
        let select = |mask: u32| {
            data.areas
                .iter()
                .enumerate()
                .filter_map(|(i, area)| {
                    let [letter] = area.name.as_bytes() else {
                        return None;
                    };
                    let bit = letter.checked_sub(b'a')?;
                    (bit < 26 && mask & (1 << bit) != 0).then_some(AreaRef {
                        kind: opts.area_kind,
                        zone,
                        area: i as i16,
                    })
                })
                .collect::<Vec<_>>()
        };
        let mut primary_areas = select(main);
        if primary_areas.is_empty() {
            primary_areas.extend((0..data.areas.len()).map(|i| AreaRef {
                kind: opts.area_kind,
                zone,
                area: i as i16,
            }));
        }
        let order = Order {
            name,
            style: opts.order_style,
            flags: 0,
            force_combat_status: 0,
            entry_script: String::new(),
            entry_script_index: -1,
            follow_squad: -1,
            follow_radius: 0.0,
            primary_areas,
            secondary_areas: Vec::new(),
            endings: 0,
        };
        let sets = [search, guard, pursuit].map(|mask| {
            let refs = select(mask);
            if refs == order.primary_areas {
                Vec::new()
            } else {
                refs
            }
        });
        let flags = [SEARCH, GUARD, PURSUIT]
            .into_iter()
            .zip(&sets)
            .fold(
                0,
                |bits, (bit, set)| if set.is_empty() { bits } else { bits | bit },
            );
        if flags != 0 {
            let first = *self.sequences.entry(sets.clone()).or_insert_with(|| {
                let first = self.rows.len();
                for primary_areas in sets.into_iter().filter(|set| !set.is_empty()) {
                    self.rows.push(Order {
                        name: format!("h1_areas_{}", self.rows.len()),
                        primary_areas,
                        ..order.clone()
                    });
                }
                first
            });
            self.links.insert(index, (flags, first));
        }
        order
    }

    pub(super) fn copy(&mut self, from: u16, to: u16) {
        if let Some(link) = self.links.get(&usize::from(from)).copied() {
            self.links.insert(usize::from(to), link);
        }
    }

    pub(super) fn link(&self, orders: &mut [Block], base: usize) -> Result<()> {
        if orders.len() > i16::MAX as usize + 1 {
            return Err(Error::Invalid("native AI area order index overflow".into()));
        }
        for (&index, &(flags, first)) in &self.links {
            orders[index].put_u16(DESCRIPTOR, MARKER | flags);
            orders[index].put_u16(FIRST, (base + first) as u16);
        }
        Ok(())
    }
}
