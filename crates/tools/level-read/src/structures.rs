//! A disc level as structures are cut from it (`structure_pack::Level`,
//! docs/apps/studio/structure-pack.md): the faces with their rooms, what
//! stops things, and what is placed that a structure may bring.
use std::io::{Read, Seek};

use anyhow::{Context, Result};
use editor_core::MapSource;
use map::{Map, TagId};
use scenario_core::collision_view::{
    CollisionSurface, collision_shaders, instance_surfaces, structure_collision, surfaces_of,
};
use scenario_core::geometry::{Marker, markers, scenario_bsps};
use scenario_core::scenario::{Scenario, Value};
use scenario_core::{BlockKind, Role};
use structure_pack::along::{FLAG_TYPE, TELEPORTER};
use structure_pack::{Cluster, Collision, Field, Level, Solid, Thing, ThingKind};
use tags::geometry::RawSource;

use crate::building::{self, Placements};

/// How far out of a room's bounds a thing may stand and be in it: one on a wall
/// is a little within the wall.
const ROUND: f32 = 0.25;

/// A level's structure BSPs, as a structure is cut from them.
pub struct Structures {
    /// One for each structure BSP.
    pub levels: Vec<Level>,
    /// For each of `levels`, the shader of each of its materials.
    pub shaders: Vec<Vec<TagId>>,
    /// For each of `levels`, the number the files beside it know it by.
    pub checksums: Vec<u32>,
    /// Sections that did not decode.
    pub failed: usize,
    /// What did not read, and why. The rest is whole.
    pub notes: Vec<String>,
}

/// Reads the level `name`. `light` reads how each face is lit as well.
pub fn level(source: &MapSource, name: &str, light: bool) -> Result<Structures> {
    read(source, name, light, true)
}

/// The same without its light and what stops things in it, for what is only
/// drawn of a structure (`structure_pack::Extent::Drawn`).
pub fn drawn(source: &MapSource, name: &str) -> Result<Structures> {
    read(source, name, false, false)
}

fn read(source: &MapSource, name: &str, light: bool, solid: bool) -> Result<Structures> {
    let mut map = source.open_map(name)?;
    let mut raw = source.resources(name)?;
    read_open(&mut map, &mut raw, name, light, solid)
}

/// The same of a level that is open already, wherever it is from.
pub(crate) fn read_open<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    name: &str,
    light: bool,
    solid: bool,
) -> Result<Structures> {
    let read = building::read_open(map, raw, name, Placements::Every, light)?;
    let scenario = Scenario::read(map)?;
    let placed = markers(&scenario);
    let played: Vec<[f32; 3]> = placed
        .iter()
        .filter(|m| is_played(m.block))
        .map(|m| m.position)
        .collect();
    let things: Vec<Thing> = placed
        .iter()
        .filter_map(|m| thing(&scenario, m, &|id| path(map, id)))
        .collect();
    let bsps = scenario_bsps(map)?;
    let mut notes = Vec::new();
    let mut lightmaps = read.lightmaps.into_iter();
    let mut levels = Vec::with_capacity(bsps.len());
    let structures = read.structures.into_iter().zip(read.rooms);
    for ((structure, rooms), &id) in structures.zip(&bsps) {
        let collision = if solid {
            collision(map, id, &mut notes)
                .with_context(|| format!("{name}, structure {}", structure.bsp))?
        } else {
            Collision::default()
        };
        levels.push(Level {
            structure,
            clusters: rooms
                .clusters
                .iter()
                .map(|c| Cluster {
                    bounds: c.bounds,
                    sky: c.sky,
                })
                .collect(),
            portals: rooms.portals,
            lightmap: lightmaps.next().unwrap_or_default(),
            collision,
            things: things.clone(),
            elsewhere: Vec::new(),
            played: played.clone(),
        });
    }
    part_things(&mut levels);
    Ok(Structures {
        levels,
        shaders: read.shaders,
        checksums: read.checksums,
        failed: read.failed,
        notes,
    })
}

/// Says of each structure BSP which things stand in another. One that stands in
/// none of their rooms, over an open level say, is every one's.
fn part_things(levels: &mut [Level]) {
    let holds = |level: &Level, at| level.clusters.iter().any(|c| c.holds(at, ROUND));
    for i in 0..levels.len() {
        let others = |at| levels.iter().enumerate().any(|(j, l)| j != i && holds(l, at));
        let things = levels[i].things.iter().enumerate();
        let away = things.filter(|(_, t)| !holds(&levels[i], t.at) && others(t.at));
        levels[i].elsewhere = away.map(|(n, _)| n as u32).collect();
    }
}

