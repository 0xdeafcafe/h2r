//! Read-only campaign inventory. All IDs and indices belong to the source disc.
//! See `docs/games/h3/import.md` for the scope of the reader.
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek};

use crate::biped::Fields;
use crate::level_info::{self, LevelInfo};
use crate::tag::Struct;
use crate::{Error, FourCc, H3Map, MapType, Result, Tag, TagId, def, disc};

mod cutscene;
pub use cutscene::{Cutscene, Stand, StandKind, campaign_map, cutscene, cutscene_level};
mod openings;
pub use openings::{mission_opening, playable_mission};
pub mod films;
pub mod played;
pub mod scripts;
pub mod squads;
pub mod transition;

/// A mission in the order given by the disc's campaign manifest.
#[derive(Debug)]
pub struct Entry {
    /// Source campaign ID from the manifest.
    pub campaign_id: u32,
    /// Level stem, source map ID, localized text and picture stem.
    pub info: LevelInfo,
    /// JPEG named by the menu entry. Two missions can share the same picture.
    pub picture: Vec<u8>,
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

// BLF chunks include their 12-byte header in their size. Only cmpn 1.1
// has the fixed table layout below. Zeroes after the last map are padding.
fn manifest(mut bytes: &[u8]) -> Result<(u32, Vec<u32>)> {
    if !bytes.starts_with(b"_blf") {
        return Err(Error::Invalid("missing campaign BLF header".into()));
    }
    let mut result = None;
    while bytes.len() >= 12 {
        let len = word(bytes, 4) as usize;
        if !(12..=bytes.len()).contains(&len) {
            return Err(Error::Invalid(format!("campaign chunk size {len}")));
        }
        let (chunk, rest) = bytes.split_at(len);
        bytes = rest;
        match &chunk[..4] {
            b"cmpn" => {
                if result.is_some() {
                    return Err(Error::Invalid("duplicate cmpn".into()));
                }
                if word(chunk, 8) != 0x0001_0001 || len != 0x1318 {
                    return Err(Error::Unsupported(format!(
                        "cmpn version {:#x}, size {len:#x}",
                        word(chunk, 8)
                    )));
                }
                let mut ids = Vec::new();
                for (i, at) in (0x1214..0x1314).step_by(4).enumerate() {
                    let id = word(chunk, at);
                    if id != 0 {
                        if i != ids.len() || ids.contains(&id) {
                            return Err(Error::Invalid(format!("unexpected cmpn map {id} at slot {i}")));
                        }
                        ids.push(id);
                    }
                }
                if ids.is_empty() {
                    return Err(Error::Invalid("empty cmpn".into()));
                }
                result = Some((word(chunk, 12), ids));
            }
            b"_eof" if bytes.is_empty() => return result.ok_or_else(|| Error::Invalid("missing cmpn".into())),
            b"_eof" => return Err(Error::Invalid("data after campaign EOF".into())),
            _ => {}
        }
    }
    Err(Error::Invalid("missing campaign EOF".into()))
}

/// Join the manifest to type-0 map headers and their menu entries by source
/// map ID. Reject a missing, extra, ambiguous or unreadable source.
pub fn inventory<R: Read + Seek>(mut image: R) -> Result<Vec<Entry>> {
    let (campaign_id, ids) = manifest(&disc::read_file(&mut image, "maps/info/halo3.campaign")?)?;
    let mut entries = BTreeMap::new();
    for source in disc::map_kinds(&mut image)? {
        let stem = source.stem;
        match source.kind {
            Ok(MapType::Campaign) => {}
            Ok(MapType::Other(kind)) => return Err(Error::Unsupported(format!("{stem}.map type {kind}"))),
            Err(e) => return Err(Error::Invalid(format!("{stem}.map header: {e}"))),
            _ => continue,
        }
        let info =
            level_info::read_info(&mut image, &stem).map_err(|e| Error::Invalid(format!("{stem}.mapinfo: {e}")))?;
        let id = info.map_id;
        if info.scenario != stem || !ids.contains(&id) || entries.contains_key(&id) {
            return Err(Error::Invalid(format!(
                "{stem}.mapinfo names {} with unexpected or duplicate id {id}",
                info.scenario
            )));
        }
        let picture = level_info::read_picture(&mut image, &info)
            .map_err(|e| Error::Invalid(format!("{stem} picture {}: {e}", info.picture)))?;
        entries.insert(
            id,
            Entry {
                campaign_id,
                info,
                picture,
            },
        );
    }
    ids.into_iter()
        .map(|id| {
            entries
                .remove(&id)
                .ok_or_else(|| Error::Invalid(format!("no map for campaign entry {id}")))
        })
        .collect()
}

/// One structure in scenario order.
#[derive(Debug)]
pub struct Bsp {
    /// Structure tag in the mission map.
    pub tag: TagId,
    /// Row in the scenario's structure lighting tag.
    pub lightmap_row: usize,
    /// Cluster count.
    pub clusters: u32,
    /// Placed geometry count.
    pub instances: u32,
    /// Pathfinding block count.
    pub pathfinding: u32,
}

/// One zone set in scenario order.
#[derive(Debug)]
pub struct Zone {
    /// Resolved string ID.
    pub name: String,
    /// Bit i selects structure i.
    pub mask: u32,
}

/// Reader coverage of one tag group. A layout doesn't imply successful export.
#[derive(Debug)]
pub struct Coverage {
    /// Occupied tag slots.
    pub count: usize,
    /// Whether the group has a typed definition.
    pub defined: bool,
}

/// A source mission. Keep the typed scenario intact so script operands,
/// device references, names and placements retain their original indices.
#[derive(Debug)]
pub struct Mission {
    /// Full scenario, including starts, profiles, switches, squads and scripts.
    pub scenario: Tag,
    /// Unique globals datum.
    pub globals: TagId,
    /// Structures indexed by zone mask bit.
    pub bsps: Vec<Bsp>,
    /// Unreferenced lighting rows as (row, BSP reference index).
    pub surplus_lighting: Vec<(usize, usize)>,
    /// Zone sets indexed by switch rows.
    pub zones: Vec<Zone>,
    /// All occupied slots by group code, including unplaced tags.
    pub groups: BTreeMap<String, Coverage>,
}

fn fields(s: &Struct) -> Fields<'_> {
    Fields { s, what: "campaign" }
}

