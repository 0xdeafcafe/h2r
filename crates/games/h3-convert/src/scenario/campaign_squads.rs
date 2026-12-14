//! Script-selected campaign squads. Squad definitions and placement calls. See
//! docs/games/h3/scenario.md for the remaining encounters and AI work.
use super::*;
use h3_map::campaign::squads::hangar::PILOTS;
use h3_map::campaign::squads::{ark_transport, Allies, Condition, Fireteam, Palette, Squad, Start, Workertown};

const GROUPS: u32 = 0x158;
const SQUADS: u32 = 0x160;
const CHARACTERS: u32 = 0x178;
const VEHICLES: u32 = 0x78;
const VEHI: FourCC = FourCC(*b"vehi");
const WEAPONS: u32 = 0x98;
const CHAR: FourCC = FourCC(*b"char");
const WEAP: FourCC = FourCC(*b"weap");

#[path = "campaign_squads_grunt.rs"]
mod grunt;
pub use grunt::{combine_grunt_camp, combine_path_a};
pub(super) use grunt::{append_grunt_camp, append_grunt_jackals, append_grunt_reinforcements, append_path_a, append_path_a_upper};

#[path = "campaign_squads_substation.rs"]
mod substation;
pub use substation::combine_substation;
pub(super) use substation::schedule_substation;

#[path = "campaign_squads_path_b.rs"]
mod path_b;
pub use path_b::combine_path_b;

#[path = "campaign_squads_ambush.rs"]
mod ambush;
pub use ambush::combine_ambush;

#[path = "campaign_squads_jungle.rs"]
mod jungle;
pub(super) use jungle::{append_jungle_walk, heroic, heroic_test};
pub use jungle::{combine, combine_ground};

