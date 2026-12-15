//! A multiplayer map's objects: every item and vehicle spawn places a Halo 1
//! object converted to a Halo 2 tag (docs/games/h1/multiplayer/multiplayer.md,
//! "Halo 1 sandbox").
//!
//! The objects come from outside through [`Halo1Objects`]: `h1_objects`
//! converts them (it depends on this crate, so it can't be called from
//! here). The converted tags are **added** to the map (a pinned base's tag
//! index can grow), first, right after the base's own slots, so their
//! datums are known when the placements are written: slot `n` gets salt
//! `0xe174 + n` (`TagSet::from_map`); [`install`] checks.
//!
//! Each spawn names a **collection** (`itmc` for items, `vehc` for
//! vehicles) built here from Halo 1's: the netgame equipment spawner
//! `0x0015aad0` reads the entry's item at `+0x58` and places something only
//! when its group is `itmc` or `vehc` (E `0x0015ab12`..`0x0015ab23`: the
//! collection is rolled by `0x0019f1a0`; any other group leaves the item
//! -1, and `0x0015ab8b` returns without placing). Through converter version
//! 49 each spawn named its `weap`/`eqip`/`vehi` directly, so nothing in the
//! Halo 1 sandbox spawned. A collection lists each converted item of the
//! Halo 1 collection with its weight (`0x0019f1a0` returns the only entry
//! of a one-entry collection whatever its weight, else rolls the weights),
//! and holds Halo 1's respawn time as its root `i16` at `+8` (read when
//! the spawn's own `+0xe` is 0, E `0x0015ac83`..`0x0015acb0`). The
//! collections are added right after the objects, so their datums are
//! known too. Type 0 (weapons) keeps a weapon the globals' weapon list
//! doesn't know (E `0x0015a640`: `0x0015eb80` returns -1, the item is
//! returned as is), and the vehicle and powerup types keep the item when
//! the variant leaves the map's default (E `0x0015a4d0`, `0x0015a5b0`).
//! Every entry carries Halo 1's game types as Halo 2's four slots
//! ([`item_slots`], [`vehicle_slots`]): the tick `0x15ae70` spawns an
//! entry only when a slot matches the running engine.

use std::io::{Cursor, Read, Seek};

use h1_map::H1Map;
use map::build::{Block, TagPayload, TagSet};
use map::scenario_layout::game_types;
use map::{FourCC, Map, TagId};
use scenario_edit::{BlockKind, Scenario, Value};

use super::{Prepared, prepare_plan};
use crate::apply::NETGAME_ITEM;
use crate::placements::{placement_entry, spawn_points_and_flags, vehicle_tag};
use crate::{Error, Result};

/// What converts Halo 1 objects into Halo 2 tags for the Halo 1 sandbox
/// (implemented by `h1_objects::sandbox`).
pub trait Halo1Objects {
    /// The converted tag for the Halo 1 object tag `name` of `group`
    /// (`weap`, `eqip`, `vehi`), converting it the first time: its index
    /// among the tags [`ObjectTags::install`] adds. An error says why it
    /// can't be converted.
    fn object(&mut self, group: [u8; 4], name: &str) -> std::result::Result<usize, String>;

    /// A light fixture machine with any authored placement lighting.
    fn fixture(
        &mut self,
        tag: &h1_map::Tag,
        lighting: Option<crate::fixture::Lighting>,
    ) -> std::result::Result<usize, String>;

    /// The converted render model for Halo 1's first-person arms `id`
    /// (its globals' first-person interface), converting it the first
    /// time: its index among the tags [`ObjectTags::install`] adds.
    fn first_person_arms(&mut self, id: h1_map::TagId) -> std::result::Result<usize, String>;

    /// The collision of the Halo 1 object tag `name` of `group`, in object
    /// space, as Halo 2 BSPs: for each collision node with any, its BSP of
    /// the first permutation of its region (the one a converted
    /// placement, which names no variant, draws), placed by the render
    /// model's default pose. Each surface names a global material index.
    /// Empty when it has no collision. Every implementor reads it (no
    /// default that reads none). [`merge_scenery_collision`] puts each
    /// placed scenery object's into the level's.
    fn collision(
        &mut self,
        group: [u8; 4],
        name: &str,
    ) -> std::result::Result<Vec<tags::collision::Bsp>, String>;

    /// The bounding sphere of the Halo 1 object tag `name` of `group`:
    /// its centre in object space (the tag's bounding offset moved by the
    /// render model's root node in its default pose, as the engine places
    /// it, `0x000bdfa9`) and its radius (an object with no render model is
    /// placed by its offset alone). [`merge_scenery_collision`] keeps the centre open and checks the
    /// volume search there.
    fn bounding_sphere(
        &mut self,
        group: [u8; 4],
        name: &str,
    ) -> std::result::Result<([f32; 3], f32), String>;

    /// Everything converted so far, ready to add to a map.
    fn take(&mut self) -> ObjectTags;
}

/// Converted object tags, to add to a `TagSet` made from the base map.
pub struct ObjectTags {
    /// How many tags [`Self::install`] adds.
    pub count: usize,
    /// Adds the tags to the set, in order, and returns their datums.
    pub install: Box<dyn Fn(&mut TagSet) -> std::result::Result<Vec<TagId>, String> + Send + Sync>,
    /// Run once every tag the placements name is in (the objects and the
    /// collections after them), with the datums `install` returned: adds
    /// what the objects name but no placement does (their sounds) after
    /// them, so it moves no datum a placement names.
    pub after: Box<dyn Fn(&mut TagSet, &[TagId]) -> std::result::Result<(), String> + Send + Sync>,
    /// One line per converted object (what it was built on, what it
    /// keeps of the template).
    pub notes: Vec<String>,
    /// HUD pairs `boot::hud_swap` switches between (docs/games/h1-runtime/hud.md): the
    /// owner, its Halo 1 HUD and its Halo 2 HUD.
    pub hud_swaps: Vec<[HudTag; 3]>,
    /// Where the player's Halo 1 HUD centres the motion sensor's blips
    /// (`h1_objects::h1hud::sensor_centre`), for `boot::hud_swap`.
    pub hud_sensor: Option<[i16; 2]>,
}

/// A tag of a HUD pair: one [`ObjectTags::install`] adds (its index among
/// them), or one of the base map's (a weapon's Halo 2 HUD).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudTag {
    Added(usize),
    Base(TagId),
}

impl std::fmt::Debug for ObjectTags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObjectTags")
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// Salt base of tags added to a set made from a map (`TagSet::from_map`).
pub const SALT_BASE: u16 = 0xe174;

/// The datum of the tag added in index slot `slot`.
pub fn added_datum(slot: usize) -> TagId {
    TagId(u32::from(SALT_BASE.wrapping_add(slot as u16)) << 16 | slot as u32)
}

/// One item a Halo 1 collection may spawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Halo1Item {
    /// `weap`, `eqip` or `vehi`.
    pub group: [u8; 4],
    /// The object tag's name.
    pub name: String,
    /// Its weight in the collection.
    pub weight: f32,
}

/// A Halo 1 sandbox spawn: its Halo 1 collection and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Halo1Spawn {
    /// The Halo 1 collection's name (the `itmc`), or the vehicle's for a
    /// vehicle spawn: spawns of the same one share a built collection.
    pub collection: String,
    /// Every item the collection may spawn, in Halo 1's order.
    pub items: Vec<Halo1Item>,
    /// The Halo 1 collection's respawn seconds, 0 for the engine's default.
    pub collection_respawn: u16,
    /// Position.
    pub position: [f32; 3],
    /// Facing, radians.
    pub facing: f32,
    /// Respawn seconds, 0 for the collection's.
    pub respawn: u16,
    /// The netgame equipment entry's four game-type slots (`+0x04`), as
    /// Halo 2's matcher reads them ([`item_slots`], [`vehicle_slots`]);
    /// `None` when Halo 1 places it in no game type Halo 2 has, and the
    /// spawn is not written.
    pub slots: Option<[i16; 4]>,
    source: SpawnSource,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SpawnSource {
    /// Halo 1's game types (kept for the report) and team.
    Equipment([h1_map::scenario::GameType; 4], u16),
    Vehicle(u8),
}

/// Halo 1's game type `t` as a Halo 2 game-type slot (the engine codes of
/// `map::scenario_layout::game_types`), `None` for one Halo 2 has no
/// engine for (0 none, 5 race, and the values past it that name no game).
///
/// Halo 1's King of the Hill is 4, Halo 2's engine code 0, and Halo 2's
/// 0 is not "none": a slot of 0 matches King of the Hill. 13 and 14 keep
/// their numbers: Halo 2's 13 and 14 match every engine but the two flag
/// games (CTF and Assault), Halo 1's every game but CTF (13) or but CTF
/// and race (14, and Halo 2 has no race).
fn h2_game_type(t: h1_map::scenario::GameType) -> Option<i16> {
    match t.0 {
        1 => Some(1),
        2 => Some(2),
        3 => Some(3),
        4 => Some(0),
        12 => Some(game_types::ALL),
        13 => Some(13),
        14 => Some(14),
        _ => None,
    }
}

