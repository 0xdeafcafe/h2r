//! Firefight's guest half (docs/formats/firefight/firefight.md, "Guest boundary"): the
//! AI switch, the kit read from the loaded scenario, and the engine entries
//! the host runtime applies at a tick boundary.
//!
//! Reads and writes take guest memory directly. An entry that calls the
//! engine is an `async` body over a [`Cx`] (`guest_layout::entry`): it runs inside
//! a guest entry at the tick boundary, which makes each guest call. Every
//! call goes to the engine's own routine, named in `points.rs`; nothing
//! here writes an actor record.

use ::firefight::Faction;
use ::firefight::director::SQUAD_SLOTS;
use guest_layout::entry::{Cx, EntryError, GuestCall, Regs};
use guest_layout::{GuestMemory, MemFault, points};

use super::host::{AiGlobals, Kit};
use ::firefight::ShipKind;

use super::ship::ShipPath;
use crate::actor_net::squads::Placement;

/// The two AI globals bytes `ai_update` (`0x1c83c0`) gates on
/// (docs/live/actor-net/ai-networking.md, "Guest boundary"): `on` (globals `+0`, the
/// script's `ai` switch) and `initialised` (`+1`). `None` before the
/// globals exist.
pub fn ai_globals(m: &dyn GuestMemory) -> Result<Option<AiGlobals>, MemFault> {
    let g = m.u32(points::AI_GLOBALS.base)?;
    if g == 0 {
        return Ok(None);
    }
    Ok(Some(AiGlobals {
        on: m.u8(g)? != 0,
        initialised: m.u8(g.wrapping_add(1))? != 0,
    }))
}

/// Set the on byte, as the script's `ai` switch does (`0x2a4d31` stores its boolean
/// at `+0`). Writes nothing and returns false when the globals do not
/// exist yet or the byte is already set.
pub fn switch_ai_on(m: &mut dyn GuestMemory) -> Result<bool, MemFault> {
    let g = m.u32(points::AI_GLOBALS.base)?;
    if g == 0 || m.u8(g)? != 0 {
        return Ok(false);
    }
    m.write(g, &[1])?;
    Ok(true)
}

/// The loaded scenario's AI blocks: a `(count, address)` pair at the field
/// and the element size. The offsets are those the kit builder writes
/// (`h1_campaign::ai::h2::layout`); the engine reads them at the addresses
/// given.
pub mod scenario {
    /// Squads: `0x201539` indexes `+0x164` by `0x74`.
    pub const SQUADS: (u32, u32) = (0x160, 0x74);
    /// Zones: `0x204fbc` indexes `+0x16c` by `0x38`.
    pub const ZONES: (u32, u32) = (0x168, 0x38);
    /// Character palette, a `char` reference each: `0x2037d9` bounds the
    /// index by `+0x178` and reads the datum at `+0x17c` `+ 8i + 4`.
    pub const CHARACTER_PALETTE: (u32, u32) = (0x178, 0x8);
    /// Orders: `0x275cdd` bounds the order by `+0x240`.
    pub const ORDERS: (u32, u32) = (0x240, 0x7c);

    /// Squad and zone and order names: 32 characters at `+0`.
    pub const NAME: u32 = 0x00;
    pub const NAME_LEN: usize = 32;
    /// Squad: team, `u16`.
    pub const SQUAD_TEAM: u32 = 0x24;
    /// Squad: how many the level places on Normal, `i16`
    /// (`scenario_core::encounters`, which this and
    /// [`START_CHARACTER`] follow).
    pub const SQUAD_COUNT: u32 = 0x2c;
    /// Squad: character palette index, `i16`, read per actor at
    /// `0x2037cc` when the start names none.
    pub const SQUAD_CHARACTER: u32 = 0x36;
    /// Squad: zone, `i16`, the squad's areas while it has no order
    /// (`0x204f93`).
    pub const SQUAD_ZONE: u32 = 0x38;
    /// Squad primary weapon index and the scenario's weap palette.
    pub const SQUAD_WEAPON: u32 = 0x3c;
    pub const WEAPON_PALETTE: (u32, u32) = (0x98, 0x28);
    /// Squad: starting locations (`0x2016c7`).
    pub const SQUAD_STARTS: (u32, u32) = (0x48, 0x64);
    /// Starting location: position, then the reference frame `i16`.
    pub const START_POSITION: u32 = 0x04;
    pub const START_REFERENCE_FRAME: u32 = 0x10;
    /// Starting location: facing, yaw then pitch, `f32` radians.
    pub const START_FACING: u32 = 0x14;
    /// Starting location: its own character palette index, `i16`, -1 for
    /// the squad's.
    pub const START_CHARACTER: u32 = 0x20;
    /// Zone: flags, `u32`; the kit's roles are above the engine's bits.
    pub const ZONE_FLAGS: u32 = 0x20;
    /// Zone: firing positions and areas.
    pub const ZONE_FIRING_POSITIONS: (u32, u32) = (0x28, 0x20);
    pub const ZONE_AREAS: (u32, u32) = (0x30, 0x88);
    /// Firing position: position, then the reference frame `i16`.
    pub const FIRING_POSITION: u32 = 0x00;
    pub const FIRING_REFERENCE_FRAME: u32 = 0x0c;
    /// Area: the mean of its firing positions.
    pub const AREA_MEAN: u32 = 0x24;
    /// Object names (`h1_campaign::scenario::OBJECT_NAMES`): the name at
    /// `+0`, then the object type `u16` and the placement's index in that
    /// type's placements `u16`.
    pub const OBJECT_NAMES: (u32, u32) = (0x48, 0x24);
    pub const OBJECT_NAME_TYPE: u32 = 0x20;
    pub const OBJECT_NAME_PLACEMENT: u32 = 0x22;
    /// The vehicle object type in an object name.
    pub const OBJECT_TYPE_VEHICLE: u16 = 1;
    /// Scripting data, one element, and in it the point sets and their
    /// points (`h1_campaign::ai::h2::layout`). A point is named at `+0`.
    pub const SCRIPTING_DATA: (u32, u32) = (0x1d8, 0x80);
    pub const POINT_SETS: (u32, u32) = (0x00, 0x30);
    pub const POINTS: (u32, u32) = (0x20, 0x3c);
    pub const POINT_POSITION: u32 = 0x20;
}

pub const GUEST_CALLS: &[u32] = &[
    points::AI_SQUAD_PLACE.base,
    points::AI_SET_TEAM.base,
    points::AI_SET_ORDERS.base,
    points::AI_ERASE.base,
    points::SCORE_ADD.base,
    points::PLAYER_ENTITY_DIRTY.base,
    points::GAME_END.base,
    points::AI_LINE_OF_SIGHT.base,
    points::SIM_COLLISION_QUERY.base,
    AI_SEE_OBJECT,
];

/// The engine's "AI encounter sees an object" routine (`0x273d30`,
/// `eax` the squad, one stack argument the object): what the HaloScript
/// evaluator `HS_AI_SEE_OBJECT` (`0x2a53b0`, `ai_magically_see_object`)
/// calls once it has read its script arguments. The evaluator takes its
/// arguments from a script thread, so this routine is called as the Halo 1
/// runtime does (`h1_ai_control::awareness`).
pub const AI_SEE_OBJECT: u32 = 0x0027_3d30;
/// Player: the current unit's object datum (`+0x2c`), `u32::MAX` between
/// lives (docs/retail/live-gamestate.md, section 4).
const PLAYER_UNIT: u32 = 0x2c;

