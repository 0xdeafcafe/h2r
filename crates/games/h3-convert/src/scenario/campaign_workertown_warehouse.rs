//! Extend continuous play through the installed destination sections.
//! Only fresh starts use insertion fades, profiles and teleports.
use super::super::{BSP, BSPS, FixupKind, FourCC, Game};
use super::*;
use h3_map::campaign::{
    ZoneMember, squads::FloodWave,
    transition::{Warehouse, workertown_to_warehouse},
};

#[path = "campaign/warehouse_actors.rs"]
mod actors;
#[path = "campaign/workertown_exit.rs"]
mod exit;
#[path = "campaign/warehouse_order.rs"]
mod order;
#[path = "campaign/factory_arm.rs"]
mod factory_arm;
#[path = "campaign/floodship.rs"]
mod floodship;
#[path = "campaign/transition_doors.rs"]
mod transition_doors;
pub use actors::schedule_warehouse_actors;

const ENTRANCE: &str = "tv_enc_warehouse";
const WAREHOUSE: &str = "enc_warehouse";
const WH_CONTROL: &str = "g_wh_obj_control";
const TA_CONTROL: &str = "g_ta_obj_control";
const LAKEBED: &str = "enc_lakebed_b";
const LB_CONTROL: &str = "g_lb_obj_control";

fn field(root: &Block, offset: u32) -> Result<&FixupKind> {
    let mut matches = root.fixups.iter().filter(|f| f.offset == offset);
    match (matches.next(), matches.next()) {
        (Some(f), None) => Ok(&f.kind),
        _ => Err(invalid(format!(
            "missing or ambiguous scenario field {offset:#x}"
        ))),
    }
}

fn block(root: &Block, offset: u32, stride: usize) -> Result<&Block> {
    if let FixupKind::Block { count, child } = field(root, offset)?
        && child.bytes.len() == *count as usize * stride
    {
        return Ok(child);
    }
    Err(invalid(format!("invalid scenario block {offset:#x}")))
}

fn destination_ready(
    converted: &Converted,
    plan: &Warehouse,
    opening: &Opening,
    destination: &[ZoneMember],
) -> Result<usize> {
    let expected = crate::structure::key(
        Game::Halo3.prefix(),
        FourCC(*b"scnr"),
        r"levels\solo\050_floodvoi\050_floodvoi",
    );
    if converted.key != expected
        || opening.zone_index != plan.switch.from
        || destination != plan.switch.members.as_slice()
    {
        return Err(invalid("expected the complete Warehouse destination"));
    }
    let descriptors = block(&converted.root, BSPS, BSP)?;
    let key = |offset: usize, group: FourCC| {
        let FixupKind::TagRef(id) = field(descriptors, offset as u32)? else {
            return Err(invalid("missing Warehouse BSP tag reference"));
        };
        converted
            .refs
            .key(*id)
            .filter(|key| key.group == group)
            .ok_or_else(|| invalid("invalid Warehouse BSP tag reference"))
    };
    let current = key(0x10, FourCC(*b"sbsp"))?;
    let count = descriptors.bytes.len() / BSP;
    // Each section up to Lakebed A uses one slot. The Flood ship has
    // two, with the retained Lakebed side first. Do not link half a ship.
    let ship = plan.floodship.switch.to;
    let last = match count {
        n if (2..=ship).contains(&n) => n - 1,
        n if n == ship + 2 => ship,
        _ => return Err(invalid("unsupported Floodgate section count")),
    };
    for slot in 1..count {
        let at = slot * BSP;
        let geometry = key(at + 0x10, FourCC(*b"sbsp"))?;
        let lighting = key(at + 0x18, FourCC(*b"ltmp"))?;
        let mut path = format!(r"{}\zone_{}", converted.key.path, slot.min(ship));
        if slot > ship {
            path.push_str("_slot_1");
        }
        if current == geometry || geometry.path != lighting.path || geometry.path != path {
            return Err(invalid(
                "expected a distinct destination BSP and its lighting",
            ));
        }
    }
    Ok(last)
}