fn path<R: Read + Seek>(map: &Map<R>, id: TagId) -> Option<String> {
    map.tag(id).ok().and_then(|t| t.name.clone())
}

/// What a game is played with: where players start, and what they pick up,
/// drive and use.
fn is_played(block: BlockKind) -> bool {
    matches!(
        block,
        BlockKind::StartingLocations
            | BlockKind::NetgameFlags
            | BlockKind::NetgameEquipment
            | BlockKind::Vehicles
            | BlockKind::Equipment
            | BlockKind::Weapons
            | BlockKind::Controls
    )
}

/// The collision of the structure BSP `id`, its placed objects' with it.
fn collision<R: Read + Seek>(
    map: &mut Map<R>,
    id: TagId,
    notes: &mut Vec<String>,
) -> Result<Collision> {
    let address = map.tag(id)?.location.as_ref().map(|l| l.address);
    let address = address.context("structure without a payload")?;
    let bytes = map.read_tag_bytes(id)?;
    let mut surfaces = match structure_collision(&bytes, address) {
        Ok(Some(bsp)) => surfaces_of(0, &bsp),
        Ok(None) => Vec::new(),
        Err(e) => {
            notes.push(format!("collision did not read: {e}"));
            Vec::new()
        }
    };
    match instance_surfaces(0, &bytes, address) {
        Ok(placed) => surfaces.extend(placed),
        Err(e) => notes.push(format!("the objects' collision did not read: {e}")),
    }
    let shaders = collision_shaders(&bytes, address).unwrap_or_else(|e| {
        notes.push(format!("collision materials did not read: {e}"));
        Vec::new()
    });
    // A row with no shader is the engine's own closing faces.
    let named: Vec<Option<String>> = shaders.iter().map(|id| path(map, *id)).collect();
    let materials = named.iter().map(|n| n.clone().unwrap_or_default());
    let solids = surfaces.into_iter().filter(|s| s.ring.len() >= 3);
    Ok(Collision {
        materials: materials.collect(),
        solids: solids
            .map(|s| Solid {
                material: named
                    .get(usize::from(s.material))
                    .is_some_and(Option::is_some)
                    .then_some(s.material),
                flags: s.flags,
                placement: s.instance.map(|i| i as u32),
                ring: wound(s),
            })
            .collect(),
    })
}

/// A surface's corners, counter-clockwise from the side it stops.
fn wound(s: CollisionSurface) -> Vec<[f32; 3]> {
    let normal = s.normal();
    let mut ring = s.ring;
    let around = ring.iter().zip(ring.iter().cycle().skip(1));
    let area = around.fold([0.0; 3], |n, (a, b)| {
        [
            n[0] + a[1] * b[2] - a[2] * b[1],
            n[1] + a[2] * b[0] - a[0] * b[2],
            n[2] + a[0] * b[1] - a[1] * b[0],
        ]
    });
    if (0..3).map(|k| area[k] * normal[k]).sum::<f32>() < 0.0 {
        ring.reverse();
    }
    ring
}