/// The kit's squad and zone names (`crates/tools/firefight-kit/src/ai.rs`
/// and `nav.rs`): `ff_slot_00` to `ff_slot_15`, drop zones `ff_drop_00`
/// up, and one zone per base, `ff_base_00` (the home base) and
/// `ff_base_01`.
const SLOT_PREFIX: &str = "ff_slot_";
const ZONE_PREFIX: &str = "ff_drop_";
const BASE_PREFIX: &str = "ff_base_";
/// The orders a kit authors for `Hunt`: `ff_hunt_NN` sends a squad at
/// base NN.
pub const HUNT_PREFIX: &str = "ff_hunt_";
/// The orders a kit authors for an allied squad: `ff_hold_NN` keeps it at
/// base NN.
pub const HOLD_PREFIX: &str = "ff_hold_";
/// The kit's parked drop ships, one object name `ff_ship_<kind>` each, and a
/// zone's flight path, the point set `ff_path_NN` for `ff_drop_NN`, with the
/// points `run_in`, `run_out` and a `hover_<kind>` for each kind it is
/// cleared for (`crates/tools/firefight-kit/src/ship.rs`).
const SHIP_PREFIX: &str = "ff_ship_";
const PATH_PREFIX: &str = "ff_path_";
/// The kit's drop pods (`crates/tools/firefight-kit/src/sky.rs`): parked
/// vehicles `ff_pod_NN` for squads and `ff_ppod_NN` for players, a zone's
/// fall, the point set `ff_fall_NN` for `ff_drop_NN`, and a starting
/// location's, `ff_pfall_NN` for start NN, with the points `top` and
/// `ground`.
const POD_PREFIX: &str = "ff_pod_";
const FLOOD_POD_PREFIX: &str = "ff_fpod_";
const PLAYER_POD_PREFIX: &str = "ff_ppod_";
const FALL_PREFIX: &str = "ff_fall_";
const PLAYER_FALL_PREFIX: &str = "ff_pfall_";

/// A pod's way down: where it starts and where it lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PodFall {
    pub top: [f32; 3],
    pub ground: [f32; 3],
}

/// The name of the order that hunts at `base`.
pub fn hunt_order_name(base: u8) -> String {
    format!("{HUNT_PREFIX}{base:02}")
}
/// The name of the order that holds `base`.
pub fn hold_order_name(base: u8) -> String {
    format!("{HOLD_PREFIX}{base:02}")
}
/// The kit's record of the classes it built: a squad `ff_class_<name>`
/// per character palette row, whose character is that row
/// (`firefight-kit`, `ai::class_squads`). The Elite is row 0 and each
/// transplanted class follows in the order the kit kept them.
const CLASS_PREFIX: &str = "ff_class_";

/// One kit zone as the scenario holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct KitZone {
    /// The scenario zone index.
    pub index: u16,
    /// Its first area's mean: where the director measures from.
    pub point: [f32; 3],
    /// Its firing positions and their reference frames: where a squad
    /// placed into the zone starts.
    pub starts: Vec<([f32; 3], u16)>,
    /// The roles the kit gave the zone (`::firefight::roles`); none for a
    /// base zone.
    pub roles: u8,
}

/// The kit on the loaded map, read from the scenario's AI blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct KitLayout {
    /// Each slot's scenario squad index.
    pub squads: [Option<u16>; SQUAD_SLOTS],
    /// The drop zones, `ff_drop_NN`, in scenario order.
    pub zones: Vec<KitZone>,
    /// The base zones by base, `ff_base_00` first: the run of base
    /// ordinals from 0 the scenario holds.
    pub bases: Vec<KitZone>,
    /// Rows in the character palette.
    pub characters: u16,
    /// The classes the kit built and each one's palette row, from its
    /// `ff_class_` squads in scenario order. A row outside the palette
    /// is not a class; a name recorded twice keeps its first row.
    pub classes: Vec<(String, u16)>,
    /// Each recorded class's faction by its palette row: the team the kit
    /// wrote on its `ff_class_` squad, as [`Faction::team`]. A class
    /// record on any other team is no class (its faction is not known, and
    /// none is assumed).
    pub factions: std::collections::BTreeMap<u16, Faction>,
    /// The team of the first slot's squad.
    pub team: u8,
    /// Each base's hunt order, `ff_hunt_NN`, by base: the scenario
    /// order index, none where the scenario has no order of that name.
    pub hunt_orders: Vec<Option<u16>>,
    /// Each base's hold order, `ff_hold_NN`, the same way.
    pub hold_orders: Vec<Option<u16>>,
    /// The parked drop ships, `ff_ship_<kind>`, by [`ShipKind::index`]: each
    /// one's index among the scenario's vehicle placements. None for a kind
    /// the kit does not carry.
    pub ships: [Option<i16>; ShipKind::ALL.len()],
    /// Each drop zone's flight path, by position in `zones`: none for a
    /// zone with no `ff_path_NN` point set, or one missing a point.
    pub paths: Vec<Option<ShipPath>>,
    /// The parked squad pods, `ff_pod_NN` in order: each one's index among
    /// the scenario's vehicle placements. Empty on a kit with no pod.
    pub pods: Vec<i16>,
    /// The parked Flood squad pods, `ff_fpod_NN`, the same way: the Flood
    /// squads fall in these, the others in `pods`.
    pub flood_pods: Vec<i16>,
    /// The parked player pods, `ff_ppod_NN`, the same way.
    pub player_pods: Vec<i16>,
    /// Each drop zone's fall, by position in `zones`: none for a zone with
    /// no `ff_fall_NN` point set, or one missing a point.
    pub falls: Vec<Option<PodFall>>,
    /// The starting locations under open sky: each one's number (its index
    /// among the scenario's starting locations) and its fall, in number
    /// order.
    pub player_falls: Vec<(u16, PodFall)>,
}

impl KitLayout {
    /// What the host runtime needs of it.
    pub fn kit(&self) -> Kit {
        Kit {
            zones: self.zones.iter().map(|z| z.point).collect(),
            bases: self.bases.iter().map(|z| z.point).collect(),
            classes: self.classes.iter().cloned().collect(),
            team: self.team,
            pod_classes: self
                .classes
                .iter()
                .filter(|(_, character)| {
                    self.factions
                        .get(character)
                        .is_some_and(|f| *f != Faction::Covenant)
                })
                .map(|(name, _)| name.clone())
                .collect(),
            flood_classes: self
                .classes
                .iter()
                .filter(|(_, character)| self.factions.get(character) == Some(&Faction::Flood))
                .map(|(name, _)| name.clone())
                .collect(),
        }
    }
}

impl KitLayout {
    /// The team a squad of palette row `character` is placed on, when the
    /// host picked `host_team` for the actors no player holds: a Covenant
    /// class takes the host's pick (the kit's slot team, 3 unless a player
    /// holds it), every other faction its own team ([`Faction::team`]). A
    /// row the kit recorded no class for is an error, not the host's team.
    pub fn placement_team(&self, character: u16, host_team: u8) -> anyhow::Result<u8> {
        match self.factions.get(&character) {
            Some(Faction::Covenant) => Ok(host_team),
            Some(faction) => Ok(faction.team()),
            None => anyhow::bail!("palette row {character} has no class record in the kit"),
        }
    }
}

/// The character property blocks an actor's update reads with no check
/// that its character has a row, by name and offset in the `char` tag
/// (`crates/formats/tag-defs-data/defs/char.txt`). The engine takes the first
/// row up the `parent` chain (`0x1e4a50`: the block's count at the
/// offset, then the parent datum at `+8`) and returns null when no tag in
/// the chain has one; `0x1f90f0` reads the movement row's `+4` at
/// `0x1f911a` on the actor's first update, so a character without one
/// faults there (docs/formats/firefight/firefight.md, "The kit").
pub const UNCHECKED_ROWS: &[(&str, u32)] = &[("movement", 0x5c)];

