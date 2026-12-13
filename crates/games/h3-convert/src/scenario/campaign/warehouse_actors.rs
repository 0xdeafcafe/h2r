//! The first Warehouse encounter shares its scenario palettes and squad
//! groups with Workertown. Only enc_warehouse wakes this placement thread.
use super::*;
use h3_map::campaign::squads::{Condition, Squad, read_warehouse_room, read_workertown_waves};

const ROOM: &str = "sc_wh_ai_placement_room_a";

pub(super) struct Room<'a> {
    placements: &'a [(i16, &'a Squad)],
    pauses: [i16; 3],
}

/// Link both encounters in one transaction so rejected dependencies
/// cannot leave a wake targeting an incomplete squad table.
pub fn schedule_warehouse_actors<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    destination: &[ZoneMember],
    written: &BTreeSet<TagKey>,
    selection: WorkertownWaves,
) -> Result<()> {
    let workertown = read_workertown_waves(map, mission, opening, selection)?;
    let source = &workertown.program;
    let plan = workertown_to_warehouse(map, mission, source)?;
    let last = destination_ready(converted, &plan, opening, destination)?;
    let room = read_warehouse_room(map, mission, source, &plan)?;
    let start = workertown.actors.squads.len();
    let all = squads::merge(&workertown.actors, &room.actors)?;
    let mut candidate = converted.clone();
    let bindings = squads::write_floodgate(&mut candidate, &all, written, start)?;
    super::super::link(
        &mut candidate.root,
        source,
        opening.script_pitch,
        Some((&bindings, &workertown)),
    )?;
    super::append(
        &mut candidate.root,
        source,
        opening.script_pitch,
        &plan,
        mission,
        last,
        Some(Room {
            placements: &bindings.placements[start..],
            pauses: room.pauses,
        }),
    )?;
    *converted = candidate;
    Ok(())
}

fn pause(nodes: &mut fade::Syntax, previous: usize, ticks: i16) -> usize {
    let (delay, args) = nodes.typed_call(19, "sleep", 4);
    let t = nodes.push(7, 7, 9, u32::MAX, ticks as u32);
    nodes.link(args, t);
    nodes.link(previous, delay);
    delay
}

pub(super) fn append(
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    previous: usize,
    room: Room<'_>,
) -> Result<usize> {
    let actors = room.placements;
    if actors.len() != 9
        || actors[5..7]
            .iter()
            .any(|(_, s)| s.condition != Condition::HeroicOrHigher)
    {
        return Err(invalid("incomplete Warehouse Room A placement branch"));
    }
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let marines = squads::append_selected(nodes, head, &actors[..2])?;
    let first = pause(nodes, marines, room.pauses[0]);
    let combat = squads::append_selected(nodes, first, &actors[2..3])?;
    let second = pause(nodes, combat, room.pauses[1]);
    let infection = squads::append_selected(nodes, second, &actors[3..5])?;
    // The single branch contains both placements. The remaining sleep
    // and combat squads execute at every difficulty.
    let (branch, test) = squads::heroic(nodes);
    let (bonus, mut tail) = nodes.typed_call(0, "begin", 4);
    nodes.link(infection, branch);
    nodes.link(test, bonus);
    for &(target, squad) in &actors[5..7] {
        let place = squads::place_count(nodes, target, &squad.name, None);
        nodes.link(tail, place);
        tail = place;
    }
    let third = pause(nodes, branch, room.pauses[2]);
    squads::append_selected(nodes, third, &actors[7..])?;

    let at = scripts.bytes.len();
    scripts.bytes.resize(at + 0x28, 0);
    name32(scripts, at, ROOM)?;
    scripts
        .put_u16(at + 0x20, 1)
        .put_u16(at + 0x22, 4)
        .put_u32(at + 0x24, fade::datum(begin));
    Ok(fade::wake(nodes, previous, ROOM, (at / 0x28) as u32))
}