fn check_switches(root: &Block, mission: &Mission, plan: &Warehouse, last: usize) -> Result<()> {
    use crate::flocks::{TRIGGER_VOLUME, TRIGGER_VOLUMES};
    use map::scenario_layout::cluster_switch;

    let ship = &plan.floodship.switch;
    let route = [
        &plan.switch,
        &plan.retirement,
        &plan.lakebed.switch,
        &plan.factory.switch,
        &plan.lake_a.switch,
        ship,
    ];
    if route
        .iter()
        .enumerate()
        .any(|(i, s)| (s.from, s.to) != (i, i + 1))
    {
        return Err(invalid("unexpected Floodgate route"));
    }
    // H2 has no prepare rows. Each source commit shape must change
    // from its own predecessor into the retained side of the new zone.
    let mut expected = BTreeSet::new();
    for step in route.into_iter().take(last) {
        for entry in &step.commit {
            expected.insert((entry.volume, step.from, step.to));
        }
    }
    if last == ship.to {
        let volumes = block(root, TRIGGER_VOLUMES, TRIGGER_VOLUME)?;
        let first = mission
            .scenario
            .root
            .block("trigger_volumes")
            .ok_or_else(|| invalid("missing Floodgate source triggers"))?
            .len();
        // BSP 7 is resident in both slots. Only the two sides of
        // the crossing need generated switches, each towards its home.
        if !ship.members.iter().map(|m| m.bsp_index).eq([5, 6, 7])
            || (ship.retained(), ship.added()) != (0xa0, 0x40)
        {
            return Err(invalid("unexpected Flood ship membership"));
        }
        let mut start = 0u16;
        for (i, member) in ship.members[..2].iter().enumerate() {
            let volume = first + i;
            let length = mission
                .bsps
                .get(member.bsp_index)
                .and_then(|b| u16::try_from(b.clusters).ok())
                .ok_or_else(|| invalid("missing Flood ship clusters"))?;
            let end = start
                .checked_add(length)
                .ok_or_else(|| invalid("Flood ship cluster overflow"))?;
            let range = volumes
                .bytes
                .chunks_exact(TRIGGER_VOLUME)
                .nth(volume)
                .and_then(cluster_switch::range);
            if range != Some(start..end) {
                return Err(invalid("missing Flood ship partition trigger"));
            }
            expected.insert((volume, ship.to + 1 - i, ship.to + i));
            start = end;
        }
    }
    let switches = block(root, 0x130, 0xe)?;
    for row in switches.bytes.chunks_exact(0xe) {
        let word = |at: usize| usize::from(u16::from_le_bytes([row[at], row[at + 1]]));
        if !expected.remove(&(word(0), word(2), word(4))) {
            return Err(invalid("unexpected or duplicate Floodgate switch"));
        }
    }
    if !expected.is_empty() {
        return Err(invalid(format!("missing Floodgate switches {expected:?}")));
    }
    Ok(())
}

/// Enable the encounter threads after installing the automatic switch
/// rows and any Workertown actors. A short route omits later sections.
/// Any failure leaves the original scenario intact.
pub fn schedule_warehouse<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    destination: &[ZoneMember],
) -> Result<()> {
    let source = Program::read(&mission.scenario.root)?;
    let plan = workertown_to_warehouse(map, mission, &source)?;
    let last = destination_ready(converted, &plan, opening, destination)?;
    if mission.zone_members(opening.zone_index)? != opening.members {
        return Err(invalid("incomplete Workertown opening"));
    }
    let mut root = converted.root.clone();
    append(
        &mut root,
        &source,
        opening.script_pitch,
        &plan,
        mission,
        last,
        None,
    )?;
    converted.root = root;
    Ok(())
}

