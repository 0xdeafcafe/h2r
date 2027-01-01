//! A mission's opening zone as a fresh campaign scenario.
//! See docs/games/h3/scenario.md for the boundary with script execution.
use super::*;
use crate::acoustics::Element;
use crate::characters::coop_seat_role;
use crate::structure::zone::{ActiveSlot, Geometry};
#[path = "campaign_slots.rs"]
mod slots;
use h3_map::campaign::{Mission, Opening, ZoneMember, transition::Switch};
use reached::{Further, Groups};

#[path = "campaign_checkpoint.rs"]
mod checkpoint;
mod ark;
mod ark_flights;
pub use ark_flights::schedule_ark_flights;
mod cortana;
mod covenant;
pub use covenant::schedule_tower;
#[cfg(test)]
pub(crate) use covenant::{check_covenant_slots, check_tower};
mod crows_nest;
pub use crows_nest::schedule_hangar;
mod ending;
mod film;
#[path = "campaign_fade.rs"]
mod fade;
#[path = "campaign_objects.rs"]
mod objects;
mod halo;
pub use halo::schedule_summit;
mod opening_threads;
mod points;
mod reached;
pub use reached::{Held, Reached, STRUCTURES};
mod storm;
pub use storm::schedule_storm;
mod tsavo;
#[path = "campaign_squads.rs"]
pub mod squads;
#[path = "campaign_workertown.rs"]
mod workertown;
pub use h3_map::campaign::squads::WorkertownWaves;
pub use workertown::{
    schedule_warehouse, schedule_warehouse_actors, schedule_workertown, schedule_workertown_waves,
};

/// Player starts every opening keeps: Chief, Arbiter and two Elites.
const COOP_SEATS: usize = 4;
const PROFILES: u32 = 0xf8;
const PROFILE: usize = 0x44;
const SCRIPTING_DATA: u32 = 0x1d8;
const FLAGS: u32 = 0x1e0;
const KILL_TRIGGERS: u32 = 0x230;

fn rows<'a>(s: &'a Struct, field: &str) -> Result<&'a [Struct]> {
    s.block(field)
        .ok_or_else(|| invalid(format!("{} has no {field}", s.def.name)))
}

fn name32(b: &mut Block, offset: usize, name: &str) -> Result<()> {
    if !name.is_ascii() || name.len() > 32 {
        return Err(invalid(format!("campaign name does not fit: {name:?}")));
    }
    b.bytes[offset..offset + name.len()].copy_from_slice(name.as_bytes());
    Ok(())
}

fn string<'a, R: Read + Seek>(map: &'a H3Map<R>, row: &Struct, field: &str) -> Result<&'a str> {
    let id = int(row, field)? as u32;
    map.string_id(id)
        .ok_or_else(|| invalid(format!("{}.{field} string {id:#x}", row.def.name)))
}

// Each source BSP owns its own palettes, but the target scenario has one
// pair. Only the scenario's copies of the cluster indices are remapped.
fn merge_palettes(bsps: &mut [BspRef]) -> Result<()> {
    let mut merged: [Vec<Element>; 2] = Default::default();
    for b in bsps.iter_mut() {
        let a = &mut b.acoustics;
        for (k, source) in [&a.backgrounds, &a.environments].into_iter().enumerate() {
            let palette = &mut merged[k];
            let mut indices = Vec::new();
            for e in source {
                let i = palette.iter().position(|p| p == e).unwrap_or_else(|| {
                    palette.push(e.clone());
                    palette.len() - 1
                });
                if i >= h1_convert::ambience::MAX_PALETTE {
                    return Err(invalid(format!("campaign acoustic palette overflow at row {i}")));
                }
                indices.push(i as i16);
            }
            for pair in &mut a.clusters {
                let old = pair[k];
                if old != -1 {
                    pair[k] = *indices
                        .get(old as usize)
                        .ok_or_else(|| invalid(format!("{} acoustic index {old}", b.sbsp)))?;
                }
            }
        }
    }
    for b in bsps {
        b.acoustics.backgrounds.clone_from(&merged[0]);
        b.acoustics.environments.clone_from(&merged[1]);
    }
    Ok(())
}

