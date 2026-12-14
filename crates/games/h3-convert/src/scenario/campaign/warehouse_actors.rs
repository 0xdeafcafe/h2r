//! The first Warehouse encounter shares its scenario palettes and squad
//! groups with Workertown. Only enc_warehouse wakes this placement thread.
use super::*;
use h3_map::campaign::squads::{
    Condition, FloodWave, PureStep, Squad, disposal, read_floodgate_wave, read_lakebed_pure,
    read_warehouse_room, read_workertown_waves,
};

#[path = "flood_combat.rs"]
mod combat;
use combat::Combat;

const ROOM: &str = "sc_wh_ai_placement_room_a";

struct Pure<'a> {
    group: i16,
    name: &'a str,
    steps: Vec<PureStep>,
    rows: &'a [(i16, &'a Squad)],
}

pub(super) struct Room<'a> {
    pub(super) exit: Option<(usize, i16, h3_map::campaign::squads::WorkertownExit, bool)>,
    disposal: Vec<disposal::Step>,
    groups: &'a std::collections::BTreeMap<usize, i16>,
    pure: Option<Pure<'a>>,
    pub(super) combat: Option<Combat<'a>>,
    placements: &'a [(i16, &'a Squad)],
    pauses: [i16; 3],
    later: Vec<(FloodWave, &'a [(i16, &'a Squad)])>,
}

/// Link both encounters in one transaction so rejected dependencies
/// cannot leave a wake targeting an incomplete squad table. Return a
/// named omission for each independent later wave missing dependencies.
pub fn schedule_warehouse_actors<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    destination: &[crate::structure::zone::Member],
    written: &BTreeSet<TagKey>,
    selection: WorkertownWaves,
) -> Result<Vec<String>> {
    let workertown = read_workertown_waves(map, mission, opening, selection)?;
    let source = &workertown.program;
    let plan = workertown_to_warehouse(map, mission, source)?;
    let members: Vec<_> = destination.iter().map(|m| m.source.clone()).collect();
    let last = destination_ready(converted, &plan, opening, &members)?;
    let room = read_warehouse_room(map, mission, source, &plan)?;
    let start = workertown.actors.squads.len();
    let mut all = squads::merge(&workertown.actors, &room.actors)?;
    let end = all.squads.len();
    let mut omissions = Vec::new();
    let mut installed = Vec::new();
    for wave in FloodWave::ALL {
        if last < wave.section(&plan) {
            continue;
        }
        let append = || {
            let actors = read_floodgate_wave(map, mission, source, &plan, wave)?;
            let required = squads::required(&actors)?;
            if let Some(key) = required.difference(written).next() {
                return Err(invalid(format!("missing exported tag {key}")));
            }
            squads::merge(&all, &actors)
        };
        match append() {
            Ok(next) => {
                installed.push((wave, all.squads.len()..next.squads.len()));
                all = next;
            }
            Err(why) => omissions.push(format!("Floodgate {wave:?} placements omitted: {why}")),
        }
    }
    // A failed task proof must not discard the independent opening waves.
    let mut pure = None;
    if installed.iter().any(|(w, _)| *w == FloodWave::LakeA) {
        let append = || {
            let branch = read_lakebed_pure(map, mission, source, &plan)?;
            if let Some(key) = squads::required(&branch.actors)?.difference(written).next() {
                return Err(invalid(format!("missing exported tag {key}")));
            }
            Ok((
                squads::merge(&all, &branch.actors)?,
                branch.group,
                branch.steps,
            ))
        };
        match append() {
            Ok((next, group, steps)) => {
                pure = Some((all.squads.len(), group, steps));
                all = next;
            }
            Err(why) => omissions.push(format!("Lakebed Pure Form reinforcements omitted: {why}")),
        }
    }
    let pure_end = all.squads.len();
    let mut combat = None;
    if installed.iter().any(|(w, _)| *w == FloodWave::LakeA)
        && installed.iter().any(|(w, _)| *w == FloodWave::Factory)
    {
        let append = || {
            let branch =
                h3_map::campaign::squads::read_floodgate_combat(map, mission, source, &plan, &all)?;
            if let Some(key) = squads::required(&branch.actors)?.difference(written).next() {
                return Err(invalid(format!("missing exported tag {key}")));
            }
            Ok((squads::merge(&all, &branch.actors)?, branch.transfer))
        };
        match append() {
            Ok((next, transfer)) => {
                combat = Some(transfer);
                all = next;
            }
            Err(why) => omissions.push(format!("Floodgate combat waves omitted: {why}")),
        }
    }
    // A script can target a group even when its squads are not installed.
    // In particular, gr_lb_flood_init is a sibling of gr_lb_flood.
    let disposal = match disposal::read(mission, source, &plan, last) {
        Ok((groups, steps)) => {
            all = squads::merge(&all, &groups)?;
            steps
        }
        Err(why) => {
            omissions.push(format!("Floodgate AI disposal omitted: {why}"));
            Vec::new()
        }
    };
    let mut candidate = converted.clone();
    let bindings = squads::write_floodgate(&mut candidate, &all, written, start)?;
    let pure = if let Some((first, source_group, steps)) = pure {
        let group = *bindings
            .groups
            .get(&source_group)
            .ok_or_else(|| invalid("missing Lakebed Pure Form group"))?;
        let name = &all.groups[group as usize].name;
        Some(Pure {
            group,
            name,
            steps,
            rows: &bindings.placements[first..pure_end],
        })
    } else {
        None
    };
    let tail = super::super::link(
        &mut candidate.root,
        source,
        opening.script_pitch,
        Some((&bindings, &workertown)),
    )?;
    let exit = if selection == WorkertownWaves::Infection {
        match h3_map::campaign::squads::read_workertown_exit(map, mission, &workertown, &plan) {
            Ok(exit) => {
                let group = *bindings.groups.get(&exit.group)
                    .ok_or_else(|| invalid("missing Workertown main group"))?;
                let tail = tail.ok_or_else(|| invalid("missing Workertown placement script"))?;
                let order = (|| -> Result<()> {
                    let areas = exit.room_a_areas(map, mission, source, &plan)?;
                    super::order::install(&mut candidate.root, mission, destination, areas)
                })();
                if let Err(why) = &order {
                    omissions.push(format!("Workertown Room A order omitted: {why}"));
                }
                Some((tail, group, exit, order.is_ok()))
            }
            Err(why) => {
                omissions.push(format!("Workertown exit prompt omitted: {why}"));
                None
            }
        }
    } else {
        None
    };
    super::append(
        &mut candidate.root,
        source,
        opening.script_pitch,
        &plan,
        mission,
        last,
        Some(Room {
            exit,
            disposal,
            groups: &bindings.groups,
            combat: combat.map(|members| Combat::new(&bindings, members, pure_end)),
            pure,
            placements: &bindings.placements[start..end],
            later: installed
                .into_iter()
                .map(|(wave, range)| (wave, &bindings.placements[range]))
                .collect(),
            pauses: room.pauses,
        }),
    )?;
    *converted = candidate;
    Ok(omissions)
}