fn append(
    root: &mut Block,
    program: &Program,
    pitch: i16,
    plan: &Warehouse,
    mission: &Mission,
    last: usize,
    room: Option<actors::Room<'_>>,
) -> Result<()> {
    check_switches(root, mission, plan, last)?;
    let names = trigger_names(root)?;
    let prefix = startup(program, pitch, &names)?;
    let FixupKind::Data(strings) = field(root, 0x1b0)? else {
        return Err(invalid("missing Workertown script tokens"));
    };
    let mut nodes = fade::Syntax(block(root, 0x238, 20)?.clone(), strings.bytes.clone());
    let mut scripts = block(root, 0x1b8, 0x28)?.clone();
    let mut globals = block(root, 0x1c0, 0x28)?.clone();
    // Regenerate the exact common mission prefix to find its terminal
    // wake. Preserve all following placement scripts and their slot IDs.
    // A second invocation fails here because the wake already has a sibling.
    if !nodes.0.bytes.starts_with(&prefix.nodes.0.bytes)
        || !nodes.1.starts_with(&prefix.nodes.1)
        || !globals.bytes.starts_with(&prefix.globals.bytes)
        || scripts.bytes.len() < 3 * 0x28
        || !scripts.bytes[2 * 0x28..].starts_with(MISSION.as_bytes())
        || scripts.bytes[2 * 0x28 + 0x24..3 * 0x28] != fade::datum(prefix.startup).to_le_bytes()
    {
        return Err(invalid("expected the original Workertown mission thread"));
    }
    let slot = (globals.bytes.len() / 0x28) as u32;
    let lakebed = last >= plan.lakebed.switch.to;
    let factory = last >= plan.factory.switch.to;
    let lake_a = last >= plan.lake_a.switch.to;
    for name in [WH_CONTROL, TA_CONTROL]
        .into_iter()
        .chain(lakebed.then_some(LB_CONTROL))
        .chain(factory.then_some(factory_arm::FB_CONTROL))
        .chain(lake_a.then_some(factory_arm::LA_CONTROL))
    {
        let global = globals.bytes.len();
        let init = nodes.push(7, 7, 9, u32::MAX, 0);
        globals.bytes.resize(global + 0x28, 0);
        name32(&mut globals, global, name)?;
        globals
            .put_u16(global + 0x20, 7)
            .put_u32(global + 0x24, fade::datum(init));
    }

    let script = scripts.bytes.len();
    let gate = checkpoint::volume_wait(&mut nodes, prefix.tail, &names, ENTRANCE, &plan.dispatch)?;
    let warehouse_wake = fade::wake(&mut nodes, gate, WAREHOUSE, (script / 0x28) as u32);
    // Reserve the encounter slot before appending its dormant placement thread.
    scripts.bytes.resize(script + 0x28, 0);
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let mut room = room;
    if let Some(c) = room.as_mut().and_then(|r| r.combat.as_mut()) {
        c.globals(&mut nodes, &mut globals)?;
    }
    let room = room.as_ref();
    if let Some((tail, group, plan, ordered)) = room.and_then(|r| r.exit.as_ref()) {
        let flags = block(root, super::super::FLAGS, 0x38)?;
        if !flags.bytes.chunks_exact(0x38).nth(plan.flag)
            .is_some_and(|row| row[4..].starts_with(b"nav_workertown_end\0"))
        {
            return Err(invalid("missing Workertown exit flag"));
        }
        exit::append(&mut nodes, &mut scripts, *tail, *group, slot, plan, *ordered)?;
    }
    let head = match room {
        Some(room) => actors::append(&mut nodes, &mut scripts, head, room)?,
        None => head,
    };
    let head = actors::wave(&mut nodes, &mut scripts, head, room, FloodWave::RoomB, slot)?;
    let exit = checkpoint::objectives(
        &mut nodes,
        head,
        &plan.warehouse,
        WH_CONTROL,
        slot,
        &names,
        None,
    )?;
    let exit = checkpoint::objectives(
        &mut nodes,
        exit,
        &plan.transition[..1],
        TA_CONTROL,
        slot + 1,
        &names,
        None,
    )?;
    let exit = actors::wave(&mut nodes, &mut scripts, exit, room, FloodWave::Transition, slot)?;
    checkpoint::objectives(
        &mut nodes,
        exit,
        &plan.transition[1..],
        TA_CONTROL,
        slot + 1,
        &names,
        None,
    )?;
    name32(&mut scripts, script, WAREHOUSE)?;
    scripts
        .put_u16(script + 0x20, 1)
        .put_u16(script + 0x22, 4)
        .put_u32(script + 0x24, fade::datum(begin));
    if lakebed {
        // Follow the mission's earlier wake, independently of the
        // Warehouse thread's final Transition A waits.
        let script = scripts.bytes.len();
        let entrance = checkpoint::volume_wait(
            &mut nodes,
            warehouse_wake,
            &names,
            "tv_enc_lakebed_b",
            &plan.lakebed.dispatch,
        )?;
        let lake_wake = fade::wake(&mut nodes, entrance, LAKEBED, (script / 0x28) as u32);
        let (begin, head) = nodes.typed_call(0, "begin", 4);
        // Reserve the Lakebed encounter slot before its placement thread.
        scripts.bytes.resize(script + 0x28, 0);
        let head = actors::wave(&mut nodes, &mut scripts, head, room, FloodWave::LakeB, slot)?;
        let (entry, _) = nodes.typed_call(588, "game_save", 4);
        nodes.link(head, entry);
        checkpoint::objectives(
            &mut nodes,
            entry,
            &plan.lakebed.objectives,
            LB_CONTROL,
            slot + 2,
            &names,
            None,
        )?;
        name32(&mut scripts, script, LAKEBED)?;
        scripts
            .put_u16(script + 0x20, 1)
            .put_u16(script + 0x22, 4)
            .put_u32(script + 0x24, fade::datum(begin));
        if factory {
            let lake_a_wake = factory_arm::append(
                &mut nodes,
                &mut scripts,
                &names,
                lake_wake,
                plan,
                slot + 3,
                lake_a,
                room,
            )?;
            if last == plan.floodship.switch.to {
                let wake = lake_a_wake.ok_or_else(|| invalid("missing Lakebed A dispatch"))?;
                floodship::append(
                    root,
                    &mut nodes,
                    &mut scripts,
                    &mut globals,
                    &names,
                    wake,
                    &plan.floodship,
                )?;
            }
        }
    }
    let corridor = plan.corridor(mission, program)?;
    let wake = transition_doors::append(
        root,
        mission,
        plan,
        &corridor,
        last,
        &mut nodes,
        &mut scripts,
        prefix.tail,
    )?;
    let wake = match room {
        Some(room) => actors::disposal(&mut nodes, &mut scripts, &globals, wake, room)?,
        None => wake,
    };
    nodes.link(wake, gate);
    fade::install(root, nodes, scripts, globals);
    Ok(())
}