/// The game-type slots of a Halo 1 netgame equipment entry with game
/// types `types`: each Halo 2 code once, in Halo 1's order, the last
/// repeated into the free slots (a zero slot would match King of the
/// Hill). `None` when no type has a Halo 2 engine.
///
/// E (docs/formats/rules/notes/2026-11-23-item-game-types.md): the
/// netgame equipment tick `0x15ae70` spawns an entry only when one of its
/// four slots matches the running engine's code (`0x15a090`); the rules
/// engine's code is Slayer's, 2. V: every Blood Gulch entry is
/// `(12, 0, 0, 0)` on the Xbox disc.
pub fn item_slots(types: [h1_map::scenario::GameType; 4]) -> Option<[i16; 4]> {
    let mut codes: Vec<i16> = Vec::with_capacity(4);
    for code in types.into_iter().filter_map(h2_game_type) {
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    let last = *codes.last()?;
    let mut out = [last; 4];
    out[..codes.len()].copy_from_slice(&codes);
    Some(out)
}

/// A Halo 1 vehicle placement's multiplayer spawn flags (`u16` at
/// `+0x5a`; its multiplayer team the byte at `+0x58`): bits 0 to 3 the
/// game types whose default vehicle set places it (Slayer, CTF, King of
/// the Hill, Oddball), bits 8 to 11 the ones a custom set may.
pub const VEHICLE_SPAWN_FLAGS: usize = 0x5a;

/// The game-type slots of a Halo 1 vehicle placement `raw` (the `0x78`
/// bytes) from a map of cache version `version`.
///
/// V: on the Xbox disc every vehicle placement of every multiplayer map
/// has the word at [`VEHICLE_SPAWN_FLAGS`] zero (Blood Gulch's eight
/// among them), and the Xbox game places them in every game type: the
/// Xbox engine reads no such flags, so an Xbox map's vehicle gets every
/// engine (12). A Custom Edition map sets them (Danger Canyon's: `0x0f0f`,
/// `0x0f02`, `0x0d09`, `0x0f00`), and its vehicle gets the codes of its
/// default bits (Slayer 2, CTF 1, King of the Hill 0, Oddball 3); `None`
/// when it has none (it is placed only by a custom vehicle set, which
/// Halo 2's variants do not have).
pub fn vehicle_slots(version: u32, raw: &[u8]) -> Option<[i16; 4]> {
    if version != h1_map::CE_VERSION {
        return Some([game_types::ALL; 4]);
    }
    let flags = u16::from_le_bytes(raw.get(VEHICLE_SPAWN_FLAGS..VEHICLE_SPAWN_FLAGS + 2)?.try_into().ok()?);
    const DEFAULTS: [(u16, i16); 4] = [(0, 2), (1, 1), (2, 0), (3, 3)];
    let codes: Vec<i16> = DEFAULTS.iter().filter(|(bit, _)| flags & (1 << bit) != 0).map(|&(_, c)| c).collect();
    let last = *codes.last()?;
    let mut out = [last; 4];
    out[..codes.len()].copy_from_slice(&codes);
    Some(out)
}

impl Halo1Spawn {
    /// Whether it spawns a vehicle (a `vehc`) rather than an item (`itmc`).
    pub fn is_vehicle(&self) -> bool {
        matches!(self.source, SpawnSource::Vehicle(_))
    }
}

/// Every item and vehicle spawn of a Halo 1 map, as Halo 1 objects.
pub fn plan_objects(h1: &H1Map) -> Result<Vec<Halo1Spawn>> {
    let mp = h1.multiplayer()?;
    let mut out = mp
        .equipment
        .iter()
        .map(|e| item_spawn(h1, e))
        .collect::<Result<Vec<_>>>()?;
    for (i, v) in mp.vehicles.iter().enumerate() {
        if let Some(tag) = vehicle_tag(h1, &mp, i, v)? {
            out.push(vehicle_spawn(h1, tag, v)?);
        }
    }
    Ok(out)
}

pub(crate) fn vehicle_spawn(
    h1: &H1Map,
    tag: &h1_map::Tag,
    v: &h1_map::scenario::ObjectPlacement,
) -> Result<Halo1Spawn> {
    let name = tag.name.as_str();
    let named = |reason: String| Error::no_rebuild(&h1.header().name, name, reason);
    let body = h1.tag_data(tag).map_err(|e| named(e.to_string()))?;
    let controller = body
        .get(0x2f4..0x2f6)
        .ok_or_else(|| named("missing vehicle type".into()))?;
    let class = match u16::from_le_bytes([controller[0], controller[1]]) {
        0 => 3,     // tank: heavy vehicle
        1 => 1,     // jeep: primary light vehicle
        3 | 5 => 4, // aircraft
        4 => 2,     // hover scout: secondary light vehicle
        6 => 6,     // stationary: primary turret
        other => return Err(named(format!("unsupported vehicle controller {other}"))),
    };
    let [x, y, z] = v.position;
    Ok(Halo1Spawn {
        collection: name.to_owned(),
        items: vec![Halo1Item {
            group: *b"vehi",
            name: name.to_owned(),
            weight: 1.0,
        }],
        collection_respawn: 0,
        position: [x, y, z + vehicle_tag_depth(h1, tag)?],
        facing: v.rotation[0],
        respawn: vehicle_respawn(class).respawn,
        slots: vehicle_slots(h1.header().version, &v.raw),
        source: SpawnSource::Vehicle(class),
    })
}

/// How a vehicle spawn's netgame equipment entry respawns its vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleRespawn {
    /// Entry flags (`+0x00`): bit 1 deletes the entry's old vehicle when
    /// the new one spawns.
    pub flags: u32,
    /// Respawn time (`+0x0e`).
    pub respawn: u16,
    /// Abandon limit (`+0x10`).
    pub abandon: i16,
    /// Respawn mode (`+0x12`).
    pub mode: i16,
}

/// The netgame equipment entry form a vehicle of `class` (the entry's
/// type byte, as [`vehicle_spawn`] gives it) is written with: Coagulation's
/// (Blood Gulch's Halo 2 base) entry of that type. Halo 1 places
/// multiplayer vehicles with no respawn fields (its variant times them).
///
/// E, the tick `0x0015ae70`: in respawn mode 0 (the template's) a vehicle
/// more than 1 unit from its spot (`[0x0045dbc0]` 1.0, squared, at
/// `0x0015b0df`) arms the countdown; at zero the spawner `0x0015aad0` runs,
/// and only with flags bit 1 (`0x0015b156`) is the old vehicle deleted
/// first (`0x0015b19f`). A converted Blood Gulch therefore spawned a
/// second scorpion into the first one once it had settled a unit off its
/// spot, every 30 updates (the default time, `[0x0045dcfc]`, for a
/// collection time of 0, `0x0015ac50`): they threw each other over, and
/// those moved further, so it went on (2026-12-05 game run, 20 scorpions
/// for 2 spawns). Mode 1 arms only on the object's `+0x10a` bit 2
/// (`0x0015b06d`); a vehicle left away from its spot is taken back by the
/// abandon count (`0x0015af7d`..`0x0015b02e`, past the abandon limit with
/// nobody in it), and flags bit 1 deletes it as its replacement spawns.
///
/// V: every retail multiplayer vehicle entry (58 on the disc, 23 on the
/// Map Pack) holds mode 1, and 54 and 21 of them flags bit 1 (the rest
/// are turrets); Coagulation's 12 all hold flags 2, mode 1, and per type
/// these times (`tests/h2_scenario.rs`,
/// `retail_vehicle_entries_respawn_by_mode_1`).
pub fn vehicle_respawn(class: u8) -> VehicleRespawn {
    let (respawn, abandon) = match class {
        1 => (75, 90),
        2 => (50, 90),
        4 => (110, 90),
        6 => (100, 120),
        // 3 and 5, the heavy slots.
        _ => (100, 160),
    };
    VehicleRespawn {
        flags: 2,
        respawn,
        abandon,
        mode: 1,
    }
}

fn item_spawn(h1: &H1Map, e: &h1_map::scenario::NetgameEquipment) -> Result<Halo1Spawn> {
    let ic = h1.item_collection(e.item.id)?;
    let mut items = Vec::with_capacity(ic.permutations.len());
    for p in ic.permutations {
        let t = h1.tag(p.item.id)?;
        items.push(Halo1Item {
            group: t.group.0.to_be_bytes(),
            name: t.name.clone(),
            weight: p.weight,
        });
    }
    Ok(Halo1Spawn {
        collection: h1.tag(e.item.id)?.name.clone(),
        items,
        collection_respawn: ic.spawn_time,
        position: e.position,
        facing: e.facing,
        respawn: e.spawn_time,
        slots: item_slots(e.game_types),
        source: SpawnSource::Equipment(e.game_types, e.team),
    })
}

/// How far the Halo 1 vehicle `name`'s render model reaches below its
/// origin (0 when it does not, or it names no model; a model that does
/// not read is an error naming the vehicle): what a vehicle spawn is
/// raised by, so the vehicle does not start in the floor.
///
/// V: Halo 1 places a vehicle's origin on the floor (every Blood Gulch
/// vehicle placement is 0.001 above the structure's collision), and the
/// hover vehicles reach below it: the ghost's hull to 0.143 under its
/// origin (`h1_objects/tests/vehicle_ground_disc.rs`). Halo 1's own mass
/// points lifted it once spawned; in Halo 2 the converted ghost started
/// 0.14 into the ground and stayed there.
pub fn vehicle_depth(h1: &H1Map, name: &str) -> Result<f32> {
    let t = h1
        .find(h1_map::Group::new(b"vehi"), name)
        .ok_or_else(|| Error::no_rebuild(&h1.header().name, name, "not a vehicle"))?;
    vehicle_tag_depth(h1, t)
}

fn vehicle_tag_depth(h1: &H1Map, t: &h1_map::Tag) -> Result<f32> {
    let named = |why: String| {
        Error::no_rebuild(&h1.header().name, &t.name, format!("vehicle depth: {why}"))
    };
    let r = h1_map::TagRef::read(h1.tag_data(t)?, VEHI_MODEL)
        .ok_or_else(|| named("model reference does not read".into()))?;
    // A vehicle with no model has nothing to reach below its origin.
    if r.id.is_none() {
        return Ok(0.0);
    }
    let mode = h1.tag(r.id)?;
    let (m, _) = h1_assets::models::model_from_map(h1, mode, &Default::default())
        .map_err(|e| named(format!("model {}: {e}", mode.name)))?;
    let lowest = m
        .geometries
        .iter()
        .flat_map(|g| &g.parts)
        .flat_map(|p| &p.vertices)
        .map(|v| v.position[2])
        .reduce(f32::min);
    Ok(lowest.map_or(0.0, |z| (-z).max(0.0)))
}

/// A Halo 1 object's render model reference (`obje +0x28`).
const VEHI_MODEL: usize = 0x28;

/// A collection the Halo 1 sandbox adds after its objects: one per Halo 1
/// item collection (or vehicle) some spawn uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Halo1Collection {
    /// `itmc` or `vehc`.
    pub group: [u8; 4],
    /// Halo 1's collection (or vehicle) name.
    pub name: String,
    /// `(object index among the converted tags, weight)`.
    pub entries: Vec<(usize, f32)>,
    /// Respawn seconds, root `i16` at `+8`.
    pub respawn: u16,
}

impl Halo1Collection {
    /// The collection's root: the entries block at `+0` (`0x10` each:
    /// weight `+0`, the object's reference `+4`, variant `+0xc` none) and
    /// the respawn time at `+8`. `object` gives each entry's datum.
    pub fn root(
        &self,
        object: impl Fn(usize) -> TagId,
    ) -> std::result::Result<Block, tags::defs::DefError> {
        use tags::defs::{self, Defs, Val};

        let group = FourCC(self.group);
        let d = Defs::builtin()
            .group(group)
            .filter(|_| matches!(&self.group, b"itmc" | b"vehc"))
            .ok_or_else(|| defs::DefError {
                path: self.name.clone(),
                why: format!("invalid collection group {group}"),
            })?;
        let entry = d.child("entries").expect("collection entries");
        let mut choices = Vec::with_capacity(self.entries.len());
        for &(id, weight) in &self.entries {
            let mut r = defs::default_record(entry);
            r.set("weight", Val::Float(weight))?;
            // The map builder resolves the object's group from its datum.
            r.set("object", Val::tag(FourCC([0; 4]), object(id)))?;
            choices.push(r);
        }
        let mut r = defs::default_record(d);
        r.set("entries", Val::Block(choices))?;
        r.set("respawn_time", Val::Int(i64::from(self.respawn as i16)))?;
        defs::to_built(d, &r, &mut |_| None)
    }
}