impl From<&crate::structure::Converted> for BspRef {
    fn from(c: &crate::structure::Converted) -> Self {
        // Each cluster's centre over all its sections.
        let centroids = (0..c.sections.len())
            .map(|i| {
                let b = c.cluster_bounds(i);
                std::array::from_fn(|i| (b[2 * i] + b[2 * i + 1]) * 0.5)
            })
            .collect();
        Self {
            sbsp: c.sbsp.clone(),
            ltmp: c.ltmp.clone(),
            checksum: c.checksum,
            centroids,
            acoustics: c.acoustics.clone(),
            camera_slots: c.camera_slots,
        }
    }
}

/// Source membership stays the same in both representations. Only the
/// destination section number changes when the world is composed.
#[derive(Clone, Copy)]
struct Sections<'a> {
    members: &'a [ZoneMember],
    homes: Option<&'a [u16]>,
}

impl Sections<'_> {
    fn target(self, source: usize) -> Option<u16> {
        self.members
            .iter()
            .position(|m| m.bsp_index == source)
            .and_then(|i| match self.homes { Some(h) => h.get(i).copied(), None => Some(i as u16) })
    }
}

fn write_starts(root: &mut Block, opening: &Opening, sections: Sections<'_>) -> Result<()> {
    write_named_starts(root, opening, sections, "set_chief_crater", |i| {
        Ok(format!("player{i}_cc_start"))
    })
}

fn write_named_starts(
    root: &mut Block,
    opening: &Opening,
    sections: Sections<'_>,
    set_name: &str,
    point_name: impl Fn(usize) -> Result<String>,
) -> Result<()> {
    let layout = layout_of(BlockKind::StartingLocations);
    let mut starts = Vec::new();
    let mut points = Vec::new();
    let mut bsp = None;
    if opening.starts.len() < COOP_SEATS {
        return Err(invalid("a co-op opening needs four player starts"));
    }
    for (i, start) in opening.starts.iter().enumerate() {
        let section = sections
            .target(start.bsp_index)
            .ok_or_else(|| invalid(format!("start outside the opening, BSP {}", start.bsp_index)))?;
        if bsp.replace(section).is_some_and(|prev| prev != section) {
            return Err(invalid("campaign start point set spans multiple structures"));
        }
        let mut b = Block::zeroed(layout.stride as usize);
        put3(&mut b, 0, start.position);
        // Seat 0 starts with the co-op Chief's profile (`chief_coop_initial`);
        // the other seats take none of their own.
        let profile = if i == 0 {
            i16::try_from(opening.coop_profile).map_err(|_| invalid("co-op profile index out of range"))?
        } else {
            coop_start::NO_PROFILE
        };
        b.put_f32(0xc, start.facing[0])
            .put_u16(start::BSP, section)
            .put_u16(0x2c, start.player_type)
            .put_u16(coop_start::PROFILE, profile as u16);
        starts.push(b);

        // H2's player start stores only yaw. A named H2 scripting point
        // holds the complete authored pose without changing the flag pose.
        let mut p = Block::zeroed(0x3c);
        name32(&mut p, 0, &point_name(i)?)?;
        put3(&mut p, 0x20, start.position);
        p.put_u16(0x2c, u16::MAX)
            .put_u32(0x30, u32::MAX)
            .put_f32(0x34, start.facing[0])
            .put_f32(0x38, start.facing[1]);
        points.push(p);
    }
    // One scripting point per seat names the role it plays (the body is
    // `characters::h3_coop_seat_body`; the starting profile is the start's
    // own `coop_start::PROFILE`).
    for (seat, start) in opening.starts.iter().enumerate() {
        let role = coop_seat_role(start.player_type)
            .ok_or_else(|| invalid(format!("seat {seat} has player type {}", start.player_type)))?;
        let name = format!("coop{seat}_{role}");
        let mut p = Block::zeroed(0x3c);
        name32(&mut p, 0, &name)?;
        put3(&mut p, 0x20, start.position);
        p.put_u16(0x2c, u16::MAX)
            .put_u32(0x30, u32::MAX)
            .put_f32(0x34, start.facing[0])
            .put_f32(0x38, start.facing[1]);
        points.push(p);
    }
    put_block(root, layout.offset, layout.stride as usize, starts);
    let mut set = Block::zeroed(0x30);
    name32(&mut set, 0, set_name)?;
    set.put_u16(0x28, bsp.ok_or_else(|| invalid("no starts"))?)
        .put_u16(0x2a, u16::MAX);
    put_block(&mut set, 0x20, 0x3c, points);
    // The Xbox scenario has a 0x80-byte scripting record. The 0x84-byte source includes an extra word.
    let mut data = Block::zeroed(0x80);
    data.block(0, 1, set);
    root.block(SCRIPTING_DATA, 1, data);

    Ok(())
}

