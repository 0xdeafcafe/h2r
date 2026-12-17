//! Author scenario AI against the multiplayer map's own tag index.
use std::io::{Read, Seek};

use firefight::Faction;
use h1_campaign::ai::convert::{ScenarioBlocks, grenade};
use h1_campaign::ai::h2::{AreaRef, Order, ScenarioAi, Squad, StartingLocation, Zone, layout};
use h1_campaign::scripts::compile::{Compiled, add_startup_squad, field};
use map::build::Block;
use map::{FourCC, Map, TagId, TagQuery};

use crate::ground::Marker;

pub(crate) mod character;
mod flights;
pub(crate) use flights::verify_flights;
#[cfg(test)]
mod tests;

pub(crate) const ELITE_PATH: &str = r"firefight\characters\elite";
/// Multiplayer biped used with the kit's campaign Elite behavior.
pub const ELITE_UNIT: &str = r"objects\characters\elite\elite_mp";

/// The kit's behavior and the separate biped chosen for its AI. Both
/// come through every fit attempt, including those which omit a ship.
#[derive(Clone, Copy)]
pub(crate) struct Elite<'a> {
    pub rows: &'a character::EliteRows,
    pub unit_path: &'a str,
    pub incursion: bool,
}

impl<'a> From<&'a character::EliteRows> for Elite<'a> {
    fn from(rows: &'a character::EliteRows) -> Self {
        Self { rows, unit_path: ELITE_UNIT, incursion: false }
    }
}

const PLASMA_PISTOL: &str = r"objects\weapons\pistol\plasma_pistol\plasma_pistol";
const BATTLE_RIFLE: &str = r"objects\weapons\rifle\battle_rifle\battle_rifle";
const WEAPONS: &[&str] = &[
    r"objects\weapons\rifle\plasma_rifle\plasma_rifle",
    r"objects\weapons\pistol\needler\needler",
    PLASMA_PISTOL,
    BATTLE_RIFLE,
];
pub(crate) const CAMPAIGN_PRIMARIES: [(&str, &str); 2] =
    [("grunt", PLASMA_PISTOL), ("marine", BATTLE_RIFLE)];
const PROBE_SCRIPT: &str = "ff_probe_place";
const PROBE_SQUAD: &str = "ff_probe_elites";
const SQUAD_SLOTS: usize = 16;
// 0x2036c0 dispatches key 3 to 0x203747, which declines promotion.
pub(super) const NO_MAJOR_UPGRADE: u16 = 3;
/// The kit's record of the classes it built: one squad per palette row,
/// `ff_class_<name>`, whose character is that row. The guest reads the
/// class table from them (`firefight::guest::read_kit`).
pub(crate) const CLASS_PREFIX: &str = "ff_class_";
/// A squad name is 32 characters with its terminator.
const MAX_CLASS_NAME: usize = 31 - CLASS_PREFIX.len();
const COVENANT_TEAM: u16 = Faction::Covenant.team() as u16;
/// The orders the guest's `hunt` entry finds by name (`AI_SET_ORDERS`,
/// 0x275cb0): `ff_hunt_NN` sends a squad at base NN.
pub(crate) const HUNT_PREFIX: &str = "ff_hunt_";
/// The orders an allied squad is given: `ff_hold_NN` keeps a squad at
/// base NN (docs/formats/firefight/firefight.md, "Allies").
pub(crate) const HOLD_PREFIX: &str = "ff_hold_";

pub(crate) fn hunt_name(base: usize) -> String {
    format!("{HUNT_PREFIX}{base:02}")
}

pub(crate) fn hold_name(base: usize) -> String {
    format!("{HOLD_PREFIX}{base:02}")
}

pub(crate) struct AiBlocks {
    pub character: Block,
    pub fields: ScenarioBlocks,
}

/// How many starting locations each slot squad of an open kit has, all at
/// the park: the host moves them to the squad's points at run time.
pub(crate) const OPEN_STARTS: usize = 8;