fn reference<R: Read + Seek>(map: &H3Map<R>, s: &Struct, field: &str, group: &str) -> Result<TagId> {
    let r = s.tag_ref(field).ok_or_else(|| fields(s).missing(field))?;
    if Some(r.group) != FourCc::new(group) || map.tag_group(r.datum).ok() != Some(r.group) {
        return Err(Error::Invalid(format!("{field} expects {group}, got {r:?}")));
    }
    Ok(r.datum)
}

fn lighting_indices(count: usize, refs: &[i64]) -> Result<(Vec<usize>, Vec<(usize, usize)>)> {
    let mut matched = vec![None; count];
    let mut surplus = Vec::new();
    for (row, &index) in refs.iter().enumerate() {
        let i = usize::try_from(index).map_err(|_| Error::Invalid(format!("lighting row {row} names BSP {index}")))?;
        if let Some(slot) = matched.get_mut(i) {
            if slot.replace(row).is_some() {
                return Err(Error::Invalid(format!("duplicate lighting for BSP {i}")));
            }
        } else {
            surplus.push((row, i));
        }
    }
    let rows = matched
        .into_iter()
        .enumerate()
        .map(|(i, row)| row.ok_or_else(|| Error::Invalid(format!("no lighting for BSP {i}"))))
        .collect::<Result<_>>()?;
    Ok((rows, surplus))
}

// Only the block headers are needed. Check the full spans in tag space
// without decoding every structure's collision, geometry and pathfinding.
fn structure<R: Read + Seek>(map: &mut H3Map<R>, tag: TagId, lightmap_row: usize) -> Result<Bsp> {
    let root = map.read_tag_addr(map.tag(tag)?.vaddr, 0x1bc)?;
    let count = |at, stride: u32| {
        let n = word(&root, at);
        let addr = word(&root, at + 4);
        if n != 0 {
            let end = n.checked_mul(stride).and_then(|len| addr.checked_add(len - 1));
            if map.header().tag_file_offset(addr).is_none()
                || end.and_then(|a| map.header().tag_file_offset(a)).is_none()
            {
                return Err(Error::Invalid(format!("{tag:?} invalid sbsp block at {at:#x}")));
            }
        }
        Ok(n)
    };
    Ok(Bsp {
        tag,
        lightmap_row,
        clusters: count(0xb4, 0xdc)?,
        instances: count(0x1b0, 0x78)?,
        pathfinding: count(0xf0, 0xa0)?,
    })
}

