//! Hangar A binds to the complete second crossing, including its
//! alternate commit. Neither the crossing nor the entrance is a clear.
use super::super::{
    BSP, BSPS, FLAGS, invalid,
    opening_threads::{resident_section, table, word},
};
use super::*;
use crate::scenario::placement;
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block};

pub(super) const POS: u32 = 3;
const SCRIPT: u32 = 7;

pub(super) fn linked(rows: &[u8], plan: &Hangar) -> bool {
    // The return and incoming highway have identical BSP masks. An
    // unconditional reverse row would skip the battle even if its target
    // were an existing section. Both disabled source triggers stay out.
    let back = &plan.return_path.switch;
    if back.prepare.iter().chain(&back.commit).any(|v| {
        rows.chunks_exact(14).any(|r| usize::from(word(r, 0)) == v.volume)
    }) {
        return false;
    }
    plan.switch.commit.iter().all(|v| {
        let mut hits = rows.chunks_exact(14).filter(|r| usize::from(word(r, 0)) == v.volume);
        matches!((hits.next(), hits.next()), (Some(r), None) if word(r, 2) == 1 && word(r, 4) == 2)
    })
}

pub(super) fn bind(root: &Block, plan: &Hangar, step: &Switch, geometry: &Geometry) -> Result<()> {
    if step != &plan.switch
        || !geometry.members.iter().map(|m| &m.source).eq(&step.members)
        || table(root, BSPS, BSP)?.len() != 3 * BSP
        || !linked(table(root, 0x130, 14)?, plan)
    {
        return Err(invalid("missing or unlinked Hangar A destination"));
    }
    require_machine(root, plan.door, HALL_DOOR)?;
    let width = OBJECT_NAME_STRIDE as usize;
    let slot = word(table(root, OBJECT_NAMES, width)?, plan.door * width + 0x22);
    let layout = block(BlockKind::Machines);
    let stride = layout.stride as usize;
    let machine = table(root, layout.offset, stride)?
        .chunks_exact(stride)
        .nth(usize::from(slot))
        .ok_or_else(|| invalid("missing Hangar A hallway door"))?;
    if usize::from(word(machine, placement::NAME)) != plan.door || word(machine, placement::FLAGS) & 0x41 != 0 {
        return Err(invalid("unbound Hangar A hallway door"));
    }
    if !table(root, FLAGS, 0x38)?
        .chunks_exact(0x38)
        .nth(plan.flag)
        .is_some_and(|r| r[4..].starts_with(REGROUP.as_bytes()) && r[4 + REGROUP.len()] == 0)
    {
        return Err(invalid("missing Hangar A regroup flag"));
    }
    Ok(())
}

pub(super) fn append(nodes: &mut fade::Syntax, names: &[&str], plan: &Hangar, dispatched: usize, attack: Option<&attack::Link>) -> Result<usize> {
    let start = checkpoint::volume_wait(nodes, dispatched, names, HANGAR_START, &plan.start)?;
    fade::wake(nodes, start, HANGAR, SCRIPT);

    let (entry, head) = nodes.typed_call(0, "begin", 4);
    let resident = resident_section(nodes, head, 2, plan.section_poll);
    let control = checkpoint::objective(nodes, resident, CONTROL, BASE, plan.control, false);
    let setup = delay(nodes, control, plan.setup_delay);
    let setup = match attack {
        Some(link) => link.launch(nodes, setup),
        None => setup,
    };
    let gate = checkpoint::volume_wait(nodes, setup, names, ENTRANCE, &plan.entrance)?;
    let saved = save(nodes, gate);
    // The player who crossed the box stays put. The retail builtin
    // handles only partners outside it, before sealing the hallway.
    if names.get(plan.entrance.volume) != Some(&ENTRANCE) {
        return Err(invalid("Hangar A regroup volume does not match the entrance"));
    }
    let (regroup, args) = nodes.typed_call(31, "volume_teleport_players_not_inside", 4);
    let token = nodes.token(ENTRANCE);
    let volume = nodes.push(13, 13, 9, token, plan.entrance.volume as u32);
    let token = nodes.token(REGROUP);
    let flag = nodes.push(14, 14, 9, token, plan.flag as u32);
    nodes.link(saved, regroup);
    nodes.link(args, volume);
    nodes.link(volume, flag);
    let mut tail = shut(nodes, regroup, HALL_DOOR, plan.door);
    for (i, (name, gate)) in POSITION_VOLUMES.into_iter().zip(&plan.positions).enumerate() {
        let position = checkpoint::volume_wait(nodes, tail, names, name, gate)?;
        tail = checkpoint::objective(nodes, position, POSITION, POS, i as i16 + 1, false);
    }
    Ok(entry)
}

#[cfg(test)]
pub(super) fn check(plan: &Hangar) {
    assert_eq!((plan.start.volume, plan.start.interval, plan.section_poll), (2, 1, 5));
    assert_eq!((plan.entrance.volume, plan.door, plan.flag), (145, 337, 81));
    assert_eq!(plan.positions.each_ref().map(|w| w.volume), [3, 95, 142]);
    let row = |volume: u16, from: u16, to: u16| {
        [volume, from, to, u16::MAX, u16::MAX, u16::MAX, u16::MAX]
            .map(u16::to_le_bytes)
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    };
    let back = &plan.return_path;
    assert_eq!((back.switch.from, back.switch.to, back.switch.retained()), (2, 3, 0x102));
    assert_eq!((back.done_global, back.start.volume, back.start.interval, back.control), (123, 10, 1, 50));
    assert_eq!((back.exit.volume, back.exit.interval, back.delay), (205, 5, 1));
    assert_eq!((back.marines.volume, back.marines.interval), (94, 5));
    let direct = row(155, 1, 2);
    let alternate = row(207, 1, 2);
    let valid = [direct.clone(), alternate.clone()].concat();
    assert!(linked(&valid, plan));
    for volume in [195, 196] {
        assert!(!linked(&[valid.clone(), row(volume, 2, 1)].concat(), plan));
    }
    assert!(!linked(&direct, plan));
    assert!(!linked(&[direct.clone(), row(207, 0, 2)].concat(), plan));
    assert!(!linked(&[direct.clone(), row(207, 1, 1)].concat(), plan));
    assert!(!linked(&[direct.clone(), alternate, direct].concat(), plan));
}
