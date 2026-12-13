//! Sierra's script-selected allies. This writes scenario data only. See
//! docs/games/h3/scenario.md for the remaining encounters and AI work.
use super::*;
use h3_map::campaign::squads::{Allies, Fireteam, Palette, Squad, Start};

const GROUPS: u32 = 0x158;
const SQUADS: u32 = 0x160;
const CHARACTERS: u32 = 0x178;
const WEAPONS: u32 = 0x98;
const CHAR: FourCC = FourCC(*b"char");
const WEAP: FourCC = FourCC(*b"weap");

/// Whether a source placement runs with `players` co-op players (1 is solo).
/// The Arbiter squad is solo only: in co-op seat 1 plays him.
pub fn placed(condition: h3_map::campaign::squads::Condition, players: u32) -> bool {
    use h3_map::campaign::squads::Condition;
    match condition {
        Condition::Always => true,
        Condition::Solo => players <= 1,
        Condition::AtMostPlayers(max) => players <= max,
    }
}

/// Original script operands to H2 block indices. The selected source rows
/// retain the placement predicates, objectives, activities and roll that
/// have no direct field in the H2 squad and starting location pair.
#[derive(Debug)]
pub struct Bindings<'a> {
    /// In script order. No ai_place call is issued by this writer.
    pub placements: Vec<(i16, &'a Squad)>,
    /// Source group index to target group index.
    pub groups: BTreeMap<usize, i16>,
    /// Source squad index to target squad index.
    pub squads: BTreeMap<usize, i16>,
    /// Source (squad, fireteam, start) to location within its target squad.
    pub starts: BTreeMap<(usize, usize, usize), i16>,
}

type SourceSlot = (FourCC, usize);

fn dependencies(allies: &Allies) -> Result<BTreeMap<SourceSlot, TagKey>> {
    let mut seen = BTreeMap::new();
    for team in allies.squads.iter().flat_map(|s| &s.fireteams) {
        for load in std::iter::once(&team.loadout).chain(team.starts.iter().map(|s| &s.loadout)) {
            if load.equipment.is_some() || load.vehicle.is_some() || load.grenades != 0 {
                return Err(invalid(
                    "unsupported Sierra ally equipment, vehicle or grenade type",
                ));
            }
            for (group, entry) in [
                (CHAR, &load.character),
                (WEAP, &load.primary),
                (WEAP, &load.secondary),
            ] {
                let Some(p) = entry else { continue };
                if p.id.is_none()
                    || p.path.is_empty()
                    || seen.insert((group, p.index), p).is_some_and(|prev| prev != p)
                {
                    return Err(invalid(format!(
                        "invalid or conflicting {group:?} palette entry {}",
                        p.index
                    )));
                }
            }
        }
    }
    Ok(seen
        .into_iter()
        .map(|(slot, p)| (slot, crate::structure::key(Game::Halo3.prefix(), slot.0, &p.path)))
        .collect())
}

/// Exact loose tags to export for this encounter, including the AI
/// characters themselves. A unit tag cannot satisfy a character reference.
pub fn required(allies: &Allies) -> Result<BTreeSet<TagKey>> {
    Ok(dependencies(allies)?.into_values().collect())
}

fn index(i: usize) -> Result<i16> {
    i16::try_from(i).map_err(|_| invalid("Sierra squad block index overflow"))
}