fn index(s: &Struct, name: &str, size: usize, optional: bool) -> Result<()> {
    let i = fields(s).int(name)?;
    if (optional && i == -1) || (0..size as i64).contains(&i) {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{}.{name} index {i} outside {size} rows",
        s.def.name
    )))
}

fn validate_switch(row: &Struct, zones: usize, volumes: usize) -> Result<()> {
    index(row, "begin_zone_set_index", zones, true)?;
    index(row, "commit_zone_set_index", zones, true)?;
    index(row, "trigger_volume_index", volumes, false)
}

fn check_mask(mask: u32, count: usize) -> Result<()> {
    if count > 32 || mask == 0 || mask.checked_shr(count as u32).unwrap_or(0) != 0 {
        return Err(Error::Invalid(format!("zone mask {mask:#x} for {count} BSPs")));
    }
    Ok(())
}

/// Read one inventory entry from the main map of its source set.
pub fn read_mission<R: Read + Seek>(map: &mut H3Map<R>, entry: &Entry) -> Result<Mission> {
    let stem = &entry.info.scenario;
    let path = format!(r"levels\solo\{stem}\{stem}");
    let header = map.header();
    if header.map_type != MapType::Campaign
        || header.name != *stem
        || header.scenario.as_bytes() != &path.as_bytes()[..path.len().min(32)]
    {
        return Err(Error::Invalid(format!(
            "{stem} does not match header for {}",
            header.name
        )));
    }
    let scnr = map.singleton(FourCc::new("scnr").unwrap())?;
    let globals = map.singleton(FourCc::new("matg").unwrap())?;
    let scenario = map.read_typed(scnr)?;
    let s = fields(&scenario.root);
    if map.tag_name(scnr) != Some(&path)
        || s.int("type")? != 0
        || s.u32("map_id")? != entry.info.map_id
        || s.u32("campaign_id")? != entry.campaign_id
    {
        return Err(Error::Invalid(format!(
            "expected {path} for campaign {} map {}",
            entry.campaign_id, entry.info.map_id
        )));
    }

    let structures = s.block("structure_bsps")?;
    let count = structures.len();
    if !(1..=32).contains(&count) {
        return Err(Error::Invalid(format!("{stem} has {count} BSPs")));
    }
    let lighting = reference(map, s.s, "lightmaps", "sLdT")?;
    let lightmaps = map.read_typed(lighting)?;
    let refs = fields(&lightmaps.root)
        .block("lightmap_bsp_s")?
        .iter()
        .map(|r| fields(r).int("bsp_reference_index"))
        .collect::<Result<Vec<_>>>()?;
    let (rows, surplus_lighting) = lighting_indices(count, &refs)?;
    let mut bsps = Vec::new();
    let mut seen = HashSet::new();
    for (i, row) in structures.iter().enumerate() {
        let tag = reference(map, row, "structure_bsp", "sbsp")?;
        if !seen.insert(tag) {
            return Err(Error::Invalid(format!("{stem} repeats structure {tag:?}")));
        }
        bsps.push(structure(map, tag, rows[i])?);
    }
    let mut zones = Vec::new();
    for row in s.block("zone_sets")? {
        let mask = fields(row).u32("runtime_bsp_zone_flags")?;
        check_mask(mask, count)?;
        let id = fields(row).u32("name")?;
        let name = map
            .string_id(id)
            .ok_or_else(|| Error::Invalid(format!("{stem} zone string {id:#x}")))?;
        zones.push(Zone {
            name: name.to_owned(),
            mask,
        });
    }
    let volumes = s.block("trigger_volumes")?.len();
    for row in s.block("zone_set_switch_trigger_volumes")? {
        validate_switch(row, zones.len(), volumes)?;
    }
    for row in s.block("player_starting_locations")? {
        index(row, "bsp_index", count, false)?;
    }
    for row in s.block("player_starting_profile")? {
        for name in ["primary_weapon", "secondary_weapon"] {
            if !fields(row).datum(name)?.is_none() {
                reference(map, row, name, "weap")?;
            }
        }
    }
    let devices = s.block("device_groups")?.len();
    let objects = s.block("object_names")?.len();
    for block in ["machines", "terminals", "controls"] {
        for row in s.block(block)? {
            index(row, "name_index", objects, true)?;
            index(row, "power_group_index", devices, true)?;
            index(row, "position_group_index", devices, true)?;
        }
    }
    for row in s.block("cinematics")? {
        reference(map, row, "cinematic", "cine")?;
    }
    for row in s.block("scripts")? {
        primitives(&scenario.root, row)?;
    }
    let mut groups = BTreeMap::new();
    for tag in map.tags().iter().filter(|t| t.group >= 0) {
        let code = map.groups()[tag.group as usize].code;
        let coverage = groups.entry(code.to_string()).or_insert_with(|| Coverage {
            count: 0,
            defined: def::group(code).is_some(),
        });
        coverage.count += 1;
    }
    Ok(Mission {
        scenario,
        globals,
        bsps,
        surplus_lighting,
        zones,
        groups,
    })
}

