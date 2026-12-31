//! Automatic changes between campaign zones and between collision
//! partitions of one zone. Keep source volumes at their original indices.
use super::*;
use super::reached::STRUCTURES;
use map::scenario_layout::cluster_switch;
use std::ops::Range;

pub(super) const SWITCHES: u32 = 0x130;
pub(super) const STRIDE: usize = 14;

/// Own each member once. Every slot must keep all authored crossings and
/// the same global cluster numbers, including on the destination side.
pub(super) fn owners(slots: &[ActiveSlot], members: &[ZoneMember], zone: usize) -> Result<Vec<u16>> {
    let first = slots.first().ok_or_else(|| invalid("empty active zone"))?;
    let n = members.len();
    if n == 0 || slots.len() > STRUCTURES || first.geometry.members.len() != n {
        return Err(invalid("invalid campaign slot or member count"));
    }
    let mut home = vec![u16::MAX; n];
    for (index, slot) in slots.iter().enumerate() {
        if slot.zone != zone
            || slot.full.len() != n
            || slot.resident.len() != n
            || slot.geometry.members.len() != n
            || slot.crossings != first.crossings
        {
            return Err(invalid("inconsistent campaign slot topology"));
        }
        for (i, owner) in slot.geometry.members.iter().enumerate() {
            let mask = &slot.resident[i];
            if owner.source != members[i]
                || owner.clusters != first.geometry.members[i].clusters
                || owner.clusters.len() != mask.len()
                || mask.is_empty()
                || slot.full[i] && !mask.iter().all(|&live| live)
            {
                return Err(invalid("inconsistent campaign cluster coverage"));
            }
            if slot.full[i] {
                // A disconnected cinematic member or an entire seam overlap
                // can be mandatory in every partition. It needs no transfer.
                if home[i] == u16::MAX {
                    home[i] = index as u16;
                } else if !slots.iter().all(|s| s.full.get(i) == Some(&true)) {
                    return Err(invalid("inconsistent campaign collision ownership"));
                }
            }
        }
        for &cluster in slot.crossings.iter().flatten() {
            if !slot
                .geometry
                .members
                .iter()
                .zip(&slot.resident)
                .any(|(owner, live)| {
                    owner.clusters.contains(&usize::from(cluster))
                        && live[usize::from(cluster) - owner.clusters.start]
                })
            {
                return Err(invalid("a collision slot is missing a seam cluster"));
            }
        }
    }
    if home.contains(&u16::MAX) {
        return Err(invalid("missing campaign collision owner"));
    }
    Ok(home)
}

pub(super) fn homes(slots: &[ActiveSlot], opening: &Opening) -> Result<Vec<u16>> {
    let home = owners(slots, &opening.members, opening.zone_index)?;
    if opening.starts.iter().any(|start| {
        !opening
            .members
            .iter()
            .zip(&home)
            .any(|(m, &i)| m.bsp_index == start.bsp_index && i == 0)
    }) {
        return Err(invalid(
            "campaign collision coverage is incomplete at insertion",
        ));
    }
    Ok(home)
}

pub(super) fn change(volume: usize, from: usize, to: u16) -> Result<Block> {
    if volume > i16::MAX as usize || from >= STRUCTURES || usize::from(to) >= STRUCTURES || from == usize::from(to) {
        return Err(invalid("invalid campaign switch volume or structure"));
    }
    let mut b = Block::new(vec![0xff; STRIDE]);
    b.put_u16(0, volume as u16)
        .put_u16(2, from as u16)
        .put_u16(4, to);
    Ok(b)
}

// This switch is defined exclusively by cluster membership. A nonempty
// box would also reject co-op placements throughout its interior, since
// 0x14e61c tests every outgoing switch as an ordinary volume at 0x11c470.
// Keep valid world axes and leave extents and radius zero. Authored
// transfers retain their own boxes through Changes::qualify.
fn trigger(name: &str, clusters: Range<usize>) -> Result<Block> {
    let mut volume = Block::zeroed(flocks::TRIGGER_VOLUME);
    volume.string_id(0, name);
    put3(&mut volume, 0xc, [1., 0., 0.]);
    put3(&mut volume, 0x18, [0., 0., 1.]);
    if !cluster_switch::mark(&mut volume.bytes, clusters) {
        return Err(invalid("invalid switch cluster span"));
    }
    Ok(volume)
}