/// Whether the player count allows a placement with `players` co-op players (1 is solo).
/// The Arbiter squad is solo only: in co-op seat 1 plays him.
pub fn placed(condition: h3_map::campaign::squads::Condition, players: u32) -> bool {
    use h3_map::campaign::squads::Condition;
    match condition {
        // Difficulty is a separate predicate in the encounter script.
        Condition::Always | Condition::HeroicOrHigher | Condition::NormalOrLower => true,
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
    /// Source squad index to first target squad index. For split fireteams
    /// use [Self::starting_location] to resolve individual starts.
    pub squads: BTreeMap<usize, i16>,
    /// Source (squad, fireteam, start) to location within its target squad.
    pub starts: BTreeMap<(usize, usize, usize), i16>,
}

/// Append the three consecutive statements from `enc_chief_crater` to
/// its existing begin. Only the statement roots belong on the outer chain.
pub(super) fn append_placements(
    nodes: &mut super::fade::Syntax,
    previous: usize,
    bindings: &Bindings<'_>,
) -> Result<usize> {
    use h3_map::campaign::squads::Condition::{Always, AtMostPlayers, Solo};

    // The reader verifies the source predicates. Check the correspondence
    // again at link time, before modifying the caller's syntax or strings.
    let expected = [
        ("sq_johnson_marines", Always),
        ("sq_arbiter", Solo),
        ("sq_marines", AtMostPlayers(2)),
    ];
    let mut targets = BTreeSet::new();
    let mut expressions = BTreeSet::new();
    if !matches!(bindings.jungle_len(), 3 | 5 | 7) {
        return Err(invalid("incomplete Sierra ally placement branch"));
    }
    for (&(target, squad), (name, condition)) in bindings.placements.iter().zip(expected) {
        if squad.name != name
            || squad.condition != condition
            || squad.expression.is_none()
            || !expressions.insert(squad.expression)
            || bindings.squads.get(&squad.index) != Some(&target)
            || target < 0
            || target as usize >= bindings.squads.len()
            || !targets.insert(target)
        {
            return Err(invalid(format!(
                "invalid Sierra placement binding for {name}"
            )));
        }
    }

    append_selected(nodes, previous, &bindings.placements[..expected.len()])
}

/// Emit a checked selection in the caller's script, preserving its player
/// count predicates and using destination squad indices.
pub(super) fn append_selected(
    nodes: &mut super::fade::Syntax,
    mut previous: usize,
    selected: &[(i16, &Squad)],
) -> Result<usize> {
    use Condition::{Always, AtMostPlayers, Solo};

    const VOID: u16 = 4;
    const BOOLEAN: u16 = 5;
    const LONG: u16 = 8;
    const OBJECT_LIST: u16 = 31;
    for &(target, squad) in selected {
        let branch = match squad.condition {
            Always => None,
            // Rejected by the exact predicate check before link.
            Condition::HeroicOrHigher | Condition::NormalOrLower => {
                return Err(invalid(
                    "unexpected difficulty predicate in squad placement",
                ));
            }
            Solo => {
                let (statement, head) = nodes.typed_call(2, "if", VOID);
                let (test, not) = nodes.typed_call(25, "not", BOOLEAN);
                let (coop, _) = nodes.typed_call(569, "game_is_cooperative", BOOLEAN);
                nodes.link(head, test);
                nodes.link(not, coop);
                Some((statement, test))
            }
            AtMostPlayers(limit) => {
                let (statement, head) = nodes.typed_call(2, "if", VOID);
                let (test, compare) = nodes.typed_call(18, "<=", BOOLEAN);
                // H2 has no game_coop_player_count. Sierra's own player_count
                // counts (players), so link this after the insertion has
                // created the player units. Widen H2's short result to long
                // to match both H3 comparison operands.
                let (count, list) = nodes.typed_call(38, "list_count", LONG);
                let (players, _) = nodes.typed_call(28, "players", OBJECT_LIST);
                let bound = nodes.push(LONG, LONG, 9, u32::MAX, limit);
                nodes.link(head, test);
                nodes.link(compare, count);
                nodes.link(list, players);
                nodes.link(count, bound);
                Some((statement, test))
            }
        };

        let place = place(nodes, target, &squad.name);
        let statement = if let Some((statement, test)) = branch {
            nodes.link(test, place);
            statement
        } else {
            place
        };
        nodes.link(previous, statement);
        previous = statement;
    }
    Ok(previous)
}

// Xbox H2 ai_place(ai), descriptor 290. A squad atom contains the
// destination index, without H3's 0x20000000 operand prefix.
fn place(nodes: &mut super::fade::Syntax, target: i16, name: &str) -> usize {
    place_count(nodes, target, name, None)
}

pub(super) fn place_count(
    nodes: &mut super::fade::Syntax,
    target: i16,
    name: &str,
    count: Option<i16>,
) -> usize {
    let (place, head) = nodes.typed_call(if count.is_some() { 291 } else { 290 }, "ai_place", 4);
    let name = nodes.token(name);
    let argument = nodes.push(19, 19, 9, name, target as u32);
    nodes.link(head, argument);
    if let Some(count) = count {
        let count = nodes.push(7, 7, 9, u32::MAX, count as u32);
        nodes.link(argument, count);
    }
    place
}

type SourceSlot = (FourCC, usize);

fn dependencies(allies: &Allies) -> Result<BTreeMap<SourceSlot, TagKey>> {
    palette_keys(allies, false)
}

fn palette_keys(allies: &Allies, storm: bool) -> Result<BTreeMap<SourceSlot, TagKey>> {
    let mut seen = BTreeMap::new();
    for (squad, team) in allies
        .squads
        .iter()
        .flat_map(|s| s.fireteams.iter().map(move |t| (s, t)))
    {
        for (i, load) in std::iter::once(&team.loadout)
            .chain(team.starts.iter().map(|s| &s.loadout))
            .enumerate()
        {
            if load.equipment.is_some()
                || (load.vehicle.is_some() && !storm && !jungle::phantom(squad)
                    && !(i == 0 && (squad.name == ark_transport::SQUADS[0] || squad.name == ark_transport::hunters::HUNTERS[0]
                        || squad.name == ark_transport::clear::ORDERS[0]
                        || PILOTS.iter().any(|&(id, name)| squad.index == id && squad.name == name))
                        && load.vehicle.as_ref().is_some_and(|v| v.path == ark_transport::UNIT))
                    && !(i == 0 && h3_map::campaign::transition::AIRCRAFT.contains(&squad.name.as_str())
                        && load.vehicle.as_ref().is_some_and(|v| v.path == r"objects\vehicles\hornet\hornet"))
                    && !(i == 0 && h3_map::campaign::squads::cell_c::battery(&squad.name, team))
                    && !(substation::dock(squad) && team.index == 2 && i == 1
                        && load.vehicle.as_ref().is_some_and(|v| v.index == 3)))
                || (load.grenades != 0
                    && !((storm || squad.name.starts_with("ziggurat_finale_"))
                        && matches!(load.grenades, 1 | 2)
                        && i == 0))
            {
                return Err(invalid(
                    "unsupported campaign squad equipment, vehicle or grenade type",
                ));
            }
            for (group, entry) in [
                (CHAR, &load.character),
                (VEHI, &load.vehicle),
                (WEAP, &load.primary),
                (WEAP, &load.secondary),
            ] {
                let Some(p) = entry else { continue };
                if p.id.is_none()
                    || p.path.is_empty()
                    || seen
                        .insert((group, p.index), p)
                        .is_some_and(|prev| prev != p)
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
        .map(|(slot, p)| {
            (
                slot,
                crate::structure::key(Game::Halo3.prefix(), slot.0, &p.path),
            )
        })
        .collect())
}

/// Exact loose tags to export for this encounter, including the AI
/// characters themselves. A unit tag cannot satisfy a character reference.
pub fn required(allies: &Allies) -> Result<BTreeSet<TagKey>> {
    Ok(dependencies(allies)?.into_values().collect())
}

fn index(i: usize) -> Result<i16> {
    i16::try_from(i).map_err(|_| invalid("campaign squad block index overflow"))
}

// Object placements already index the weapon palette. Reuse those entries
// and extend the existing block in place, leaving its original slots intact.
pub(super) fn extend(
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

#[derive(Clone, Copy, PartialEq)]
enum Encounter {
    Hangar,
    Bowl,
    Crater,
    JungleWalk,
    SierraGround,
    Storm,
    Workertown,
    Summit,
    Tower,
}

fn location(
    squad: &Squad,
    team: &Fireteam,
    s: &Start,
    slots: &BTreeMap<SourceSlot, i16>,
    encounter: Encounter,
    warehouse: bool,
) -> Result<(Block, i16)> {
    // Jungle Walk and Workertown validate their placement commands in
    // the source reader. No H3 command script index enters the H2 row.
    let jungle = encounter == Encounter::JungleWalk;
    // Floodgate readers check each start against its own encounter.
    // Xbox rows use world coordinates and have no source BSP field.
    let storm = encounter == Encounter::Storm;
    let interior = encounter == Encounter::Tower && matches!(s.bsp, 6 | 7);
    let battery = encounter == Encounter::Tower && s.bsp == 5 && team.loadout.vehicle.is_some();
    let carrier = encounter == Encounter::Bowl && team.loadout.vehicle.as_ref()
        .is_some_and(|v| v.path == ark_transport::UNIT);
    let valid_bsp = if encounter == Encounter::Hangar {
        matches!(s.bsp, -1 | 2 | 8) && s.seat == 0 && s.script == -1
    } else if encounter == Encounter::SierraGround {
        matches!(s.bsp, -1 | 3..=7) && s.seat == 0 && s.script == -1
    } else if storm {
        (0..=2).contains(&s.bsp) && s.script == -1 && matches!(s.seat, 0 | 2 | 3 | 6)
    } else if encounter == Encounter::Summit {
        matches!(s.bsp, 2 | 3 | 5) && s.script == -1
    } else if encounter == Encounter::Tower {
        s.script == -1 && ((matches!(s.bsp, 4..=7) && s.seat == 0)
            || (battery && matches!(s.seat, 2 | 3))
            || (s.bsp == 0 && matches!(s.seat, 0 | 3 | 6)
                && team.loadout.vehicle.as_ref().is_some_and(|v| v.path == r"objects\vehicles\hornet\hornet")))
    } else if encounter == Encounter::Bowl {
        // The Bowl 2 sniper starts have no BSP hint. The encounter reader
        // checks the exact squad and requires world-space coordinates.
        if ark_transport::clear::ORDERS[1..].contains(&squad.name.as_str()) {
            s.bsp == 1
        } else {
            matches!(s.bsp, -1 | 0)
        }
    } else if warehouse {
        matches!(s.bsp, -1 | 1..=5)
    } else {
        s.bsp == i16::from(jungle)
    };
    if !valid_bsp
        || s.reference_frame != -1
        || (!jungle && encounter != Encounter::SierraGround && (s.place_on != 0 || (!storm && encounter != Encounter::Tower && s.seat != 0)))
        || (encounter == Encounter::Crater && s.script != -1)
        || !s.movement_distance.is_finite()
        || s.movement_distance < 0.0
        || s.swarm_count < 0
        || (encounter != Encounter::Workertown
            && ((!interior && s.movement_distance != 0.0) || s.swarm_count != 0))
        || (s.movement_mode != 0 && !(interior && s.bsp == 7 && s.movement_mode == 2))
        || s.flags & !(if storm || battery { 4 | 16 } else if carrier { 32 } else { 4 }) != 0
        || !s.position.iter().chain(&s.facing).all(|v| v.is_finite())
    {
        return Err(invalid(format!(
            "unsupported campaign squad start {}",
            s.name
        )));
    }
    // H2 represents a fireteam default by writing the resolved value
    // on each of its starts. -1 must never inherit a different team's gear.
    let slot = |group, p: Option<&Palette>| match p {
        Some(p) => slots
            .get(&(group, p.index))
            .copied()
            .ok_or_else(|| invalid(format!("unresolved squad tag {}", p.path))),
        None => Ok(-1),
    };
    let a = &team.loadout;
    let b = &s.loadout;
    let character = slot(CHAR, b.character.as_ref().or(a.character.as_ref()))?;
    if character < 0 {
        return Err(invalid(format!(
            "campaign squad start {} has no character",
            s.name
        )));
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
        .put_u16(
            0x28,
            slot(VEHI, b.vehicle.as_ref().or(a.vehicle.as_ref()))? as u16,
        )
        .put_u16(0x2a, s.seat as u16)
        .put_u16(0x2e, s.swarm_count as u16)
        .put_f32(0x38, s.movement_distance)
        .put_u16(0x3c, u16::MAX)
        .put_u16(0x3e, s.movement_mode as u16)
        .put_u16(0x60, u16::MAX);
    for (off, value) in [
        (0, &s.name),
        (0x30, &s.actor_variant),
        (0x34, if (storm || battery || encounter == Encounter::Hangar) && b.vehicle_variant.is_empty() {
            &a.vehicle_variant
        } else {
            &b.vehicle_variant
        }),
    ] {
        if !value.is_empty() {
            row.string_id(off, value);
        }
    }
    Ok((row, character))
}

// Each later Floodgate or Covenant fireteam has a separate quota and a larger pool
// of possible starts. Keep the first row's source name and number the rest.
pub(super) fn split_floodgate(s: &Squad) -> bool {
    if matches!(s.name.as_str(), "lock_c03_flood02" | "lock_c04_flood01" | "lock_c04_flood03") {
        return true;
    }
    if matches!(s.name.as_str(), "sq_la_combat_04" | "sq_la_combat_05" | "sq_la_combat_06") {
        return true;
    }
    s.fireteams.len() > 1 && h3_map::campaign::squads::FloodWave::ALL.iter()
        .any(|wave| wave.sequence().0.contains(&s.name.as_str()))
}

pub(super) fn floodgate_name(s: &Squad, team: usize) -> String {
    if team == 0 { s.name.clone() } else { format!("{}_ft{team}", s.name) }
}

// Preserve script placement order and share ancestors by source index.
pub(super) fn merge(opening: &Allies, next: &Allies) -> Result<Allies> {
    let mut all = opening.clone();
    for g in &next.groups {
        if let Some(prior) = all.groups.iter().find(|p| p.index == g.index) {
            if prior.name != g.name || prior.parent != g.parent || prior.objective != g.objective {
                return Err(invalid(format!(
                    "conflicting campaign squad group {}",
                    g.index
                )));
            }
        } else {
            all.groups.push(g.clone());
        }
    }
    all.groups.sort_by_key(|g| g.index);
    all.squads.extend_from_slice(&next.squads);
    Ok(all)
}

/// Add the encounter to a converted Sierra opening once the caller has
/// exported its direct dependencies. A failure leaves the scenario intact.
pub fn write<'a>(
    scenario: &mut Converted,
    allies: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, allies, written, Encounter::Crater, None)
}

pub(super) fn write_workertown<'a>(
    scenario: &mut Converted,
    workertown: &'a Workertown,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(
        scenario,
        &workertown.actors,
        written,
        Encounter::Workertown,
        None,
    )
}

pub(super) fn write_floodgate<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
    warehouse_from: usize,
) -> Result<Bindings<'a>> {
    write_rows(
        scenario,
        actors,
        written,
        Encounter::Workertown,
        Some(warehouse_from),
    )
}