/// Named primitive atoms reached through a script's salted root, in authored
/// order. This walks expressions within the script, without executing branches
/// or following calls into other scripts. Unused expression slots are ignored.
pub fn script_atoms<'a>(scenario: &'a Struct, script: &Struct) -> Result<Vec<&'a str>> {
    Ok(primitives(scenario, script)?
        .into_iter()
        .filter_map(|atom| atom.name)
        .collect())
}

fn expression(expressions: &[Struct], id: TagId) -> Result<&Struct> {
    let expr = expressions
        .get(id.index())
        .ok_or_else(|| Error::Invalid(format!("expression {id:?} out of range")))?;
    if id.is_none() || id.salt() != fields(expr).int("salt")? as u16 {
        return Err(Error::Invalid(format!("invalid expression {id:?}")));
    }
    Ok(expr)
}

fn value(expr: &Struct) -> Result<u32> {
    let e = fields(expr);
    Ok(u32::from_be_bytes([
        e.int("value_03_msb")? as u8,
        e.int("value_02_byte")? as u8,
        e.int("value_01_byte")? as u8,
        e.int("value_00_lsb")? as u8,
    ]))
}

struct Atom<'a> {
    name: Option<&'a str>,
    expr: &'a Struct,
}

fn primitives<'a>(scenario: &'a Struct, script: &Struct) -> Result<Vec<Atom<'a>>> {
    let s = fields(scenario);
    let expressions = s.block("script_expressions")?;
    let strings = &scenario
        .data("script_strings")
        .ok_or_else(|| s.missing("script_strings"))?
        .data;
    let root = TagId(fields(script).u32("root_expression")?);
    let mut pending = vec![root];
    let mut visited = HashSet::new();
    let mut atoms = Vec::new();
    while let Some(id) = pending.pop() {
        let expr = expression(expressions, id)?;
        let e = fields(expr);
        if !visited.insert(id) {
            return Err(Error::Invalid(format!("repeated expression {id:?} in root {root:?}")));
        }
        let next = TagId(e.u32("next_expression")?);
        if !next.is_none() {
            pending.push(next);
        }
        if e.u32("flags")? & 1 == 0 {
            // A non-primitive's value is a child datum, visited before its sibling.
            pending.push(TagId(value(expr)?));
            continue;
        }
        // Function names must resolve. A literal can instead carry a source
        // position outside the compiled strings.
        let at = e.u32("string_address")? as usize;
        let text = strings.get(at..).and_then(|tail| {
            let end = tail.iter().position(|&b| b == 0)?;
            std::str::from_utf8(&tail[..end]).ok().filter(|t| !t.is_empty())
        });
        if text.is_none() && e.int("value_type")? == 2 {
            return Err(Error::Invalid(format!("function name at {at:#x} in expression {id:?}")));
        }
        atoms.push(Atom { name: text, expr });
    }
    Ok(atoms)
}

/// A zone member with both sides of the source lighting association.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneMember {
    /// Scenario BSP index, also the bit in the selected zone mask.
    pub bsp_index: usize,
    /// Source `sbsp` datum.
    pub bsp: TagId,
    /// Source `sLdT` datum.
    pub lighting: TagId,
    /// Row within that lighting tag.
    pub lightmap_row: usize,
}