/// A `char` definition's parent reference datum (the tag reference at
/// `+4`, its datum at `+8`).
const CHAR_PARENT: u32 = 0x08;

/// Whether palette row `row`'s character can drive an actor: its palette
/// entry names a loaded `char` tag, and that tag or one of its parents
/// has a row of each of [`UNCHECKED_ROWS`]. The error names the row, the
/// tag datum and the missing properties, so a class whose character would
/// fault on its first update is refused before any actor is placed.
pub fn character_ready(m: &dyn GuestMemory, row: u16) -> anyhow::Result<()> {
    let fault = |e: MemFault| anyhow::anyhow!("reading palette row {row}'s character faulted at {:#010x}", e.addr);
    let u32_at = |at: u32| m.u32(at).map_err(fault);
    let scnr = u32_at(points::SCENARIO.base)?;
    let entry = *block(m, scnr, scenario::CHARACTER_PALETTE)
        .map_err(fault)?
        .get(usize::from(row))
        .ok_or_else(|| anyhow::anyhow!("character {row} is outside the map's palette"))?;
    let character = u32_at(entry + 4)?;
    anyhow::ensure!(
        character != u32::MAX,
        "palette row {row} names no character, so the engine would place an actor with none"
    );
    let table = u32_at(guest_layout::global::TAG_ENTRIES.base)?;
    let mut missing: Vec<&str> = UNCHECKED_ROWS.iter().map(|(name, _)| *name).collect();
    let mut datum = character;
    // A parent chain longer than this is a loop, not a character.
    for _ in 0..16 {
        if datum == u32::MAX || missing.is_empty() {
            break;
        }
        let definition = u32_at(table.wrapping_add((datum & 0xffff) * 16 + 8))?;
        anyhow::ensure!(
            definition != 0,
            "palette row {row}'s character {character:#010x} (or its parent {datum:#010x}) is not loaded"
        );
        for &(name, offset) in UNCHECKED_ROWS {
            if u32_at(definition + offset)? > 0 {
                missing.retain(|n| *n != name);
            }
        }
        datum = u32_at(definition + CHAR_PARENT)?;
    }
    anyhow::ensure!(
        missing.is_empty(),
        "palette row {row}'s character {character:#010x} and its parents have no {} row, which the engine reads unchecked on an actor's first update (0x1f911a), so the class is not placed",
        missing.join(", ")
    );
    Ok(())
}

/// Test fixture for [`character_ready`]: `rows` palette entries at
/// `palette`, row `i` naming the loaded `char` tag `0xe000_0000 | i`,
/// whose definition is at [`FAKE_CHARACTERS`] `+ 0x100 * i`, has no
/// parent and has one row of each of [`UNCHECKED_ROWS`].
#[cfg(test)]
pub fn fake_characters(m: &mut guest_layout::testing::FakeGuest, palette: u32, rows: u32) {
    m.put_u32(guest_layout::global::TAG_ENTRIES.base, FAKE_TAGS);
    for i in 0..rows {
        let definition = FAKE_CHARACTERS + 0x100 * i;
        m.put_u32(palette + 8 * i, u32::from_le_bytes(*b"char"))
            .put_u32(palette + 8 * i + 4, 0xe000_0000 | i)
            .put_u32(FAKE_TAGS + 16 * i + 8, definition)
            .map(definition, 0xec)
            .put_u32(definition + CHAR_PARENT, u32::MAX);
        for &(_, offset) in UNCHECKED_ROWS {
            m.put_u32(definition + offset, 1).put_u32(definition + offset + 4, definition + 0xf0);
        }
    }
}
#[cfg(test)]
pub const FAKE_TAGS: u32 = 0xa_0000;
#[cfg(test)]
pub const FAKE_CHARACTERS: u32 = 0xb_0000;

/// A block's elements: `(address, count)`.
pub fn block(m: &dyn GuestMemory, owner: u32, (field, size): (u32, u32)) -> Result<Vec<u32>, MemFault> {
    let count = m.u32(owner + field)?;
    let at = m.u32(owner + field + 4)?;
    if at == 0 {
        return Ok(Vec::new());
    }
    // Tag blocks hold at most 32767 elements; more is not a block.
    Ok((0..count.min(0x7fff))
        .map(|i| at.wrapping_add(i.wrapping_mul(size)))
        .collect())
}