/// A placement as something a structure may bring. What a game is played with
/// only a whole level does (`ThingKind::is_played`).
fn thing(scenario: &Scenario, m: &Marker, path: &dyn Fn(TagId) -> Option<String>) -> Option<Thing> {
    let kind = match m.block {
        BlockKind::Scenery => ThingKind::Scenery,
        BlockKind::Machines => ThingKind::Machine,
        BlockKind::Controls => ThingKind::Control,
        BlockKind::Crates => ThingKind::Crate,
        BlockKind::SoundScenery => ThingKind::Sound,
        BlockKind::LightFixtures => ThingKind::Light,
        BlockKind::Decals => ThingKind::Decal,
        BlockKind::NetgameFlags => ThingKind::Flag,
        BlockKind::StartingLocations => ThingKind::Start,
        BlockKind::Vehicles => ThingKind::Vehicle,
        BlockKind::Weapons => ThingKind::Weapon,
        BlockKind::Equipment => ThingKind::Equipment,
        BlockKind::NetgameEquipment => ThingKind::Pickup,
        _ => return None,
    };
    let get = |field| scenario.get(m.block, m.index, field).ok();
    let is_end = || {
        let is = get(FLAG_TYPE).and_then(Value::as_int);
        is.is_some_and(|is| TELEPORTER.contains(&is))
    };
    let kind = match kind {
        ThingKind::Flag if is_end() => ThingKind::Teleporter,
        kind => kind,
    };
    let def = scenario.block(m.block).def;
    let turn = match (def.role(Role::Rotation), def.role(Role::Facing)) {
        (Some(f), _) => get(f.name).and_then(Value::as_vec3).unwrap_or_default(),
        (None, Some(f)) => {
            let yaw = get(f.name).and_then(Value::as_f32).unwrap_or_default();
            [yaw, 0.0, 0.0]
        }
        _ => [0.0; 3],
    };
    // Its name is a row of the level's own table.
    let plain = def
        .fields
        .iter()
        .filter(|f| f.role == Role::Plain && f.name != "name index");
    let fields = plain.filter_map(|f| {
        let value = match get(f.name)? {
            Value::Int(n) => Field::Whole(n),
            Value::Float(x) => Field::Real(x),
            Value::Vec3(p) => Field::Place(p),
            Value::Tag(_) => return None,
        };
        Some((f.name.to_string(), value))
    });
    Some(Thing {
        kind,
        index: m.index as u32,
        tag: scenario
            .object_tag(m.block, m.index)
            .and_then(|r| path(r.id))
            .unwrap_or_default(),
        at: m.position,
        turn,
        scale: m.scale,
        fields: fields.collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use scenario_core::fixture::{self, FLAGS_AT, sfile};

    use super::*;

    fn open(bytes: Vec<u8>) -> Map<Cursor<Vec<u8>>> {
        let length = bytes.len() as u64;
        Map::from_region(Cursor::new(bytes), 0, length).unwrap()
    }

    fn things(bytes: Vec<u8>) -> Vec<Thing> {
        let scenario = Scenario::read(&mut open(bytes)).unwrap();
        markers(&scenario)
            .iter()
            .filter_map(|m| thing(&scenario, m, &|_| Some("it".into())))
            .collect()
    }

    #[test]
    fn a_thing_is_of_the_part_it_stands_in() {
        let room = |x: f32| Cluster { bounds: [x, x + 10.0, 0.0, 10.0, 0.0, 10.0], sky: false };
        let thing = |x: f32| Thing {
            kind: ThingKind::Scenery,
            index: 0,
            tag: "it".into(),
            at: [x, 5.0, 5.0],
            turn: [0.0; 3],
            scale: 1.0,
            fields: Vec::new(),
        };
        let part = |x: f32| Level {
            clusters: vec![room(x)],
            things: vec![thing(5.0), thing(15.0), thing(500.0), thing(10.0)],
            ..Level::default()
        };
        let mut levels = [part(0.0), part(10.0)];
        part_things(&mut levels);
        assert_eq!(levels.each_ref().map(|l| l.elsewhere.clone()), [vec![1], vec![0]]);
    }

    #[test]
    fn weapons_and_starts_are_things_a_game_is_played_with() {
        let (played, plain): (Vec<Thing>, Vec<Thing>) = things(fixture::fixture())
            .into_iter()
            .partition(|t| t.kind.is_played());
        let kinds: Vec<ThingKind> = played.iter().map(|t| t.kind).collect();
        assert!(kinds.contains(&ThingKind::Flag), "{kinds:?}");
        let kinds: Vec<ThingKind> = plain.iter().map(|t| t.kind).collect();
        // Its one flag is where a bomb starts.
        assert_eq!(kinds, [ThingKind::Scenery]);
        assert_eq!((plain[0].at, plain[0].scale), ([5.0; 3], 1.0));
        assert_eq!(plain[0].tag, "");

        let mut bytes = fixture::fixture();
        bytes[sfile(FLAGS_AT) + 0x10] = TELEPORTER[0] as u8;
        let with = things(bytes);
        assert_eq!(with.iter().filter(|t| !t.kind.is_played()).count(), 2);
        let end = with
            .iter()
            .find(|t| t.kind == ThingKind::Teleporter)
            .unwrap();
        assert_eq!((end.at, end.turn), ([3.0; 3], [3.0, 0.0, 0.0]));
        assert_eq!(end.whole(FLAG_TYPE), Some(7));
        assert_eq!(end.whole(structure_pack::along::CHANNEL), Some(0));
    }

    #[test]
    fn collision_is_the_levels_own_and_each_placed_objects() {
        let mut map = open(fixture::fixture_with_instance_collision());
        let id = scenario_bsps(&mut map).unwrap()[0];
        let mut notes = Vec::new();
        let c = collision(&mut map, id, &mut notes).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert!(
            c.solids
                .iter()
                .all(|s| s.ring.len() == 4 && s.material.is_none())
        );
        let of: Vec<Option<u32>> = c.solids.iter().map(|s| s.placement).collect();
        assert_eq!(of, [None, None, None, Some(0)]);
        assert_eq!(c.solids[2].flags, structure_pack::collide::BREAKABLE);
    }
}