// Object placements already index the weapon palette. Reuse those entries
// and extend the existing block in place, leaving its original slots intact.
fn extend(
    root: &mut Block,
    refs: &mut Refs,
    at: u32,
    stride: usize,
    group: FourCC,
    keys: &BTreeMap<SourceSlot, TagKey>,
    slots: &mut BTreeMap<SourceSlot, i16>,
) -> Result<()> {
    let mut positions = BTreeMap::new();
    let mut output = Block::zeroed(0);
    let mut count = 0;
    if let Some(i) = root.fixups.iter().position(|f| f.offset == at) {
        let FixupKind::Block { count: n, child } = root.fixups.remove(i).kind else {
            return Err(invalid("invalid scenario palette fixup"));
        };
        if child.bytes.len() != n as usize * stride || child.fixups.len() != n as usize {
            return Err(invalid(format!("invalid {group:?} palette size")));
        }
        for f in &child.fixups {
            let FixupKind::TagRef(id) = &f.kind else {
                return Err(invalid("expected scenario palette tag reference"));
            };
            let key = refs
                .key(*id)
                .filter(|k| k.group == group)
                .ok_or_else(|| invalid("wrong scenario palette tag group"))?;
            let off = f.offset as usize;
            if off >= child.bytes.len() || off % stride != 0 {
                return Err(invalid("invalid palette reference offset"));
            }
            positions.insert(key.clone(), index(off / stride)?);
        }
        output = child;
        count = n;
    }
    for (&source, key) in keys.iter().filter(|(_, k)| k.group == group) {
        let i = if let Some(&i) = positions.get(key) {
            i
        } else {
            let i = index(count as usize)?;
            let offset = output.bytes.len();
            output.bytes.resize(offset + stride, 0);
            output.tag_ref(offset as u32, refs.id(key));
            positions.insert(key.clone(), i);
            count += 1;
            i
        };
        slots.insert(source, i);
    }
    if count > 0 {
        root.block(at, count, output);
    }
    Ok(())
}

fn location(team: &Fireteam, s: &Start, slots: &BTreeMap<SourceSlot, i16>) -> Result<Block> {
    if s.bsp != 0
        || s.reference_frame != -1
        || s.place_on != 0
        || s.script != -1
        || s.seat != 0
        || s.flags & !4 != 0
        || !s.position.iter().chain(&s.facing).all(|v| v.is_finite())
    {
        return Err(invalid(format!("unsupported Sierra ally start {}", s.name)));
    }
    // H2 represents a fireteam default by writing the resolved value
    // on each of its starts. -1 must never inherit a different team's gear.
    let slot = |group, p: Option<&Palette>| match p {
        Some(p) => slots
            .get(&(group, p.index))
            .copied()
            .ok_or_else(|| invalid(format!("unresolved ally tag {}", p.path))),
        None => Ok(-1),
    };
    let a = &team.loadout;
    let b = &s.loadout;
    let character = slot(CHAR, b.character.as_ref().or(a.character.as_ref()))?;
    if character < 0 {
        return Err(invalid(format!("Sierra ally {} has no character", s.name)));
    }
    let mut row = Block::zeroed(0x64);
    put3(&mut row, 4, s.position);
    row.put_u16(0x10, u16::MAX)
        .put_f32(0x14, s.facing[0])
        .put_f32(0x18, s.facing[1])
        .put_u32(0x1c, s.flags)
        .put_u16(0x20, character as u16)
        .put_u16(
            0x22,
            slot(WEAP, b.primary.as_ref().or(a.primary.as_ref()))? as u16,
        )
        .put_u16(
            0x24,
            slot(WEAP, b.secondary.as_ref().or(a.secondary.as_ref()))? as u16,
        )
        .put_u16(0x28, u16::MAX)
        .put_u16(0x3c, u16::MAX)
        .put_u16(0x60, u16::MAX);
    for (off, value) in [(0, &s.name), (0x30, &s.actor_variant), (0x34, &b.vehicle_variant)] {
        if !value.is_empty() {
            row.string_id(off, value);
        }
    }
    Ok(row)
}