fn name(m: &dyn GuestMemory, at: u32) -> Result<String, MemFault> {
    let bytes = m.bytes(at + scenario::NAME, scenario::NAME_LEN)?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// The numbered suffix of a kit name, as in `ff_slot_07`.
fn ordinal(name: &str, prefix: &str) -> Option<usize> {
    let digits = name.strip_prefix(prefix)?;
    if digits.len() != 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The kit, or none on a map whose scenario has no `ff_slot_` squad. The
/// `firefight_kit_vN` string ID the builder interns is not checked: the
/// game has no reader for the loaded map's string IDs. A base zone's point
/// is its first area's mean, as a drop zone's is.
pub fn read_kit(m: &dyn GuestMemory) -> Result<Option<KitLayout>, MemFault> {
    let scnr = m.u32(points::SCENARIO.base)?;
    if scnr == 0 {
        return Ok(None);
    }
    let characters = m
        .u32(scnr + scenario::CHARACTER_PALETTE.0)?
        .min(u16::MAX.into()) as u16;
    let mut squads = [None; SQUAD_SLOTS];
    let mut team = None;
    let mut classes: Vec<(String, u16)> = Vec::new();
    let mut factions = std::collections::BTreeMap::new();
    for (index, at) in block(m, scnr, scenario::SQUADS)?.into_iter().enumerate() {
        let squad_name = name(m, at)?;
        if let Some(class) = squad_name.strip_prefix(CLASS_PREFIX) {
            let row = m.u16(at + scenario::SQUAD_CHARACTER)?;
            // The record squad's team is the class's faction's team.
            let faction = Faction::from_team(m.u16(at + scenario::SQUAD_TEAM)? as u8);
            if let Some(faction) = faction
                && !class.is_empty()
                && row < characters
                && !classes.iter().any(|(known, _)| known == class)
            {
                classes.push((class.to_string(), row));
                factions.insert(row, faction);
            }
            continue;
        }
        let Some(slot) = ordinal(&squad_name, SLOT_PREFIX).filter(|&s| s < SQUAD_SLOTS) else {
            continue;
        };
        squads[slot] = Some(index as u16);
        if slot == 0 || team.is_none() {
            team = Some(m.u16(at + scenario::SQUAD_TEAM)? as u8);
        }
    }
    let Some(team) = team else {
        return Ok(None);
    };
    let mut zones = Vec::new();
    // Each drop zone's number, `NN` of `ff_drop_NN`, in `zones` order.
    let mut numbers: Vec<usize> = Vec::new();
    let mut bases = std::collections::BTreeMap::new();
    for (index, at) in block(m, scnr, scenario::ZONES)?.into_iter().enumerate() {
        let zone_name = name(m, at)?;
        let base = ordinal(&zone_name, BASE_PREFIX);
        if ordinal(&zone_name, ZONE_PREFIX).is_none() && base.is_none() {
            continue;
        }
        let Some(&area) = block(m, at, scenario::ZONE_AREAS)?.first() else {
            continue;
        };
        let starts = block(m, at, scenario::ZONE_FIRING_POSITIONS)?
            .into_iter()
            .map(|fp| {
                Ok((
                    m.vec3(fp + scenario::FIRING_POSITION)?,
                    m.u16(fp + scenario::FIRING_REFERENCE_FRAME)?,
                ))
            })
            .collect::<Result<_, MemFault>>()?;
        let zone = KitZone {
            index: index as u16,
            point: m.vec3(area + scenario::AREA_MEAN)?,
            starts,
            roles: ::firefight::roles::unpack(m.u32(at + scenario::ZONE_FLAGS)?),
        };
        match base {
            Some(n) => {
                bases.entry(n).or_insert(zone);
            }
            None => {
                numbers.push(ordinal(&zone_name, ZONE_PREFIX).unwrap_or(usize::MAX));
                zones.push(zone);
            }
        }
    }
    let bases = bases
        .into_iter()
        .enumerate()
        .take_while(|(i, (n, _))| i == n)
        .map(|(_, (_, zone))| zone)
        .collect();
    let mut hunt_orders: Vec<Option<u16>> = Vec::new();
    let mut hold_orders: Vec<Option<u16>> = Vec::new();
    for (index, at) in block(m, scnr, scenario::ORDERS)?.into_iter().enumerate() {
        let order = name(m, at)?;
        let (orders, base) = match ordinal(&order, HUNT_PREFIX) {
            Some(base) => (&mut hunt_orders, base),
            None => match ordinal(&order, HOLD_PREFIX) {
                Some(base) => (&mut hold_orders, base),
                None => continue,
            },
        };
        if orders.len() <= base {
            orders.resize(base + 1, None);
        }
        orders[base].get_or_insert(index as u16);
    }
    let ships = read_ships(m, scnr)?;
    let found = read_paths(m, scnr)?;
    let paths = numbers.iter().map(|n| found.get(n).copied()).collect();
    let pods = read_pool(m, scnr, POD_PREFIX)?;
    let player_pods = read_pool(m, scnr, PLAYER_POD_PREFIX)?;
    let flood_pods = read_pool(m, scnr, FLOOD_POD_PREFIX)?;
    let zone_falls = read_falls(m, scnr, FALL_PREFIX)?;
    let falls = numbers.iter().map(|n| zone_falls.get(n).copied()).collect();
    let player_falls = read_falls(m, scnr, PLAYER_FALL_PREFIX)?
        .into_iter()
        .filter_map(|(n, fall)| Some((u16::try_from(n).ok()?, fall)))
        .collect();
    Ok(Some(KitLayout {
        squads,
        zones,
        bases,
        characters,
        classes,
        factions,
        team,
        hunt_orders,
        hold_orders,
        ships,
        paths,
        pods,
        flood_pods,
        player_pods,
        falls,
        player_falls,
    }))
}

/// `ff_ship_<kind>`: the vehicle placement each object name points at.
fn read_ships(m: &dyn GuestMemory, scnr: u32) -> Result<[Option<i16>; ShipKind::ALL.len()], MemFault> {
    let mut found = [None; ShipKind::ALL.len()];
    for at in block(m, scnr, scenario::OBJECT_NAMES)? {
        let text = name(m, at)?;
        let Some(kind) = text
            .strip_prefix(SHIP_PREFIX)
            .and_then(|k| ShipKind::ALL.into_iter().find(|kind| kind.name() == k))
        else {
            continue;
        };
        if m.u16(at + scenario::OBJECT_NAME_TYPE)? == scenario::OBJECT_TYPE_VEHICLE {
            found[kind.index()].get_or_insert(m.u16(at + scenario::OBJECT_NAME_PLACEMENT)? as i16);
        }
    }
    Ok(found)
}

/// The scenario's `ff_path_NN` point sets by zone number: each with its
/// `run_in`, `hover` and `run_out` points. The first set of a number wins.
fn read_paths(
    m: &dyn GuestMemory,
    scnr: u32,
) -> Result<std::collections::BTreeMap<usize, ShipPath>, MemFault> {
    let mut found = std::collections::BTreeMap::new();
    for data in block(m, scnr, scenario::SCRIPTING_DATA)? {
        for set in block(m, data, scenario::POINT_SETS)? {
            let Some(number) = ordinal(&name(m, set)?, PATH_PREFIX) else {
                continue;
            };
            let mut run_in = None;
            let mut run_out = None;
            let mut hovers = [None; ShipKind::ALL.len()];
            for point in block(m, set, scenario::POINTS)? {
                let at = m.vec3(point + scenario::POINT_POSITION)?;
                let text = name(m, point)?;
                match text.as_str() {
                    "run_in" => {
                        run_in.get_or_insert(at);
                    }
                    "run_out" => {
                        run_out.get_or_insert(at);
                    }
                    _ => {
                        if let Some(kind) = text
                            .strip_prefix("hover_")
                            .and_then(|k| ShipKind::ALL.into_iter().find(|kind| kind.name() == k))
                        {
                            hovers[kind.index()].get_or_insert(at);
                        }
                    }
                }
            }
            if let (Some(run_in), Some(run_out)) = (run_in, run_out)
                && hovers.iter().any(Option::is_some)
            {
                found.entry(number).or_insert(ShipPath { run_in, hovers, run_out });
            }
        }
    }
    Ok(found)
}

/// The vehicle placements of the objects named `prefix`NN, in NN order.
fn read_pool(m: &dyn GuestMemory, scnr: u32, prefix: &str) -> Result<Vec<i16>, MemFault> {
    let mut found = std::collections::BTreeMap::new();
    for at in block(m, scnr, scenario::OBJECT_NAMES)? {
        if let Some(n) = ordinal(&name(m, at)?, prefix)
            && m.u16(at + scenario::OBJECT_NAME_TYPE)? == scenario::OBJECT_TYPE_VEHICLE
        {
            found
                .entry(n)
                .or_insert(m.u16(at + scenario::OBJECT_NAME_PLACEMENT)? as i16);
        }
    }
    Ok(found.into_values().collect())
}

/// The scenario's `prefix`NN point sets by number: each with its `top` and
/// `ground` points. The first set of a number wins.
fn read_falls(
    m: &dyn GuestMemory,
    scnr: u32,
    prefix: &str,
) -> Result<std::collections::BTreeMap<usize, PodFall>, MemFault> {
    let mut found = std::collections::BTreeMap::new();
    for data in block(m, scnr, scenario::SCRIPTING_DATA)? {
        for set in block(m, data, scenario::POINT_SETS)? {
            let Some(number) = ordinal(&name(m, set)?, prefix) else {
                continue;
            };
            let mut points: [Option<[f32; 3]>; 2] = [None; 2];
            for point in block(m, set, scenario::POINTS)? {
                let at = m.vec3(point + scenario::POINT_POSITION)?;
                match name(m, point)?.as_str() {
                    "top" => points[0].get_or_insert(at),
                    "ground" => points[1].get_or_insert(at),
                    _ => continue,
                };
            }
            if let [Some(top), Some(ground)] = points {
                found.entry(number).or_insert(PodFall { top, ground });
            }
        }
    }
    Ok(found)
}

/// The active structure's tag (`[0x4e0348]`) and its world box at `+0x1ec`,
/// `x0 y0 z0 x1 y1 z1`: the box Havok's world is built from
/// (docs/apps/studio/notes/2026-12-14-incursion-scenario.md).
const ACTIVE_STRUCTURE: u32 = 0x004e_0348;
const STRUCTURE_WORLD_BOX: u32 = 0x1ec;

/// The play volume: the loaded structure's world box, its least and
/// greatest corner. None with no structure loaded, or for a box that is
/// not finite with a size on every axis.
pub fn world_box(m: &dyn GuestMemory) -> Option<[[f32; 3]; 2]> {
    let sbsp = m.u32(ACTIVE_STRUCTURE).ok().filter(|&at| at != 0)?;
    let least = m.vec3(sbsp + STRUCTURE_WORLD_BOX).ok()?;
    let greatest = m.vec3(sbsp + STRUCTURE_WORLD_BOX + 12).ok()?;
    let sound = (0..3).all(|a| least[a].is_finite() && greatest[a].is_finite() && least[a] < greatest[a]);
    sound.then_some([least, greatest])
}

pub fn guest(e: impl Into<EntryError>) -> anyhow::Error {
    anyhow::anyhow!("{}", e.into())
}

/// One guest call, refused before it is made when it does not fit the
/// callee's signature in [`points`]: a callee that finds its stack
/// argument missing reads and writes the entry's own frame, its return
/// address first.
pub async fn call(cx: &Cx, c: GuestCall) -> anyhow::Result<Regs> {
    check_shape(&c)?;
    cx.call(c).await.map_err(guest)
}

pub fn check_shape(c: &GuestCall) -> anyhow::Result<()> {
    let Some(point) = points::by_base(c.target) else {
        return Ok(());
    };
    match c.shape_error(&point.sig) {
        Some(why) => anyhow::bail!("the call to {} ({:#x}) is refused: {why}", point.name, c.target),
        None => Ok(()),
    }
}

pub fn squad_index(kit: &KitLayout, slot: u8) -> anyhow::Result<u16> {
    kit.squads
        .get(usize::from(slot))
        .copied()
        .flatten()
        .ok_or_else(|| anyhow::anyhow!("the kit reserves no squad for slot {slot}"))
}

/// The AI units in scenario squad `squad`, with or without a replication
/// entity: a local game publishes none.
fn squad_actors(cx: &Cx, squad: u16) -> anyhow::Result<usize> {
    cx.read(|m| {
        let mut n = 0;
        sim_state::visit_ai_units(m, false, |a| n += usize::from(a.squad == squad))
            .map_err(|e| anyhow::anyhow!("the actor pool faulted: {e:?}"))?;
        Ok(n)
    })
}

/// What a placement resolves to in the kit and the map: the scenario
/// squad, the team its actors join and the kit zone. A placement at a
/// point may name no zone ([`::firefight::NO_ZONE`]): its squad then has
/// none, and with it no firing positions and no order's areas.
struct Parts<'a> {
    squad: u16,
    team: u8,
    primary: Option<u16>,
    zone: Option<&'a KitZone>,
}

impl Parts<'_> {
    /// The scenario zone index the squad record takes: none (`0xffff`)
    /// for a squad with no zone.
    fn zone_index(&self) -> u16 {
        self.zone.map_or(u16::MAX, |zone| zone.index)
    }
}

