//! Extend the continuous mission thread once the destination geometry and
//! the two automatic switches have been installed. The insertion script is
//! deliberately absent: its fades, profile changes and teleports are for a
//! fresh start at Warehouse, not this crossing.
use super::super::{BSP, BSPS, FixupKind, FourCC, Game};
use super::*;
use h3_map::campaign::{
    ZoneMember,
    transition::{Warehouse, workertown_to_warehouse},
};

#[path = "campaign/transition_doors.rs"]
mod transition_doors;

const ENTRANCE: &str = "tv_enc_warehouse";
const WAREHOUSE: &str = "enc_warehouse";
const WH_CONTROL: &str = "g_wh_obj_control";
const TA_CONTROL: &str = "g_ta_obj_control";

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
) -> Result<bool> {
    let expected = crate::structure::key(
        Game::Halo3.prefix(),
        FourCC(*b"scnr"),
        r"levels\solo\050_floodvoi\050_floodvoi",
    );
    if converted.key != expected
        || (
            plan.switch.from,
            plan.switch.to,
            plan.retirement.from,
            plan.retirement.to,
        ) != (0, 1, 1, 2)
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
    let retire = descriptors.bytes.len() >= BSP * 3;
    // The campaign writer keeps the original volume indices and may
    // append other triggers. Each pair of shapes shares one source name.
    let switches = block(&converted.root, 0x130, 0xe)?;
    for step in [&plan.switch, &plan.retirement]
        .into_iter()
        .take(if retire { 2 } else { 1 })
    {
        let at = step.to * BSP;
        let geometry = key(at + 0x10, FourCC(*b"sbsp"))?;
        let lighting = key(at + 0x18, FourCC(*b"ltmp"))?;
        if current == geometry
            || geometry.path != lighting.path
            || geometry.path != format!(r"{}\zone_{}", converted.key.path, step.to)
        {
            return Err(invalid(
                "expected a distinct destination BSP and its lighting",
            ));
        }
        for entry in &step.commit {
            let volume =
                i16::try_from(entry.volume).map_err(|_| invalid("Warehouse volume overflow"))?;
            if !switches.bytes.chunks_exact(0xe).any(|row| {
                row[..2] == volume.to_le_bytes()
                    && row[2..4] == (step.from as u16).to_le_bytes()
                    && row[4..6] == (step.to as u16).to_le_bytes()
            }) {
                return Err(invalid(format!(
                    "missing Warehouse switch at volume {volume}"
                )));
            }
        }
    }
    // The source disables the Warehouse prepare and commit volumes on
    // retirement. H2 has no prepare rows. Commit rows require BSP 0 and
    // cannot fire again once the mission permanently leaves Workertown.
    if retire
        && switches
            .bytes
            .chunks_exact(0xe)
            .any(|row| row[4..6] == [0, 0])
    {
        return Err(invalid(
            "reverse switch would reactivate retired Workertown",
        ));
    }
    Ok(retire)
}

/// Enable the Warehouse and Transition A objectives after the caller has built the
/// destination and installed its switch rows. Run this after linking the
/// optional Workertown actors. Any failure leaves the old scenario intact.
pub fn schedule_warehouse<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    destination: &[ZoneMember],
) -> Result<()> {
    let source = Program::read(&mission.scenario.root)?;
    let plan = workertown_to_warehouse(map, mission, &source)?;
    let retire = destination_ready(converted, &plan, opening, destination)?;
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
        retire,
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
    retire: bool,
) -> Result<()> {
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
    for name in [WH_CONTROL, TA_CONTROL] {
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
    fade::wake(&mut nodes, gate, WAREHOUSE, (script / 0x28) as u32);
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let exit = checkpoint::objectives(
        &mut nodes,
        head,
        &plan.warehouse,
        WH_CONTROL,
        slot,
        &names,
        None,
    )?;
    checkpoint::objectives(
        &mut nodes,
        exit,
        &plan.transition,
        TA_CONTROL,
        slot + 1,
        &names,
        None,
    )?;
    scripts.bytes.resize(script + 0x28, 0);
    name32(&mut scripts, script, WAREHOUSE)?;
    scripts
        .put_u16(script + 0x20, 1)
        .put_u16(script + 0x22, 4)
        .put_u32(script + 0x24, fade::datum(begin));
    let wake = transition_doors::append(
        root,
        mission,
        plan,
        retire,
        &mut nodes,
        &mut scripts,
        prefix.tail,
    )?;
    nodes.link(wake, gate);
    fade::install(root, nodes, scripts, globals);
    Ok(())
}
