//! Link Floodgate's concurrent lock thread. H2 publishes a single active
//! structure index after a switch. Both source wait phases therefore see
//! the newly loaded structure, in script order, at their authored periods.

use super::{Block, FixupKind, Mission, Result, Warehouse, block, fade, invalid, name32};
use crate::scenario::{BLOCKS, MACHINE_PLACEMENT, UNIQUE_ID_HIGH, object_type, placement};
use h3_map::campaign::transition::LockPhase;
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block as layout};

const LOCK: &str = "gs_lock_doors";
const NAME: usize = OBJECT_NAME_STRIDE as usize;
const MAX_NAMES: usize = map::limits::Limits::ENGINE.object_names;

// scenario::read visits every placement in BLOCKS order. objects::write
// keeps this ordinal in the low word of its unique ID even when it omits
// an earlier placement. Environment placements are appended afterwards.
fn placement_id(mission: &Mission, kind: &str, index: usize) -> Result<u32> {
    let mut first = 0;
    for &(name, _, _) in BLOCKS {
        let count = mission.scenario.root.block(name).unwrap_or_default().len();
        if name == kind && index < count {
            let id = u16::try_from(first + index).map_err(|_| invalid("placement ID overflow"))?;
            return Ok(UNIQUE_ID_HIGH << 16 | u32::from(id));
        }
        first += count;
    }
    Err(invalid(format!("missing {kind} placement {index}")))
}

fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

fn unique(row: &[u8]) -> u32 {
    let at = placement::UNIQUE_ID;
    u32::from_le_bytes(row[at..at + 4].try_into().unwrap())
}

fn binding(names: &Block, index: usize, ty: u8, row: usize) -> Result<&str> {
    let bad = || invalid(format!("unbound campaign object name {index}"));
    let name = names.bytes.chunks_exact(NAME).nth(index).ok_or_else(bad)?;
    if index >= MAX_NAMES
        || word(name, 0x20) != u16::from(ty)
        || usize::from(word(name, 0x22)) != row
    {
        return Err(bad());
    }
    let token = &name[..name[..32].iter().position(|&v| v == 0).unwrap_or(32)];
    if token.is_empty() {
        return Err(bad());
    }
    std::str::from_utf8(token).map_err(|_| bad())
}