fn placement_parts<'a>(cx: &Cx, kit: &'a KitLayout, p: &Placement) -> anyhow::Result<Parts<'a>> {
    let squad = squad_index(kit, p.slot)?;
    let team = kit.placement_team(p.character, p.team)?;
    let zone = if p.zone == ::firefight::NO_ZONE {
        anyhow::ensure!(p.at.is_some(), "a squad with no zone is placed at a point");
        None
    } else {
        let zone = kit
            .zones
            .get(usize::from(p.zone))
            .ok_or_else(|| anyhow::anyhow!("the kit has no zone {}", p.zone))?;
        anyhow::ensure!(
            !zone.starts.is_empty(),
            "kit zone {} has no firing positions",
            p.zone
        );
        Some(zone)
    };
    anyhow::ensure!(
        p.character < kit.characters,
        "character {} is outside the map's {} palette rows",
        p.character,
        kit.characters
    );
    cx.read(|m| character_ready(m, p.character))?;
    let primary = cx.read(|m| class_weapon(m, kit, p.character))?;
    Ok(Parts { squad, team, primary, zone })
}

// Restore the requested class weapon on every Incursion placement, even
// if the optional sniper did not fit. The same slot can serve both teams.
// The immutable class records sit outside the reusable slot banks.
fn class_weapon(m: &dyn GuestMemory, kit: &KitLayout, row: u16) -> anyhow::Result<Option<u16>> {
    if !kit.classes.iter().any(|(name, r)| {
        matches!((name.as_str(), *r), ("campaign_elite", 2) | ("jackal_sniper", 4))
    }) {
        return Ok(None);
    }
    let (label, _) = kit.classes.iter().find(|(_, r)| *r == row)
        .ok_or_else(|| anyhow::anyhow!("no class for weapon selection in row {row}"))?;
    let expected = format!("{CLASS_PREFIX}{label}");
    let root = m.u32(points::SCENARIO.base).map_err(guest)?;
    for at in block(m, root, scenario::SQUADS).map_err(guest)? {
        if m.u16(at + scenario::SQUAD_CHARACTER).map_err(guest)? != row
            || name(m, at).map_err(guest)? != expected {
            continue;
        }
        let weapon = m.u16(at + scenario::SQUAD_WEAPON).map_err(guest)?;
        let palette = block(m, root, scenario::WEAPON_PALETTE).map_err(guest)?;
        let entry = *palette.get(usize::from(weapon))
            .ok_or_else(|| anyhow::anyhow!("invalid primary weapon {weapon} for {label}"))?;
        anyhow::ensure!(m.u32(entry + 4).map_err(guest)? != u32::MAX,
            "empty primary weapon {weapon} for {label}");
        return Ok(Some(weapon));
    }
    anyhow::bail!("missing primary weapon record {expected}")
}

/// The scenario squad's record.
fn squad_record(m: &dyn GuestMemory, squad: u16) -> Result<u32, MemFault> {
    let scnr = m.u32(points::SCENARIO.base)?;
    block(m, scnr, scenario::SQUADS)?
        .get(usize::from(squad))
        .copied()
        .ok_or(MemFault {
            addr: scnr + scenario::SQUADS.0,
            len: 4,
            write: false,
        })
}

/// Set the squad's character, zone and starts in the scenario, place
/// `p.count` actors through the engine's squad placement as the counted
/// `ai_place` does, then set their team. The squad's start records take
/// `starts` (a position and its reference frame) in turn, and `yaw` as
/// their facing when it is given.
async fn place_at_starts(
    cx: &Cx,
    p: Placement,
    parts: &Parts<'_>,
    starts: &[([f32; 3], u16)],
    yaw: Option<f32>,
) -> anyhow::Result<()> {
    let (squad, team, zone) = (parts.squad, parts.team, parts.zone_index());
    cx.write(|m| {
        let at = squad_record(m, squad)?;
        m.set_u16(at + scenario::SQUAD_CHARACTER, p.character)?;
        if let Some(primary) = parts.primary {
            m.set_u16(at + scenario::SQUAD_WEAPON, primary)?;
        }
        m.set_u16(at + scenario::SQUAD_ZONE, zone)?;
        for (i, start) in block(m, at, scenario::SQUAD_STARTS)?
            .into_iter()
            .enumerate()
        {
            let (position, frame) = starts[i % starts.len()];
            for (k, v) in position.into_iter().enumerate() {
                m.set_f32(start + scenario::START_POSITION + 4 * k as u32, v)?;
            }
            m.set_u16(start + scenario::START_REFERENCE_FRAME, frame)?;
            if let Some(yaw) = yaw {
                m.set_f32(start + scenario::START_FACING, yaw)?;
                m.set_f32(start + scenario::START_FACING + 4, 0.0)?;
            }
        }
        Ok::<_, MemFault>(())
    })
    .map_err(guest)?;
    let none = format!(
        "the engine placed no actor for slot {}: class row {} at zone {}",
        p.slot, p.character, p.zone
    );
    make(cx, squad, p.count, team, none).await
}