/// The netgame equipment type (`+0x14`) of an item spawn whose first item
/// is the Halo 1 object `name` of `group`, by the words of its path. V, on
/// every retail multiplayer map: weapons 0, grenades 8, powerups 9;
/// vehicles 1 (warthogs), 2 (ghost), 3 (scorpion), 4 (banshee). The
/// engine's spawner switches on it (E `0x0015b0ef`): 0 and 8..9 go
/// through the game variant's weapon and powerup settings, 1..7 through
/// its vehicle settings. Equipment that is neither a grenade nor a
/// weapon (the health pack, ammunition) is a powerup.
pub fn halo1_netgame_type(group: [u8; 4], name: &str) -> u8 {
    let path = name.to_ascii_lowercase();
    match &group {
        b"eqip" if !path.contains("ammo") && path.contains("grenade") => 8,
        b"eqip" => 9,
        b"vehi" if path.contains("ghost") => 2,
        b"vehi" if path.contains("scorpion") => 3,
        b"vehi" if path.contains("banshee") => 4,
        b"vehi" => 1,
        _ => 0,
    }
}

fn collect_spawns(
    map: &str,
    source: Vec<Halo1Spawn>,
    mut object: impl FnMut([u8; 4], &str) -> std::result::Result<usize, String>,
) -> Result<(Vec<Halo1Collection>, Vec<(Halo1Spawn, usize, u8)>)> {
    // Each Halo 1 collection some spawn uses, built once, and the spawns
    // naming it (collection index, netgame type).
    let mut collections: Vec<Halo1Collection> = Vec::new();
    // Each collection's netgame type: its first converted item's class
    // (weapons, grenades, powerups, a vehicle's).
    let mut spawns: Vec<(Halo1Spawn, usize, u8)> = Vec::new();
    let mut kinds = Vec::new();
    for sp in source {
        let group = if sp.is_vehicle() { *b"vehc" } else { *b"itmc" };
        let c = match collections
            .iter()
            .position(|c| c.group == group && c.name == sp.collection)
        {
            Some(c) => c,
            None => {
                let first = sp.items.first().ok_or_else(|| {
                    Error::no_rebuild(
                        map,
                        &sp.collection,
                        format!("empty collection at {:?}", sp.position),
                    )
                })?;
                let kind = match sp.source {
                    SpawnSource::Vehicle(class) => class,
                    SpawnSource::Equipment(..) => halo1_netgame_type(first.group, &first.name),
                };
                let mut entries = Vec::with_capacity(sp.items.len());
                for it in &sp.items {
                    let k = object(it.group, &it.name)
                        .map_err(|why| Error::no_rebuild(map, &it.name, why))?;
                    entries.push((k, it.weight));
                }
                collections.push(Halo1Collection {
                    group,
                    name: sp.collection.clone(),
                    entries,
                    respawn: sp.collection_respawn,
                });
                kinds.push(kind);
                collections.len() - 1
            }
        };
        spawns.push((sp, c, kinds[c]));
    }
    Ok((collections, spawns))
}

/// Refuses a level whose item and vehicle spawns don't fit Halo 2's
/// netgame equipment block, before any object converts, naming the block,
/// the counts and the limit. Each spawn takes one entry; the engine keeps
/// a state slot per entry, allocated for `map::limits::Limits::ENGINE`
/// entries (`scenario_layout::BlockDef::max_count`;
/// docs/engine/engine/netgame-equipment.md). Retail's array held 100 (E
/// `0x15acf4`); Icefields needs 130 (106 items and 24 vehicles).
fn spawn_room(level: &str, placed: &[Halo1Spawn], present: usize) -> Result<()> {
    let def = scenario_edit::layout::block(BlockKind::NetgameEquipment);
    let Some(max) = def.max_count else { return Ok(()) };
    let vehicles = placed.iter().filter(|s| s.is_vehicle()).count();
    let items = placed.len() - vehicles;
    let need = present + placed.len();
    if need <= max {
        return Ok(());
    }
    Err(Error::no_rebuild(
        level,
        "item and vehicle spawns",
        format!(
            "{items} item and {vehicles} vehicle spawns need {need} {} entries; \
             the engine's entry limit is {max}",
            def.label
        ),
    ))
}

fn write_spawn(
    scenario: &mut Scenario,
    mut entry: Vec<u8>,
    sp: &Halo1Spawn,
    group: [u8; 4],
    id: TagId,
    kind: u8,
    slots: [i16; 4],
) -> Result<()> {
    let e = BlockKind::NetgameEquipment;
    // Every entry's four game-type slots: the template's are zero, which
    // matches King of the Hill alone, so a weapon, grenade or vehicle
    // left with them never spawned under any other engine.
    let at = game_types::ITEM_SLOTS as usize;
    for (i, slot) in slots.iter().enumerate() {
        entry[at + 2 * i..at + 2 + 2 * i].copy_from_slice(&slot.to_le_bytes());
    }
    if kind == 9 {
        if let SpawnSource::Equipment(_, team) = sp.source {
            // The team is in the same slot as on the source netgame
            // equipment.
            entry[0xc..0xe].copy_from_slice(&team.to_le_bytes());
        }
    }
    // The scenario editor can write the placement fields. The reference
    // names a collection the builder will add after the converted objects.
    entry[NETGAME_ITEM..NETGAME_ITEM + 4].copy_from_slice(&FourCC(group).as_u32().to_le_bytes());
    entry[NETGAME_ITEM + 4..NETGAME_ITEM + 8].copy_from_slice(&id.0.to_le_bytes());
    let i = scenario.add(e, entry)?;
    scenario.set(e, i, "position", Value::Vec3(sp.position))?;
    scenario.set(e, i, "orientation", Value::Vec3([sp.facing, 0.0, 0.0]))?;
    scenario.set(e, i, "respawn time", Value::Int(sp.respawn.into()))?;
    scenario.set(e, i, "type", Value::Int(kind.into()))?;
    if let SpawnSource::Vehicle(class) = sp.source {
        let r = vehicle_respawn(class);
        scenario.set(e, i, "flags", Value::Int(r.flags.into()))?;
        scenario.set(e, i, "abandon limit", Value::Int(r.abandon.into()))?;
        scenario.set(e, i, "respawn mode", Value::Int(r.mode.into()))?;
    }
    Ok(())
}

/// A Halo 1 multiplayer map's conversion short of writing a map: the
/// structure, spawns and flags ([`super::prepare_plan`]), then every item
/// and vehicle spawn placing its Halo 1 object from `objects`. A failed
/// object conversion names its source tag and map.
pub fn prepare_halo1<R: Read + Seek>(
    h1: &H1Map,
    source_sha256: content_hash::Sha256,
    base: &mut Map<R>,
    objects: &mut dyn Halo1Objects,
) -> Result<Prepared> {
    let plan = spawn_points_and_flags(&h1.multiplayer()?);
    let p = prepare_plan(h1, source_sha256, base, plan)?;
    prepare_objects(h1, p, base.index_slots() as usize, objects)
}

pub(super) fn prepare_objects(
    h1: &H1Map,
    mut p: Prepared,
    first: usize,
    objects: &mut dyn Halo1Objects,
) -> Result<Prepared> {
    let template = p
        .scenario
        .new_entry(BlockKind::NetgameEquipment, None, None)?;
    let mut applied = std::mem::take(&mut p.applied);
    // A spawn in no game type Halo 2 has is not written: said, not placed.
    let (placed, unplaced): (Vec<_>, Vec<_>) =
        plan_objects(h1)?.into_iter().partition(|sp| sp.slots.is_some());
    for sp in unplaced {
        let types = match sp.source {
            SpawnSource::Equipment(types, _) => {
                types.map(|t| t.name()).join(", ")
            }
            SpawnSource::Vehicle(_) => "no default vehicle set".to_owned(),
        };
        applied.unresolved.push(format!(
            "{} at {:?}: in no Halo 2 game type (Halo 1's: {types})",
            sp.collection, sp.position
        ));
    }
    spawn_room(
        &h1.header().name,
        &placed,
        p.scenario.block(BlockKind::NetgameEquipment).len(),
    )?;
    let (mut collections, spawns) = collect_spawns(
        &h1.header().name,
        placed,
        |group, name| objects.object(group, name),
    )?;
    // The player who picks the Chief: Halo 1's multiplayer biped, converted
    // like the objects. The Elite stays the base's `elite_mp`.
    let player_name = &player_biped(h1)?
        .ok_or_else(|| {
            Error::no_rebuild(
                &h1.header().name,
                "player biped",
                "the globals' multiplayer information names no unit",
            )
        })?
        .name;
    let player_biped = Some(added_datum(
        first
            + objects
                .object(*b"bipd", player_name)
                .map_err(|e| Error::no_rebuild(&h1.header().name, player_name, e))?,
    ));
    let mut scenery = plan_scenery(h1, objects, first, &mut applied.unresolved)?;
    p.fixtures = plan_fixtures(h1, objects, first, scenery.placements.len() as u32)?;
    merge_scenery_collision(objects, &mut p, &mut scenery, &mut applied.unresolved)?;
    // The player's first-person arms: Halo 1's, which Halo 1's
    // first-person graphs name node for node (the engine binds them by
    // name; Halo 2's arms match no node of them).
    let player_hands = match crate::globals::h1_first_person_hands(h1)? {
        Some(id) => Some(added_datum(
            first
                + objects.first_person_arms(id).map_err(|e| {
                    Error::no_rebuild(
                        &h1.header().name,
                        h1.tag(id).map_or("first-person arms", |t| &t.name),
                        e,
                    )
                })?,
        )),
        None => None,
    };
    // Halo 1's grenade types, converted like the objects.
    let mut grenades = Vec::new();
    for g in crate::globals::h1_grenades(h1)? {
        let mut one = |id: Option<h1_map::TagId>, group: [u8; 4]| -> Result<Option<TagId>> {
            let Some(id) = id else { return Ok(None) };
            let tag = h1.tag(id)?;
            let k = objects
                .object(group, &tag.name)
                .map_err(|e| Error::no_rebuild(&h1.header().name, &tag.name, e))?;
            Ok(Some(added_datum(first + k)))
        };
        grenades.push(crate::globals::Grenade {
            maximum: g.maximum,
            equipment: one(g.equipment, *b"eqip")?,
            projectile: one(g.projectile, *b"proj")?,
        });
    }
    let starting = plan_starting_equipment(h1, objects, &mut collections)?;
    let objects_out = objects.take();
    // The collections follow the objects.
    let after = first + objects_out.count;
    let s = &mut p.scenario;
    for (sp, c, kind) in &spawns {
        write_spawn(
            s,
            template.clone(),
            sp,
            collections[*c].group,
            added_datum(after + c),
            *kind,
            sp.slots.expect("spawns in no Halo 2 game type are left out above"),
        )?;
        applied.counts[2] += 1;
        if sp.is_vehicle() {
            applied.vehicles += 1;
        }
    }
    // The starting equipment names the Halo 1 collections made for it.
    let k = BlockKind::StartingEquipment;
    while !s.block(k).is_empty() {
        s.remove(k, s.block(k).len() - 1)?;
    }
    for row in starting {
        let mut entry = s.new_entry(k, None, None)?;
        entry[..12].copy_from_slice(&row.filters);
        for (at, collection) in STARTING_EQUIPMENT_COLLECTIONS
            .into_iter()
            .zip(row.collections)
        {
            let id = collection.map_or(TagId::NULL, |index| added_datum(after + index));
            entry[at..at + 4].copy_from_slice(&FourCC(*b"itmc").as_u32().to_le_bytes());
            entry[at + 4..at + 8].copy_from_slice(&id.0.to_le_bytes());
        }
        s.add(k, entry)?;
    }
    let tags_out = with_collections(objects_out, first, collections);
    p.applied = applied;
    p.objects = Some(tags_out);
    p.objects_first = first;
    p.player_biped = player_biped;
    p.scenery = Some(scenery);
    p.player_hands = player_hands;
    p.grenades = grenades;
    p.read_pickup_text(h1)?;
    Ok(p)
}