#[cfg(test)]
pub(super) fn storm_keys(actors: &Allies) -> Result<BTreeSet<TagKey>> {
    Ok(palette_keys(actors, true)?.into_values().collect())
}

pub(super) fn write_storm<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, actors, written, Encounter::Storm, None)
}

pub(super) fn write_summit<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, actors, written, Encounter::Summit, None)
}

/// (actor group, second fireteam) for payloads with independent quotas.
pub(super) fn hangar_split(index: usize) -> Option<(&'static str, &'static str)> {
    Some(match index {
        8 => ("hangar_a_drop_a", "hangar_a_drop_a_grunts"),
        118 => ("hangar_a_init_drop", "hangar_a_init_drop_grunts"),
        10 => ("hangar_a_02a", "hangar_a_02a_captain"),
        11 => ("hangar_a_02b", "hangar_a_02b_jackals"),
        12 => ("hangar_a_03a", "hangar_a_03a_captain"),
        178 => ("hangar_a_04c", "hangar_a_04c_jackals"),
        _ => return None,
    })
}

pub(super) fn write_hangar<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, actors, written, Encounter::Hangar, None)
}

pub(super) fn write_bowl<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, actors, written, Encounter::Bowl, None)
}

pub(super) fn write_tower<'a>(
    scenario: &mut Converted,
    actors: &'a Allies,
    written: &BTreeSet<TagKey>,
) -> Result<Bindings<'a>> {
    write_rows(scenario, actors, written, Encounter::Tower, None)
}