/// The kit's AI: the character, the palette, the slot and class squads,
/// the drop and base zones, and the Hunt and Hold orders. Open kits park
/// each slot's [`OPEN_STARTS`] starting positions. Only the Incursion
/// variant adds zones and orders for its published ramp.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare<R: Read + Seek>(
    map: &mut Map<R>,
    drops: Vec<Zone>,
    bases: Vec<Zone>,
    elite: TagId,
    body: Elite<'_>,
    classes: &[(&str, TagId, Faction)],
    beam: Option<TagId>,
    probe: bool,
    stands: &[Marker],
    park: Option<[f32; 3]>,
) -> Result<AiBlocks, String> {
    let location = map
        .scenario()
        .and_then(|tag| tag.location)
        .ok_or("missing scenario data")?;
    if (location.size as usize) < layout::SCENARIO_MIN {
        return Err("truncated scenario".into());
    }
    let at = location.file_offset().map_err(|e| e.to_string())?;
    let root = map
        .read_file_range(at, layout::SCENARIO_MIN as u64)
        .map_err(|e| e.to_string())?;
    for (field, _) in [
        layout::CHARACTER_PALETTE,
        layout::SQUADS,
        layout::ZONES,
        layout::ORDERS,
    ] {
        if root[field..field + 4] != [0; 4] {
            return Err(
                "the multiplayer base already has characters, squads, zones or orders".into(),
            );
        }
    }

    let unit = map
        .tag(TagQuery::NameInGroup(body.unit_path, FourCC(*b"bipd")))
        .map_err(|e| format!("required Elite biped {}: {e}", body.unit_path))?
        .id;
    let weapon = WEAPONS
        .iter()
        .find_map(|path| map.tag(TagQuery::NameInGroup(path, FourCC(*b"weap"))).ok())
        .ok_or("the base has no supported Elite weapon (plasma rifle, needler, plasma pistol or battle rifle)")?
        .id;
    let character =
        character::elite(unit, weapon, body.rows).map_err(|e| format!("author Elite: {e}"))?;
    let mut fields = ScenarioBlocks { fields: Vec::new() };
    let (weapon_index, primaries) =
        weapon_slots(map, &root, weapon, beam, body.incursion, &mut fields)?;
    let mut squads = squads(&drops, weapon_index, probe, stands, park, body.incursion)?;
    if !probe {
        let names: Vec<(&str, Faction)> = std::iter::once(("elite", Faction::Covenant))
            .chain(classes.iter().map(|(name, _, faction)| (*name, *faction)))
            .collect();
        squads.extend(class_squads(&drops, weapon_index, &names, park)?);
        for (class, index) in primaries {
            let name = format!("{CLASS_PREFIX}{class}");
            let record = squads.iter_mut().find(|s| s.name == name)
                .ok_or_else(|| format!("primary weapon requested without a {class} class"))?;
            record.initial_weapon = index;
        }
    }
    // The base zones follow the drop zones, so a squad's zone index is a
    // drop zone and base N's zone is `drops.len() + N`.
    let base_zones: Vec<usize> = (drops.len()..drops.len() + bases.len()).collect();
    let mut zones = drops;
    zones.extend(bases);
    // Incursion uses two hunt orders and two calm area orders per flight.
    let orders = if body.incursion {
        if park.is_none() || probe || !zones.is_empty() {
            return Err("Incursion requires parked slots and no static arena".into());
        }
        let (flights, orders) = flights::prepare(map).map_err(|e| e.to_string())?;
        zones = flights;
        orders
    } else if park.is_some() {
        zones.clear();
        Vec::new()
    } else {
        let mut orders = hunt_orders(&zones, &base_zones)?;
        orders.extend(hold_orders(&zones, &base_zones)?);
        orders
    };
    let ai = ScenarioAi {
        orders,
        zones,
        squads,
        character_palette: std::iter::once(elite)
            .chain(classes.iter().map(|(_, tag, _)| *tag))
            .collect(),
        ..Default::default()
    };
    // Preserve the map's scripting data (including point sets) and squad
    // groups. This kit owns four scenario AI fields; the orders block is
    // empty in the base (checked above), so `ff_hunt_NN` is order NN and
    // `ff_hold_NN` follows the hunt orders.
    fields
        .fields
        .extend(ai.blocks().fields.into_iter().filter(|(field, _, _)| {
            [
                layout::CHARACTER_PALETTE.0,
                layout::SQUADS.0,
                layout::ZONES.0,
                layout::ORDERS.0,
            ]
            .contains(&(*field as usize))
        }));
    if probe {
        probe_startup(map, &mut fields)?;
    }
    Ok(AiBlocks { character, fields })
}