/// The starting equipment's collection references (`scnr +0x128`,
/// `0x9c` each, five `itmc` references from `+0x3c`, 8 apart). E: with the
/// variant's starting weapon at 0 (the map's default, which most built-in
/// variants hold), `0x0019ef40` rolls them (`0x0019efef`, `0x0019f1a0`)
/// for the player's weapons.
pub const STARTING_EQUIPMENT_COLLECTIONS: [usize; 5] = [0x3c, 0x44, 0x4c, 0x54, 0x5c];

struct StartingEquipment {
    filters: [u8; 12],
    collections: [Option<usize>; 5],
}

/// H1 starting equipment rows have flags, four game-type selectors and
/// collection references at +0x3c (16 bytes apart). The H2 spawn code
/// reads the same selectors and rolls its five compact references. The
/// map's rows are Halo 1's custom starting equipment, which Halo 1's
/// built-in variants mostly use (Slayer, CTF, ...); after them comes the
/// generic row ([`plan_generic_equipment`]).
fn plan_starting_equipment(
    h1: &H1Map,
    objects: &mut dyn Halo1Objects,
    collections: &mut Vec<Halo1Collection>,
) -> Result<Vec<StartingEquipment>> {
    let (at, stride) = h1_map::scenario::layout::STARTING_EQUIPMENT;
    let scnr = h1.tag_data(h1.scenario())?;
    let space = h1.tag_space();
    let mut rows = Vec::new();
    for src in space.block_at(scnr, at, stride)? {
        let mut row = StartingEquipment {
            filters: src[..12].try_into().expect("starting equipment header"),
            collections: [None; 5],
        };
        for i in 0..6 {
            let r = h1_map::TagRef::read(src, 0x3c + 16 * i).expect("starting equipment reference");
            if r.id.is_none() {
                continue;
            }
            let tag = h1.tag(r.id)?;
            if i >= row.collections.len() {
                return Err(Error::no_rebuild(
                    &h1.header().name,
                    &tag.name,
                    "sixth starting collection has no H2 slot",
                ));
            }
            let existing = collections
                .iter()
                .position(|c| c.group == *b"itmc" && c.name == tag.name);
            let index = if let Some(index) = existing {
                index
            } else {
                let collection = h1.item_collection(r.id)?;
                let mut entries = Vec::new();
                for p in collection.permutations {
                    let item = h1.tag(p.item.id)?;
                    let index = objects
                        .object(item.group.0.to_be_bytes(), &item.name)
                        .map_err(|why| Error::no_rebuild(&h1.header().name, &item.name, why))?;
                    entries.push((index, p.weight));
                }
                collections.push(Halo1Collection {
                    group: *b"itmc",
                    name: tag.name.clone(),
                    entries,
                    respawn: collection.spawn_time,
                });
                collections.len() - 1
            };
            row.collections[i] = Some(index);
        }
        rows.push(row);
    }
    rows.extend(plan_generic_equipment(h1, objects, collections)?);
    Ok(rows)
}

/// Halo 1's unit weapons: the `unit` block at `+0x2d8`, `0x24` each, a
/// `weap` reference at `+0`. E: the unit's initial weapons `0x000449e0`
/// read its count at `+0x2d8`, its elements at `+0x2dc` and each datum at
/// `+0xc` (`0x00044a13`..`0x00044a3c`), and give each (`0x00044a91`).
pub const H1_UNIT_WEAPONS: (usize, usize) = (0x2d8, 0x24);

/// The game-type selector Halo 1 and Halo 2 both read as "all games"
/// (Halo 1 `0x001023df`, Halo 2 `0x0015a0db`).
pub const ALL_GAME_TYPES: i16 = 12;

/// Where the generic starting equipment's collections are named.
pub const GENERIC_EQUIPMENT_COLLECTIONS: &str = r"item collections\generic starting equipment";

/// Halo 1's generic starting equipment as a last row that matches every
/// game type: the multiplayer biped's own weapons (`unit +0x2d8`), in
/// order, with Halo 2's grenades (flags 0). Halo 1 gives a spawning
/// player its biped's weapons (`0x000449e0`) and then, unless the variant
/// asks for generic equipment, the first scenario row whose game type
/// matches replaces them (`0x00107bfb`..`0x00107c1b` -> `0x001078e0`).
/// When no row matches, the player keeps the biped's weapons. Halo 2
/// gives weapons only from a matching row (`0x0019ef40`) and stops at the
/// first one, so the map's rows come first and this row covers what they
/// leave out. `None` when the biped holds no weapon.
fn plan_generic_equipment(
    h1: &H1Map,
    objects: &mut dyn Halo1Objects,
    collections: &mut Vec<Halo1Collection>,
) -> Result<Option<StartingEquipment>> {
    let Some(biped) = player_biped(h1)? else {
        return Ok(None);
    };
    let bytes = h1.tag_data(biped)?;
    let mut row = StartingEquipment {
        filters: generic_filters(),
        collections: [None; 5],
    };
    let mut slot = 0;
    for e in h1
        .tag_space()
        .block_at(bytes, H1_UNIT_WEAPONS.0, H1_UNIT_WEAPONS.1)?
    {
        let r = h1_map::TagRef::read(e, 0).expect("unit weapon reference");
        if r.id.is_none() {
            continue;
        }
        let weapon = h1.tag(r.id)?;
        if slot == row.collections.len() {
            return Err(Error::no_rebuild(
                &h1.header().name,
                &weapon.name,
                "sixth generic starting weapon has no H2 slot",
            ));
        }
        let object = objects
            .object(weapon.group.0.to_be_bytes(), &weapon.name)
            .map_err(|why| Error::no_rebuild(&h1.header().name, &weapon.name, why))?;
        let collection = format!("{GENERIC_EQUIPMENT_COLLECTIONS}\\{}", weapon.name);
        let index = match collections
            .iter()
            .position(|c| c.group == *b"itmc" && c.name == collection)
        {
            Some(index) => index,
            None => {
                collections.push(Halo1Collection {
                    group: *b"itmc",
                    name: collection,
                    entries: vec![(object, 1.0)],
                    respawn: 0,
                });
                collections.len() - 1
            }
        };
        row.collections[slot] = Some(index);
        slot += 1;
    }
    Ok((slot > 0).then_some(row))
}

/// The generic row's header: flags 0 (Halo 2's grenades), then the four
/// game-type selectors, the first [`ALL_GAME_TYPES`].
fn generic_filters() -> [u8; 12] {
    let mut f = [0u8; 12];
    f[4..6].copy_from_slice(&ALL_GAME_TYPES.to_le_bytes());
    f
}

/// `objects` followed by `collections`, whose entries name the objects
/// by their datums once added from slot `first`.
fn with_collections(
    objects: ObjectTags,
    first: usize,
    collections: Vec<Halo1Collection>,
) -> ObjectTags {
    let ObjectTags {
        count,
        install,
        after,
        mut notes,
        hud_swaps,
        hud_sensor,
    } = objects;
    for c in &collections {
        notes.push(format!(
            "{} {}: {} item(s), respawn {} s",
            String::from_utf8_lossy(&c.group),
            c.name,
            c.entries.len(),
            c.respawn
        ));
    }
    ObjectTags {
        // The collections come after the objects: the pairs' indices hold.
        hud_swaps,
        hud_sensor,
        count: count + collections.len(),
        install: Box::new(move |set| {
            let mut ids = install(set)?;
            for c in &collections {
                let g = FourCC(c.group);
                if c.group == *b"vehc" {
                    for &(k, _) in &c.entries {
                        if ids.get(k).and_then(|id| set.tag(*id)).map(|t| t.group)
                            != Some(FourCC(*b"vehi"))
                        {
                            return Err(format!(
                                "{}: vehicle collection {} needs rebuilt vehi at index {k}",
                                set.name, c.name
                            ));
                        }
                    }
                }
                set.add_group(g, None, None);
                let root = c
                    .root(|k| added_datum(first + k))
                    .map_err(|e| e.to_string())?;
                ids.push(
                    set.add_tag(g, &c.name, TagPayload::Built(root))
                        .map_err(|e| e.to_string())?,
                );
            }
            Ok(ids)
        }),
        after,
        notes,
    }
}

/// `scnr +0x50`: scenery placements (`0x5c` each, E: the object type
/// table `0x00468630`; `scenario_edit::layout`).
pub const SCENERY_PLACEMENTS: u32 = 0x50;
pub const SCENERY_PLACEMENT: usize = 0x5c;
/// `scnr +0x58`: the scenery palette (`0x28` each, the `scen` reference
/// first).
pub const SCENERY_PALETTE: u32 = 0x58;
pub const SCENERY_PALETTE_ENTRY: usize = 0x28;
/// The high word of a converted placement's unique ID (`+0x28`), as
/// `h1_campaign` writes them.
pub const UNIQUE_ID_HIGH: u32 = 0x4831;
/// Halo 2's scenery object type (`+0x2e` of a placement).
const SCENERY_TYPE: u8 = 6;