/// Keep generated cluster volumes separate until every original volume
/// has been copied. Script indices and author-supplied commit rows are fixed.
#[derive(Default)]
pub(super) struct Changes {
    automatic: Vec<Block>,
    pub(super) internal: Vec<Block>,
    pub(super) extra: Vec<Block>,
    pub(super) transfers: std::collections::BTreeMap<usize, Range<usize>>,
    pub(super) homes: Vec<Vec<u16>>,
}

impl Changes {
    /// The box keeps its authored shape, name and source index. The
    /// qualifier belongs to the origin's cluster layout, which can
    /// differ from the landing slot's layout for the same member.
    pub(super) fn qualify(&self, index: usize, volume: &mut Block) -> Result<()> {
        if let Some(shared) = self.transfers.get(&index)
            && !cluster_switch::mark_transfer(&mut volume.bytes, shared.clone())
        {
            return Err(invalid("cannot qualify vehicle transfer box"));
        }
        Ok(())
    }

    /// Take one authored crossing out of the unconditional switch table.
    /// The mission script owns its enable time. Keep the destination
    /// computed from geometry and refuse a partition-dependent landing.
    pub(super) fn defer(&mut self, volume: usize) -> Result<u16> {
        let bad = || invalid("missing or ambiguous deferred campaign switch");
        let belongs = |r: &Block| usize::from(opening_threads::word(&r.bytes, 0)) == volume;
        let mut landing = None;
        for r in self.automatic.iter().filter(|r| belongs(r)) {
            let to = opening_threads::word(&r.bytes, 4);
            if landing.replace(to).is_some_and(|previous| previous != to) {
                return Err(bad());
            }
        }
        let to = landing.ok_or_else(bad)?;
        self.automatic.retain(|r| !belongs(r));
        Ok(to)
    }

    pub(super) fn install(mut self, root: &mut Block, volumes: &mut Vec<Block>) {
        volumes.append(&mut self.extra);
        self.automatic.append(&mut self.internal);
        if !self.automatic.is_empty() {
            put_block(root, SWITCHES, STRIDE, self.automatic);
        }
    }

    pub(super) fn partition(
        &mut self,
        source_volumes: usize,
        slots: &[ActiveSlot],
        home: &[u16],
        base: usize,
    ) -> Result<()> {
        if slots.len() <= 1 {
            return Ok(());
        }
        let zone = &slots[0].geometry;
        // One trigger per contiguous span keeps a team straddling the
        // seam in the same collision tree. Shared members need no change.
        let mut first = 0;
        for group in home.chunk_by(|a, b| a == b) {
            let to = usize::from(group[0]);
            let member = &zone.members[first];
            let start = first;
            first += group.len();
            if slots
                .iter()
                .all(|s| s.full[start..first].iter().all(|&full| full))
            {
                continue;
            }
            let end = zone.members[first - 1].clusters.end;
            let volume = source_volumes + self.extra.len();
            let name = format!("zone_{}_member_{}", slots[0].zone, member.source.bsp_index);
            self.extra.push(trigger(&name, member.clusters.start..end)?);
            for (local, slot) in slots.iter().enumerate() {
                if local != to && !slot.full[start..first].iter().all(|&full| full) {
                    self.internal
                        .push(change(volume, base + local, (base + to) as u16)?);
                }
            }
        }
        Ok(())
    }
}

/// An automatic source volume can switch from any live partition. Every
/// retained member must be fully resident together on the destination side.
/// A disjoint landing needs a more specific trigger and must not be guessed.
fn landing(retained: &[bool], full: &[&[bool]]) -> Result<usize> {
    full.iter()
        .position(|mask| {
            mask.len() == retained.len()
                && retained
                    .iter()
                    .zip(mask.iter())
                    .all(|(&same, &live)| !same || live)
        })
        .ok_or_else(|| invalid("no partition contains the retained campaign structures"))
}