/// A squad refers to a weapon by palette index, its char by tag datum.
/// Keep every byte and index of the base palette if the weapon needs a new row.
fn weapon_slots<R: Read + Seek>(
    map: &mut Map<R>,
    root: &[u8],
    weapon: TagId,
    beam: Option<TagId>,
    incursion: bool,
    fields: &mut ScenarioBlocks,
) -> Result<(i16, Vec<(&'static str, i16)>), String> {
    use h1_campaign::scenario::PALETTE;
    let (_, field, _) = tags::object::OBJECT_TYPES[2]
        .placement
        .expect("weapon palette");
    let rows = scenario_edit::scene::metadata_block(map, root, usize::from(field), PALETTE)
        .map_err(|e| format!("scenario weapon palette: {e}"))?;
    let mut palette = Block::new(rows.concat());
    let mut slot = |id: TagId| -> Result<i16, String> {
        if let Some(i) = rows.iter().position(|row| row[4..8] == id.0.to_le_bytes()) {
            return i16::try_from(i).map_err(|_| "weapon palette index overflow".into());
        }
        // The builder writes a new reference only when it packs the map.
        // A class can share the default if the base lacks a plasma rifle.
        if let Some(f) = palette.fixups.iter().find(|f| f.kind == map::build::FixupKind::TagRef(id)) {
            return i16::try_from(f.offset as usize / PALETTE)
                .map_err(|_| "weapon palette index overflow".into());
        }
        let at = palette.bytes.len();
        let index = i16::try_from(at / PALETTE).map_err(|_| "weapon palette index overflow")?;
        palette.bytes.resize(at + PALETTE, 0);
        palette.tag_ref(at as u32, id);
        Ok(index)
    };
    let default = slot(weapon)?;
    let mut primaries = Vec::new();
    if let Some(id) = beam {
        primaries.push((crate::open::equipment::SNIPER.0, slot(id)?));
    }
    if incursion {
        for (class, path) in CAMPAIGN_PRIMARIES {
            let id = map.tag(TagQuery::NameInGroup(path, FourCC(*b"weap")))
                .map_err(|e| format!("required Incursion {class} weapon {path}: {e}"))?.id;
            primaries.push((class, slot(id)?));
        }
    }
    let count = palette.bytes.len() / PALETTE;
    if count > rows.len() {
        fields.fields.push((u32::from(field), count as u32, palette));
    }
    Ok((default, primaries))
}

/// The scenario order's force combat status (`scnr` order `+0x28`, an
/// `enum16`: 0 none, 1 asleep, 2 idle, 3 alert, 4 combat; the layout in
/// `tag-defs-data/defs/scnr.txt`). A hunt order forces 4, combat, so its
/// actors stay alert and move at combat speed instead of idling at the
/// walk of an unaware actor. The layout fixes the value and its name; that
/// the engine then moves a forced-combat actor at combat speed is not
/// verified against retail code.
const FORCE_COMBAT: u16 = 4;
/// No forced status: the actor's own awareness decides.
const FORCE_NONE: u16 = 0;

/// The Hunt orders, one per base: `ff_hunt_NN` engages from every area of
/// base NN's zone (`bases[NN]`, a zone index), so a squad sent to it
/// pushes into that base. It forces the combat status
/// ([`FORCE_COMBAT`]). No style, script or follow target; the guest finds
/// each by its name.
fn hunt_orders(zones: &[Zone], bases: &[usize]) -> Result<Vec<Order>, String> {
    base_orders(zones, bases, "Hunt", hunt_name, usize::MAX, FORCE_COMBAT)
}

/// The Hold orders, one per base: `ff_hold_NN` keeps a squad on base NN's
/// first area only, the base's own ground, where a hunt order spans every
/// area of the zone. An allied squad is given it and holds there.
fn hold_orders(zones: &[Zone], bases: &[usize]) -> Result<Vec<Order>, String> {
    base_orders(zones, bases, "Hold", hold_name, 1, FORCE_NONE)
}

/// One order per base over the first `most` areas of its zone.
fn base_orders(
    zones: &[Zone],
    bases: &[usize],
    kind: &str,
    name_of: fn(usize) -> String,
    most: usize,
    force_combat_status: u16,
) -> Result<Vec<Order>, String> {
    if bases.is_empty() {
        return Err(format!("no base zones for the {kind} orders"));
    }
    bases
        .iter()
        .enumerate()
        .map(|(base, &zone)| {
            let name = name_of(base);
            let areas = zones.get(zone).map_or(0, |z| z.areas.len()).min(most);
            if areas == 0 {
                return Err(format!(
                    "base {base} has no zone areas for the {kind} order {name}"
                ));
            }
            Ok(Order {
                name,
                style: -1,
                flags: 0,
                force_combat_status,
                entry_script: String::new(),
                entry_script_index: -1,
                follow_squad: -1,
                follow_radius: 0.0,
                primary_areas: (0..areas)
                    .map(|area| AreaRef {
                        kind: 0,
                        zone: zone as i16,
                        area: area as i16,
                    })
                    .collect(),
                secondary_areas: Vec::new(),
                endings: 0,
            })
        })
        .collect()
}

/// The probe squad's start points, one Elite each: the `ff_stand` labels
/// when there are any, else the first two firing positions of drop zone 0.
/// The squad's zone is the drop zone nearest the first stand; each stand
/// takes that zone's reference frame. An open kit's slot squads (`park`)
/// each start [`OPEN_STARTS`] times at the park, in no zone.
fn squads(
    zones: &[Zone],
    weapon: i16,
    probe: bool,
    stands: &[Marker],
    park: Option<[f32; 3]>,
    incursion: bool,
) -> Result<Vec<Squad>, String> {
    if zones.is_empty() && park.is_none() {
        return Err("no drop zones for the Firefight squads".into());
    }
    let slots = if probe {
        1
    } else if incursion {
        pathfind::incursion::KIT_SLOTS
    } else {
        SQUAD_SLOTS
    };
    let mut squads = Vec::with_capacity(slots);
    let start = |position: [f32; 3], reference_frame: i16, yaw: f32| StartingLocation {
        name: 0,
        position,
        reference_frame,
        facing: [yaw, 0.0],
        flags: 0,
        character: -1,
        initial_weapon: -1,
        initial_secondary_weapon: -1,
        vehicle: -1,
        seat_type: 0,
        grenade_type: 0,
        swarm_count: 0,
        emitter_vehicle: -1,
        placement_script: String::new(),
        placement_script_index: -1,
    };
    for slot in 0..slots {
        let mut zone = slot % zones.len().max(1);
        let starting_locations: Vec<StartingLocation> = match (park, stands.first().filter(|_| probe)) {
            (Some(at), _) => (0..OPEN_STARTS).map(|_| start(at, -1, 0.0)).collect(),
            (None, Some(first)) => {
                let near = |z: &Zone| {
                    z.firing_positions.first().map_or(f32::MAX, |p| {
                        (0..3).map(|i| (p.position[i] - first.position[i]).powi(2)).sum()
                    })
                };
                zone = (0..zones.len())
                    .min_by(|&a, &b| near(&zones[a]).total_cmp(&near(&zones[b])))
                    .unwrap_or(0);
                let frame = zones[zone].firing_positions.first().map_or(-1, |p| p.reference_frame);
                stands.iter().map(|m| start(m.position, frame, m.facing)).collect()
            }
            (None, None) => zones[zone]
                .firing_positions
                .get(..2)
                .ok_or("a drop zone needs two starts")?
                .iter()
                .map(|p| start(p.position, p.reference_frame, 0.0))
                .collect(),
        };
        let count = if probe { starting_locations.len() as i16 } else { 0 };
        squads.push(Squad {
            name: if probe {
                PROBE_SQUAD.into()
            } else {
                format!("ff_slot_{slot:02}")
            },
            flags: 0,
            team: COVENANT_TEAM,
            parent: -1,
            delay: 0.0,
            normal_count: count,
            insane_count: count,
            // The Director binds an exact campaign character to each slot.
            major_upgrade: if incursion { NO_MAJOR_UPGRADE } else { 0 },
            character: if probe { 0 } else { -1 },
            initial_zone: if probe { zone as i16 } else { -1 },
            initial_weapon: weapon,
            initial_secondary_weapon: -1,
            vehicle: -1,
            initial_order: -1,
            grenade_type: grenade::COVENANT,
            starting_locations,
        });
    }
    Ok(squads)
}

/// The class record: squad `ff_class_<name>` for each palette row, in
/// palette order, `names[row]`. They place no one (no count, no slot);
/// each is shaped like a slot squad so the engine reads them as it does
/// those. A record squad's team is its class's faction's team: the game
/// reads the faction from it (`firefight::guest::read_kit`).
fn class_squads(
    zones: &[Zone],
    weapon: i16,
    names: &[(&str, Faction)],
    park: Option<[f32; 3]>,
) -> Result<Vec<Squad>, String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(names.len());
    for (row, (name, faction)) in names.iter().enumerate() {
        let valid = !name.is_empty()
            && name.len() <= MAX_CLASS_NAME
            && name.as_bytes()[0].is_ascii_lowercase()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !valid {
            return Err(format!(
                "class name {name:?} must be a lowercase identifier of at most {MAX_CLASS_NAME} characters"
            ));
        }
        if !seen.insert(*name) {
            return Err(format!("class {name} is named twice"));
        }
        let mut squad = squads(zones, weapon, false, &[], park, false)?.swap_remove(0);
        squad.name = format!("{CLASS_PREFIX}{name}");
        squad.character = i16::try_from(row).map_err(|_| "class palette index overflow")?;
        squad.team = u16::from(faction.team());
        out.push(squad);
    }
    Ok(out)
}

fn probe_startup<R: Read + Seek>(
    map: &mut Map<R>,
    fields: &mut ScenarioBlocks,
) -> Result<(), String> {
    let original = hs::Scenario::read(map).map_err(|e| e.to_string())?;
    if original
        .scripts()
        .iter()
        .any(|s| s.name().ok() == Some(PROBE_SCRIPT))
    {
        return Err(format!("a script named {PROBE_SCRIPT} already exists"));
    }
    let mut code = Compiled {
        scripts: original.scripts().iter().map(hs::Script::encode).collect(),
        nodes: original.nodes().to_vec(),
        strings: original.strings().to_vec(),
        ..Compiled::default()
    };
    add_startup_squad(&mut code, PROBE_SCRIPT, PROBE_SQUAD, 0).map_err(|e| e.to_string())?;
    fields.fields.extend([
        (
            field::SCRIPTS,
            code.scripts.len() as u32,
            Block::new(code.scripts.concat()),
        ),
        (
            field::NODES,
            code.nodes.len() as u32,
            Block::new(code.nodes.iter().flat_map(|n| n.encode()).collect()),
        ),
        (
            field::STRINGS,
            code.strings.len() as u32,
            Block::new(code.strings),
        ),
    ]);
    Ok(())
}