/// Halo 1's scenery as Halo 2 scenario blocks: the palette (each a
/// converted `scen`'s datum once added) and the placements. Written into
/// the scenario of a fresh build ([`crate::fresh`]), which lays the
/// scenario out anew; the pinned build can't grow its palette.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scenery {
    /// The palette: one converted `scen` per Halo 1 palette entry that
    /// converted, in Halo 1's order.
    pub palette: Vec<TagId>,
    /// The placements, [`SCENERY_PLACEMENT`] bytes each.
    pub placements: Vec<Vec<u8>>,
    /// Source placements for which Halo 1 creates no object.
    pub empty_placements: usize,
    /// Each placement written, as Halo 1 has it, in order.
    pub placed: Vec<PlacedScenery>,
    /// Placements whose collision joined the level's
    /// ([`merge_scenery_collision`]).
    pub solid: usize,
}

/// A placed Halo 1 scenery object: its tag, where it stands, and whether
/// it is there from the start (Halo 1's "not placed automatically" bit,
/// `+4` bit 0, clear).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedScenery {
    pub name: String,
    /// Position (`+8`).
    pub position: [f32; 3],
    /// Yaw, pitch and roll in radians (`+0x14`).
    pub rotation: [f32; 3],
    pub at_start: bool,
}

impl Scenery {
    /// The palette block (`+0x58`).
    pub fn palette_block(&self) -> Block {
        let mut b = Block::zeroed(SCENERY_PALETTE_ENTRY * self.palette.len());
        for (k, id) in self.palette.iter().enumerate() {
            b.tag_ref((k * SCENERY_PALETTE_ENTRY) as u32, *id);
        }
        b
    }

    /// The placements block (`+0x50`).
    pub fn placements_block(&self) -> Block {
        Block::new(self.placements.concat())
    }
}

/// One Halo 2 scenery placement from Halo 1's (`0x48`: `i16` palette
/// index `+0`, `u16` flags `+4`, position `+8`, rotation `+0x14`), on
/// palette entry `palette`: no name, Halo 1's "not placed automatically"
/// bit, unique ID `unique`, the fields `h1_campaign` writes on every
/// placement.
pub fn scenery_placement(h1: &[u8], palette: u16, unique: u32) -> Vec<u8> {
    let mut b = vec![0u8; SCENERY_PLACEMENT];
    b[0..2].copy_from_slice(&palette.to_le_bytes());
    b[2..4].copy_from_slice(&u16::MAX.to_le_bytes());
    let flags = u32::from(u16::from_le_bytes([h1[4], h1[5]]) & 1);
    b[4..8].copy_from_slice(&flags.to_le_bytes());
    b[8..0x20].copy_from_slice(&h1[8..0x20]);
    b[0x28..0x2c].copy_from_slice(&(UNIQUE_ID_HIGH << 16 | unique).to_le_bytes());
    b[0x2c..0x2e].copy_from_slice(&u16::MAX.to_le_bytes());
    b[0x2e] = SCENERY_TYPE;
    b[0x2f] = 1;
    b[0x32..0x34].copy_from_slice(&u16::MAX.to_le_bytes());
    b
}

pub(crate) const MACHINE_PLACEMENTS: u32 = 0xa8;
pub(crate) const MACHINE_PALETTE: u32 = 0xb0;
const MACHINE_PLACEMENT: usize = 0x48;
const MACHINE_PALETTE_ENTRY: usize = 0x28;

#[derive(Default)]
pub(crate) struct Fixtures {
    pub palette: Vec<TagId>,
    pub placements: Vec<Vec<u8>>,
}

impl Fixtures {
    pub fn palette_block(&self) -> Block {
        let mut block = Block::zeroed(self.palette.len() * MACHINE_PALETTE_ENTRY);
        for (i, &id) in self.palette.iter().enumerate() {
            block.tag_ref((i * MACHINE_PALETTE_ENTRY) as u32, id);
        }
        block
    }

    pub fn patch_pinned(&self, mut map: Map<Cursor<Vec<u8>>>) -> Result<Map<Cursor<Vec<u8>>>> {
        let address = map
            .scenario()
            .and_then(|t| t.location)
            .ok_or(Error::Invalid("the pinned scenario has no payload"))?
            .address;
        let mut palette = Block::zeroed(self.palette.len() * MACHINE_PALETTE_ENTRY);
        for (i, id) in self.palette.iter().enumerate() {
            let at = i * MACHINE_PALETTE_ENTRY;
            palette.put_u32(at, FourCC(*b"mach").as_u32());
            palette.put_u32(at + 4, id.0);
        }
        let mut editor = map.edit();
        for (field, count, bytes) in [
            (MACHINE_PALETTE, self.palette.len(), palette.bytes),
            (
                MACHINE_PLACEMENTS,
                self.placements.len(),
                self.placements.concat(),
            ),
        ] {
            let offset = editor.append_metadata(&bytes, 16)?;
            let mut descriptor = Block::zeroed(8);
            descriptor.put_u32(0, count as u32);
            descriptor.put_u32(4, offset);
            editor.patch_metadata(address + field, &descriptor.bytes)?;
        }
        let mut out = Cursor::new(Vec::new());
        editor.write_to(&mut out)?;
        Ok(Map::from_reader(Cursor::new(out.into_inner()))?)
    }
}

fn plan_fixtures(
    h1: &H1Map,
    objects: &mut dyn Halo1Objects,
    first: usize,
    first_unique: u32,
) -> Result<Fixtures> {
    use crate::fixture::{Lighting, PALETTE, PLACEMENTS};

    let scnr = h1.tag_data(h1.scenario())?;
    let space = h1.tag_space();
    let palette = space.block_at(scnr, PALETTE.0, PALETTE.1)?;
    let mut out = Fixtures::default();
    for (index, row) in space
        .block_at(scnr, PLACEMENTS.0, PLACEMENTS.1)?
        .into_iter()
        .enumerate()
    {
        let slot = u16::from_le_bytes([row[0], row[1]]) as usize;
        let failure = |reason: &str| {
            Error::no_rebuild(&h1.header().name, format!("light fixture {index}"), reason)
        };
        let source = palette
            .get(slot)
            .and_then(|row| h1_map::TagRef::read(row, 0))
            .filter(|r| !r.id.is_none())
            .ok_or_else(|| failure("placement has no fixture palette entry"))?;
        let tag = h1.tag(source.id)?;
        if row[2..4] != [0xff; 2] || row[0x28..0x2c] != [0xff; 4] {
            return Err(failure("named or grouped multiplayer light fixture"));
        }
        let lighting =
            Lighting::read(row).map_err(|e| Error::no_rebuild(&h1.header().name, &tag.name, e))?;
        let variant = objects
            .fixture(tag, lighting)
            .map_err(|e| Error::no_rebuild(&h1.header().name, &tag.name, e))?;
        let id = added_datum(first + variant);
        let slot = out
            .palette
            .iter()
            .position(|&existing| existing == id)
            .unwrap_or_else(|| {
                let slot = out.palette.len();
                out.palette.push(id);
                slot
            });
        let unique = first_unique + index as u32;
        let mut placement = scenery_placement(row, slot as u16, unique);
        placement.truncate(MACHINE_PLACEMENT);
        placement[0x2e] = 7;
        placement[0x34..0x3c].copy_from_slice(&row[0x28..0x30]);
        out.placements.push(placement);
    }
    Ok(out)
}

/// Converts Halo 1's scenery palette through `objects` (whose tags are
/// added from slot `first`) and plans its placements. Only H1's two
/// no-object sentinels count as empty placements.
pub fn plan_scenery(
    h1: &H1Map,
    objects: &mut dyn Halo1Objects,
    first: usize,
    _unresolved: &mut Vec<String>,
) -> Result<Scenery> {
    use h1_map::scenario::layout;
    let scnr = h1.tag_data(h1.scenario())?;
    let space = h1.tag_space();
    let palette = space.block_at(scnr, layout::SCENERY_PALETTE.0, layout::SCENERY_PALETTE.1)?;
    let mut out = Scenery::default();
    // Halo 1 palette index -> Halo 2's, and the tag's name.
    let mut index = Vec::new();
    for (i, e) in palette.iter().enumerate() {
        let named =
            |why: String| Error::no_rebuild(&h1.header().name, format!("scenery palette {i}"), why);
        let r = h1_map::TagRef::read(e, 0).ok_or_else(|| named("truncated reference".into()))?;
        if r.id.is_none() {
            index.push(None);
            continue;
        }
        let tag = h1.tag(r.id).map_err(|e| named(e.to_string()))?;
        if tag.group != h1_map::Group::new(b"scen") {
            return Err(named(format!("{} names a {}", tag.name, tag.group)));
        }
        let object = objects
            .object(*b"scen", &tag.name)
            .map_err(|e| Error::no_rebuild(&h1.header().name, &tag.name, e))?;
        let slot =
            i16::try_from(out.palette.len()).map_err(|_| named("palette exceeds i16".into()))?;
        index.push(Some((slot as u16, tag.name.clone())));
        out.palette.push(added_datum(first + object));
    }
    let placements = space.block_at(scnr, layout::SCENERY.0, layout::SCENERY.1)?;
    for (row, e) in placements.into_iter().enumerate() {
        let p = i16::from_le_bytes([e[0], e[1]]);
        match placement_entry(&h1.header().name, "scenery", row, p, &index)?
            .cloned()
            .flatten()
        {
            Some((k, name)) => {
                let unique = out.placements.len() as u32;
                out.placements.push(scenery_placement(e, k, unique));
                let f = |at: usize| f32::from_le_bytes(e[at..at + 4].try_into().expect("4"));
                out.placed.push(PlacedScenery {
                    name,
                    position: [f(8), f(0xc), f(0x10)],
                    rotation: [f(0x14), f(0x18), f(0x1c)],
                    at_start: u16::from_le_bytes([e[4], e[5]]) & 1 == 0,
                });
            }
            None => out.empty_placements += 1,
        }
    }
    Ok(out)
}