// When the old and new sets share more collision than one slot can
// contain, use the commit box to exclude retained members that the
// players cannot be entering from. Never pick an arbitrary home when
// the box overlaps disjoint members. Attached boxes move with their object.
pub(super) fn gate_bounds(v: &Struct) -> Result<[[f32; 2]; 3]> {
    if int(v, "object_name_index")? != -1 {
        return Err(invalid("cannot localise an attached campaign switch"));
    }
    let f = floats::<3>(v, "forward")?;
    let u = floats::<3>(v, "up")?;
    let p = floats::<3>(v, "position")?;
    let e = floats::<3>(v, "extents")?;
    let bounds = oriented_bounds(f, u, p, e);
    if !crate::structure::bounded_box(&bounds.as_flattened().try_into().unwrap())
        || e.iter().any(|&x| x <= 0.)
    {
        return Err(invalid("invalid campaign switch bounds"));
    }
    Ok(bounds)
}

fn oriented_bounds(f: [f32; 3], u: [f32; 3], p: [f32; 3], e: [f32; 3]) -> [[f32; 2]; 3] {
    std::array::from_fn(|axis| {
        let (j, k) = ((axis + 1) % 3, (axis + 2) % 3);
        let left = u[j] * f[k] - u[k] * f[j];
        let mut span = [p[axis]; 2];
        for d in [f[axis] * e[0], left * e[1], u[axis] * e[2]] {
            span[usize::from(d >= 0.)] += d;
        }
        span
    })
}

pub(super) fn touches(a: [[f32; 2]; 3], b: [[f32; 2]; 3]) -> bool {
    // An unknown extent gives no evidence for excluding this member.
    !crate::structure::bounded_box(&b.as_flattened().try_into().unwrap())
        || (0..3).all(|i| a[i][0] <= b[i][1] && b[i][0] <= a[i][1])
}

pub(super) fn entry_slot(group: &[ActiveSlot], retained: &[bool], volume: &Struct) -> Result<usize> {
    if group.len() <= 1 {
        return Ok(0);
    }
    let full: Vec<_> = group.iter().map(|s| s.full.as_slice()).collect();
    if let Ok(slot) = landing(retained, &full) {
        return Ok(slot);
    }
    let bounds = gate_bounds(volume)?;
    let first = &group[0];
    let mut at_gate = retained.to_vec();
    for (live, member) in at_gate.iter_mut().zip(&first.geometry.members) {
        let boxes = first
            .cluster_bounds
            .get(member.clusters.clone())
            .ok_or_else(|| invalid("missing campaign switch cluster bounds"))?;
        *live &= boxes.iter().any(|&c| touches(bounds, c));
    }
    if !at_gate.contains(&true) {
        return Err(invalid(
            "no retained campaign member touches the commit box",
        ));
    }
    landing(&at_gate, &full)
}