fn profile(row: &Struct, src: &Profile, resolve: Items<'_>, refs: &mut Refs) -> Result<Block> {
    let mut b = Block::zeroed(PROFILE);
    let name = row.text("name").ok_or_else(|| invalid("profile has no name"))?;
    name32(&mut b, 0, &name)?;
    for (at, field) in [(0x20, "starting_health_damage"), (0x24, "starting_shield_damage")] {
        b.put_f32(
            at,
            row.float(field)
                .ok_or_else(|| invalid(format!("{name} missing {field}")))?,
        );
    }
    for (at, slot, object) in [(0x28, "primary", &src.primary), (0x34, "secondary", &src.secondary)] {
        let r = row
            .tag_ref(&format!("{slot}_weapon"))
            .ok_or_else(|| invalid(format!("{name} missing {slot}")))?;
        let id = if r.datum.is_none() {
            map::TagId::NULL
        } else {
            let o = object
                .as_ref()
                .ok_or_else(|| invalid(format!("{name} has an unresolved {slot} weapon")))?;
            let key = resolve(o).map_err(|why| invalid(format!("profile {name} {slot} {}: {why}", o.path)))?;
            if key != o.key(Game::Halo3.prefix()) || &key.group.0 != b"weap" {
                return Err(invalid(format!(
                    "profile {name} {slot} requires its direct weapon, got {key}"
                )));
            }
            refs.id(&key)
        };
        b.tag_ref(at as u32, id)
            .put_u16(at + 8, int(row, &format!("{slot}_rounds_loaded"))? as u16)
            .put_u16(at + 10, int(row, &format!("{slot}_rounds_total"))? as u16);
    }
    b.bytes[0x40..0x44].copy_from_slice(&src.grenades);
    Ok(b)
}

fn radius(extents: [f32; 3]) -> f32 {
    0.5 * extents.into_iter().map(|d| d * d).sum::<f32>().sqrt()
}

fn volumes_and_flags<R: Read + Seek>(
    map: &H3Map<R>,
    scenario: &Struct,
    root: &mut Block,
    changes: slots::Changes,
    further: Vec<Block>,
) -> Result<()> {
    let film = h3_map::campaign::cutscene_level(&map.header().name);
    let volumes = rows(scenario, "trigger_volumes")?;
    let kills = rows(scenario, "scenario_kill_triggers")?;
    let object_names = rows(scenario, "object_names")?;
    let mut targets = Vec::new();
    for v in volumes {
        let mut b = Block::zeroed(flocks::TRIGGER_VOLUME);
        let name = string(map, v, "name")?;
        // objects::write keeps every name in its source slot. H2 can resolve
        // the marker when the object exists and ignores an absent attachment.
        let frame = int(v, "object_name_index")?;
        if frame != -1 && object_names.get(frame as usize).is_none() {
            return Err(invalid(format!("volume {name} names missing object {frame}")));
        }
        b.string_id(0, name)
            .put_u16(4, frame as u16)
            .put_u16(6, int(v, "node_index")? as u16);
        if int(v, "node_name")? != 0 {
            b.string_id(8, string(map, v, "node_name")?);
        }
        for (at, field) in [(0xc, "forward"), (0x18, "up"), (0x24, "position"), (0x30, "extents")] {
            put3(&mut b, at, floats(v, field)?);
        }
        b.put_f32(0x3c, radius(floats(v, "extents")?))
            .put_u16(0x40, int(v, "kill_trigger_volume_index")? as u16);
        changes.qualify(targets.len(), &mut b)?;
        targets.push(b);
    }
    changes.install(root, &mut targets);
    targets.extend(further);
    put_block(root, flocks::TRIGGER_VOLUMES, flocks::TRIGGER_VOLUME, targets);
    let mut triggers = Vec::new();
    for (index, kill) in kills.iter().enumerate() {
        let i = int(kill, "trigger_volume_index")? as usize;
        if volumes.get(i).and_then(|v| v.int("kill_trigger_volume_index")) != Some(index as i64) {
            return Err(invalid(format!("kill trigger {index} and volume {i} disagree")));
        }
        triggers.push(Block::new((i as u16).to_le_bytes().to_vec()));
    }
    put_block(root, KILL_TRIGGERS, 2, triggers);
    let mut flags = Vec::new();
    for flag in rows(scenario, "cutscene_flags")? {
        let mut b = Block::zeroed(0x38);
        let name = string(map, flag, "name")?;
        name32(&mut b, 4, if film { film::flag_name(name) } else { name })?;
        put3(&mut b, 0x24, floats(flag, "position")?);
        let [yaw, pitch] = floats(flag, "facing")?;
        b.put_f32(0x30, yaw).put_f32(0x34, pitch);
        flags.push(b);
    }
    put_block(root, FLAGS, 0x38, flags);
    Ok(())
}