/// Puts the collision of every placed scenery object that has one into
/// the level's ([`crate::scenery_collision`]): the engine gives scenery no
/// Havok body, so Halo 1's rocks and trees are solid only as structure,
/// the way retail Halo 2 builds its rocks. Each placement there from the
/// start has its object's collision ([`Halo1Objects::collision`]) moved
/// to its place and merged into `p.collision`, its new leaves in the
/// cluster of the level leaf each stands in (`p.sound_leaves`); its
/// surfaces keep the substance of their source object collision material.
/// The object still draws as scenery, and its bounding centre is kept
/// open ([`crate::scenery_collision::POCKET`]). A placement whose
/// collision can't be read or doesn't fit Halo 2's packed fields fails the
/// map conversion, and so does a level whose objects' location searches
/// would spend the game thread's budget ([`check_placement_searches`]).
pub fn merge_scenery_collision(
    objects: &mut dyn Halo1Objects,
    p: &mut Prepared,
    scenery: &mut Scenery,
    _unresolved: &mut Vec<String>,
) -> Result<()> {
    use crate::collision::LevelBsp;
    use crate::scenery_collision::{Pose, merge_wide, narrow, transformed};
    type Read = (Vec<tags::collision::Bsp>, ([f32; 3], f32));
    let mut collisions: std::collections::HashMap<String, Read> = std::collections::HashMap::new();
    // The merge runs over the wide form: a retail level is widened here and
    // narrowed back to Halo 2's u16 form after its last piece.
    let retail_word = p.collision.retail().map(|b| b.unknown_00);
    let mut level = match &p.collision {
        LevelBsp::Retail(b) => level_geo::wide_bsp::from_tags(b),
        LevelBsp::Wide(w) => w.clone(),
    };
    let mut spheres = Vec::new();
    for placed in scenery.placed.iter().filter(|s| s.at_start) {
        let name = &placed.name;
        let (bsps, sphere) = match collisions.entry(name.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut bsps = objects
                    .collision(*b"scen", name)
                    .map_err(|e| Error::no_rebuild(&p.h1_name, name, e))?;
                for surface in bsps.iter_mut().flat_map(|bsp| &mut bsp.surfaces) {
                    let material = (None, surface.material);
                    let palette = &mut p.textures.collision;
                    let index = palette
                        .iter()
                        .position(|row| *row == material)
                        .unwrap_or_else(|| {
                            palette.push(material);
                            palette.len() - 1
                        });
                    surface.material = u16::try_from(index).map_err(|_| {
                        Error::no_rebuild(&p.h1_name, name, "collision material index overflow")
                    })?;
                }
                p.collision_materials = p.textures.collision.len();
                let sphere = if bsps.is_empty() {
                    ([0.0; 3], 0.0)
                } else {
                    objects
                        .bounding_sphere(*b"scen", name)
                        .map_err(|e| Error::no_rebuild(&p.h1_name, name, e))?
                };
                entry.insert((bsps, sphere))
            }
        };
        if bsps.is_empty() {
            continue;
        }
        let pose = Pose::placement(placed.position, placed.rotation);
        let centre = pose.point(sphere.0).map(|v| v as f32);
        spheres.push((name.clone(), placed.position, centre, sphere.1));
        let mut joined = false;
        for bsp in bsps.iter() {
            match transformed(bsp, &pose).and_then(|world| {
                merge_wide(&mut level, &world, |index| index, Some(centre))
            }) {
                Ok(m) => {
                    for l in m.stand_ins {
                        let c = p.sound_leaves.get(l).copied().unwrap_or(0);
                        p.sound_leaves.push(c);
                    }
                    joined |= m.slots > 0;
                }
                Err(e) => return Err(Error::no_rebuild(
                    &p.h1_name, name, format!("scenery collision at {:?}: {e}", placed.position),
                )),
            }
        }
        scenery.solid += usize::from(joined);
    }
    p.collision = match retail_word {
        Some(word) => LevelBsp::Retail(
            narrow(&level, word).map_err(|e| Error::no_rebuild(&p.h1_name, "scenery collision", e.to_string()))?,
        ),
        None => LevelBsp::Wide(level),
    };
    // The merged level as a whole, once: each piece was checked as it joined.
    crate::collision::check_bounds(p.collision.tree())
        .map_err(|e| Error::no_rebuild(&p.h1_name, "scenery collision", e.to_string()))?;
    check_placement_searches(p.collision.tree(), &spheres, crate::collision::MAX_PLACEMENT_SURFACE_TESTS)
        .map_err(|(what, e)| Error::no_rebuild(&p.h1_name, &what, e))
}

/// One placed object's bounding sphere, for [`check_placement_searches`]:
/// its name, position, bounding centre and radius.
pub type PlacedSphere = (String, [f32; 3], [f32; 3], f32);

/// Refuses, naming the worst placement, a level whose placed objects'
/// location searches would spend the game thread's budget: for each
/// object whose bounding centre the merged structure calls solid, the
/// volume search at its bounding radius (`0x000bf510`,
/// [`crate::collision::sphere_walk`]), summed against `max` (the import
/// passes [`crate::collision::MAX_PLACEMENT_SURFACE_TESTS`]).
pub fn check_placement_searches<T: crate::collision::Tree + ?Sized>(
    bsp: &T,
    spheres: &[PlacedSphere],
    max: usize,
) -> std::result::Result<(), (String, String)> {
    use crate::collision::{locate, sphere_walk};
    let (mut total, mut solid) = (0usize, 0usize);
    let mut worst: Option<(usize, usize)> = None;
    for (i, &(_, _, centre, radius)) in spheres.iter().enumerate() {
        if locate(bsp, centre).is_some() {
            continue;
        }
        solid += 1;
        let tests = sphere_walk(bsp, centre, radius).surface_tests;
        total = total.saturating_add(tests);
        if worst.is_none_or(|(_, w)| tests > w) {
            worst = Some((i, tests));
        }
    }
    match worst {
        Some((i, tests)) if total > max => {
            let (name, position, centre, radius) = &spheres[i];
            Err((
                name.clone(),
                format!(
                    "scenery location searches: {solid} placed objects' bounding centres are in \
                     solid and their volume searches make {total} surface tests, over the \
                     {max} the game thread's budget holds; the most, \
                     {tests}, at {position:?} (centre {centre:?}, radius {radius})"
                ),
            ))
        }
        _ => Ok(()),
    }
}

impl Prepared {
    fn read_pickup_text(&mut self, map: &H1Map) -> Result<()> {
        self.pickup_text = Some(
            h1_assets::text::multiplayer::PickupText::read(map, true)
                .map_err(|e| Error::Objects(format!("{} pickup text: {e}", self.h1_name)))?,
        );
        Ok(())
    }
}

/// The Halo 1 map's multiplayer player biped: the unit its globals'
/// multiplayer information names ([`crate::globals::h1_multiplayer_unit`]),
/// which Halo 1's spawn creates with no fallback. Found by datum, so a
/// protected map's made-up name serves. `None` when the globals name no
/// unit there; an error when the unit is not a `bipd`.
pub fn player_biped(h1: &H1Map) -> Result<Option<&h1_map::Tag>> {
    let Some(id) = crate::globals::h1_multiplayer_unit(h1)? else {
        return Ok(None);
    };
    let tag = h1.tag(id)?;
    if tag.group != h1_map::Group::new(b"bipd") {
        return Err(Error::no_rebuild(
            &h1.header().name,
            &tag.name,
            format!("the globals' multiplayer unit is a {}, not a bipd", tag.group),
        ));
    }
    Ok(Some(tag))
}