/// Bind each change to its declared source zone's complete slot range. A
/// non-partitioned geometry supplied directly uses a single slot.
#[allow(clippy::too_many_arguments)]
pub(super) fn overlap(
    mission: &Mission,
    opening: &Opening,
    level: &Level<'_>,
    original: Option<&Geometry>,
    initial: &[ActiveSlot],
    steps: &[(&Switch, &Geometry)],
    partitions: &[&[ActiveSlot]],
    shared: &std::collections::BTreeMap<usize, usize>,
    changes: &mut Changes,
    bsps: &mut Vec<BspRef>,
) -> Result<()> {
    if bsps.is_empty()
        || steps.is_empty()
        || (!partitions.is_empty() && steps.len() != partitions.len())
    {
        return Err(invalid("invalid automatic campaign section count"));
    }
    let volumes = rows(&mission.scenario.root, "trigger_volumes")?;
    let count = volumes.len();
    // Allocation order differs from activation order when a mission
    // returns to an earlier zone before taking another branch.
    let mut origins = std::collections::BTreeMap::from([(
        opening.zone_index, (0..bsps.len(), original, initial),
    )]);
    for (index, &(switch, target)) in steps.iter().enumerate() {
        let group = partitions.get(index).copied().unwrap_or_default();
        let base = bsps.len();
        let width = group.len().max(1);
        let (previous, origin, source) = origins.get(shared.get(&switch.from).unwrap_or(&switch.from)).cloned()
            .ok_or_else(|| invalid("unbound campaign transition origin"))?;
        if base + width > STRUCTURES
            || switch.from_mask != mission.zones[switch.from].mask
            || switch.retained() == 0
            || origins.contains_key(&switch.to)
            || mission.zone_members(switch.to)? != switch.members
            || switch.to_mask != mission.zones[switch.to].mask
            || !target.members.iter().map(|m| &m.source).eq(&switch.members)
            || switch.commit.is_empty()
        {
            return Err(invalid("incomplete or disconnected campaign transition"));
        }
        let retained: Vec<_> = switch
            .members
            .iter()
            .map(|m| switch.retained() & (1 << m.bsp_index) != 0)
            .collect();
        let mut homes = if group.is_empty() {
            vec![0; switch.members.len()]
        } else {
            let homes = owners(group, &switch.members, switch.to)?;
            changes.partition(count, group, &homes, base)?;
            homes
        };
        for home in &mut homes {
            *home += base as u16;
        }
        changes.homes.push(homes);
        let vehicle = switch
            .vehicle_member()
            .map_err(|e| invalid(e.to_string()))?;
        let shared = if let Some(bsp) = vehicle {
            let member = origin
                .and_then(|g| g.members.iter().find(|m| m.source.bsp_index == bsp))
                .ok_or_else(|| invalid("missing vehicle transfer origin"))?;
            if !target.members.iter().any(|m| {
                m.source.bsp_index == bsp
                    && m.checksum == member.checksum
                    && m.clusters.len() == member.clusters.len()
            }) {
                return Err(invalid(
                    "vehicle transfer changes the shared collision member",
                ));
            }
            Some(member.clusters.clone())
        } else {
            None
        };
        // An authored zone change can retain the entire structure set.
        // A single box can span both collision homes. Preserve the
        // originating partition only when the actual collision agrees.
        let unchanged = switch.from_mask == switch.to_mask && width > 1;
        if unchanged {
            if source.len() != group.len()
                || source.iter().zip(group).any(|(a, b)| {
                    let left = &a.geometry.structure;
                    let right = &b.geometry.structure;
                    a.full != b.full
                        || a.resident != b.resident
                        || a.crossings != b.crossings
                        || left.leaf_clusters != right.leaf_clusters
                        || left.collision != right.collision
                })
            {
                return Err(invalid(
                    "campaign switch changes retained collision partitions",
                ));
            }
        }
        for entry in &switch.commit {
            if entry.volume >= count {
                return Err(invalid("missing zone switch volume"));
            }
            if let Some(range) = &shared {
                gate_bounds(&volumes[entry.volume])?;
                if changes
                    .transfers
                    .insert(entry.volume, range.clone())
                    .is_some()
                {
                    return Err(invalid("ambiguous vehicle transfer volume"));
                }
            }
            let arrival = if unchanged {
                gate_bounds(&volumes[entry.volume])?;
                None
            } else {
                Some(entry_slot(group, &retained, &volumes[entry.volume])?)
            };
            for (local, origin) in previous.clone().enumerate() {
                let to = base + arrival.unwrap_or(local);
                changes
                    .automatic
                    .push(change(entry.volume, origin, to as u16)?);
            }
        }
        for local in 0..width {
            let structure = &group
                .get(local)
                .map_or(target, |slot| &slot.geometry)
                .structure;
            let mut expected = format!(r"{}\zone_{}", level.key.path, switch.to);
            if local > 0 {
                expected.push_str(&format!("_slot_{local}"));
            }
            if structure.sbsp != TagKey::new(FourCC(*b"sbsp"), &expected)
                || structure.ltmp != TagKey::new(FourCC(*b"ltmp"), &expected)
            {
                return Err(invalid(format!("expected campaign slot {expected}")));
            }
            bsps.push(BspRef::from(structure));
        }
        origins.insert(switch.to, (base..bsps.len(), Some(target), group));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_switch_preserves_the_composed_landing_and_other_routes() {
        let mut changes = Changes::default();
        changes.automatic = vec![
            change(10, 3, 5).unwrap(),
            change(13, 5, 7).unwrap(),
            change(13, 6, 8).unwrap(),
            change(15, 7, 9).unwrap(),
        ];
        assert!(changes.defer(13).is_err());
        assert_eq!(changes.automatic.len(), 4);
        changes.automatic[2] = change(13, 6, 7).unwrap();
        assert_eq!(changes.defer(13).unwrap(), 7);
        assert!(changes.defer(13).is_err());
        assert!(
            changes
                .automatic
                .iter()
                .map(|row| opening_threads::word(&row.bytes, 0))
                .eq([10, 15])
        );
    }

    #[test]
    fn switch_box_uses_the_signed_axes_and_keeps_boundary_contacts() {
        let b = oriented_bounds([0., -1., 0.], [0., 0., 1.], [2., 1., -3.], [4., 3., 2.]);
        assert_eq!(b, [[2., 5.], [-3., 1.], [-3., -1.]]);
        assert!(touches(b, [[5., 6.], [-1., 0.], [-1., 0.]]));
        assert!(!touches(b, [[5.1, 6.], [-1., 0.], [-1., 0.]]));
        assert!(touches(b, [[5.1, f32::MAX], [-1., 0.], [-1., 0.]]));
    }

    #[test]
    fn crossing_requires_all_retained_collision_in_one_partition() {
        let left = [true, false, true];
        let right = [false, true, true];
        let slots = &[left.as_slice(), right.as_slice()];
        assert_eq!(landing(&left, slots).unwrap(), 0);
        assert_eq!(landing(&right, slots).unwrap(), 1);
        assert!(landing(&[true, true, false], slots).is_err());
        assert!(landing(&[false, true], slots).is_err());
    }

    #[test]
    fn qualifying_an_authored_switch_keeps_its_physical_box() {
        let mut changes = Changes::default();
        changes.transfers.insert(7, 8..20);
        let mut authored = Block::zeroed(flocks::TRIGGER_VOLUME);
        authored.put_u16(4, u16::MAX).put_u16(0x40, u16::MAX);
        put3(&mut authored, 0xc, [1., 0., 0.]);
        put3(&mut authored, 0x18, [0., 0., 1.]);
        put3(&mut authored, 0x24, [-5., -2., 0.]);
        put3(&mut authored, 0x30, [8., 4., 6.]);
        authored.put_f32(0x3c, radius([8., 4., 6.]));
        let physical = authored.bytes[0xc..0x40].to_vec();
        changes.qualify(7, &mut authored).unwrap();
        assert_eq!(authored.bytes[0xc..0x40], physical);
        assert!(cluster_switch::is_transfer(&authored.bytes));
        assert_eq!(cluster_switch::range(&authored.bytes), Some(8..20));
    }

    #[test]
    fn switch_owns_its_destination_and_keeps_default_tails() {
        let volume = trigger("zone_member_2", 8..20).unwrap();
        assert_eq!(volume.bytes[0x30..0x40], [0; 16]);
        assert!(!cluster_switch::is_transfer(&volume.bytes));
        assert_eq!(cluster_switch::range(&volume.bytes), Some(8..20));
        let row = change(51, 1, 2).unwrap();
        assert_eq!(row.bytes[..6], [51, 0, 1, 0, 2, 0]);
        assert_eq!(row.bytes[6..], [0xff; 8]);
        assert!(change(22, 1, 1).is_err());
        assert!(change(0x8000, 1, 0).is_err());
    }
}