/// Places `count` actors of the scenario squad `squad` from its starts and
/// puts them on `team`; the error `none` when the engine placed none.
async fn make(cx: &Cx, squad: u16, count: u16, team: u8, none: String) -> anyhow::Result<()> {
    let before = squad_actors(cx, squad)?;
    // Any start (-1), not forced, spawn flag 1: the arguments the counted
    // evaluator passes at 0x2a5052.
    call(
        cx,
        GuestCall::new(points::AI_SQUAD_PLACE.base)
            .eax(u32::from(count))
            .args([u32::from(squad), u32::MAX, 0, 1]),
    )
    .await?;
    anyhow::ensure!(squad_actors(cx, squad)? > before, "{none}");
    call(
        cx,
        GuestCall::new(points::AI_SET_TEAM.base)
            .eax(u32::from(squad))
            .ebx(u32::from(team)),
    )
    .await?;
    Ok(())
}

/// Place a squad: set the slot squad's character, zone and starts in the
/// scenario, place `count` actors through the engine's squad placement as
/// the counted `ai_place` does, then set their team: the class's faction's
/// ([`KitLayout::placement_team`]). The scenario writes
/// are the same on every machine that applies the entry. The placement's
/// weapon tier is not applied. The kit can supply a class-specific primary. A
/// placement that adds no actor to the squad is an error naming the slot,
/// the class row and the zone, so a wave is never silently empty. The
/// starts are the zone's firing positions; [`place_squad_around`] places a
/// squad around a point.
pub async fn place_squad(cx: &Cx, kit: &KitLayout, p: Placement) -> anyhow::Result<()> {
    let parts = placement_parts(cx, kit, &p)?;
    let zone = parts
        .zone
        .ok_or_else(|| anyhow::anyhow!("a squad with no zone is placed at a point"))?;
    place_at_starts(cx, p, &parts, &zone.starts, None).await
}

/// The flags of a start's ground cast: the structure and the instances the
/// pathfinding data knows (`0x40000`), front sides (`0x800000`). They are
/// the place lookup's (`0x84000d` at `0xdf880`, `0xf1182` and `0x26d18c`)
/// without the objects, so a start's ground is ground the placed actor's
/// own lookup stands on, live ground included
/// (docs/engine/sim-ai/actors-on-live-ground.md).
pub const GROUND_FLAGS: u32 = 0x0084_0005;
/// The most ground casts one placement makes.
pub const GROUND_CASTS: usize = 256;
/// The guest memory a ground cast uses: the start at `+0`, the vector at
/// `+0x10` and the query's `0x5c`-byte record at `+0x20`.
pub const GROUND_SCRATCH: u32 = 0x80;
const GROUND_VECTOR: u32 = 0x10;
const GROUND_RECORD: u32 = 0x20;
/// The record's hit position (`+8`).
const RECORD_POSITION: u32 = 0x08;
/// The record's material word (`+0x24`), none before the cast as the
/// AI's own casts set it.
const RECORD_MATERIAL: u32 = 0x24;

/// The height of the ground under `[x, y]` between `top` and `bottom`:
/// one cast of the collision query (`0x1697c0`) straight down with
/// [`GROUND_FLAGS`]. None when the cast meets nothing. `scratch` is
/// [`GROUND_SCRATCH`] bytes of guest memory the entry owns.
pub async fn ground(cx: &Cx, scratch: u32, [x, y]: [f32; 2], top: f32, bottom: f32) -> anyhow::Result<Option<f32>> {
    let record = scratch + GROUND_RECORD;
    cx.write(|m| {
        for (k, v) in [x, y, top].into_iter().enumerate() {
            m.set_f32(scratch + 4 * k as u32, v)?;
        }
        for (k, v) in [0.0, 0.0, bottom - top].into_iter().enumerate() {
            m.set_f32(scratch + GROUND_VECTOR + 4 * k as u32, v)?;
        }
        for at in (0..0x5c).step_by(4) {
            m.set_u32(record + at, 0)?;
        }
        m.set_u32(record + RECORD_MATERIAL, 0xffff)?;
        Ok::<_, MemFault>(())
    })
    .map_err(guest)?;
    let r = call(
        cx,
        GuestCall::new(points::SIM_COLLISION_QUERY.base).args([
            GROUND_FLAGS,
            scratch,
            scratch + GROUND_VECTOR,
            u32::MAX,
            u32::MAX,
            record,
        ]),
    )
    .await?;
    if r.eax as u8 == 0 {
        return Ok(None);
    }
    let z = cx.read(|m| m.f32(record + RECORD_POSITION + 8)).map_err(guest)?;
    Ok(z.is_finite().then_some(z))
}

/// [`place_squad`] around a point (`firefight::Command::PlaceSquad`'s
/// `at`): the squad's starts are `spot`'s lattice cells in its seeded
/// order, each at the height of the ground under it, live ground included
/// ([`ground`]), in world space, facing `spot`'s yaw when it has one. The
/// zone still becomes the squad's, for its firing positions and orders; a
/// placement that names none ([`::firefight::NO_ZONE`]) leaves the squad
/// with no zone.
///
/// A start's ground is looked for from `GROUND_ABOVE` above the point to
/// `GROUND_BELOW` below it; a cell with none is passed over. The placement
/// is an error, with nothing written and the engine not asked, when the
/// point itself has no ground in that range or when fewer than `count`
/// cells have ground within [`GROUND_CASTS`] casts. The casts read the
/// world this machine holds, so the entry places the same starts on every
/// machine that holds the same ground.
pub async fn place_squad_around(
    cx: &Cx,
    kit: &KitLayout,
    p: Placement,
    spot: ::firefight::Spot,
    scratch: u32,
) -> anyhow::Result<()> {
    let parts = placement_parts(cx, kit, &p)?;
    place_around(cx, parts, p, spot, scratch).await
}

// The opening passenger has no ramp to defend. Keep that exception
// exclusive to its own scenario row, outside the two encounter banks.
fn incursion_marine_zone(squad: u16, zone: u8, count: u16) -> bool {
    if usize::from(squad) == agent::hot::region::OPENING_SLOT {
        return zone == ::firefight::NO_ZONE && count == 1;
    }
    usize::from(zone) < agent::hot::region::FLIGHTS
}

/// A campaign Marine in a private Incursion match joins the local multiplayer
/// team. Ordinary Firefight placement still uses the Human faction's own team.
pub async fn place_incursion_marine(
    cx: &Cx,
    kit: &KitLayout,
    p: Placement,
    spot: ::firefight::Spot,
    scratch: u32,
) -> anyhow::Result<()> {
    let mut parts = placement_parts(cx, kit, &p)?;
    anyhow::ensure!(
        p.team < 8
            && incursion_marine_zone(parts.squad, p.zone, p.count)
            && kit.zones.len() == agent::hot::region::FLIGHTS + agent::hot::region::PATROLS
            && kit.bases.is_empty()
            && kit.factions.get(&p.character) == Some(&Faction::Human)
            && kit
                .classes
                .iter()
                .any(|(name, row)| name == "marine" && *row == p.character),
        "expected the allied Marine in an open Incursion kit"
    );
    parts.team = p.team;
    place_around(cx, parts, p, spot, scratch).await
}