/// Adds `objects` to `set` and checks they landed where the placements
/// expect them.
pub(super) fn install(objects: &ObjectTags, first: usize, set: &mut TagSet) -> Result<()> {
    if set.slots.len() != first {
        return Err(Error::Invalid(
            "the Halo 1 objects must be the first tags added",
        ));
    }
    let ids = (objects.install)(set).map_err(Error::Objects)?;
    let want: Vec<TagId> = (0..objects.count).map(|k| added_datum(first + k)).collect();
    if ids != want {
        return Err(Error::Invalid(
            "the Halo 1 objects' datums moved from what the placements name",
        ));
    }
    (objects.after)(set, &ids).map_err(Error::Objects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{COLLECTION_ENTRY, COLLECTION_ROOT};

    #[test]
    fn added_tags_take_the_salt_of_their_slot() {
        // TagSet::from_map: slot n gets salt 0xe174 + n.
        assert_eq!(added_datum(0), TagId(0xe174_0000));
        assert_eq!(added_datum(0x1234), TagId(0xf3a8_1234));
    }

    #[test]
    fn a_collection_lists_each_object_at_its_weight_with_its_respawn_time() {
        use map::build::FixupKind;
        let c = Halo1Collection {
            group: *b"itmc",
            name: "weapons\\multiplayer\\random".into(),
            entries: vec![(3, 0.25), (7, 0.75)],
            respawn: 45,
        };
        let root = c.root(|k| added_datum(100 + k)).unwrap();
        assert_eq!(root.bytes.len(), COLLECTION_ROOT);
        assert_eq!(u16::from_le_bytes([root.bytes[8], root.bytes[9]]), 45);
        let [f] = root.fixups.as_slice() else {
            panic!("one block")
        };
        let FixupKind::Block { count, child } = &f.kind else {
            panic!("a block")
        };
        assert_eq!((f.offset, *count), (0, 2));
        assert_eq!(child.bytes.len(), 2 * COLLECTION_ENTRY);
        let w = |at: usize| f32::from_le_bytes(child.bytes[at..at + 4].try_into().unwrap());
        assert_eq!([w(0), w(COLLECTION_ENTRY)], [0.25, 0.75]);
        let refs: Vec<_> = child
            .fixups
            .iter()
            .map(|f| match f.kind {
                FixupKind::TagRef(id) => (f.offset, id),
                ref k => panic!("{k:?}"),
            })
            .collect();
        assert_eq!(refs, [(4, added_datum(103)), (0x14, added_datum(107))]);
    }

    #[test]
    fn unmatched_vehicle_is_rebuilt_once_and_placed_at_both_source_sites() {
        use h1_map::scenario::layout::{VEHICLE_PALETTE, VEHICLES};
        use h1_map::testing::{BASE, SCNR_ID, Spec, build_with_extra_tags, group, put};
        use map::build::FixupKind;

        const NAME: &str = r"vehicles\custom\ghost_transport";
        let mut built = build_with_extra_tags(
            &Default::default(),
            vec![Spec {
                group: b"vehi",
                parent: Some(b"unit"),
                name: NAME,
                data: Some(vec![0; 0x600]),
            }],
        );
        let scnr = built.data_at[0].unwrap();
        let id = built.data_at.len() - 1;
        let vehicle = built.data_at[id].unwrap();
        built.file[scnr..scnr + 0x600].fill(0);
        put(&mut built.file, vehicle + VEHI_MODEL + 12, u32::MAX);
        put(&mut built.file, vehicle + 0x2f4, 3); // dropship
        let palette = vehicle + 0x340;
        let rows = palette + 2 * VEHICLE_PALETTE.1;
        for (field, count, at) in [(VEHICLE_PALETTE.0, 2, palette), (VEHICLES.0, 4, rows)] {
            put(&mut built.file, scnr + field, count);
            put(
                &mut built.file,
                scnr + field + 4,
                BASE + (at - h1_map::HEADER_LEN) as u32,
            );
        }
        put(&mut built.file, palette, group(b"vehi"));
        put(&mut built.file, palette + 12, SCNR_ID + id as u32);
        put(&mut built.file, palette + VEHICLE_PALETTE.1 + 12, u32::MAX);
        for (row, index) in [0i16, -1, 1, 0].into_iter().enumerate() {
            let at = rows + row * VEHICLES.1;
            built.file[at..at + 2].copy_from_slice(&index.to_le_bytes());
            put(&mut built.file, at + 8, (row as f32).to_bits());
            put(&mut built.file, at + 0x14, (0.25 * row as f32).to_bits());
        }
        let map = H1Map::from_decompressed(built.file).unwrap();
        let mut calls = Vec::new();
        let (collections, spawns) = collect_spawns(
            "tiny",
            plan_objects(&map).unwrap(),
            |group, path| {
                calls.push((group, path.to_owned()));
                Ok(5)
            },
        )
        .unwrap();
        assert_eq!(calls, [(*b"vehi", NAME.to_owned())]);
        let [collection] = collections.as_slice() else {
            panic!("expected one vehicle collection")
        };
        assert_eq!(collection.group, *b"vehc");
        let root = collection.root(added_datum).unwrap();
        let FixupKind::Block { count, child } = &root.fixups[0].kind else {
            panic!("entries")
        };
        assert_eq!(*count, 1);
        assert_eq!(child.fixups[0].kind, FixupKind::TagRef(added_datum(5)));
        assert_eq!(spawns.len(), 2);
        for ((spawn, collection_index, kind), x) in spawns.iter().zip([0.0, 3.0]) {
            assert_eq!((*collection_index, *kind), (0, 4));
            assert_eq!(spawn.slots, Some([12; 4]), "an Xbox map's vehicle is in every game type");
            assert_eq!(spawn.position, [x, 0.0, 0.0]);
            assert_eq!(spawn.facing, x * 0.25);
            assert_eq!(spawn.respawn, vehicle_respawn(4).respawn);
        }
    }

    /// A vehicle spawn's entry takes Coagulation's form for its type (flags
    /// bit 1, mode 1, the respawn time and abandon limit), so a vehicle that
    /// settles a unit off its spot is not spawned into again; an item
    /// spawn keeps the template's flags and mode.
    #[test]
    fn a_vehicle_spawn_respawns_as_the_bases_vehicles_do() {
        use std::io::Cursor;
        let mut base =
            map::Map::from_reader(Cursor::new(scenario_edit::fixture::fixture_at_end())).unwrap();
        let mut s = Scenario::read(&mut base).unwrap();
        let e = BlockKind::NetgameEquipment;
        let template = s.new_entry(e, None, None).unwrap();
        let first = s.block(e).len();
        let spawn = |source, respawn| Halo1Spawn {
            collection: "c".into(),
            items: Vec::new(),
            collection_respawn: 0,
            position: [1.0, 2.0, 3.0],
            facing: 0.5,
            respawn,
            slots: Some([12; 4]),
            source,
        };
        let heavy = spawn(SpawnSource::Vehicle(3), vehicle_respawn(3).respawn);
        write_spawn(&mut s, template.clone(), &heavy, *b"vehc", added_datum(1), 3, [12; 4]).unwrap();
        let item = spawn(SpawnSource::Equipment([h1_map::scenario::GameType::ALL; 4], 0), 30);
        write_spawn(&mut s, template.clone(), &item, *b"itmc", added_datum(2), 0, [12; 4]).unwrap();
        let int = |i: usize, f: &str| s.get(e, i, f).unwrap().as_int().unwrap();
        let fields = |i| {
            ["flags", "respawn time", "abandon limit", "respawn mode", "type"].map(|f| int(i, f))
        };
        assert_eq!(fields(first), [2, 100, 160, 1, 3]);
        let t = |o: usize| i64::from(i16::from_le_bytes([template[o], template[o + 1]]));
        let flags = i64::from(u32::from_le_bytes(template[..4].try_into().unwrap()));
        assert_eq!(fields(first + 1), [flags, 30, t(0x10), t(0x12), 0]);
    }

    /// Icefields' 106 items and 24 vehicles fit the engine's netgame
    /// equipment entries; spawns past the limit are refused before any
    /// object converts, naming the block, both counts and the limit.
    #[test]
    fn spawns_past_the_netgame_equipment_limit_name_the_block() {
        let spawn = |source| Halo1Spawn {
            collection: "c".into(),
            items: Vec::new(),
            collection_respawn: 0,
            position: [0.0; 3],
            facing: 0.0,
            respawn: 0,
            slots: Some([12; 4]),
            source,
        };
        let item = spawn(SpawnSource::Equipment([h1_map::scenario::GameType::ALL; 4], 0));
        let vehicle = spawn(SpawnSource::Vehicle(3));
        let mut placed = vec![item.clone(); 106];
        placed.extend(std::iter::repeat_n(vehicle.clone(), 24));
        assert!(spawn_room("icefields", &placed, 0).is_ok(), "Ice Fields' 130 fit");
        let limit = map::limits::Limits::ENGINE.netgame_equipment;
        let mut full = vec![item; limit - 24];
        full.extend(std::iter::repeat_n(vehicle, 24));
        assert!(spawn_room("big", &full, 0).is_ok());
        let message = spawn_room("big", &full, 1).unwrap_err().to_string();
        assert_eq!(
            message,
            "big: no rebuild for Halo 1 item and vehicle spawns: 231 item and 24 vehicle \
             spawns need 256 Netgame equipment entries; the engine's entry limit is 255"
        );
    }

    #[test]
    fn malformed_palette_indices_identify_the_map_and_placement() {
        for index in [-2, 2] {
            let err = placement_entry("a10", "scenery", 17, index, &[1, 2]).unwrap_err();
            let message = err.to_string();
            assert!(message.contains("a10"));
            assert!(message.contains("scenery placement 17"));
            assert!(message.contains(&format!("palette index {index}")));
        }
    }

    #[test]
    fn a_scenery_placement_keeps_halo1_s_place_on_its_new_palette_entry() {
        let mut h1 = vec![0u8; 0x48];
        h1[0..2].copy_from_slice(&7i16.to_le_bytes());
        h1[4..6].copy_from_slice(&0x0003u16.to_le_bytes());
        for (k, v) in [1.0f32, -2.0, 3.5, 0.25, 0.0, -0.5].iter().enumerate() {
            h1[8 + 4 * k..12 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        let b = scenery_placement(&h1, 2, 9);
        assert_eq!(b.len(), SCENERY_PLACEMENT);
        let u16_at = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let u32_at = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!(u16_at(0), 2, "the Halo 2 palette entry");
        assert_eq!(u16_at(2), 0xffff, "no name");
        assert_eq!(u32_at(4), 1, "only Halo 1's not-placed-automatically bit");
        assert_eq!(b[8..0x20], h1[8..0x20], "position and rotation");
        assert_eq!(u32_at(0x28), UNIQUE_ID_HIGH << 16 | 9);
        assert_eq!((b[0x2e], b[0x2f]), (SCENERY_TYPE, 1));
        let sc = Scenery {
            palette: vec![added_datum(5), added_datum(6)],
            placements: vec![b.clone(), b],
            ..Scenery::default()
        };
        assert_eq!(sc.palette_block().bytes.len(), 2 * SCENERY_PALETTE_ENTRY);
        assert_eq!(sc.palette_block().fixups.len(), 2);
        assert_eq!(sc.placements_block().bytes.len(), 2 * SCENERY_PLACEMENT);
    }

    /// Halo 1's netgame equipment game types become slots Halo 2's matcher
    /// (`map::scenario_layout::game_types::slot_matches`) reads the same
    /// way: Blood Gulch's `(12, 0, 0, 0)` spawns under Slayer's code (the
    /// rules engine's), where a zero slot (the template's) matches only
    /// King of the Hill.
    #[test]
    fn halo1_game_types_become_halo2_slots() {
        use h1_map::scenario::GameType;
        let s = |t: [u16; 4]| item_slots(t.map(GameType));
        assert_eq!(s([12, 0, 0, 0]), Some([12; 4]));
        assert_eq!(s([2, 4, 0, 0]), Some([2, 0, 0, 0]), "King of the Hill is Halo 2's 0");
        assert_eq!(s([1, 2, 2, 0]), Some([1, 2, 2, 2]), "each code once, the last repeated");
        assert_eq!(s([13, 14, 0, 0]), Some([13, 14, 14, 14]));
        assert_eq!(s([0; 4]), None, "none");
        assert_eq!(s([5, 6, 0, 0]), None, "race and terminator have no Halo 2 engine");
        let slayer = |slots: [i16; 4]| game_types::first_match(&slots, Some(2)).is_some();
        assert!(slayer(s([12, 0, 0, 0]).unwrap()));
        assert!(!slayer([0; 4]), "the zero template spawns nothing under Slayer");
        assert!(!slayer(s([4, 0, 0, 0]).unwrap()));
        assert!(game_types::first_match(&s([4, 0, 0, 0]).unwrap(), Some(0)).is_some());
    }

    /// An Xbox map's vehicle (its spawn flags zero, as every disc map's
    /// are) is in every game type; a Custom Edition map's in the game
    /// types of its default bits, and in none without one.
    #[test]
    fn a_vehicle_takes_the_game_types_of_its_map_and_flags() {
        let raw = |flags: u16| {
            let mut r = vec![0u8; 0x78];
            r[VEHICLE_SPAWN_FLAGS..VEHICLE_SPAWN_FLAGS + 2].copy_from_slice(&flags.to_le_bytes());
            r
        };
        assert_eq!(vehicle_slots(5, &raw(0)), Some([12; 4]));
        let ce = |flags| vehicle_slots(h1_map::CE_VERSION, &raw(flags));
        assert_eq!(ce(0x0f0f), Some([2, 1, 0, 3]));
        assert_eq!(ce(0x0f02), Some([1; 4]), "CTF alone");
        assert_eq!(ce(0x0d09), Some([2, 3, 3, 3]), "Slayer and Oddball");
        assert_eq!(ce(0x0f00), None, "custom vehicle sets only");
    }

    #[test]
    fn a_halo1_object_takes_the_netgame_type_of_its_kind() {
        let t = |g: &[u8; 4], n: &str| halo1_netgame_type(*g, n);
        assert_eq!(t(b"weap", "weapons\\assault rifle\\assault rifle"), 0);
        assert_eq!(t(b"weap", "weapons\\pistol\\pistol"), 0);
        assert_eq!(t(b"vehi", "vehicles\\warthog\\warthog"), 1);
        assert_eq!(t(b"vehi", "vehicles\\ghost\\ghost_mp"), 2);
        assert_eq!(t(b"vehi", "vehicles\\scorpion\\scorpion_mp"), 3);
        assert_eq!(t(b"eqip", "weapons\\frag grenade\\frag grenade"), 8);
        assert_eq!(t(b"eqip", "powerups\\health pack"), 9);
        assert_eq!(t(b"eqip", "powerups\\over shield"), 9);
        assert_eq!(t(b"eqip", "powerups\\active camouflage"), 9);
        assert_eq!(t(b"eqip", "powerups\\frag grenade ammo"), 9);
        assert_eq!(t(b"vehi", "vehicles\\banshee\\banshee_mp"), 4);
        assert_eq!(t(b"vehi", "vehicles\\rwarthog\\rwarthog"), 1);
    }

    /// Converts objects to consecutive indices and remembers the order.
    #[derive(Default)]
    struct Recorded(Vec<String>);

    impl Halo1Objects for Recorded {
        fn object(&mut self, _: [u8; 4], name: &str) -> std::result::Result<usize, String> {
            Ok(match self.0.iter().position(|n| n == name) {
                Some(k) => k,
                None => {
                    self.0.push(name.to_owned());
                    self.0.len() - 1
                }
            })
        }
        fn fixture(
            &mut self,
            _: &h1_map::Tag,
            _: Option<crate::fixture::Lighting>,
        ) -> std::result::Result<usize, String> {
            unreachable!("no fixtures")
        }
        fn first_person_arms(&mut self, _: h1_map::TagId) -> std::result::Result<usize, String> {
            unreachable!("no arms")
        }
        fn collision(
            &mut self,
            _: [u8; 4],
            _: &str,
        ) -> std::result::Result<Vec<tags::collision::Bsp>, String> {
            Ok(Vec::new())
        }
        fn bounding_sphere(
            &mut self,
            _: [u8; 4],
            _: &str,
        ) -> std::result::Result<([f32; 3], f32), String> {
            Ok(([0.0; 3], 0.0))
        }
        fn take(&mut self) -> ObjectTags {
            unreachable!("nothing taken")
        }
    }

    /// A map whose `cyborg_mp` holds an assault rifle and a pistol, and,
    /// with `row`, whose scenario has Blood Gulch's non-CTF row (no
    /// grenades, all games but CTF, a plasma pistol collection).
    fn starting_equipment_map(row: bool) -> H1Map {
        equipment_map(row, r"characters\cyborg_mp\cyborg_mp", Some(6))
    }

    /// [`starting_equipment_map`] with the biped (tag 6) named `biped`,
    /// and globals (tag 11) whose multiplayer information names tag
    /// `mp_unit` with a name address of 0, or has no element for `None`.
    fn equipment_map(row: bool, biped_name: &'static str, mp_unit: Option<u32>) -> H1Map {
        use crate::globals::{H1_MULTIPLAYER_UNIT, sounds::H1_MULTIPLAYER};
        use h1_map::scenario::layout::{ITEM_PERMUTATIONS, STARTING_EQUIPMENT};
        use h1_map::testing::{BASE, SCNR_ID, Spec, build_with_extra_tags, group, put};

        let weap = |name| Spec {
            group: b"weap",
            parent: Some(b"item"),
            name,
            data: Some(vec![0; 0x10]),
        };
        let mut built = build_with_extra_tags(
            &Default::default(),
            vec![
                Spec {
                    group: b"bipd",
                    parent: Some(b"unit"),
                    name: biped_name,
                    data: Some(vec![0; 0x400]),
                },
                weap(r"weapons\assault rifle\assault rifle"),
                weap(r"weapons\pistol\pistol"),
                Spec {
                    group: b"itmc",
                    parent: None,
                    name: r"item collections\single weapons\plasma pistol",
                    data: Some(vec![0; 0x100]),
                },
                weap(r"weapons\plasma pistol\plasma pistol"),
                Spec {
                    group: b"matg",
                    parent: None,
                    name: r"globals\globals",
                    data: Some(vec![0; 0x300]),
                },
            ],
        );
        let address = |at: usize| BASE + (at - h1_map::HEADER_LEN) as u32;
        let matg = built.data_at[11].unwrap();
        if let Some(tag) = mp_unit {
            let element = matg + 0x200;
            put(&mut built.file, matg + H1_MULTIPLAYER, 1);
            put(&mut built.file, matg + H1_MULTIPLAYER + 4, address(element));
            // The protection tool's stale name address is no key: 0 here.
            put(&mut built.file, element + H1_MULTIPLAYER_UNIT, group(b"bipd"));
            put(&mut built.file, element + H1_MULTIPLAYER_UNIT + 12, SCNR_ID + tag);
        }
        let (biped, itmc) = (6usize, 9usize);
        let reference = |file: &mut [u8], at: usize, g: &[u8; 4], tag: usize| {
            put(file, at, group(g));
            put(file, at + 12, SCNR_ID + tag as u32);
        };
        let scnr = built.data_at[0].unwrap();
        built.file[scnr..scnr + 0x600].fill(0);
        if row {
            let at = scnr + 0x500;
            put(&mut built.file, scnr + STARTING_EQUIPMENT.0, 1);
            put(&mut built.file, scnr + STARTING_EQUIPMENT.0 + 4, address(at));
            put(&mut built.file, at, 1);
            built.file[at + 4..at + 6].copy_from_slice(&13i16.to_le_bytes());
            reference(&mut built.file, at + 0x3c, b"itmc", itmc);
            for i in 1..6 {
                put(&mut built.file, at + 0x3c + 16 * i + 12, u32::MAX);
            }
        }
        let collection = built.data_at[itmc].unwrap();
        let permutation = collection + 0x80;
        put(&mut built.file, collection + ITEM_PERMUTATIONS.0, 1);
        put(&mut built.file, collection + ITEM_PERMUTATIONS.0 + 4, address(permutation));
        put(&mut built.file, permutation + 0x20, 1f32.to_bits());
        reference(&mut built.file, permutation + 0x24, b"weap", 10);
        let unit = built.data_at[biped].unwrap();
        let weapons = unit + 0x300;
        put(&mut built.file, unit + H1_UNIT_WEAPONS.0, 2);
        put(&mut built.file, unit + H1_UNIT_WEAPONS.0 + 4, address(weapons));
        for (k, tag) in [7, 8].into_iter().enumerate() {
            reference(&mut built.file, weapons + k * H1_UNIT_WEAPONS.1, b"weap", tag);
        }
        H1Map::from_decompressed(built.file).unwrap()
    }

    #[test]
    fn the_maps_rows_come_first_then_the_bipeds_weapons_for_every_game_type() {
        let map = starting_equipment_map(true);
        let mut objects = Recorded::default();
        let mut collections = Vec::new();
        let rows = plan_starting_equipment(&map, &mut objects, &mut collections).unwrap();
        assert_eq!(rows.len(), 2);
        // The map's own row, unchanged: no grenades, all games but CTF.
        assert_eq!(rows[0].filters[..6], [1, 0, 0, 0, 13, 0]);
        assert_eq!(rows[0].collections, [Some(0), None, None, None, None]);
        // The generic row: Halo 2's grenades, every game type, the
        // biped's weapons in its order (assault rifle first, the primary).
        assert_eq!(rows[1].filters, generic_filters());
        assert_eq!(rows[1].filters[..6], [0, 0, 0, 0, 12, 0]);
        assert_eq!(rows[1].collections, [Some(1), Some(2), None, None, None]);
        assert_eq!(
            objects.0,
            [
                r"weapons\plasma pistol\plasma pistol",
                r"weapons\assault rifle\assault rifle",
                r"weapons\pistol\pistol",
            ]
        );
        let names: Vec<_> = collections.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                r"item collections\single weapons\plasma pistol",
                r"item collections\generic starting equipment\weapons\assault rifle\assault rifle",
                r"item collections\generic starting equipment\weapons\pistol\pistol",
            ]
        );
        for (c, object) in collections[1..].iter().zip([1, 2]) {
            assert_eq!(c.group, *b"itmc");
            assert_eq!(c.entries, [(object, 1.0)]);
            assert_eq!(c.respawn, 0);
        }
    }

    #[test]
    fn a_map_without_rows_still_spawns_the_bipeds_weapons() {
        let map = starting_equipment_map(false);
        let mut collections = Vec::new();
        let rows =
            plan_starting_equipment(&map, &mut Recorded::default(), &mut collections).unwrap();
        let [row] = rows.as_slice() else {
            panic!("only the generic row")
        };
        assert_eq!(row.filters, generic_filters());
        assert_eq!(row.collections, [Some(0), Some(1), None, None, None]);
    }

    /// Halo 1 spawns the unit the globals' multiplayer information names
    /// (`0x000f6c07`), by datum: a protected map's made-up name, which
    /// says nothing of `cyborg`, still finds it, and its weapons are the
    /// generic row's.
    #[test]
    fn the_player_biped_is_the_globals_multiplayer_unit_whatever_its_name() {
        let map = equipment_map(false, r"protected\tiny\bipd\6", Some(6));
        let biped = player_biped(&map).unwrap().expect("the globals name it");
        assert_eq!(biped.name, r"protected\tiny\bipd\6");
        let mut objects = Recorded::default();
        let rows = plan_starting_equipment(&map, &mut objects, &mut Vec::new()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(objects.0, [r"weapons\assault rifle\assault rifle", r"weapons\pistol\pistol"]);
    }

    /// No multiplayer information element: no player biped, even with a
    /// `cyborg_mp` in the map (the engine has no fallback), and no generic
    /// row.
    #[test]
    fn globals_without_a_multiplayer_unit_name_no_player_biped() {
        let map = equipment_map(false, r"characters\cyborg_mp\cyborg_mp", None);
        assert!(player_biped(&map).unwrap().is_none());
        let rows =
            plan_starting_equipment(&map, &mut Recorded::default(), &mut Vec::new()).unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn a_multiplayer_unit_that_is_not_a_biped_is_refused() {
        // Tag 7 is a weapon.
        let map = equipment_map(false, r"characters\cyborg_mp\cyborg_mp", Some(7));
        let e = player_biped(&map).unwrap_err().to_string();
        assert!(e.contains("not a bipd"), "{e}");
    }
}