/// Convert a mission without additional BSP environment placements.
pub fn convert<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    level: &Level<'_>,
) -> Result<Converted> {
    let path = map
        .tag_name(mission.scenario.id)
        .ok_or_else(|| invalid("unnamed campaign scenario"))?;
    let src = read(map, &mission.scenario.root, path)?;
    convert_with_source(map, mission, opening, &src, level)
}

/// Convert an opening, including BSP environment placements appended to
/// `src`. Supply the converted structures in `opening.members` order. Here
/// `level.items` resolves direct source tags, including every profile weapon.
pub fn convert_with_source<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
) -> Result<Converted> {
    build(map, mission, opening, src, level, None, &[], &[], &[], None)
}

/// Build a single active H2 section from both original members. Supply the
/// original pair in `level.bsps` and the output of `structure::zone::compose`
/// for this exact opening. Only the composed pair enters the scenario closure.
pub fn convert_composed<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    geometry: &Geometry,
) -> Result<Converted> {
    build(map, mission, opening, src, level, Some(geometry), &[], &[], &[], None)
}

/// Link every collision slot of one opening. Slot zero must own all starts.
pub fn convert_slots<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    active: &[ActiveSlot],
) -> Result<Converted> {
    let first = active.first().ok_or_else(|| invalid("missing campaign slots"))?;
    build(map, mission, opening, src, level, Some(&first.geometry), active, &[], &[], None)
}

/// Keep the opening active until an authored switch into a joined zone
/// sharing at least one of its structures. A joined opening occupies a
/// single slot, just like the direct opening of a one-member zone.
pub fn convert_overlap<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    initial: Option<&Geometry>,
    steps: &[(&Switch, &Geometry)],
) -> Result<Converted> {
    if steps.is_empty() || initial.is_some() != (opening.members.len() > 1) {
        return Err(invalid("missing initial structure or transition destinations"));
    }
    build(map, mission, opening, src, level, initial, &[], steps, &[], None)
}

/// Bind consecutive H2 collision partitions to the zones they represent.
/// A direct one-member opening already occupies section zero in the library.
pub fn convert_route<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    slots: &[ActiveSlot],
    onward: &[Switch],
) -> Result<Converted> {
    route(map, mission, opening, src, level, slots, onward, None)
}

/// A route, then the structures of the zone sets it does not have
/// ([`Reached`]), with a switch row from every zone set to every one that a
/// volume in its rooms commits. `slots` holds no structure of a shared one.
#[allow(clippy::too_many_arguments)]
pub fn convert_reached<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    slots: &[ActiveSlot],
    onward: &[Switch],
    reached: &Reached,
) -> Result<Converted> {
    route(map, mission, opening, src, level, slots, onward, Some(reached))
}

#[allow(clippy::too_many_arguments)]
fn route<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    slots: &[ActiveSlot],
    onward: &[Switch],
    reached: Option<&Reached>,
) -> Result<Converted> {
    let mut groups = slots.chunk_by(|a, b| a.zone == b.zone);
    let initial = if opening.members.len() == 1 {
        &[][..]
    } else {
        groups.next().ok_or_else(|| invalid("missing campaign opening partitions"))?
    };
    let groups: Vec<_> = groups.collect();
    let own = |s: &&Switch| reached.is_none_or(|r| !r.shared.contains_key(&s.to));
    let onward: Vec<_> = onward.iter().filter(own).collect();
    let zones: &[(usize, Vec<ZoneMember>)] = match reached {
        Some(r) => &r.zones,
        None => &[],
    };
    if groups.is_empty() || groups.len() != onward.len() + zones.len() {
        return Err(invalid("campaign route missing destination partitions"));
    }
    let (targets, further) = groups.split_at(onward.len());
    if !further.iter().map(|g| g[0].zone).eq(zones.iter().map(|z| z.0)) {
        return Err(invalid("campaign structures out of the zone sets' order"));
    }
    let steps: Vec<_> = onward.into_iter().zip(targets.iter().map(|g| &g[0].geometry)).collect();
    build(
        map, mission, opening, src, level, initial.first().map(|s| &s.geometry),
        initial, &steps, targets, reached.map(|reached| Groups { reached, slots: further }),
    )
}