impl Mission {
    /// All structures active in the named zone, in source BSP order.
    pub fn zone_members(&self, zone_index: usize) -> Result<Vec<ZoneMember>> {
        let zone = self
            .zones
            .get(zone_index)
            .ok_or_else(|| Error::Invalid(format!("no zone {zone_index}")))?;
        check_mask(zone.mask, self.bsps.len())?;
        let lighting = fields(&self.scenario.root).datum("lightmaps")?;
        Ok(self
            .bsps
            .iter()
            .enumerate()
            .filter(|(i, _)| zone.mask & (1u32 << i) != 0)
            .map(|(bsp_index, b)| ZoneMember {
                bsp_index,
                bsp: b.tag,
                lighting,
                lightmap_row: b.lightmap_row,
            })
            .collect())
    }
}

/// One player slot's scenario start or scripted teleport destination.
#[derive(Debug)]
pub struct PlayerStart {
    /// Original campaign player type, including scenarios with four type-0 starts.
    pub player_type: u16,
    /// Source BSP containing this start.
    pub bsp_index: usize,
    /// Index in the scenario's cutscene flags, or [`Self::NO_FLAG`] for a raw start.
    pub flag_index: usize,
    /// Authored start point in world units.
    pub position: [f32; 3],
    /// Authored yaw and pitch in radians, before scripted changes.
    pub facing: [f32; 2],
}

impl PlayerStart {
    /// A scenario start with no scripted teleport.
    pub const NO_FLAG: usize = usize::MAX;
}

/// The playable insertion, resolved against the source scenario.
#[derive(Debug)]
pub struct Opening {
    /// Zone set requested by the insertion script or selected by the initial cinematic.
    pub zone_index: usize,
    /// All BSP and lightmap pairs selected by the zone mask.
    pub members: Vec<ZoneMember>,
    /// Starts in script player order, with the solo Chief first.
    pub starts: [PlayerStart; 4],
    /// Starting profile given to the Chief in solo play.
    pub solo_profile: usize,
    /// Starting profile given to the Chief in cooperative play.
    pub coop_profile: usize,
    /// Scripted pitch in degrees, zero when there is no setter. This is
    /// separate from the authored angles in radians on each start.
    pub script_pitch: i16,
}

// Match a typed operand to its call in the known Sierra insertion. Literal
// short indices occupy the high half-word. A variable stores a full index.
fn operand<'a>(atoms: &[Atom<'a>], call: &str, player: Option<&str>, name: &str, kind: &str) -> Result<&'a Struct> {
    let last = if player.is_some() { 2 } else { 1 };
    let mut matches = atoms.windows(last + 1).filter(|args| {
        args[0].name == Some(call)
            && args[0].expr.enum_name("value_type") == Some("function_name")
            && player.is_none_or(|p| {
                args[1].name == Some(p) && args[1].expr.enum_name("value_type") == Some("function_name")
            })
            && args[last].name == Some(name)
            && args[last].expr.enum_name("value_type") == Some(kind)
    });
    match (matches.next(), matches.next()) {
        (Some(args), None) => Ok(args[last].expr),
        _ => Err(Error::Invalid(format!(
            "expected one {call} operand {name} of type {kind}"
        ))),
    }
}

fn short_operand(expr: &Struct) -> Result<i16> {
    if fields(expr).u32("flags")? & 7 != 1 {
        return Err(Error::Invalid("expected a literal script operand".into()));
    }
    Ok((value(expr)? >> 16) as i16)
}

fn components<const N: usize>(s: &Struct, name: &str) -> Result<[f32; N]> {
    s.floats(name)
        .filter(|v| v.iter().all(|x| x.is_finite()))
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| fields(s).missing(name))
}

fn placement(start: &Struct, flag: &Struct, flag_index: usize, members: &[ZoneMember]) -> Result<PlayerStart> {
    let position = components::<3>(start, "position")?;
    let facing = components::<2>(start, "facing")?;
    let bsp_index = fields(start).int("bsp_index")? as usize;
    // Flag pitch is zero on the disc. Its yaw differs from the corresponding
    // start by up to one float rounding step.
    if !members.iter().any(|m| m.bsp_index == bsp_index)
        || position != components::<3>(flag, "position")?
        || (facing[0] - components::<2>(flag, "facing")?[0]).abs() > 1e-6
    {
        return Err(Error::Invalid(format!(
            "start in BSP {bsp_index} does not match active flag {flag_index}"
        )));
    }
    Ok(PlayerStart {
        player_type: fields(start).int("campaign_player_type")? as u16,
        bsp_index,
        flag_index,
        position,
        facing,
    })
}

