//! Automatic structure changes for one zone that exceeds a single
//! collision tree. Keep source volumes at their original indices.
use super::*;
use map::scenario_layout::cluster_switch;
use std::ops::Range;

const SWITCHES: u32 = 0x130;
const STRIDE: usize = 14;

/// Own each member once. Every slot must keep all authored crossings and
/// the same global cluster numbers, including on the destination side.
pub(super) fn homes(slots: &[ActiveSlot], opening: &Opening) -> Result<Vec<u16>> {
    let first = slots.first().ok_or_else(|| invalid("empty active zone"))?;
    let n = opening.members.len();
    if n == 0 || slots.len() > 16 || first.geometry.members.len() != n {
        return Err(invalid("invalid campaign slot or member count"));
    }
    let mut home = vec![u16::MAX; n];
    for (index, slot) in slots.iter().enumerate() {
        if slot.full.len() != n
            || slot.resident.len() != n
            || slot.geometry.members.len() != n
            || slot.crossings != first.crossings
        {
            return Err(invalid("inconsistent campaign slot topology"));
        }
        for (i, owner) in slot.geometry.members.iter().enumerate() {
            let mask = &slot.resident[i];
            if owner.source != opening.members[i]
                || owner.clusters != first.geometry.members[i].clusters
                || owner.clusters.len() != mask.len()
                || mask.is_empty()
                || slot.full[i] != mask.iter().all(|&live| live)
            {
                return Err(invalid("inconsistent campaign cluster coverage"));
            }
            if slot.full[i] {
                if home[i] != u16::MAX {
                    return Err(invalid("duplicate campaign collision owner"));
                }
                home[i] = index as u16;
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
    if home.contains(&u16::MAX)
        || opening.starts.iter().any(|start| {
            !opening
                .members
                .iter()
                .zip(&home)
                .any(|(m, &i)| m.bsp_index == start.bsp_index && i == 0)
        })
    {
        return Err(invalid(
            "campaign collision coverage is incomplete at insertion",
        ));
    }
    Ok(home)
}

fn change(volume: usize, from: usize, to: u16) -> Result<Block> {
    if volume > i16::MAX as usize || from > 15 || to > 15 || from == usize::from(to) {
        return Err(invalid("invalid campaign switch volume or structure"));
    }
    let mut b = Block::new(vec![0xff; STRIDE]);
    b.put_u16(0, volume as u16)
        .put_u16(2, from as u16)
        .put_u16(4, to);
    Ok(b)
}

fn trigger(name: &str, clusters: Range<usize>, bounds: [f32; 6]) -> Result<Block> {
    let mut volume = Block::zeroed(flocks::TRIGGER_VOLUME);
    volume.string_id(0, name);
    put3(&mut volume, 0xc, [1., 0., 0.]);
    put3(&mut volume, 0x18, [0., 0., 1.]);
    put3(&mut volume, 0x24, [bounds[0], bounds[2], bounds[4]]);
    let extents = std::array::from_fn(|i| bounds[2 * i + 1] - bounds[2 * i]);
    put3(&mut volume, 0x30, extents);
    volume.put_f32(0x3c, radius(extents));
    if !cluster_switch::mark(&mut volume.bytes, clusters) {
        return Err(invalid("invalid switch cluster span"));
    }
    Ok(volume)
}

pub(super) fn append(
    root: &mut Block,
    volumes: &mut Vec<Block>,
    slots: &[ActiveSlot],
    home: &[u16],
) -> Result<()> {
    if slots.len() <= 1 {
        return Ok(());
    }
    let zone = &slots[0].geometry;
    let mut rows = Vec::new();
    // A team can straddle adjacent members with the same home. Give the
    // native predicate their entire contiguous span so it can switch once.
    let mut first = 0;
    for group in home.chunk_by(|a, b| a == b) {
        let to = group[0];
        let member = &zone.members[first];
        first += group.len();
        let end = zone.members[first - 1].clusters.end;
        let volume = volumes.len();
        let name = format!("zone_member_{}", member.source.bsp_index);
        volumes.push(trigger(
            &name,
            member.clusters.start..end,
            zone.structure.bounds,
        )?);
        for from in 0..slots.len() {
            if from != usize::from(to) {
                rows.push(change(volume, from, to)?);
            }
        }
    }
    put_block(root, SWITCHES, STRIDE, rows);
    Ok(())
}

/// Source commit volumes keep their indices, including distinct shapes
/// sharing a name. Prepare-only volumes do not activate a section.
pub(super) fn overlap(
    mission: &Mission,
    opening: &Opening,
    level: &Level<'_>,
    steps: &[(&Switch, &Geometry)],
    root: &mut Block,
    bsps: &mut Vec<BspRef>,
) -> Result<()> {
    if opening.members.len() != 1 || bsps.len() != 1 || steps.is_empty() || steps.len() >= 16 {
        return Err(invalid("invalid automatic campaign section count"));
    }
    let count = rows(&mission.scenario.root, "trigger_volumes")?.len();
    let mut switches = Vec::new();
    let mut from = opening.zone_index;
    let mut destinations = std::collections::BTreeSet::from([from]);
    for (index, &(switch, target)) in steps.iter().enumerate() {
        let expected = format!(r"{}\zone_{}", level.key.path, switch.to);
        if switch.from != from
            || switch.from_mask != mission.zones[from].mask
            || switch.retained() == 0
            || !destinations.insert(switch.to)
            || mission.zone_members(switch.to)? != switch.members
            || switch.to_mask != mission.zones[switch.to].mask
            || !target.members.iter().map(|m| &m.source).eq(&switch.members)
            || target.structure.sbsp != TagKey::new(FourCC(*b"sbsp"), &expected)
            || target.structure.ltmp != TagKey::new(FourCC(*b"ltmp"), &expected)
            || switch.commit.is_empty()
        {
            return Err(invalid("incomplete or disconnected campaign transition"));
        }
        for entry in &switch.commit {
            if entry.volume >= count || entry.teleport_vehicles {
                return Err(invalid(
                    "unsupported zone switch volume or vehicle transfer",
                ));
            }
            switches.push(change(entry.volume, index, (index + 1) as u16)?);
        }
        bsps.push(BspRef::from(&target.structure));
        from = switch.to;
    }
    put_block(root, SWITCHES, STRIDE, switches);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_owns_its_destination_and_keeps_default_tails() {
        let volume = trigger("zone_member_2", 8..20, [-5., 3., -2., 2., 0., 6.]).unwrap();
        assert_eq!(cluster_switch::range(&volume.bytes), Some(8..20));
        let row = change(51, 1, 2).unwrap();
        assert_eq!(row.bytes[..6], [51, 0, 1, 0, 2, 0]);
        assert_eq!(row.bytes[6..], [0xff; 8]);
        assert!(change(22, 1, 1).is_err());
        assert!(change(0x8000, 1, 0).is_err());
    }
}