fn write_rows<'a>(
    scenario: &mut Converted,
    allies: &'a Allies,
    written: &BTreeSet<TagKey>,
    opening: Encounter,
    warehouse_from: Option<usize>,
) -> Result<Bindings<'a>> {
    let path = match opening {
        Encounter::Hangar => r"levels\solo\020_base\020_base",
        Encounter::Bowl => r"levels\solo\070_waste\070_waste",
        Encounter::Storm => r"levels\solo\040_voi\040_voi",
        Encounter::Crater => r"levels\solo\010_jungle\010_jungle",
        Encounter::Workertown => r"levels\solo\050_floodvoi\050_floodvoi",
        Encounter::Summit => r"levels\solo\120_halo\120_halo",
        Encounter::Tower => r"levels\solo\100_citadel\100_citadel",
        Encounter::JungleWalk | Encounter::SierraGround => return Err(invalid("Jungle Walk requires the crater opening")),
    };
    let expected = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), path);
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
        return Err(invalid(
            "expected a matching campaign opening without squads",
        ));
    }
    if opening == Encounter::Crater && allies.squads.len() > 3 {
        let first = grunt::prefix(&allies.squads)?;
        jungle::validate(&allies.squads[..first])?;
    }
    let keys = palette_keys(allies, opening == Encounter::Storm)?;
    let missing: Vec<_> = keys
        .values()
        .filter(|k| !written.contains(*k))
        .map(ToString::to_string)
        .collect();
    if !missing.is_empty() {
        return Err(invalid(format!(
            "missing converted campaign squad dependencies: {}",
            missing.join(", ")
        )));
    }
    let mut root = scenario.root.clone();
    let mut refs = scenario.refs.clone();
    let mut slots = BTreeMap::new();
    extend(&mut root, &mut refs, CHARACTERS, 8, CHAR, &keys, &mut slots)?;
    extend(&mut root, &mut refs, WEAPONS, 0x28, WEAP, &keys, &mut slots)?;
    if keys.values().any(|k| k.group == VEHI) {
        extend(
            &mut root, &mut refs, VEHICLES, 0x28, VEHI, &keys, &mut slots,
        )?;
    }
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
    for (ordinal, s) in allies.squads.iter().enumerate() {
        let encounter = if opening == Encounter::Crater && ordinal >= 3 {
            if grunt::ground(s) { Encounter::SierraGround } else { Encounter::JungleWalk }
        } else {
            opening
        };
        let jungle = encounter == Encounter::JungleWalk;
        let i = index(squad_rows.len())?;
        if squads.insert(s.index, i).is_some()
            || (!jungle && s.flags != 0
                && !(encounter == Encounter::Hangar && s.index == 1 && s.flags == 32)
                && !(encounter == Encounter::Tower && s.flags == 32
                && matches!(s.name.as_str(), "cell_c_aa_right" | "cell_c_aa_left")))
            || (s.team != 0 && !(encounter == Encounter::Workertown && s.team == 4))
            || s.fireteams.is_empty()
        {
            return Err(invalid(format!("invalid campaign squad {}", s.name)));
        }
        let names;
        // The lake captain and the four-of-six Grunt pool each have
        // a quota. One H2 squad would allow five Grunts and no captain.
        let rows = if encounter == Encounter::Hangar && let Some((_, second)) = hangar_split(s.index) {
            if s.fireteams.len() != 2 {
                return Err(invalid("missing fireteam in Hangar A cargo"));
            }
            vec![(s.name.as_str(), &s.fireteams[..1], 0), (second, &s.fireteams[1..], 0)]
        } else if encounter == Encounter::SierraGround {
            grunt::rows(s)
        } else if (encounter == Encounter::Bowl && (matches!(s.name.as_str(),
            h3_map::campaign::squads::BOWL_SNIPERS | h3_map::campaign::squads::BOWL_PACK)
            || s.name == ark_transport::SQUADS[2] || s.name == ark_transport::clear::ORDERS[1]))
            || split_floodgate(s) || (encounter == Encounter::Storm && s.name == "lake_a_cov_center02") {
            names = (0..s.fireteams.len()).map(|i| floodgate_name(s, i)).collect::<Vec<_>>();
            names.iter().zip(&s.fireteams).map(|(n, t)| (n.as_str(), std::slice::from_ref(t), 0)).collect()
        } else {
            jungle::rows(s, jungle)
        };
        for (name, teams, mask) in rows {
            let mut locations = Vec::new();
            let mut common_character = None;
            let mut desired = 0usize;
            let upgrade = teams[0].major_upgrade;
            for team in teams {
                let before = locations.len();
                // The second sniper and first rear passenger fireteams
                // each have a separate Heroic placement guard.
                let high = encounter == Encounter::Bowl && team.place_on == 12
                    && ((team.index == 1 && s.name == h3_map::campaign::squads::BOWL_SNIPERS)
                        || (team.index == 0 && s.name == ark_transport::SQUADS[2]));
                if (team.place_on != 0 && !high && !(encounter == Encounter::Summit && team.place_on == 15))
                    || team.count <= 0
                    || team.major_upgrade != upgrade
                    || (!jungle && upgrade != 0
                        && !(encounter == Encounter::Hangar && s.index == 178 && team.index == 0 && upgrade == 2))
                    || (!matches!(encounter, Encounter::Workertown | Encounter::Bowl) && team.script != -1)
                {
                    return Err(invalid(format!(
                        "cannot flatten {} fireteam {}",
                        s.name, team.index
                    )));
                }
                for start in &team.starts {
                    if encounter == Encounter::SierraGround && !matches!(start.bsp, 3 | 4)
                        && !h3_map::campaign::squads::SUBSTATION.contains(&s.name.as_str())
                        && !h3_map::campaign::squads::PATH_B.contains(&s.name.as_str())
                        && !h3_map::campaign::squads::AMBUSH.contains(&s.name.as_str())
                    {
                        return Err(invalid("start outside the Sierra ground encounter"));
                    }
                    // The dock's third fireteam chooses two Marines. Only
                    // its Heroic pool includes the turret start.
                    // The Ambush's first captain also has a common start
                    // plus one high-only alternative.
                    let common = start.place_on == 0 && ((substation::dock(s) && team.index == 2)
                        || (s.name == "sq_ba_cov_01" && team.index == 0));
                    if mask != 0 && !common && start.place_on & mask == 0 {
                        continue;
                    }
                    // The reinforcement captain's all-mode start belongs to
                    // both pools. Keep the first binding as the canonical one.
                    let shared = encounter == Encounter::SierraGround && (common || start.place_on == 15) && mask == 12;
                    if !shared && starts
                        .insert((s.index, team.index, start.index), index(locations.len())?)
                        .is_some()
                    {
                        return Err(invalid(format!(
                            "duplicate starting location in {}",
                            s.name
                        )));
                    }
                    let (row, character) = location(
                        s,
                        team,
                        start,
                        &slots,
                        encounter,
                        warehouse_from.is_some_and(|first| ordinal >= first),
                    )?;
                    common_character = Some(match common_character {
                        Some(prior) if prior != character => -1,
                        _ => character,
                    });
                    locations.push(row);
                }
                // H2 keeps a location pool and a separate requested count.
                // Floodgate allows unmasked alternative starts.
                let available = locations.len() - before;
                let requested = team.count as usize;
                desired += requested;
                if available < requested
                    || (!matches!(encounter, Encounter::Workertown | Encounter::Summit | Encounter::Storm | Encounter::Tower | Encounter::SierraGround | Encounter::Bowl | Encounter::Hangar)
                        && available != requested)
                {
                    return Err(invalid(format!(
                        "cannot flatten {} fireteam {}",
                        s.name, team.index
                    )));
                }
            }
            let count = index(desired)? as u16;
            let mut row = Block::zeroed(0x74);
            name32(&mut row, 0, name)?;
            row.put_u32(0x20, s.flags)
                .put_u16(0x24, s.team as u16)
                .put_u16(0x26, parent(s.parent)? as u16)
                .put_u16(0x2c, count)
                .put_u16(0x2e, count)
                .put_u16(0x30, upgrade as u16)
                // Squad-level consumers read +0x36 without visiting starts.
                // Only a single effective character can describe this row.
                .put_u16(0x36, common_character.unwrap_or(-1) as u16);
            // Resolve gear on each start. An H3 objective is not an H2 order.
            for off in [0x34, 0x38, 0x3c, 0x3e, 0x42, 0x70] {
                row.put_u16(off, u16::MAX);
            }
            if matches!(encounter, Encounter::Summit | Encounter::Storm) {
                row.put_u16(0x40, teams[0].loadout.grenades as u16);
            }
            put_block(&mut row, 0x48, 0x64, locations);
            squad_rows.push(row);
        }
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

// The checked source encounter has one bodyguard fireteam with no quota.
// H2 draws every squad from a single start pool. Including the zero-count
// alternatives can replace the sole Chieftain with a bodyguard.
pub(crate) fn prepare_third(plan: &mut h3_map::campaign::squads::tower::third::Third<'_>) {
    for s in &mut plan.actors.squads {
        s.fireteams.retain(|t| t.count > 0);
        for t in &mut s.fireteams {
            // The reader checks both Stalker teams for the same H3-only
            // equipment. The schedule reports this explicit conversion loss.
            t.loadout.equipment = None;
        }
    }
}