fn gate(nodes: &mut fade::Syntax, previous: usize, zone: usize, interval: i16) -> usize {
    let (wait, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(17, ">=", 5);
    let (current, _) = nodes.typed_call(510, "structure_bsp_index", 7);
    let target = nodes.push(7, 7, 9, u32::MAX, zone as u32);
    let period = nodes.push(7, 7, 9, u32::MAX, interval as u32);
    nodes.link(previous, wait);
    nodes.link(head, test);
    nodes.link(args, current);
    nodes.link(current, target);
    nodes.link(test, period);
    wait
}

// H2 has object_destroy but no folder operand. Bind only the installed
// members of the exact three source folders. Append names for anonymous
// placements without changing any existing script, trigger or name index.
fn cleanup(
    root: &mut Block,
    mission: &Mission,
    phase: &LockPhase,
    nodes: &mut fade::Syntax,
    mut previous: usize,
) -> Result<usize> {
    let mut names = block(root, OBJECT_NAMES, NAME)?.clone();
    // A source crate without its own collision may be emitted as scenery.
    // Index the actual installed blocks by source ID, never by source type.
    let mut installed = std::collections::BTreeMap::new();
    for fix in &mut root.fixups {
        let Some(def) = map::scenario_layout::BLOCKS
            .iter()
            .find(|def| def.offset == fix.offset && def.object_type.is_some())
        else {
            continue;
        };
        let ty = def.object_type.unwrap() as u8;
        let stride = def.stride as usize;
        let FixupKind::Block { count, child } = &mut fix.kind else {
            return Err(invalid("retirement placement fixup"));
        };
        if child.bytes.len() != *count as usize * stride {
            return Err(invalid("retirement placement stride"));
        }
        for (i, row) in child.bytes.chunks_exact_mut(stride).enumerate() {
            let id = unique(row);
            if id >> 16 != UNIQUE_ID_HIGH {
                continue;
            }
            if row[placement::TYPE] != ty || installed.insert(id, (ty, i, row)).is_some() {
                return Err(invalid("ambiguous retirement placement"));
            }
        }
    }
    for (kind, index) in phase.retiring_placements(mission)? {
        let id = placement_id(mission, kind, index)?;
        let Some((ty, i, row)) = installed.remove(&id) else {
            // No target was installed, e.g. a source biped without an H2
            // placement or an object outside this conversion's BSP mask.
            continue;
        };
        let mut name = word(row, placement::NAME);
        if name == u16::MAX {
            let at = names.bytes.len();
            if at / NAME >= MAX_NAMES {
                return Err(invalid("retirement exceeds the object name limit"));
            }
            name = (at / NAME) as u16;
            names.bytes.resize(at + NAME, 0);
            name32(&mut names, at, &format!("retire_{kind}_{index}"))?;
            names
                .put_u16(at + 0x20, ty.into())
                .put_u16(at + 0x22, i as u16);
            row[placement::NAME..placement::NAME + 2].copy_from_slice(&name.to_le_bytes());
        }
        let token = nodes.token(binding(&names, name as usize, ty, i)?);
        let (call, arg) = nodes.typed_call(52, "object_destroy", 4);
        let object = nodes.push(56, 50, 9, token, name.into());
        nodes.link(previous, call);
        nodes.link(arg, object);
        previous = call;
    }
    root.fixups.retain(|f| f.offset != OBJECT_NAMES);
    root.block(OBJECT_NAMES, (names.bytes.len() / NAME) as u32, names);
    Ok(previous)
}

pub(super) fn append(
    root: &mut Block,
    mission: &Mission,
    plan: &Warehouse,
    corridor: &[h3_map::campaign::transition::Door; 2],
    last: usize,
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    previous: usize,
) -> Result<usize> {
    let (begin, mut tail) = nodes.typed_call(0, "begin", 4);
    for phase in plan.locks.iter().filter(|p| p.zone <= last) {
        tail = gate(nodes, tail, phase.zone, phase.interval);
        let names = block(root, OBJECT_NAMES, NAME)?;
        let machines = block(root, layout(BlockKind::Machines).offset, MACHINE_PLACEMENT)?;
        // Loading commands may close a door on the outgoing side.
        // Once fully active, the target zone must itself own that door.
        let mut valid = mission.zones[phase.zone].mask;
        if !phase.fully_active && phase.zone > 0 {
            valid |= mission.zones[phase.zone - 1].mask;
        }
        // Project the continuous device thread onto the forward activation
        // gates. WH01 is absent in the direct opening and WT01 retires at 2.
        let additional = match (phase.zone, phase.fully_active) {
            (0, true) => &corridor[..1],
            (1, true) => &corridor[..],
            _ => &[],
        };
        for d in phase.doors.iter().chain(additional) {
            let id = placement_id(mission, "machines", d.machine)?;
            let mut rows = machines
                .bytes
                .chunks_exact(MACHINE_PLACEMENT)
                .enumerate()
                .filter(|(_, r)| unique(r) == id);
            let bad = || invalid(format!("missing or inconsistent Floodgate door {}", d.name));
            let (i, machine) = rows.next().ok_or_else(bad)?;
            if rows.next().is_some()
                || d.mask & valid == 0
                || machine[placement::TYPE] != object_type::MACHINE
                || usize::from(word(machine, placement::NAME)) != d.object_name
                || binding(names, d.object_name, object_type::MACHINE, i)? != d.name
            {
                return Err(bad());
            }
            let (call, args) = nodes.typed_call(258, "device_set_position_immediate", 4);
            let token = nodes.token(&d.name);
            // The VM resolves device_name -> device against the live placement.
            let device = nodes.push(60, 54, 9, token, d.object_name as u32);
            let position = nodes.push(6, 6, 9, u32::MAX, d.position.to_bits());
            nodes.link(tail, call);
            nodes.link(args, device);
            nodes.link(device, position);
            tail = call;
        }
        if !phase.retiring_folders.is_empty() {
            tail = cleanup(root, mission, phase, nodes, tail)?;
        }
    }
    let at = scripts.bytes.len();
    scripts.bytes.resize(at + 0x28, 0);
    name32(scripts, at, LOCK)?;
    scripts
        .put_u16(at + 0x20, 1)
        .put_u16(at + 0x22, 4)
        .put_u32(at + 0x24, fade::datum(begin));
    Ok(fade::wake(nodes, previous, LOCK, (at / 0x28) as u32))
}