fn composed_bsp(mission: &Mission, opening: &Opening, level: &Level<'_>, geometry: &Geometry, slot: usize) -> Result<BspRef> {
    let c = &geometry.structure;
    let mut path = format!(r"{}\zone_{}", level.key.path, opening.zone_index);
    if slot != 0 {
        path.push_str(&format!("_slot_{slot}"));
    }
    if c.sbsp != TagKey::new(FourCC(*b"sbsp"), &path) || c.ltmp != TagKey::new(FourCC(*b"ltmp"), &path) {
        return Err(invalid(format!("expected composed structure and lightmap at {path}")));
    }
    let result = BspRef::from(c);
    let mut clusters = 0;
    let mut placements = 0;
    for (i, member) in geometry.members.iter().enumerate() {
        let expected = &opening.members[i];
        let source = &mission.bsps[expected.bsp_index];
        let cluster_range = clusters..clusters + source.clusters as usize;
        let placement_range = placements..placements + source.instances as usize;
        if member.source != *expected
            || member.clusters != cluster_range
            || member.placements != placement_range
            || result.centroids.get(cluster_range.clone()) != level.bsps[i].centroids.get(..cluster_range.len())
            || cluster_range.is_empty()
            || cluster_range.end > result.centroids.len()
        {
            return Err(invalid(format!(
                "composed member {i} does not match source BSP {}",
                expected.bsp_index
            )));
        }
        clusters = cluster_range.end;
        placements = placement_range.end;
    }
    if c.source_clusters != clusters
        || c.placements.len() != placements
        || c.sections.len() != level.bsps.iter().map(|b| b.centroids.len()).sum::<usize>()
        || c.acoustics.clusters.len() != c.sections.len()
        || c.acoustics.backgrounds.len().max(c.acoustics.environments.len()) > h1_convert::ambience::MAX_PALETTE
    {
        return Err(invalid(
            "incomplete source coverage or invalid acoustic tables in composed BSP",
        ));
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn build<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    src: &Source,
    level: &Level<'_>,
    geometry: Option<&Geometry>,
    active: &[ActiveSlot],
    steps: &[(&Switch, &Geometry)],
    partitions: &[&[ActiveSlot]],
    further: Option<Groups<'_>>,
) -> Result<Converted> {
    let s = &mission.scenario.root;
    let prefix = Game::Halo3.prefix();
    if map.header().map_type != h3_map::MapType::Campaign
        || map.singleton(h3_map::FourCc::new("scnr").unwrap())? != mission.scenario.id
        || map.tag_name(mission.scenario.id) != Some(src.path.as_str())
        || crate::structure::key(prefix, FourCC(*b"scnr"), &src.path) != level.key
    {
        return Err(invalid("campaign scenario key does not match its source"));
    }
    if opening.members.is_empty()
        || level.bsps.len() != opening.members.len()
        || geometry.is_some_and(|g| g.members.len() != opening.members.len())
        || mission.zone_members(opening.zone_index)? != opening.members
    {
        return Err(invalid("campaign opening requires every original BSP in zone order"));
    }
    for (b, m) in level.bsps.iter().zip(&opening.members) {
        let name = map
            .tag_name(m.bsp)
            .ok_or_else(|| invalid(format!("unnamed structure {:?}", m.bsp)))?;
        if b.sbsp != crate::structure::key(prefix, FourCC(*b"sbsp"), name)
            || b.ltmp != crate::structure::key(prefix, FourCC(*b"ltmp"), name)
            || b.centroids.is_empty()
        {
            return Err(invalid(format!(
                "missing or mismatched structure and lightmap for {name}"
            )));
        }
    }
    let homes = if active.is_empty() {
        geometry.map(|_| vec![0; opening.members.len()])
    } else {
        Some(slots::homes(active, opening)?)
    };
    let sections = Sections { members: &opening.members, homes: homes.as_deref() };
    let mut bsps = if let Some(g) = geometry {
        let mut bsps = vec![composed_bsp(mission, opening, level, g, 0)?];
        for (index, slot) in active.iter().enumerate().skip(1) {
            bsps.push(composed_bsp(mission, opening, level, &slot.geometry, index)?);
        }
        bsps
    } else {
        let mut bsps = level.bsps.to_vec();
        merge_palettes(&mut bsps)?;
        bsps
    };
    let mut refs = Refs::new();
    let mut root = fresh_root();
    root.put_u16(SCENARIO_TYPE, 0).put_f32(
        0x1c,
        s.float("local_north").ok_or_else(|| invalid("missing local north"))?,
    );
    let mut changes = slots::Changes::default();
    changes.partition(rows(s, "trigger_volumes")?.len(), active, homes.as_deref().unwrap_or_default(), 0)?;
    let none = BTreeMap::new();
    let shared = further.map_or(&none, |f| &f.reached.shared);
    if !steps.is_empty() {
        // A second departure from an earlier zone is valid only after
        // the source reader proves the return path and its script guards.
        if steps.windows(2).any(|w| w[0].0.to != w[1].0.from) {
            let expected = h3_map::campaign::transition::opening_switches(map, mission, opening)?;
            if !steps.iter().map(|(s, _)| *s).eq(expected.iter().filter(|s| !shared.contains_key(&s.to))) {
                return Err(invalid("unexpected campaign branch or return origin"));
            }
        }
        slots::overlap(
            mission,
            opening,
            level,
            geometry,
            active,
            steps,
            partitions,
            shared,
            &mut changes,
            &mut bsps,
        )?;
    }
    let opening_only = steps.is_empty() && further.is_none();
    let whole = further.is_some();
    let mut further = match further {
        Some(groups) => Further::build(mission, opening, level, active, partitions, steps, groups, &mut changes, &mut bsps)?,
        None => Further::default(),
    };
    if !opening_only {
        merge_palettes(&mut bsps)?;
    }
    write_world(&mut root, &mut refs, &src.path, &bsps, level.fog.as_ref())?;
    further.hide(&mut root);
    if map.header().name == "010_jungle" {
        write_starts(&mut root, opening, sections)?;
        let scripts = h3_map::campaign::scripts::sierra_117_scripts(map, mission)?;
        fade::write(&mut root, opening.script_pitch, &scripts)?;
    } else {
        let flags = rows(s, "cutscene_flags")?;
        let zone = &mission.zones[opening.zone_index];
        write_named_starts(&mut root, opening, sections, &zone.name, |i| {
            let index = opening.starts[i].flag_index;
            if index == h3_map::campaign::PlayerStart::NO_FLAG {
                return Ok(format!("player{i}_start"));
            }
            let row = flags.get(index).ok_or_else(|| invalid(format!("missing start flag {index}")))?;
            Ok(string(map, row, "name")?.to_owned())
        })?;
    }
    let source_profiles = rows(s, "player_starting_profile")?;
    let film = h3_map::campaign::cutscene_level(&map.header().name);
    let mut lost = Vec::new();
    let profiles = if film {
        film::profiles(source_profiles, &src.profiles, level.items, &mut refs, &mut lost)?
    } else {
        if src.profiles.len() != source_profiles.len()
            || opening.solo_profile >= source_profiles.len()
            || opening.coop_profile >= source_profiles.len()
        {
            return Err(invalid("incomplete campaign starting profiles"));
        }
        source_profiles
            .iter()
            .zip(&src.profiles)
            .map(|(r, p)| profile(r, p, level.items, &mut refs))
            .collect::<Result<Vec<_>>>()?
    };
    put_block(&mut root, PROFILES, PROFILE, profiles);
    let target_homes = std::mem::take(&mut changes.homes);
    let return_slot = if map.header().name == "110_hc" && steps.len() > 4 {
        Some(changes.defer(h3_map::campaign::scripts::cortana::rescue::BRIDGE_VOLUME)?)
    } else {
        None
    };
    volumes_and_flags(map, s, &mut root, changes, std::mem::take(&mut further.volumes))?;
    if map.header().name == "050_floodvoi" {
        workertown::write(&mut root, s, opening.script_pitch)?;
    }
    let mut report = Report {
        starts: opening.starts.len(),
        ..Report::default()
    };
    let mut mask = mission.zones[opening.zone_index].mask;
    // A placement is authored against a source BSP, not a zone. Bind it
    // to the first section that contains it, even after a retirement.
    let mut placement_members = opening.members.clone();
    let mut placement_homes = homes.clone().unwrap_or_else(|| vec![0; placement_members.len()]);
    for ((switch, _), owners) in steps.iter().zip(target_homes) {
        for (m, home) in switch.members.iter().zip(owners) {
            if mask & (1 << m.bsp_index) == 0 {
                placement_members.push(m.clone());
                placement_homes.push(home);
            }
        }
        mask |= switch.to_mask;
    }
    for (m, home) in std::mem::take(&mut further.homes) {
        if mask & (1 << m.bsp_index) == 0 {
            mask |= 1 << m.bsp_index;
            placement_members.push(m);
            placement_homes.push(home);
        }
    }
    let sections = if placement_members.len() == opening.members.len() {
        sections
    } else {
        Sections { members: &placement_members, homes: Some(&placement_homes) }
    };
    objects::write(map, s, src, level, mask, sections, &further.within, &mut root, &mut refs, &mut report)?;
    report.unmapped.extend(lost.into_iter().map(|why| Unmapped {
        key: TagKey::new(level.key.group, &format!(r"{}\player_starting_profile", level.key.path)),
        why,
        dropped: false,
        count: 1,
    }));
    report.unmapped.sort();
    if map.header().name == "020_base" {
        crows_nest::write(&mut root, map, mission, opening.script_pitch, steps)?;
    } else if map.header().name == "030_outskirts" {
        tsavo::write(&mut root, map, mission, opening.script_pitch)?;
    } else if map.header().name == "040_voi" {
        storm::write(&mut root, map, mission, opening.script_pitch, steps)?;
    } else if map.header().name == "070_waste" {
        ark::write(&mut root, map, mission, opening.script_pitch)?;
    } else if map.header().name == "110_hc" {
        cortana::write(&mut root, &mut refs, map, mission, opening.script_pitch, steps, return_slot)?;
    } else if map.header().name == "120_halo" {
        // Its hand-made route needs names the whole mission has used up, and
        // the mission's own scripts replace it.
        if !whole {
            halo::write(&mut root, map, mission, opening.script_pitch, steps)?;
        }
    } else if map.header().name == "100_citadel" {
        covenant::write(&mut root, map, mission, opening)?;
    } else if film {
        film::startup(&mut root)?;
    } else if !matches!(map.header().name.as_str(), "010_jungle" | "050_floodvoi") {
        return Err(invalid(format!("no campaign opening for {}", map.header().name)));
    }
    further.install(&mut root);
    Ok(Converted {
        key: level.key.clone(),
        root,
        refs,
        report,
    })
}

// Link only the names at the start of destination rows, never the optional
// marker name at +8 on an attached volume.
fn trigger_names(root: &Block) -> Result<Vec<&str>> {
    let Some(FixupKind::Block { count, child }) = root
        .fixups
        .iter()
        .find(|f| f.offset == flocks::TRIGGER_VOLUMES)
        .map(|f| &f.kind)
    else {
        return Err(invalid("missing campaign trigger volumes"));
    };
    let mut names = vec![""; *count as usize];
    for field in &child.fixups {
        let offset = field.offset as usize;
        if offset % flocks::TRIGGER_VOLUME == 0 {
            let FixupKind::StringId(name) = &field.kind else {
                return Err(invalid("missing campaign trigger name"));
            };
            *names
                .get_mut(offset / flocks::TRIGGER_VOLUME)
                .ok_or_else(|| invalid("campaign trigger outside destination table"))? = name;
        }
    }
    Ok(names)
}

/// Link the direct-start encounter only after the exported ally references
/// have resolved. A link error keeps the visual startup.
pub fn schedule_crater<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    bindings: &squads::Bindings<'_>,
) -> Result<()> {
    let source = h3_map::campaign::scripts::sierra_117_scripts(map, mission)?;
    let names = trigger_names(&converted.root)?;
    let lowered = crate::campaign_scripts::lower(&source, &names);
    let route = source.jungle_route(map, mission)?;
    let (nodes, scripts, globals) = fade::schedule(&lowered, bindings, &route, &names)?;
    fade::install(&mut converted.root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
#[path = "campaign_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "campaign_source_tests.rs"]
mod source_tests;