/// Add the encounter to a converted Sierra opening once the caller has
/// exported its direct dependencies. A failure leaves the scenario intact.
pub fn write<'a>(
    scenario: &mut Converted,
    allies: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    let expected = crate::structure::key(
        Game::Halo3.prefix(),
        FourCC(*b"scnr"),
        r"levels\solo\010_jungle\010_jungle",
    );
    if scenario.key != expected
        || scenario.root.bytes.len() != ROOT
        || scenario.root.bytes[SCENARIO_TYPE..SCENARIO_TYPE + 2] != [0, 0]
        || allies.squads.is_empty()
        || scenario
            .root
            .fixups
            .iter()
            .any(|f| matches!(f.offset, GROUPS | SQUADS))
    {
        return Err(invalid("expected a Sierra campaign opening without squads"));
    }
    let keys = dependencies(allies)?;
    let missing: Vec<_> = keys
        .values()
        .filter(|k| !written.contains(*k))
        .map(ToString::to_string)
        .collect();
    if !missing.is_empty() {
        return Err(invalid(format!(
            "missing converted Sierra allies: {}",
            missing.join(", ")
        )));
    }
    let mut root = scenario.root.clone();
    let mut refs = scenario.refs.clone();
    let mut slots = BTreeMap::new();
    extend(&mut root, &mut refs, CHARACTERS, 8, CHAR, &keys, &mut slots)?;
    extend(&mut root, &mut refs, WEAPONS, 0x28, WEAP, &keys, &mut slots)?;
    let mut groups = BTreeMap::new();
    for (i, g) in allies.groups.iter().enumerate() {
        if groups.insert(g.index, index(i)?).is_some() || g.objective != -1 {
            return Err(invalid(format!("duplicate or ordered group {}", g.name)));
        }
    }
    let parent = |id: i16| {
        if id == -1 {
            Ok(-1)
        } else {
            groups
                .get(&(id as usize))
                .copied()
                .ok_or_else(|| invalid(format!("missing squad group {id}")))
        }
    };
    let mut group_rows = Vec::new();
    for g in &allies.groups {
        let mut row = Block::zeroed(0x24);
        name32(&mut row, 0, &g.name)?;
        row.put_u16(0x20, parent(g.parent)? as u16)
            .put_u16(0x22, u16::MAX);
        group_rows.push(row);
    }
    let mut squads = BTreeMap::new();
    let mut starts = BTreeMap::new();
    let mut placements = Vec::new();
    let mut squad_rows = Vec::new();
    for s in &allies.squads {
        let i = index(squad_rows.len())?;
        if squads.insert(s.index, i).is_some() || s.flags != 0 || s.team != 0 || s.fireteams.is_empty() {
            return Err(invalid(format!("invalid Sierra ally squad {}", s.name)));
        }
        let mut locations = Vec::new();
        for team in &s.fireteams {
            // One H2 squad per script operand is lossless for counts only
            // when every team places every start on every difficulty.
            if team.place_on != 0
                || team.count <= 0
                || team.count as usize != team.starts.len()
                || team.major_upgrade != 0
                || team.script != -1
            {
                return Err(invalid(format!(
                    "cannot flatten {} fireteam {}",
                    s.name, team.index
                )));
            }
            for start in &team.starts {
                if starts
                    .insert((s.index, team.index, start.index), index(locations.len())?)
                    .is_some()
                {
                    return Err(invalid(format!("duplicate starting location in {}", s.name)));
                }
                locations.push(location(team, start, &slots)?);
            }
        }
        let count = index(locations.len())? as u16;
        let mut row = Block::zeroed(0x74);
        name32(&mut row, 0, &s.name)?;
        row.put_u16(0x26, parent(s.parent)? as u16)
            .put_u16(0x2c, count)
            .put_u16(0x2e, count);
        // No vehicle, character, AI zone, weapons, order or placement script.
        // An H3 objective index is not an H2 order index.
        for off in [0x34, 0x36, 0x38, 0x3c, 0x3e, 0x42, 0x70] {
            row.put_u16(off, u16::MAX);
        }
        put_block(&mut row, 0x48, 0x64, locations);
        squad_rows.push(row);
        placements.push((i, s));
    }
    put_block(&mut root, GROUPS, 0x24, group_rows);
    put_block(&mut root, SQUADS, 0x74, squad_rows);
    scenario.root = root;
    scenario.refs = refs;
    Ok(Bindings {
        groups,
        squads,
        starts,
        placements,
    })
}

#[cfg(test)]
#[path = "campaign_squads_tests.rs"]
mod tests;