async fn place_around(
    cx: &Cx,
    parts: Parts<'_>,
    p: Placement,
    spot: ::firefight::Spot,
    scratch: u32,
) -> anyhow::Result<()> {
    use ::firefight::spot::{GROUND_ABOVE, GROUND_BELOW, seed};
    spot.check_count(p.count)?;
    let records = cx
        .read(|m| Ok::<_, MemFault>(block(m, squad_record(m, parts.squad)?, scenario::SQUAD_STARTS)?.len()))
        .map_err(guest)?;
    let wanted = usize::from(p.count).max(records);
    let [px, py, pz] = spot.point();
    let (top, bottom) = (pz + GROUND_ABOVE, pz - GROUND_BELOW);
    let cells: Vec<[f32; 2]> = spot.offsets(seed(p.slot, &spot)).take(GROUND_CASTS).collect();
    let mut starts = Vec::with_capacity(wanted);
    for (i, [x, y]) in cells.into_iter().enumerate() {
        match ground(cx, scratch, [x, y], top, bottom).await? {
            Some(z) => starts.push(([x, y, z], u16::MAX)),
            None if i == 0 => anyhow::bail!(
                "no ground within {GROUND_BELOW} world units below [{px}, {py}, {pz}] for slot {}",
                p.slot
            ),
            None => {}
        }
        if starts.len() == wanted {
            break;
        }
    }
    anyhow::ensure!(
        starts.len() >= usize::from(p.count),
        "only {} of the {} actors of slot {} have ground within {} world units of [{px}, {py}, {pz}]",
        starts.len(),
        p.count,
        p.slot,
        spot.radius()
    );
    place_at_starts(cx, p, &parts, &starts, spot.facing()).await
}

/// The unit of every living player, bots included: the players array's
/// listed slots (a slot with a salt) whose current unit is not none.
pub fn player_units(m: &dyn GuestMemory) -> Result<Vec<u32>, MemFault> {
    let mut units = Vec::new();
    for slot in 0..16u8 {
        if player_datum(m, slot)?.is_none() {
            continue;
        }
        let unit = m.u32(player_record(m, slot)? + PLAYER_UNIT)?;
        if unit != u32::MAX {
            units.push(unit);
        }
    }
    Ok(units)
}

/// Make a slot's squad aware of every living player at once
/// ([`AI_SEE_OBJECT`], one call a player).
pub async fn see_players(cx: &Cx, squad: u16) -> anyhow::Result<()> {
    let units = cx.read(|m| player_units(m)).map_err(guest)?;
    for unit in units {
        call(cx, GuestCall::new(AI_SEE_OBJECT).eax(u32::from(squad)).args([unit])).await?;
    }
    Ok(())
}

/// Send a slot's squad at base `base` (0 the home base) through the kit's
/// hunt order for it, `ff_hunt_NN`, then make it aware of every living
/// player ([`see_players`]), so it goes for them as it is placed and again
/// each time it is ordered. A kit without that order is an error naming
/// it: no other order stands in. A kit with no base at all (the open kit)
/// authors no order, so its squads are made aware of the players and
/// given none.
pub async fn hunt(cx: &Cx, kit: &KitLayout, slot: u8, base: u8) -> anyhow::Result<()> {
    let squad = squad_index(kit, slot)?;
    let order = kit.hunt_orders.get(usize::from(base)).copied().flatten();
    let Some(order) = order else {
        anyhow::ensure!(kit.bases.is_empty(), "the kit has no {} order", hunt_order_name(base));
        return see_players(cx, squad).await;
    };
    call(
        cx,
        GuestCall::new(points::AI_SET_ORDERS.base)
            .eax(u32::from(squad))
            .ecx(u32::from(order)),
    )
    .await?;
    see_players(cx, squad).await
}

/// Make a slot's squad an ally: its actors join the engine team `team`
/// (the player team it serves), then are given the kit's hold order for
/// `base`, `ff_hold_NN`, in place of any hunt. A kit without that order is
/// an error naming it: no other order stands in.
pub async fn ally(cx: &Cx, kit: &KitLayout, slot: u8, team: u8, base: u8) -> anyhow::Result<()> {
    let squad = squad_index(kit, slot)?;
    let order = kit
        .hold_orders
        .get(usize::from(base))
        .copied()
        .flatten()
        .ok_or_else(|| anyhow::anyhow!("the kit has no {} order", hold_order_name(base)))?;
    call(
        cx,
        GuestCall::new(points::AI_SET_TEAM.base)
            .eax(u32::from(squad))
            .ebx(u32::from(team)),
    )
    .await?;
    call(
        cx,
        GuestCall::new(points::AI_SET_ORDERS.base)
            .eax(u32::from(squad))
            .ecx(u32::from(order)),
    )
    .await?;
    Ok(())
}

/// Remove a slot's squad: its actors, their units and what it placed.
pub async fn erase_squad(cx: &Cx, kit: &KitLayout, slot: u8) -> anyhow::Result<()> {
    erase(cx, squad_index(kit, slot)?).await
}

/// Remove the scenario squad `squad`: its actors, their units and what it
/// placed.
pub async fn erase(cx: &Cx, squad: u16) -> anyhow::Result<()> {
    call(
        cx,
        GuestCall::new(points::AI_ERASE.base).args([u32::from(squad)]),
    )
    .await?;
    Ok(())
}

/// Give the scenario squad `squad` the scenario order `order`.
pub async fn give_order(cx: &Cx, squad: u16, order: u16) -> anyhow::Result<()> {
    call(
        cx,
        GuestCall::new(points::AI_SET_ORDERS.base)
            .eax(u32::from(squad))
            .ecx(u32::from(order)),
    )
    .await?;
    Ok(())
}

/// The names of the scenario's squads and of its orders, in its own order,
/// and whether each squad has a starting location. None on a map with no
/// scenario.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encounters {
    pub squads: Vec<(String, bool)>,
    pub orders: Vec<String>,
}

pub fn read_encounters(m: &dyn GuestMemory) -> Result<Encounters, MemFault> {
    let scnr = m.u32(points::SCENARIO.base)?;
    if scnr == 0 {
        return Ok(Encounters::default());
    }
    let mut out = Encounters::default();
    for at in block(m, scnr, scenario::SQUADS)? {
        out.squads.push((name(m, at)?, !block(m, at, scenario::SQUAD_STARTS)?.is_empty()));
    }
    for at in block(m, scnr, scenario::ORDERS)? {
        out.orders.push(name(m, at)?);
    }
    Ok(out)
}

/// Whether the scenario has any squad, the kit's or its own.
pub fn has_squads(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let scnr = m.u32(points::SCENARIO.base)?;
    Ok(scnr != 0 && !block(m, scnr, scenario::SQUADS)?.is_empty())
}

/// A scenario squad as the level places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authored {
    /// How many on Normal.
    pub count: u16,
    pub team: u8,
    /// The character palette rows of its members, each once.
    pub characters: Vec<u16>,
}

pub fn authored(m: &dyn GuestMemory, squad: u16) -> Result<Authored, MemFault> {
    let at = squad_record(m, squad)?;
    let own = m.u16(at + scenario::SQUAD_CHARACTER)?;
    let mut characters = Vec::new();
    for start in block(m, at, scenario::SQUAD_STARTS)? {
        let row = m.u16(start + scenario::START_CHARACTER)?;
        let row = if row == u16::MAX { own } else { row };
        if !characters.contains(&row) {
            characters.push(row);
        }
    }
    let count = i16::from_le_bytes(m.u16(at + scenario::SQUAD_COUNT)?.to_le_bytes());
    Ok(Authored {
        count: u16::try_from(count).unwrap_or(0),
        team: m.u16(at + scenario::SQUAD_TEAM)? as u8,
        characters,
    })
}