/// Resolve Sierra 117's first playable zone from the authored
/// `ins_chief_crater` script. This is a static binding of one insertion,
/// without interpreting arbitrary scripts or selecting a zone by proximity.
pub fn sierra_117_opening<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Opening> {
    let s = fields(&mission.scenario.root);
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || s.int("map_id")? != 3010
    {
        return Err(Error::Unsupported("expected Sierra 117 and its source scenario".into()));
    }
    let mut scripts = s
        .block("scripts")?
        .iter()
        .filter(|r| r.text("script_name").as_deref() == Some("ins_chief_crater"));
    let (Some(script), None) = (scripts.next(), scripts.next()) else {
        return Err(Error::Invalid("expected one ins_chief_crater script".into()));
    };
    let atoms = primitives(s.s, script)?;
    let zone = operand(&atoms, "switch_zone_set", None, "set_chief_crater", "zone_set")?;
    let zone_index = short_operand(zone)? as usize;
    if mission
        .zones
        .get(zone_index)
        .is_none_or(|z| z.name != "set_chief_crater")
    {
        return Err(Error::Invalid(format!("set_chief_crater references zone {zone_index}")));
    }
    let members = mission.zone_members(zone_index)?;
    let profile = |name: &str| {
        let arg = operand(&atoms, "unit_add_equipment", Some("player0"), name, "starting_profile")?;
        let i = short_operand(arg)? as usize;
        if s.block("player_starting_profile")?
            .get(i)
            .and_then(|r| r.text("name"))
            .as_deref()
            != Some(name)
        {
            return Err(Error::Invalid(format!("{name} references profile {i}")));
        }
        Ok(i)
    };
    let locations = s.block("player_starting_locations")?;
    if locations.len() != 4 {
        return Err(Error::Invalid("expected four Sierra starts".into()));
    }
    let mut starts = Vec::new();
    let mut pitch = None;
    for (i, start) in locations.iter().enumerate() {
        let player = format!("player{i}");
        let name = format!("{player}_cc_start");
        let arg = operand(&atoms, "object_teleport", Some(&player), &name, "cutscene_flag")?;
        let flag_index = short_operand(arg)? as usize;
        let flag = s
            .block("cutscene_flags")?
            .get(flag_index)
            .ok_or_else(|| Error::Invalid(format!("no flag {flag_index} for {player}")))?;
        if map.string_id(fields(flag).u32("name")?) != Some(name.as_str()) {
            return Err(Error::Invalid(format!("flag {flag_index} does not name {name}")));
        }
        let start = placement(start, flag, flag_index, &members)?;
        if start.player_type != [0, 1, 4, 4][i] {
            return Err(Error::Invalid(format!(
                "unexpected player type {} for {player}",
                start.player_type
            )));
        }
        starts.push(start);
        let call = format!("{player}_set_pitch");
        let arg = operand(&atoms, &call, None, "g_player_start_pitch", "real")?;
        let index = value(arg)? as usize;
        if fields(arg).u32("flags")? & 4 == 0 || pitch.replace(index).is_some_and(|old| old != index) {
            return Err(Error::Invalid(format!("unexpected pitch global in {call}")));
        }
    }
    let starts = starts
        .try_into()
        .map_err(|_| Error::Invalid("expected four Sierra starts".into()))?;
    let global = pitch
        .and_then(|i| s.s.block("globals")?.get(i))
        .filter(|g| g.text("name").as_deref() == Some("g_player_start_pitch") && g.enum_name("type") == Some("short"))
        .ok_or_else(|| Error::Invalid("missing g_player_start_pitch".into()))?;
    let init = TagId(fields(global).u32("initialization_expression")?);
    let expr = expression(s.block("script_expressions")?, init)?;
    if expr.enum_name("value_type") != Some("short") {
        return Err(Error::Invalid("invalid g_player_start_pitch initializer".into()));
    }
    Ok(Opening {
        zone_index,
        members,
        starts,
        solo_profile: profile("chief_initial")?,
        coop_profile: profile("chief_coop_initial")?,
        script_pitch: short_operand(expr)?,
    })
}

#[cfg(test)]
#[path = "campaign_tests.rs"]
mod campaign_tests;