/// The script is independent of the lock and encounter threads. Preserve
/// the one-argument sleep_until so the VM uses its default poll interval.
pub(super) fn disposal(
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    globals: &Block,
    previous: usize,
    room: &Room<'_>,
) -> Result<usize> {
    if room.disposal.is_empty() {
        return Ok(previous);
    }
    let (begin, mut tail) = nodes.typed_call(0, "begin", 4);
    for step in &room.disposal {
        let mut slots = globals.bytes.chunks_exact(0x28).enumerate().filter(|(_, row)| {
            row[..32].split(|&b| b == 0).next() == Some(step.control.as_bytes())
                && row[32..34] == 7u16.to_le_bytes()
        });
        let (Some((slot, _)), None) = (slots.next(), slots.next()) else {
            return Err(invalid(format!("unbound disposal control {}", step.control)));
        };
        let (wait, args) = nodes.typed_call(21, "sleep_until", 4);
        let (positive, compare) = nodes.typed_call(15, ">", 5);
        let name = nodes.token(step.control);
        let control = nodes.push(7, 7, 13, name, slot as u32);
        let zero = nodes.push(7, 7, 9, u32::MAX, 0);
        nodes.link(tail, wait);
        nodes.link(args, positive);
        nodes.link(compare, control);
        nodes.link(control, zero);
        tail = wait;
        for &(source, name) in &step.groups {
            let slot = room.groups.get(&source)
                .ok_or_else(|| invalid(format!("missing disposal group {name}")))?;
            let (action, args) = nodes.typed_call(299, "ai_disposable", 4);
            let token = nodes.token(name);
            let group = nodes.push(19, 19, 9, token, 0x4000_0000 | *slot as u32);
            let yes = nodes.push(5, 5, 9, u32::MAX, 1);
            nodes.link(tail, action);
            nodes.link(args, group);
            nodes.link(group, yes);
            tail = action;
        }
    }
    let index = factory_arm::dormant(scripts, disposal::SCRIPT, begin)?;
    Ok(fade::wake(nodes, previous, disposal::SCRIPT, index))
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
    room: &Room<'_>,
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

/// Emit one verified, installed prefix. The initial Room B wait belongs
/// to its own thread, so it cannot stall the Warehouse objective updates.
pub(super) fn wave(
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    previous: usize,
    room: Option<&Room<'_>>,
    wave: FloodWave,
    warehouse_slot: u32,
) -> Result<usize> {
    let Some((_, rows)) = room.and_then(|r| r.later.iter().find(|(w, _)| *w == wave)) else {
        return Ok(previous);
    };
    let (names, pauses) = wave.sequence();
    if !rows
        .iter()
        .map(|(_, s)| s.name.as_str())
        .eq(names.iter().copied())
    {
        return Err(invalid("unresolved Floodgate wave"));
    }
    let Some(script) = wave.script() else {
        return squads::append_selected(nodes, previous, rows);
    };
    let (begin, mut tail) = nodes.typed_call(0, "begin", 4);
    if wave == FloodWave::RoomB {
        let (sleep, head) = nodes.typed_call(21, "sleep_until", 4);
        let (test, args) = nodes.typed_call(17, ">=", 5);
        let name = nodes.token(WH_CONTROL);
        let control = nodes.push(7, 7, 13, name, warehouse_slot);
        let threshold = nodes.push(7, 7, 9, u32::MAX, 6);
        let period = nodes.push(7, 7, 9, u32::MAX, 1);
        nodes.link(tail, sleep);
        nodes.link(head, test);
        nodes.link(args, control);
        nodes.link(control, threshold);
        nodes.link(test, period);
        tail = sleep;
    }
    for (i, row) in rows.iter().enumerate() {
        if pauses.contains(&i) {
            tail = pause(nodes, tail, 1);
        }
        tail = place_teams(nodes, tail, *row)?;
    }
    if wave == FloodWave::LakeA
        && let Some(pure) = room.and_then(|r| r.pure.as_ref())
    {
        pure.append(nodes, tail, warehouse_slot + 4)?;
    }
    if wave == FloodWave::Factory
        && let Some(c) = room.and_then(|r| r.combat.as_ref())
    {
        c.factory(nodes, tail, warehouse_slot + 3)?;
    }
    let slot = factory_arm::dormant(scripts, script, begin)?;
    Ok(fade::wake(nodes, previous, script, slot))
}

impl Pure<'_> {
    fn append(&self, nodes: &mut fade::Syntax, mut tail: usize, slot: u32) -> Result<()> {
        for step in &self.steps {
            let (sleep, head) = nodes.typed_call(21, "sleep_until", 4);
            let (progress, args) = nodes.typed_call(17, ">=", 5);
            let token = nodes.token(factory_arm::LA_CONTROL);
            let control = nodes.push(7, 7, 13, token, slot);
            let threshold = nodes.push(7, 7, 9, u32::MAX, step.control as u32);
            let period = nodes.push(7, 7, 9, u32::MAX, step.period as u32);
            nodes.link(tail, sleep);
            nodes.link(head, progress);
            nodes.link(args, control);
            nodes.link(control, threshold);
            nodes.link(progress, period);

            // The H2 group walk includes both child groups. Sample it once
            // per source if, never once per squad or on a retry timer.
            let (branch, predicate) = nodes.typed_call(2, "if", 4);
            let (test, compare) = nodes.typed_call(18, "<=", 5);
            let (count, member) = nodes.typed_call(326, "ai_living_count", 7);
            let token = nodes.token(self.name);
            let group = nodes.push(19, 19, 9, token, 0x4000_0000 | self.group as u32);
            let limit = nodes.push(7, 7, 9, u32::MAX, step.limit as u32);
            let (body, places) = nodes.typed_call(0, "begin", 4);
            nodes.link(sleep, branch);
            nodes.link(predicate, test);
            nodes.link(compare, count);
            nodes.link(member, group);
            nodes.link(count, limit);
            nodes.link(test, body);
            squads::append_selected(nodes, places, &self.rows[step.rows.clone()])?;
            tail = branch;
        }
        Ok(())
    }
}

fn place_teams(nodes: &mut fade::Syntax, mut tail: usize, row: (i16, &Squad)) -> Result<usize> {
    let (base, squad) = row;
    for (team, _) in squad.fireteams.iter().enumerate() {
        let target =
            i16::try_from(base as usize + team).map_err(|_| invalid("Floodgate squad overflow"))?;
        let name = squads::floodgate_name(squad, team);
        let place = squads::place_count(nodes, target, &name, None);
        nodes.link(tail, place);
        tail = place;
    }
    Ok(tail)
}