/// Places the scenario squad `squad` as the level has it: `count` of its
/// own characters at its own starts, on `team`.
pub async fn place_authored(cx: &Cx, squad: u16, count: u16, team: u8) -> anyhow::Result<()> {
    make(cx, squad, count, team, format!("the engine placed no actor of squad {squad}")).await
}

/// The players array's record size and its data pointer
/// (docs/retail/live-gamestate.md, section 4).
const PLAYER_SIZE: u32 = 0x21c;
const PLAYERS_DATA: u32 = 0x44;
/// Player: lives remaining, `i16`, -1 unlimited.
pub const PLAYER_LIVES: u32 = 0x1ac;
/// The player entity's replication bit for lives (`0x15d03d`, `0x24e257`).
pub const LIVES_DIRTY: u32 = 0x20;
/// Game globals: the variant's lives setting (`0x15db37`), the mode byte
/// the engine's game end skips (`0x15b5f9`), and the end latch.
pub const GLOBALS_LIVES: u32 = 0x1b8;
pub const GLOBALS_MODE: u32 = 0x0c;
pub const GLOBALS_MODE_NO_END: u8 = 4;
pub const GLOBALS_ENDED: u32 = 0x1128;
/// Game engine globals: flags (bit `0x20` set after a score or round
/// change, `0x15b911`) and the engine state (1 in progress, 2 over,
/// `0x15b5fe`).
pub const ENGINE_FLAGS: u32 = 0x00;
pub const ENGINE_CHANGED: u32 = 0x20;
pub const ENGINE_STATE: u32 = 0xc04;
pub const ENGINE_OVER: u32 = 2;
/// The update helpers' clamp.
pub const SCORE_MAX: u32 = 30_000;

/// The salted player datum of an absolute player slot, or none.
pub fn player_datum(m: &dyn GuestMemory, slot: u8) -> Result<Option<u32>, MemFault> {
    let players = m.u32(points::PLAYERS.base)?;
    if players == 0 || slot >= 16 {
        return Ok(None);
    }
    let at = m.u32(players + PLAYERS_DATA)? + u32::from(slot) * PLAYER_SIZE;
    let salt = m.u16(at)?;
    Ok((salt != 0).then_some(u32::from(salt) << 16 | u32::from(slot)))
}

/// The player record of an absolute player slot (the rules runtime reads
/// lives there too).
pub fn player_record(m: &dyn GuestMemory, slot: u8) -> Result<u32, MemFault> {
    let players = m.u32(points::PLAYERS.base)?;
    Ok(m.u32(players + PLAYERS_DATA)? + u32::from(slot) * PLAYER_SIZE)
}

/// Add `points` to the player's score through the engine's score entry,
/// which also updates the team score and the statborg's replication. An
/// engine that takes no score (no game engine, a game not in progress, a
/// machine that is not the authority) is an error.
pub async fn credit_score(cx: &Cx, slot: u8, points: u32) -> anyhow::Result<()> {
    anyhow::ensure!(
        points <= SCORE_MAX,
        "{points} points is over the engine's {SCORE_MAX}"
    );
    let datum = cx
        .read(|m| player_datum(m, slot))
        .map_err(guest)?
        .ok_or_else(|| anyhow::anyhow!("no player in slot {slot}"))?;
    let r = call(
        cx,
        GuestCall::new(points::SCORE_ADD.base)
            .eax(points)
            .args([datum]),
    )
    .await?;
    anyhow::ensure!(r.eax as u8 != 0, "the engine took no score for slot {slot}");
    Ok(())
}

/// The engine holds a dead player while the variant's lives setting is
/// positive and the player's lives are 0 (`PLAYER_OUT_OF_LIVES`). Firefight
/// runs with the setting at 1: a death takes the player to 0, and only
/// [`respawn`] lets it back.
pub fn engine_holds_respawns(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let g = m.u32(points::GAME_GLOBALS.base)?;
    Ok(g != 0 && m.i32(g + GLOBALS_LIVES)? > 0)
}

/// Let one held player respawn: one life, marked for replication; the
/// engine spawns the player when its respawn delay runs out and takes the
/// life again at the next death. Refused while the engine does not hold
/// respawns, since it would respawn the player by itself.
pub async fn respawn(cx: &Cx, slot: u8) -> anyhow::Result<()> {
    anyhow::ensure!(
        cx.read(engine_holds_respawns).map_err(guest)?,
        "the variant's lives are unlimited, so the engine respawns players itself"
    );
    let datum = cx
        .read(|m| player_datum(m, slot))
        .map_err(guest)?
        .ok_or_else(|| anyhow::anyhow!("no player in slot {slot}"))?;
    cx.write(|m| {
        let at = player_record(m, slot)?;
        m.set_u16(at + PLAYER_LIVES, 1)
    })
    .map_err(guest)?;
    call(
        cx,
        GuestCall::new(points::PLAYER_ENTITY_DIRTY.base).args([datum, LIVES_DIRTY]),
    )
    .await?;
    Ok(())
}

/// End the game as the engine's round-over path does at its end
/// (`0x15b5f9` to `0x15b624`): the engine state to over, the game end
/// latch through `GAME_END` once, then the engine's changed flag.
/// Refused before the globals exist and in the mode the engine never ends
/// a game from.
pub async fn end_game(cx: &Cx) -> anyhow::Result<()> {
    let (e, latched) = cx
        .read(|m| {
            let g = m.u32(points::GAME_GLOBALS.base)?;
            let e = m.u32(points::GAME_ENGINE.base)?;
            if g == 0 || e == 0 {
                return Ok(None);
            }
            if m.u8(g + GLOBALS_MODE)? == GLOBALS_MODE_NO_END {
                return Ok(Some((e, None)));
            }
            Ok::<_, MemFault>(Some((e, Some(m.u8(g + GLOBALS_ENDED)? != 0))))
        })
        .map_err(guest)?
        .ok_or_else(|| anyhow::anyhow!("no game to end"))?;
    let latched = latched.ok_or_else(|| {
        anyhow::anyhow!(
            "game globals +{GLOBALS_MODE:#x} is {GLOBALS_MODE_NO_END}: the engine does not end games there"
        )
    })?;
    cx.write(|m| m.set_u32(e + ENGINE_STATE, ENGINE_OVER))
        .map_err(guest)?;
    if !latched {
        call(cx, GuestCall::new(points::GAME_END.base)).await?;
    }
    cx.write(|m| {
        let flags = m.u32(e + ENGINE_FLAGS)?;
        m.set_u32(e + ENGINE_FLAGS, flags | ENGINE_CHANGED)
    })
    .map_err(guest)?;
    Ok(())
}

/// Whether the AI's clear-line test passes from `from` to `to`, ignoring
/// the two `ignore` datums (`u32::MAX` for an unused slot). `scratch` is 24 bytes of
/// guest memory the entry owns, for the two points.
pub async fn line_of_sight(
    cx: &Cx,
    scratch: u32,
    from: [f32; 3],
    to: [f32; 3],
    ignore: [u32; 2],
) -> anyhow::Result<bool> {
    cx.write(|m| {
        for (k, v) in from.into_iter().chain(to).enumerate() {
            m.set_f32(scratch + 4 * k as u32, v)?;
        }
        Ok::<_, MemFault>(())
    })
    .map_err(guest)?;
    let r = call(
        cx,
        GuestCall::new(points::AI_LINE_OF_SIGHT.base)
            .esi(scratch)
            .edi(scratch + 12)
            .edx(ignore[0])
            .ecx(ignore[1]),
    )
    .await?;
    Ok(r.eax as u8 != 0)
}

#[cfg(test)]
mod tests;
