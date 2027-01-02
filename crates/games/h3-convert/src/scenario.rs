//! A Halo 3 multiplayer scenario as a Halo 2 `scnr` for the tag store
//! (docs/games/h3/scenario.md).
//!
//! [`read`] takes what the conversion needs out of the typed Halo 3 `scnr`
//! ([`Source`]): its one player starting location, every object
//! placement with its palette entry's tag and its multiplayer fields, the
//! skies and the decal palette.
//! [`convert`] writes a Halo 2 scenario from nothing (every root field
//! empty, as `h1_campaign::scenario::fresh_root` starts) with these fields:
//!
//! | Halo 2 field | Stride | From |
//! |---|---|---|
//! | `+0x08` skies | `0x08` | each `skies` element's sky, the `sky ` [`Level::skies`] names |
//! | `+0x10` scenario type | | 1, multiplayer |
//! | `+0x50` scenery, `+0x58` its palette | `0x5c`, `0x28` | every scenery and effect scenery placement outside `objects\multi\`, on the object [`Level::objects`] names ([`object_placement`]) |
//! | `+0xa0` device groups | `0x28` | every device group: name, initial value, change-only-once |
//! | `+0xa8` machines, `+0xb0` their palette | `0x48`, `0x28` | every machine placement, the same way, with its power and position groups, device flags and machine flags |
//! | `+0xb8` controls, `+0xc0` their palette | `0x44`, `0x28` | every control placement, on its `ctrl` tag, with the same device fields |
//! | `+0x328` crates, `+0x330` their palette | `0x4c`, `0x28` | every crate placement outside `objects\multi\`, the same way: a static crate; one with no collision model is converted as scenery and placed in the scenery block |
//! | `+0xd8` sound scenery, `+0xe0` its palette | `0x50`, `0x28` | every sound scenery placement, on the `ssce` [`Level::sound_scenery`] names ([`sound_placement`]) |
//! | `+0x100` player starting locations | `0x34` | every `respawn_point` and `respawn_point_invisible` scenery placement, every `<mode>_initial_spawn_point`; the scenario's own list only when it places no respawn point |
//! | `+0x118` netgame flags | `0x20` | the CTF flag spawns and return areas, assault bomb spawns and goals, oddball spawns, territories and King of the Hill hills (crates) |
//! | `+0x120` netgame equipment | `0x90` | every weapon, equipment and vehicle placement, its tag the one [`Level::items`] names |
//! | `+0x210` BSP descriptors | `0x44` | one per structure BSP: its region, `sbsp` and `ltmp` |
//! | `+0x290` cluster data, `+0x388` BSP points | `0x34`, `0x10` | one element per BSP, as the Halo 1 campaign writes them |
//! | `+0x340` atmosphere | `0xf4` | one element: the level's authored fog ([`Level::fog`]) |
//!
//! Starts, flags and items each begin with an empty Halo 2 record. Anything the
//! conversion does not write is in [`Report::unmapped`], named with the
//! Halo 3 tag it came from: a placement left out (a respawn zone, a
//! Juggernaut or VIP goal, an object that did not convert, an item whose
//! role Halo 2 lacks) and a field a written placement loses (a device's
//! groups). The decals are not the scenario's to write: the structure
//! step projects them into each BSP ([`crate::decals`]).

/// Sierra 117's two-structure campaign insertion.
pub mod campaign;

#[path = "scenario/sky_attachments.rs"]
mod sky_children;
pub use sky_children::{SkyAttachment, apply_zone_skies, sky_attachments};
pub mod squad_starts;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_assets::sky::h1::Fog;
use h1_store::key::Game;
use h1_store::{Built, Refs};
use h3_map::H3Map;
use h3_map::tag::{Struct, Value};
use map::FourCC;
use map::build::{Block, BspField, FixupKind};
use map::scenario_layout::{BlockKind, block as layout_of, game_types};
use tags::repo::TagKey;

use crate::flocks::{self, Flock, Params, Volume};
use crate::{Result, invalid};

/// `scnr` root size (`tag-defs-data/defs/scnr.txt`).
pub const ROOT: usize = 0x3e0;
/// `scenario_type` (`u16`): 1 is a multiplayer scenario.
pub const SCENARIO_TYPE: usize = 0x10;
/// BSP descriptors.
pub const BSPS: u32 = 0x210;
pub const BSP: usize = 0x44;
/// Cluster data, one element per BSP (`h1_campaign::scenario::CLUSTER_DATA`).
pub const CLUSTER_DATA: u32 = 0x290;
pub const CLUSTER_DATUM: usize = 0x34;
/// The background sound palette (`0x64` each,
/// [`h1_convert::ambience::background_entry`]).
pub const BACKGROUND_SOUNDS: u32 = h1_convert::ambience::BACKGROUND_SOUNDS as u32;
/// The sound environment palette (`0x48` each).
pub const SOUND_ENVIRONMENTS: u32 = h1_convert::ambience::SOUND_ENVIRONMENTS as u32;
/// Per-BSP points, one element per BSP.
pub const BSP_POINTS: u32 = 0x388;
pub const BSP_POINT: usize = 0x10;
/// The atmosphere block (`h1_assets::sky::atmosphere`).
pub const ATMOSPHERE: u32 = h1_assets::sky::atmosphere::SCENARIO_FIELD;

/// Null tag references a fresh scenario root holds, as retail writes them
/// (`h1_campaign::scenario::FRESH_NULL_REFS`, V on 05a, 03a, Coagulation).
pub const FRESH_NULL_REFS: [(u32, [u8; 4]); 4] = [
    (0x000, *b"sbsp"),
    (0x1f8, *b"unic"),
    (0x208, *b"hmt "),
    (0x320, *b"sfx+"),
];

/// Starting location fields of the public layout (`tag-defs-data/defs/scnr.txt`,
/// C). The rules host checks the mode and phase before the engine
/// chooses among the eligible positions (docs/formats/rules/rules-engine-host.md).
mod start {
    pub const TEAM: usize = 0x10;
    pub const BSP: usize = 0x12;
    pub const GAME_TYPES: usize = 0x14;
    pub const SPAWN_TYPES: usize = 0x1c;
    /// `type_n` enum value: every game.
    pub const ALL_GAMES: u16 = 12;
    /// `spawn_type_n`: the round's first spawn only.
    pub const INITIAL_ONLY: u16 = 1;
}

/// The co-op binding a converted campaign start carries, read by the
/// runtime's roster provider (`h3-sim`'s `coop_roster`). The 16-bit word at
/// [`PROFILE`] of each start is a field of the converter's own: the public
/// layout leaves the bytes after `player_type` unnamed and no engine reader
/// of them was found. It holds the index of the scenario starting profile
/// (`scnr +0xf8`) the seat's spawn applies, or [`NO_PROFILE`].
pub mod coop_start {
    /// The scenario's starting location block.
    pub const STARTS: u32 = 0x100;
    /// One starting location.
    pub const STRIDE: u32 = 0x34;
    /// The scenario's starting profile block.
    pub const PROFILES: u32 = 0xf8;
    /// The seat's starting profile index, a signed 16-bit word.
    pub const PROFILE: usize = 0x2e;
    /// The seat takes no profile of its own.
    pub const NO_PROFILE: i16 = -1;
}

/// Netgame flag fields (`map::scenario_layout`).
mod flag {
    pub const FACING: usize = 0x0c;
    pub const TYPE: usize = 0x10;
    pub const TEAM: usize = 0x12;
    pub const IDENTIFIER: usize = 0x14;
    pub use map::scenario_layout::flag_rules::{FLAGS, needed};
}

/// Netgame equipment fields (`map::scenario_layout`).
pub mod item {
    pub const SLOTS: usize = 0x04;
    pub const RESPAWN: usize = 0x0e;
    pub const ABANDON: usize = 0x10;
    pub const CLASS: usize = 0x14;
    pub const POSITION: usize = 0x40;
    pub const ORIENTATION: usize = 0x4c;
    pub const ITEM: u32 = 0x58;
}

/// Starting equipment fields (`scnr +0x128`, `map::scenario_layout`).
/// E: with the variant's starting weapon at 0 (the map's default, which the
/// built-in variants hold), `0x0019ef40` rolls the collections for the
/// player's weapons (`h1_convert::convert::halo1::STARTING_EQUIPMENT_COLLECTIONS`);
/// retail Lockout's one entry names `multiplayer\single_weapons\smg` at the
/// first.
pub mod starting {
    pub const LEN: usize = 0x9c;
    /// Four game-type slots, as a netgame equipment entry's.
    pub const SLOTS: usize = 0x04;
    /// The five collection references, 8 apart: the primary weapon's
    /// first, the secondary's second.
    pub const COLLECTIONS: [u32; 5] = [0x3c, 0x44, 0x4c, 0x54, 0x5c];
}

/// Halo 2 netgame flag types (`starter_map::FlagKind`, V on the disc).
pub mod flag_type {
    pub const CTF_FLAG_SPAWN: u16 = 0;
    pub const CTF_FLAG_RETURN: u16 = 1;
    pub const ASSAULT_BOMB_SPAWN: u16 = 2;
    pub const ASSAULT_BOMB_RETURN: u16 = 3;
    pub const ODDBALL_SPAWN: u16 = 4;
    pub const TERRITORY: u16 = 10;
    /// Hill `n`'s corners are type `HILL + n`, `n` 0 to 7.
    pub const HILL: u16 = 11;
}

/// Neutral, in both games' team enums.
pub const NEUTRAL: u16 = 8;

/// `symmetric_placement` 2: placed in asymmetric games only.
pub const ASYMMETRIC_ONLY: u32 = 2;

// ---- the source ----------------------------------------------------------

/// A palette entry's tag: its group (four characters) and its path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Object {
    pub group: String,
    pub path: String,
}

impl Object {
    /// The last part of the path, lower case.
    pub fn name(&self) -> String {
        self.path.rsplit('\\').next().unwrap_or(&self.path).to_ascii_lowercase()
    }

    /// The key it would have under `prefix`.
    pub fn key(&self, prefix: &str) -> TagKey {
        let mut g = [b' '; 4];
        for (d, s) in g.iter_mut().zip(self.group.bytes()) {
            *d = s;
        }
        TagKey::new(FourCC(g), format!("{prefix}{}", self.path.to_ascii_lowercase()))
    }
}

/// A placement's multiplayer fields (`scnr.txt`: `symmetric_placement` to
/// the boundary heights).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mp {
    pub symmetric: u32,
    /// `game_engine_flags`: bit 0 CTF, 1 Slayer, 2 Oddball, 3 King of the
    /// Hill, 4 Juggernaut, 5 Territories, 6 Assault, 7 VIP, 8 Infection, 9
    /// target training; 0 is every mode.
    pub modes: u16,
    /// 0 red, 1 blue, 2 green, 3 orange, 4 purple, 5 yellow, 6 brown, 7
    /// pink, 8 neutral.
    pub team: u16,
    /// `spawn_order`: the hill's or territory's number.
    pub order: i8,
    /// Bit 0 unique spawn, bit 1 not initially placed.
    pub spawn_flags: u8,
    /// Seconds.
    pub spawn_time: i16,
    pub abandon_time: i16,
    pub remap: u8,
    /// 0 none, 1 sphere, 2 cylinder, 3 box.
    pub shape: u8,
    pub teleporter: i8,
    /// Width or radius, box length, height up, height down.
    pub bounds: [f32; 4],
}

/// One object placement of the Halo 3 scenario.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placement {
    /// The placement block (`scenery`, `weapons`, `crates`, ...).
    pub block: &'static str,
    /// Its index in the block.
    pub index: usize,
    /// Its palette entry's tag; `None` for a palette index of -1 or a null
    /// entry.
    pub object: Option<Object>,
    pub position: [f32; 3],
    /// Yaw, pitch, roll, radians.
    pub rotation: [f32; 3],
    /// `origin_bsp_index`.
    pub bsp: i16,
    /// `None` for a block with no multiplayer fields (bipeds, machines).
    pub mp: Option<Mp>,
    /// `scale`; 0 is 1, as in Halo 2.
    pub scale: f32,
    /// `placement_flags`: bit 0 not placed automatically.
    pub flags: u32,
    /// A device's `power_group_index` and `position_group_index` (-1 none;
    /// both -1 for a placement that is not a device's).
    pub groups: [i16; 2],
    /// A device's `device_flags` and its `machine_flags` or `control_flags`.
    pub device_flags: u32,
    pub own_flags: u32,
    /// A sound scenery placement's own fields; `None` for any other block.
    pub sound: Option<SoundFields>,
}

/// A Halo 3 sound scenery placement's own fields (`scnr.txt`, `+0x54` to
/// `+0x6c`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundFields {
    /// `volume_type`: 0 sphere, 1 vertical cylinder, 2 pill.
    pub volume_type: u32,
    pub height: f32,
    /// `override_distance_bounds`, world units.
    pub distance: [f32; 2],
    /// `override_cone_angle_bounds`, radians.
    pub cone: [f32; 2],
    /// `override_outer_cone_gain`, dB.
    pub outer_gain: f32,
}

fn sound_fields(p: &Struct) -> Result<SoundFields> {
    Ok(SoundFields {
        volume_type: int(p, "volume_type")? as u32,
        height: p.float("height").ok_or_else(|| invalid(format!("{} has no height", p.def.name)))?,
        distance: floats(p, "override_distance_bounds")?,
        cone: floats(p, "override_cone_angle_bounds")?,
        outer_gain: p
            .float("override_outer_cone_gain")
            .ok_or_else(|| invalid(format!("{} has no override_outer_cone_gain", p.def.name)))?,
    })
}

/// One `player_starting_locations` element.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub position: [f32; 3],
    /// Yaw, radians.
    pub facing: f32,
    pub bsp: i16,
}

/// One `player_starting_profile` element: what a player starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub primary: Option<Object>,
    pub secondary: Option<Object>,
    /// Frag, plasma, spike and firebomb grenades.
    pub grenades: [u8; 4],
}

/// What the conversion reads of a Halo 3 scenario.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// The scenario tag's path.
    pub path: String,
    pub starts: Vec<Start>,
    pub placements: Vec<Placement>,
    pub profiles: Vec<Profile>,
    /// The `skies` block: each element's sky object (`scen`).
    pub skies: Vec<Option<Object>>,
    /// Automatic scenery with a named sky parent, in original scenery order.
    pub sky_attachments: Vec<SkyAttachment>,
    /// Original scenery indices confirmed composed into their sky models.
    pub bound_sky_scenery: BTreeSet<usize>,
    /// The decal palette's tags, each with the decals placed from it.
    pub decals: Vec<(Option<Object>, usize)>,
    /// The scenario's device groups, in its order.
    pub device_groups: Vec<DeviceGroup>,
    /// The `character_palette`'s tags, each with what places it (the AI
    /// squads; [`CharacterUse`]).
    pub characters: Vec<CharacterUse>,
    /// The scenario's `squads`.
    pub squads: usize,
    /// The `creatures_palette`'s tags, each with the flocks naming it.
    pub creatures: Vec<CreatureUse>,
    /// The `flock_palette`'s tags, each with the scenario's flocks that
    /// use it.
    pub flock_tags: Vec<FlockUse>,
    /// The count of the scenario's `creatures` block, the placed creatures
    /// ([`creature_placements_loss`]).
    pub creature_placements: usize,
    /// The scenario's `flocks`, in its order ([`crate::flocks`]).
    pub flocks: Vec<Flock>,
    /// The scenario's `trigger_volumes`, which the flocks' bounding volumes
    /// index.
    pub volumes: Vec<Volume>,
    /// The scenario's `object_names`, which an attached trigger volume
    /// indexes.
    pub object_names: Vec<ObjectName>,
    /// The paths of the placed machines' tags that are doors
    /// ([`door_tags`]).
    pub door_tags: BTreeSet<String>,
    /// The `editor_folders` a mission's scripts make or remove whole.
    pub scripted_folders: BTreeSet<usize>,
}

/// The start of the names this conversion gives the nameless objects in an
/// editor folder. Halo 2's scripts know no folders, and reach them all by
/// these characters.
pub fn folder_mark(folder: usize) -> String {
    format!("folder{folder:03}_")
}

/// One `object_names` element: the placement block its type names and the
/// placement's index in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObjectName {
    /// The element's `type` (`0` biped ... `13` effect scenery; `-1` null).
    pub kind: i16,
    pub placement: i16,
}

impl ObjectName {
    /// The placement block of this name's object type; `None` for a type
    /// with no placement block read (a creature, a terminal, a projectile).
    pub fn block(&self) -> Option<&'static str> {
        Some(match self.kind {
            0 => "bipeds",
            1 => "vehicles",
            2 => "weapons",
            3 => "equipment",
            6 => "scenery",
            7 => "machines",
            8 => "controls",
            9 => "sound_scenery",
            10 => "crates",
            12 => "giants",
            13 => "effect_scenery",
            _ => return None,
        })
    }
}

impl Source {
    /// Where the placement the object name `name` stands for puts its
    /// object; `None` for an index that names no placement.
    pub fn object_frame(&self, name: i16) -> Option<flocks::ObjectFrame> {
        let n = self.object_names.get(usize::try_from(name).ok()?)?;
        let (block, index) = (n.block()?, usize::try_from(n.placement).ok()?);
        let p = self.placements.iter().find(|p| p.block == block && p.index == index)?;
        Some(flocks::ObjectFrame {
            position: p.position,
            rotation: p.rotation,
            moves: !matches!(block, "scenery" | "crates" | "sound_scenery" | "effect_scenery"),
        })
    }
}

/// One `creatures_palette` entry (a `crea` tag: an AI-free creature, a
/// sentinel, a bird, a fish) and the flocks that name it. The scenario's
/// `creatures` block places one by palette index too, but `scnr.txt` holds
/// that block as three raw words (the first is its count, read into
/// [`Source::creature_placements`]); no disc map has an element in it. A
/// `crea` converts when a flock releases it ([`crate::flocks`]); a placed one
/// is a named loss (docs/games/h3/scenario.md, "Creatures and flocks").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreatureUse {
    pub object: Option<Object>,
    /// Flocks (`flocks`, `creature_palette_index`) naming it.
    pub flocks: usize,
}

/// One `flock_palette` entry (a `flck` tag) and the scenario's flocks that
/// use it: how many, with their sources and sinks, the sum of their largest
/// boid counts, and the creature tags they release.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlockUse {
    pub object: Option<Object>,
    pub flocks: usize,
    pub sources: usize,
    pub sinks: usize,
    pub boids: usize,
    /// The paths of the creatures the flocks release, once each.
    pub creatures: Vec<String>,
    /// The tag's steering numbers, read by [`read_flock_params`]; the error
    /// when it did not read.
    pub params: Option<std::result::Result<Params, String>>,
}

/// One `character_palette` entry (a `char` tag, an AI character: a unit with
/// its perception, firing and `styl` behaviour styles) and the places that
/// name it. A `char` is placed only by a squad: a fire team's
/// `character_type_index` or one of its starting locations'
/// (`scnr.txt`, `squads`), and a squad is driven by AI tasks, so it is a
/// named loss, never a placement (docs/games/h3/scenario.md, "Characters").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharacterUse {
    pub object: Option<Object>,
    /// Fire teams naming it.
    pub fire_teams: usize,
    /// Starting locations naming it.
    pub locations: usize,
}

/// The block names a structure BSP's `environment_objects` take as
/// [`Placement::block`]: by the palette tag's group, scenery, crate, machine
/// and control (placed like the scenario's own of those blocks), and
/// [`BSP_OTHER`] for any other group (dropped, named).
pub const BSP_SCENERY: &str = "bsp_scenery";
pub const BSP_CRATES: &str = "bsp_crates";
pub const BSP_MACHINES: &str = "bsp_machines";
pub const BSP_CONTROLS: &str = "bsp_controls";
pub const BSP_OTHER: &str = "bsp_objects";

/// Yaw, pitch and roll (radians, the `Rz(yaw) * Ry(-pitch) * Rx(roll)` of
/// [`Placement::rotation`]) of the quaternion `q` (`i, j, k, w`), which is
/// how a structure BSP's `environment_objects` hold a rotation. A zero
/// quaternion is no rotation.
pub fn euler_of(q: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = q.map(f64::from);
    let n = x * x + y * y + z * z + w * w;
    if n <= 1e-12 {
        return [0.0; 3];
    }
    let s = 2.0 / n;
    // The rotation matrix's first column and the last row's tail.
    let (r00, r10, r20) = (1.0 - s * (y * y + z * z), s * (x * y + w * z), s * (x * z - w * y));
    let (r21, r22) = (s * (y * z + w * x), 1.0 - s * (x * x + y * y));
    let pitch = r20.clamp(-1.0, 1.0).asin();
    if r20.abs() > 0.999_999 {
        // Looking straight up or down: yaw and roll turn the same axis.
        let (r01, r11) = (s * (x * y - w * z), 1.0 - s * (x * x + z * z));
        return [(-r01).atan2(r11) as f32, pitch as f32, 0.0];
    }
    [r10.atan2(r00) as f32, pitch as f32, r21.atan2(r22) as f32]
}

/// The objects a structure BSP places (`sbsp.environment_objects`) as
/// placements for BSP number `bsp`: each names its palette entry's
/// definition (`environment_object_palette`), whose group picks the block
/// ([`BSP_SCENERY`] and the rest). Their position is world space, as the
/// scenario's. Returns them in the block's order, without the ones `placed`
/// lists ([`placed_ids`]).
///
/// The level's artist places an object with the structure, and the editor
/// makes a scenario placement of it with the same `unique_id` and an
/// environment lock. All 1,997 of the disc's and 24 of the map packs' have
/// theirs, and none names a definition of its own, so the scenario's is the
/// one to place.
pub fn read_environment_objects<R: Read + Seek>(
    map: &H3Map<R>,
    sbsp: &Struct,
    bsp: i16,
    placed: &BTreeSet<u32>,
) -> Result<Vec<Placement>> {
    environment_placements(sbsp, bsp, placed, &|tag| {
        Some(Object { group: map.tag_group(tag).ok()?.to_string(), path: map.tag_name(tag)?.to_owned() })
    })
}

fn environment_placements(
    sbsp: &Struct,
    bsp: i16,
    placed: &BTreeSet<u32>,
    named: &dyn Fn(h3_map::TagId) -> Option<Object>,
) -> Result<Vec<Placement>> {
    let palette: Vec<Option<Object>> = sbsp
        .block("environment_object_palette")
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let r = e.tag_ref("definition")?;
            if r.datum.is_none() {
                return None;
            }
            named(r.datum)
        })
        .collect();
    let mut out = Vec::new();
    for (index, e) in sbsp.block("environment_objects").unwrap_or_default().iter().enumerate() {
        if e.int("unique_id").is_some_and(|id| placed.contains(&(id as u32))) {
            continue;
        }
        let object = usize::try_from(int(e, "palette_index")?).ok().and_then(|i| palette.get(i).cloned().flatten());
        let block = match object.as_ref().map(|o| o.group.as_str()) {
            Some("scen") => BSP_SCENERY,
            Some("bloc") => BSP_CRATES,
            Some("mach") => BSP_MACHINES,
            Some("ctrl") => BSP_CONTROLS,
            _ => BSP_OTHER,
        };
        out.push(Placement {
            block,
            index,
            object,
            position: floats(e, "translation")?,
            rotation: euler_of(floats(e, "rotation")?),
            bsp,
            scale: e.float("scale").unwrap_or(1.0),
            groups: [-1, -1],
            ..Placement::default()
        });
    }
    Ok(out)
}

/// The `unique_id` of every object the scenario places itself.
pub fn placed_ids(scnr: &Struct) -> BTreeSet<u32> {
    BLOCKS
        .iter()
        .flat_map(|(block, ..)| scnr.block(block).unwrap_or_default())
        .filter_map(|p| p.int("unique_id"))
        .map(|id| id as u32)
        .filter(|&id| id != 0 && id != u32::MAX)
        .collect()
}

/// The placement blocks read: block, palette, the palette entry's
/// reference field.
pub const BLOCKS: &[(&str, &str, &str)] = &[
    ("scenery", "scenery_palette", "scenery"),
    ("bipeds", "biped_palette", "biped"),
    ("vehicles", "vehicle_palette", "vehicle"),
    ("equipment", "equipment_palette", "equipment"),
    ("weapons", "weapon_palette", "weapon"),
    ("machines", "machine_palette", "machine"),
    ("controls", "control_palette", "control"),
    ("sound_scenery", "sound_scenery_palette", "sound_scenery"),
    ("giants", "giant_palette", "giant"),
    ("effect_scenery", "effect_scenery_palette", "effect_scenery"),
    ("crates", "crates_palette", "crate"),
];

/// The paths of the machine tags `src` places that are doors:
/// `machine_type` (`mach.txt` +0x190) 0.
pub fn door_tags<R: Read + Seek>(map: &mut H3Map<R>, src: &Source) -> BTreeSet<String> {
    const MACHINE_TYPE: usize = 0x190;
    let group = h3_map::FourCc::new("mach").expect("a group");
    let placed = src.placements.iter().filter_map(|p| p.object.as_ref()).filter(|o| o.group == "mach");
    let paths: BTreeSet<&str> = placed.map(|o| o.path.as_str()).collect();
    let mut doors = BTreeSet::new();
    for path in paths {
        let bytes = map.find_tag(path, group).and_then(|id| map.read_tag(id).ok());
        if bytes.is_some_and(|b| b.get(MACHINE_TYPE..MACHINE_TYPE + 2) == Some(&[0, 0])) {
            doors.insert(path.to_owned());
        }
    }
    doors
}

/// The tag of each row of the scenario's vehicle palette.
pub fn vehicle_palette<R: Read + Seek>(map: &H3Map<R>, scnr: &Struct) -> Vec<Option<Object>> {
    let entries = scnr.block("vehicle_palette").unwrap_or_default();
    let tag = |e: &Struct| {
        let r = e.tag_ref("vehicle").filter(|r| !r.datum.is_none())?;
        Some(Object { group: map.tag_group(r.datum).ok()?.to_string(), path: map.tag_name(r.datum)?.to_owned() })
    };
    entries.iter().map(tag).collect()
}

/// The scenario's creature palette, flock palette and flocks into
/// [`Source::creatures`], [`Source::flock_tags`] and
/// [`Source::creature_placements`]. `object` names the tag a palette entry's
/// reference field holds.
fn read_creatures(
    scnr: &Struct,
    object: &dyn Fn(&Struct, &str) -> Option<Object>,
    name: &dyn Fn(&Struct, &str) -> String,
    out: &mut Source,
) {
    out.creatures = scnr
        .block("creatures_palette")
        .unwrap_or_default()
        .iter()
        .map(|e| CreatureUse { object: object(e, "creature"), flocks: 0 })
        .collect();
    out.flock_tags = scnr
        .block("flock_palette")
        .unwrap_or_default()
        .iter()
        .map(|e| FlockUse { object: object(e, "flock"), ..FlockUse::default() })
        .collect();
    let index = |s: &Struct, name: &str| s.int(name).and_then(|i| usize::try_from(i).ok());
    for f in scnr.block("flocks").unwrap_or_default() {
        let creature = index(f, "creature_palette_index");
        if let Some(c) = creature.and_then(|i| out.creatures.get_mut(i)) {
            c.flocks += 1;
        }
        let creature_path = creature
            .and_then(|i| out.creatures.get(i))
            .and_then(|c| c.object.as_ref())
            .map(|o| o.path.clone());
        if let Some(t) = index(f, "flock_palette_index").and_then(|i| out.flock_tags.get_mut(i)) {
            t.flocks += 1;
            t.sources += f.block("sources").map_or(0, <[Struct]>::len);
            t.sinks += f.block("sinks").map_or(0, <[Struct]>::len);
            if let Some(Value::Ints(r)) = f.get("boid_count") {
                t.boids += r.get(1).map_or(0, |&hi| hi.max(0) as usize);
            }
            if let Some(p) = creature_path.filter(|p| !t.creatures.contains(p)) {
                t.creatures.push(p);
            }
        }
    }
    out.creature_placements = index(scnr, "creatures_block").unwrap_or(0);
    out.flocks = scnr.block("flocks").unwrap_or_default().iter().map(|f| Flock::read(f, name)).collect();
    out.volumes = scnr.block("trigger_volumes").unwrap_or_default().iter().map(|v| Volume::read(v, name)).collect();
    out.object_names = scnr
        .block("object_names")
        .unwrap_or_default()
        .iter()
        .map(|e| ObjectName {
            kind: e.int("type").unwrap_or(-1) as i16,
            placement: e.int("placement_index").unwrap_or(-1) as i16,
        })
        .collect();
}

/// Reads each `flck` of the flock palette into [`FlockUse::params`]; one
/// that does not read keeps the reason.
pub fn read_flock_params<R: Read + Seek>(map: &mut H3Map<R>, out: &mut Source) {
    for t in &mut out.flock_tags {
        let Some(o) = &t.object else { continue };
        let read = h3_map::FourCc::new(&o.group)
            .and_then(|g| map.find_tag(&o.path, g))
            .ok_or_else(|| "not in the map".to_owned())
            .and_then(|id| map.read_typed(id).map_err(|e| e.to_string()))
            .and_then(|tag| Params::read(&tag.root).map_err(|e| e.to_string()));
        t.params = Some(read);
    }
}

fn floats<const N: usize>(s: &Struct, name: &str) -> Result<[f32; N]> {
    s.floats(name)
        .and_then(|f| f.get(..N))
        .and_then(|f| f.try_into().ok())
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

fn int(s: &Struct, name: &str) -> Result<i64> {
    s.int(name)
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// A float field whose name starts with `prefix` (the fourth boundary
/// value's name carries its offset).
fn float_named(s: &Struct, prefix: &str) -> Result<f32> {
    s.def
        .fields
        .iter()
        .find(|f| f.name.starts_with(prefix))
        .and_then(|f| s.float(&f.name))
        .ok_or_else(|| invalid(format!("{} has no {prefix}*", s.def.name)))
}

fn mp_of(s: &Struct) -> Result<Option<Mp>> {
    if s.get("game_engine_flags").is_none() {
        return Ok(None);
    }
    Ok(Some(Mp {
        symmetric: int(s, "symmetric_placement")? as u32,
        modes: int(s, "game_engine_flags")? as u16,
        team: int(s, "team")? as u16,
        order: int(s, "spawn_order")? as i8,
        spawn_flags: int(s, "spawn_flags")? as u8,
        spawn_time: int(s, "spawn_time")? as i16,
        abandon_time: int(s, "abandonment_time")? as i16,
        remap: int(s, "remapping_policy")? as u8,
        shape: int(s, "boundary_shape")? as u8,
        teleporter: int(s, "teleporter_channel")? as i8,
        bounds: [
            float_named(s, "boundary_shape_width_radius")?,
            float_named(s, "boundary_shape_box_length")?,
            s.float("boundary_shape_height")
                .ok_or_else(|| invalid(format!("{} has no boundary_shape_height", s.def.name)))?,
            float_named(s, "boundary_shape_height_")?,
        ],
    }))
}

/// Reads the conversion's source out of `scnr`, the typed scenario of
/// `map`.
pub fn read<R: Read + Seek>(map: &H3Map<R>, scnr: &Struct, path: &str) -> Result<Source> {
    let mut out = Source {
        path: path.to_owned(),
        ..Source::default()
    };
    for s in scnr.block("player_starting_locations").unwrap_or_default() {
        let facing: [f32; 2] = floats(s, "facing")?;
        out.starts.push(Start {
            position: floats(s, "position")?,
            facing: facing[0],
            bsp: int(s, "bsp_index")? as i16,
        });
    }
    let object = |e: &Struct, field: &str| -> Option<Object> {
        let r = e.tag_ref(field)?;
        if r.datum.is_none() {
            return None;
        }
        Some(Object {
            group: map.tag_group(r.datum).ok()?.to_string(),
            path: map.tag_name(r.datum)?.to_owned(),
        })
    };
    for s in scnr.block("player_starting_profile").unwrap_or_default() {
        out.profiles.push(Profile {
            primary: object(s, "primary_weapon"),
            secondary: object(s, "secondary_weapon"),
            grenades: [
                int(s, "starting_frag_grenade_count")? as u8,
                int(s, "starting_plasma_grenade_count")? as u8,
                int(s, "starting_spike_grenade_count")? as u8,
                int(s, "starting_firebomb_grenade_count")? as u8,
            ],
        });
    }
    for &(block, palette, field) in BLOCKS {
        let entries = scnr.block(palette).unwrap_or_default();
        let objects: Vec<Option<Object>> = entries.iter().map(|e| object(e, field)).collect();
        for (index, p) in scnr.block(block).unwrap_or_default().iter().enumerate() {
            let pi = int(p, "palette_index")?;
            let object = usize::try_from(pi).ok().and_then(|i| objects.get(i).cloned().flatten());
            out.placements.push(Placement {
                block,
                index,
                object,
                position: floats(p, "position")?,
                rotation: floats(p, "rotation")?,
                bsp: p.int("origin_bsp_index").unwrap_or(0) as i16,
                mp: mp_of(p)?,
                scale: p.float("scale").unwrap_or(1.0),
                flags: p.int("placement_flags").unwrap_or(0) as u32,
                groups: [
                    p.int("power_group_index").unwrap_or(-1) as i16,
                    p.int("position_group_index").unwrap_or(-1) as i16,
                ],
                device_flags: p.int("device_flags").unwrap_or(0) as u32,
                own_flags: p.int("machine_flags").or_else(|| p.int("control_flags")).unwrap_or(0) as u32,
                sound: if block == "sound_scenery" { Some(sound_fields(p)?) } else { None },
            });
        }
    }
    for s in scnr.block("device_groups").unwrap_or_default() {
        out.device_groups.push(DeviceGroup {
            name: s.text("name").unwrap_or_default(),
            initial_value: s.float("initial_value").unwrap_or(0.0),
            flags: s.int("flags").unwrap_or(0) as u32,
        });
    }
    for s in scnr.block("skies").unwrap_or_default() {
        out.skies.push(object(s, "sky_object"));
    }
    out.characters = scnr
        .block("character_palette")
        .unwrap_or_default()
        .iter()
        .map(|e| CharacterUse { object: object(e, "character"), ..CharacterUse::default() })
        .collect();
    let name = |s: &Struct, field: &str| -> String {
        s.int(field)
            .and_then(|i| u32::try_from(i).ok())
            .and_then(|i| map.string_id(i))
            .map(str::to_owned)
            .unwrap_or_default()
    };
    read_creatures(scnr, &object, &name, &mut out);
    out.sky_attachments = sky_attachments(map, scnr, &out)?;
    let squads = scnr.block("squads").unwrap_or_default();
    out.squads = squads.len();
    for team in squads.iter().flat_map(|s| s.block("fire_teams").unwrap_or_default()) {
        let mut bump = |at: Option<i64>, location: bool| {
            if let Some(c) = at.and_then(|i| usize::try_from(i).ok()).and_then(|i| out.characters.get_mut(i)) {
                if location {
                    c.locations += 1;
                } else {
                    c.fire_teams += 1;
                }
            }
        };
        bump(team.int("character_type_index"), false);
        for l in team.block("starting_locations").unwrap_or_default() {
            bump(l.int("character_type_index"), true);
        }
    }
    let decals = scnr.block("decals").unwrap_or_default();
    for (k, e) in scnr.block("decal_palette").unwrap_or_default().iter().enumerate() {
        let n = decals.iter().filter(|d| d.int("palette_index") == Some(k as i64)).count();
        out.decals.push((object(e, "decal"), n));
    }
    Ok(out)
}

// ---- the conversion ------------------------------------------------------

/// `scnr +0x08`: the skies, an 8-byte `sky ` reference each
/// (`h1_convert::sky::SKIES`); every converted cluster shows sky 0.
pub const SKIES: u32 = 0x08;
pub const SKY: usize = 8;
/// A scenery placement's bytes (`+0x50`, E: the object type table
/// `0x00468630`).
pub const SCENERY_PLACEMENT: usize = 0x5c;
/// A machine placement's bytes (`+0xa8`).
pub const MACHINE_PLACEMENT: usize = 0x48;
/// A crate placement's bytes (`+0x328`).
pub const CRATE_PLACEMENT: usize = 0x4c;
/// A sound scenery placement's bytes (`+0xd8`, E: the type 10 descriptor
/// `0x004680b8`).
pub const SOUND_PLACEMENT: usize = 0x50;
/// The control placements (`+0xb8`, `0x44` each) and their palette (`+0xc0`,
/// `0x28`): the head every object placement has, then the device fields
/// ([`placement::POWER_GROUP`] on). V: Halo 1's control placements are
/// written to this layout and run
/// (docs/games/h1/objects/notes/2026-12-05-rebuild-reference.md).
pub const CONTROLS: u32 = 0xb8;
pub const CONTROL_PLACEMENT: usize = 0x44;
pub const CONTROL_PALETTE: u32 = 0xc0;
pub const CONTROL_PALETTE_STRIDE: usize = 0x28;
/// The device groups (`+0xa0`, `0x28` each): a name (`0x20` bytes), the
/// initial value (`+0x20`) and the flags (`+0x24`, bit 0 change only once).
pub const DEVICE_GROUPS: u32 = 0xa0;
pub const DEVICE_GROUP: usize = 0x28;

/// A Halo 2 sound scenery placement's own fields, which the placement
/// callback `0x00207bc0` copies into the object and the sound source build
/// `0x0018cbc0` reads for object type 10 only.
pub mod sound {
    /// `i16`: 0 sphere, 1 vertical cylinder.
    pub const VOLUME_TYPE: usize = 0x34;
    /// A cylinder's height: a listener below its base or above its top
    /// hears nothing; inside, the distance is horizontal (E `0x00127e20`).
    pub const HEIGHT: usize = 0x38;
    /// Minimum and maximum distance; each used when above 0, in place of
    /// the looping sound's and its sounds' (E `0x0018cbc0`, `0x0021a250`).
    pub const DISTANCE: usize = 0x3c;
    /// Inner and outer cone angle, radians; each used when above 0.
    pub const CONE: usize = 0x44;
    /// Outer cone gain, dB; used when below 0 (E `0x002195f0`).
    pub const OUTER_GAIN: usize = 0x4c;
    pub const SPHERE: u16 = 0;
    pub const CYLINDER: u16 = 1;
}
/// The high word of a converted placement's unique ID (`+0x28`): `H3`.
pub const UNIQUE_ID_HIGH: u32 = 0x4833;

/// Halo 2 object types, a placement's `+0x2e` (docs/formats/tags/objects.md).
pub mod object_type {
    pub const BIPED: u8 = 0;
    pub const SCENERY: u8 = 6;
    pub const MACHINE: u8 = 7;
    pub const CONTROL: u8 = 8;
    pub const SOUND_SCENERY: u8 = 10;
    pub const CRATE: u8 = 11;
}

/// Object placement fields (`map::scenario_layout`, the common head; the
/// rest as `h1_convert::convert::halo1::scenery_placement` writes them).
pub mod placement {
    pub const PALETTE: usize = 0x00;
    pub const NAME: usize = 0x02;
    pub const FLAGS: usize = 0x04;
    pub const POSITION: usize = 0x08;
    pub const ROTATION: usize = 0x14;
    pub const SCALE: usize = 0x20;
    pub const UNIQUE_ID: usize = 0x28;
    pub const ORIGIN_BSP: usize = 0x2c;
    pub const TYPE: usize = 0x2e;
    pub const SOURCE: usize = 0x2f;
    /// Which structures it is in (`u8`): 0 the origin, 1 all ([`ALWAYS`]), 2
    /// those of a mask.
    pub const BSP_POLICY: usize = 0x30;
    pub const ALWAYS: u8 = 1;
    pub const WORD_32: usize = 0x32;
    /// A machine's power and position groups (`i16`, -1 none), then its
    /// device and machine flags.
    pub const POWER_GROUP: usize = 0x34;
    pub const POSITION_GROUP: usize = 0x36;
    /// The device flags (`u32`): bit 0 initially open, 1 initially off, 2
    /// change only once, 3 position reversed, 4 not usable from any side
    /// (Halo 3's names; the same bits, and the same meaning, in Halo 2's
    /// placement: the device placement `0x1076e0` reads them).
    pub const DEVICE_FLAGS: usize = 0x38;
    /// A machine's flags (bits 0 to 5, in Halo 3's order) or a control's
    /// (bit 0 usable from both sides), `u32`.
    pub const OWN_FLAGS: usize = 0x3c;
}

/// Halo 3 machine placement flags hold bits 0 to 5 (does not operate
/// automatically, one sided, never appears locked, opened by melee, one sided
/// for player, does not close automatically); Halo 2's `+0x3c` has the same
/// six, in the same order (the machine placement `0x115020` maps them to the
/// machine word). Bit 6 (ignores player) is Halo 3's alone.
pub const MACHINE_OWN_MASK: u32 = 0x3f;
/// A control's flags: bit 0 usable from both sides, in both games.
pub const CONTROL_OWN_MASK: u32 = 1;
/// The device flags both games' placements share: bits 0 to 4.
pub const DEVICE_FLAGS_MASK: u32 = 0x1f;

/// One device group of the Halo 3 scenario (`scnr.txt` `device_groups`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceGroup {
    pub name: String,
    pub initial_value: f32,
    /// Bit 0: can change only once.
    pub flags: u32,
}

/// One object block in the making: its palette (the converted objects'
/// stand-in datums) and placements.
#[derive(Default)]
struct Placed {
    palette: Vec<map::TagId>,
    placements: Vec<Block>,
}

impl Placed {
    fn slot(&mut self, id: map::TagId) -> u16 {
        match self.palette.iter().position(|&p| p == id) {
            Some(i) => i as u16,
            None => {
                self.palette.push(id);
                (self.palette.len() - 1) as u16
            }
        }
    }
}

/// A Halo 2 object placement of `len` bytes from `p`, on palette entry
/// `slot`: no name, Halo 3's "not placed automatically" bit, position,
/// rotation, scale, unique ID `H3` and `unique`, the object type, source
/// editor, and the words the Halo 1 import writes -1 (`+0x2c`, `+0x32`); a
/// machine's power and position groups none.
pub fn object_placement(p: &Placement, slot: u16, unique: u32, ty: u8, len: usize) -> Block {
    let mut b = Block::zeroed(len);
    b.put_u16(placement::PALETTE, slot)
        .put_u16(placement::NAME, u16::MAX)
        .put_u32(placement::FLAGS, p.flags & 1);
    put3(&mut b, placement::POSITION, p.position);
    put3(&mut b, placement::ROTATION, p.rotation);
    b.put_f32(placement::SCALE, if p.scale == 0.0 { 1.0 } else { p.scale })
        .put_u32(placement::UNIQUE_ID, UNIQUE_ID_HIGH << 16 | (unique & 0xffff))
        .put_u16(placement::ORIGIN_BSP, u16::MAX)
        .put_u16(placement::WORD_32, u16::MAX);
    b.bytes[placement::TYPE] = ty;
    b.bytes[placement::SOURCE] = 1;
    if ty == object_type::MACHINE || ty == object_type::CONTROL {
        b.put_u16(placement::POWER_GROUP, u16::MAX).put_u16(placement::POSITION_GROUP, u16::MAX);
    }
    b
}

/// Halo 3's choice of a bound: the placement's override when above 0, else
/// the `ssce`'s own (E, Halo 3 `0x8231e8c0`).
fn bound(over: f32, tag: f32) -> f32 {
    if over > 0.0 { over } else { tag }
}

/// A Halo 2 sound scenery placement of `p` (an [`object_placement`] head)
/// whose `ssce` has distance bounds `distance` and cone angle bounds
/// `cone`. Halo 3 takes each distance bound from the placement's override
/// when above 0, else from the `ssce`; Halo 2 takes it from the override
/// when above 0, else from the looping sound. So the placement holds the
/// bound Halo 3 uses, and Halo 2 plays the loop at Halo 3's distances. The
/// cone the same way; the outer cone gain as Halo 3's override (Halo 2
/// uses it when below 0, as Halo 3 holds it). A pill (Halo 3's volume type
/// 2) is placed as a sphere: Halo 2's cylinder is silent past its ends, a
/// pill is not. Returns the placement and what it lost, named.
pub fn sound_placement(p: &Placement, slot: u16, unique: u32, distance: [f32; 2], cone: [f32; 2]) -> (Block, Vec<String>) {
    let mut b = object_placement(p, slot, unique, object_type::SOUND_SCENERY, SOUND_PLACEMENT);
    let mut lost = Vec::new();
    let f = p.sound.clone().unwrap_or_default();
    let volume = match f.volume_type {
        0 => sound::SPHERE,
        1 => sound::CYLINDER,
        2 => {
            lost.push(format!("volume type pill (height {}): placed as a sphere; Halo 2 has no pill", f.height));
            sound::SPHERE
        }
        n => {
            lost.push(format!("volume type {n}: no Halo 3 meaning; placed as a sphere"));
            sound::SPHERE
        }
    };
    b.put_u16(sound::VOLUME_TYPE, volume).put_f32(sound::HEIGHT, f.height);
    let d = [bound(f.distance[0], distance[0]), bound(f.distance[1], distance[1])];
    let c = [bound(f.cone[0], cone[0]), bound(f.cone[1], cone[1])];
    for (at, v) in [(sound::DISTANCE, d), (sound::CONE, c)] {
        b.put_f32(at, v[0].max(0.0)).put_f32(at + 4, v[1].max(0.0));
    }
    b.put_f32(sound::OUTER_GAIN, f.outer_gain);
    if p.scale != 0.0 && p.scale != 1.0 {
        lost.push(format!("scale {}: Halo 3 scales the sound's reach by it; Halo 2's sound source does not", p.scale));
    }
    (b, lost)
}

/// A device placement's group indices as Halo 2 holds them: the index when
/// the scenario has that group, else -1 (none), and whether one was lost.
fn device_groups_of(p: &Placement, count: usize) -> ([i16; 2], bool) {
    let mut lost = false;
    let g = p.groups.map(|g| {
        if g < 0 {
            -1
        } else if (g as usize) < count {
            g
        } else {
            lost = true;
            -1
        }
    });
    (g, lost)
}

/// Writes a device placement's fields into `b` (a machine's or control's,
/// head from [`object_placement`]): the power and position groups, the
/// device flags and the machine's or control's flags. Returns what it lost,
/// named. Every bit written means the same in Halo 2
/// ([`placement::DEVICE_FLAGS`]); bit 6 of a machine's flags (ignores
/// player) has no Halo 2 bit and is dropped.
fn device_fields(b: &mut Block, p: &Placement, groups: usize, control: bool) -> Vec<String> {
    let mut lost = Vec::new();
    let (g, bad) = device_groups_of(p, groups);
    if bad {
        lost.push(format!(
            "device groups (power {}, position {}): a group the scenario does not hold; none",
            p.groups[0], p.groups[1]
        ));
    }
    b.put_u16(placement::POWER_GROUP, g[0] as u16).put_u16(placement::POSITION_GROUP, g[1] as u16);
    b.put_u32(placement::DEVICE_FLAGS, p.device_flags & DEVICE_FLAGS_MASK);
    let mask = if control { CONTROL_OWN_MASK } else { MACHINE_OWN_MASK };
    b.put_u32(placement::OWN_FLAGS, p.own_flags & mask);
    if p.device_flags & !DEVICE_FLAGS_MASK != 0 {
        lost.push(format!("device_flags {:#x}: only bits 0 to 4 are written", p.device_flags));
    }
    if p.own_flags & !mask != 0 {
        lost.push(format!(
            "{} {:#x}: only the bits Halo 2 has are written (ignores player is Halo 3's alone)",
            if control { "control_flags" } else { "machine_flags" },
            p.own_flags
        ));
    }
    lost
}

/// The Halo 2 device groups, written over a scenario root's `+0xa0`.
fn device_group_blocks(groups: &[DeviceGroup]) -> Vec<Block> {
    groups
        .iter()
        .map(|g| {
            let mut b = Block::zeroed(DEVICE_GROUP);
            // 31 bytes of name and the NUL.
            for (d, s) in b.bytes[..0x1f].iter_mut().zip(g.name.bytes()) {
                *d = s;
            }
            b.put_f32(0x20, g.initial_value).put_u32(0x24, g.flags & 1);
            b
        })
        .collect()
}

/// What a written object placement loses, each named.
fn object_losses(p: &Placement) -> Vec<String> {
    let mut out = Vec::new();
    if p.flags & !1 != 0 {
        out.push(format!("placement_flags {:#x}: only bit 0 (not placed automatically) is written", p.flags));
    }
    if let Some(mp) = &p.mp {
        if mp.modes != 0 && mp.modes & 0x7f != 0x7f {
            out.push(format!("game_engine_flags {:#x}: placed in every game", mp.modes));
        }
        if mp.symmetric != 0 {
            out.push(format!("symmetric_placement {}: placed in every game", mp.symmetric));
        }
    }
    out
}

/// The spawner uses +0x14 to choose the variant's settings. Vehicles
/// take the class of the resolved Halo 2 collection, including aliases
/// (docs/games/h1/multiplayer/multiplayer-vehicles.md).
fn equipment_class(object: &Object, collection: &TagKey) -> u8 {
    match object.group.as_str() {
        "vehi" => match collection.path.rsplit('\\').next() {
            Some("warthog" | "warthog_gauss") => 1,
            Some("ghost") => 2,
            Some("wraith" | "scorpion") => 3,
            Some("banshee") => 4,
            _ => TURRET, // turret collections made by the import
        },
        "eqip" if object.name().ends_with("_grenade") => 8,
        "eqip" => 9,
        _ => 0,
    }
}

/// The spawner's class of a turret that stands on the ground.
const TURRET: u8 = 6;

/// Where an item of `class` is placed. Halo 2 lets a player into a seat only
/// when a straight line from their middle to the vehicle's meets nothing
/// (`0xc92c0`), and a turret's middle is its foot. Halo 3 sets some a hair
/// under the ground (Valhalla's 1 mm, Avalanche's 2 cm), so each is lifted.
fn stands(class: u8, [x, y, z]: [f32; 3]) -> [f32; 3] {
    const CLEAR: f32 = 0.05;
    [x, y, if class == TURRET { z + CLEAR } else { z }]
}

/// A converted structure BSP as the scenario names it.
#[derive(Clone, Debug, PartialEq)]
pub struct BspRef {
    pub sbsp: TagKey,
    pub ltmp: TagKey,
    /// `sbsp+0x08`.
    pub checksum: u32,
    /// One per Halo 2 cluster.
    pub centroids: Vec<[f32; 3]>,
    /// The ambient sound palettes and each Halo 2 cluster's entries
    /// ([`crate::acoustics`]).
    pub acoustics: crate::acoustics::Acoustics,
    /// How many settings the camera's atmosphere chooses between
    /// ([`crate::structure::Converted::camera_slots`]); 0 for one.
    pub camera_slots: usize,
}

/// The Halo 2 collection (`itmc`, `vehc`) a Halo 3 item spawns from, or
/// why it has none. The netgame equipment spawner and the starting
/// equipment place an item only through a collection (E `0x0015ab03` to
/// `0x0015ab46`: any other group leaves the definition -1).
pub type Items<'a> = &'a dyn Fn(&Object) -> std::result::Result<TagKey, String>;

/// The converted Halo 2 object (`scen`, `mach`, `bloc`) a scenery,
/// machine, control or crate placement names, or why there is none: the import's object step
/// ([`crate::objects::convert_object`]). The same for a sky object and its
/// Halo 2 `sky ` ([`crate::objects::convert_sky`]).
pub type Objects<'a> = &'a dyn Fn(&Object) -> std::result::Result<TagKey, String>;

/// What the conversion is given besides the source.
pub struct Level<'a> {
    /// The scenario's key (`halo3\<scenario path>`).
    pub key: TagKey,
    /// The structure BSPs, in the scenario's order.
    pub bsps: &'a [BspRef],
    /// The level's authored Halo 2 fog: atmosphere element 0, which every
    /// cluster names ([`crate::structure::Converted::fogged`]); `None`
    /// writes no atmosphere block, and the level's surfaces draw under
    /// Halo 3's own atmosphere (docs/games/h3/scenario.md, "Fog and the
    /// structure").
    pub fog: Option<Fog>,
    /// The Halo 2 collection of an item: the sandbox rows' Halo 2 tag, then
    /// the retail collection holding it alone.
    pub items: Items<'a>,
    /// The object a scenery, machine, control or crate placement names.
    pub objects: Objects<'a>,
    /// The `sky ` a skies element names.
    pub skies: Objects<'a>,
    /// The Halo 2 `ssce` a sound scenery placement names, with the Halo 3
    /// `ssce`'s distance and cone angle bounds.
    pub sound_scenery: SoundScenery<'a>,
}

/// The converted Halo 2 `ssce` of a Halo 3 one and the Halo 3 tag's
/// distance and cone angle bounds, or why there is none
/// ([`crate::sound_scenery::convert`]).
pub type SoundScenery<'a> = &'a dyn Fn(&Object) -> std::result::Result<(TagKey, [[f32; 2]; 2]), String>;

/// One thing the conversion did not write, by the Halo 3 tag it came from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unmapped {
    /// The Halo 3 tag's key (`halo3\<path>.<group>`); for a placement with
    /// no tag, `scnr` `<scenario path>\<block>`.
    pub key: TagKey,
    /// Why, naming what was lost.
    pub why: String,
    /// Whether the placement was left out (else it is written without the
    /// named field).
    pub dropped: bool,
    /// Placements it stands for.
    pub count: usize,
}

/// What a conversion wrote and left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Player starting locations written.
    pub starts: usize,
    /// Netgame flags written, by Halo 2 type.
    pub flags: BTreeMap<u16, usize>,
    /// The Halo 2 teams the starting locations written belong to (neutral,
    /// 8, among them).
    pub start_teams: BTreeSet<u16>,
    /// The Halo 2 teams of the netgame flags written, by Halo 2 type.
    pub flag_teams: BTreeMap<u16, BTreeSet<u16>>,
    /// Netgame equipment entries written.
    pub items: usize,
    /// Starting equipment entries written.
    pub starting: usize,
    /// Scenery placements written (`+0x50`), and their palette's size.
    pub scenery: usize,
    pub scenery_palette: usize,
    /// Machine placements written (`+0xa8`; controls among them), and their
    /// palette's size.
    pub machines: usize,
    pub machine_palette: usize,
    /// Control placements written (`+0xb8`), their palette's size, and the
    /// device groups written (`+0xa0`).
    pub controls: usize,
    pub control_palette: usize,
    pub device_groups: usize,
    /// Crate placements written (`+0x328`), and their palette's size.
    pub crates: usize,
    pub crate_palette: usize,
    /// Sound scenery placements written (`+0xd8`), and their palette's size.
    pub sound_scenery: usize,
    pub sound_scenery_palette: usize,
    /// Skies written (`+0x08`).
    pub skies: usize,
    /// Flocks written (`+0x350`), and the trigger volumes they bound
    /// (`+0x108`).
    pub flocks: usize,
    pub flock_volumes: usize,
    /// Each thing not written, sorted, one entry per (tag, reason).
    pub unmapped: Vec<Unmapped>,
}

impl Report {
    /// Netgame flags written, every type.
    pub fn flag_count(&self) -> usize {
        self.flags.values().sum()
    }

    /// The most teams each Halo 2 game type takes on this scenario, as the
    /// map list holds them: 16 bytes indexed by the game engine number
    /// (1 CTF, 2 Slayer, 3 Oddball, 4 King of the Hill, 7 Juggernaut,
    /// 8 Territories, 9 Assault; 5 and 6 serve as Slayer does). The retail
    /// maps hold 8 for the modes that need no objective, 2 or 4 for a flag
    /// or bomb mode, and 0 for a mode the map lacks the markers of
    /// (docs/games/h3/level-info.md, "Teams"). Here:
    ///
    /// | game type | takes | teams |
    /// |---|---|---|
    /// | Slayer, Juggernaut, 5, 6 | a starting location | the teams of the starts |
    /// | Oddball | an oddball spawn | the teams of the starts |
    /// | King of the Hill | a hill | the teams of the starts |
    /// | Territories | a territory | the teams of the starts |
    /// | CTF | a flag spawn | the teams of the flag spawns |
    /// | Assault | a bomb spawn | the teams of the bomb spawns |
    ///
    /// A mode without what it takes is 0. A set of teams counts the teams
    /// but neutral; only neutral markers serve any of the 8 teams.
    pub fn game_type_teams(&self) -> [u8; 16] {
        fn teams(set: &BTreeSet<u16>) -> u8 {
            match set.iter().filter(|&&t| t != NEUTRAL).count() {
                0 if set.is_empty() => 0,
                0 => 8,
                n => n.min(8) as u8,
            }
        }
        let starts = teams(&self.start_teams);
        let of = |ty: u16| self.flag_teams.get(&ty).map(teams).unwrap_or(0);
        let with = |ty: u16| if self.flags.get(&ty).copied().unwrap_or(0) > 0 { starts } else { 0 };
        let hills = (0..8).map(|n| flag_type::HILL + n).any(|ty| self.flags.get(&ty).copied().unwrap_or(0) > 0);
        let mut out = [0u8; 16];
        out[1] = of(flag_type::CTF_FLAG_SPAWN);
        for engine in [2, 5, 6, 7] {
            out[engine] = starts;
        }
        out[3] = with(flag_type::ODDBALL_SPAWN);
        out[4] = if hills { starts } else { 0 };
        out[8] = with(flag_type::TERRITORY);
        out[9] = of(flag_type::ASSAULT_BOMB_SPAWN);
        out
    }

    /// Placements left out.
    pub fn dropped(&self) -> usize {
        self.unmapped.iter().filter(|u| u.dropped).map(|u| u.count).sum()
    }

    /// One line per unmapped entry.
    pub fn lines(&self) -> Vec<String> {
        self.unmapped
            .iter()
            .map(|u| {
                let n = if u.count == 1 { String::new() } else { format!(" (x{})", u.count) };
                let what = if u.dropped { "not placed" } else { "placed without" };
                format!("{}{n}: {what}: {}", u.key, u.why)
            })
            .collect()
    }
}

/// A converted scenario.
#[derive(Debug, Clone)]
pub struct Converted {
    pub key: TagKey,
    pub root: Block,
    pub refs: Refs,
    pub report: Report,
}

impl Converted {
    /// The scenario as a store tag: the BSPs a `Ref` to their `halo3\`
    /// keys, each item a `Ref` to its Halo 2 key (a template).
    pub fn to_store(&self) -> Result<Built> {
        Ok(Built::new_in(Game::Halo3, self.key.clone(), &self.root, &[], None, &self.refs, None)?)
    }
}

/// What a placement becomes.
#[derive(Debug, Clone, PartialEq)]
enum Becomes {
    /// A starting location; `Some(mode)` for a mode's initial spawn point
    /// (the `type_n` enum value).
    Start(Option<u16>),
    Flag(u16),
    Territory,
    Hill,
    Item,
    /// A scenery object, device or crate, placed as a Halo 2 object.
    Object,
    /// A sound scenery, placed as Halo 2 sound scenery.
    SoundScenery,
    Dropped(String),
}

/// A Halo 3 mode word in a path (`ctf`, `koth`) as the starting location's
/// `type_n` value (the public layout's enum, C).
fn start_mode(word: &str) -> Option<u16> {
    START_MODES.iter().find_map(|&(name, code)| (name == word).then_some(code))
}

// In game_engine_flags bit order. These are starting-location types,
// not equipment matcher codes (King is 4 here). Target training has
// no corresponding starting-location type.
const START_MODES: [(&str, u16); 9] = [
    ("ctf", 1),
    ("slayer", 2),
    ("oddball", 3),
    ("koth", 4),
    ("juggernaut", 7),
    ("territories", 8),
    ("assault", 9),
    ("vip", 16),
    ("infection", 17),
];

/// Each location has four alternative mode slots. For a wider mask
/// emit disjoint groups at the same transform, so a mode gets the
/// authored start exactly once. Unused slots are zero ("none").
fn respawn_modes(mask: u16) -> Vec<[u16; 4]> {
    if mask == 0 || mask & 0x1ff == 0x1ff {
        return vec![[start::ALL_GAMES; 4]];
    }
    let mut rows = Vec::new();
    let mut row = [0; 4];
    let mut used = 0;
    for (bit, &(_, code)) in START_MODES.iter().enumerate() {
        if mask & (1 << bit) == 0 {
            continue;
        }
        row[used] = code;
        used += 1;
        if used == row.len() {
            rows.push(row);
            row = [0; 4];
            used = 0;
        }
    }
    if used != 0 {
        rows.push(row);
    }
    rows
}

/// What an `objects\multi\box_*` or `wall_*` crate is: an invisible volume
/// Halo 3's game types attach their rules to (a boundary, a trigger or a
/// zone; the crate carries a multiplayer shape and bounds), in five sizes
/// (`m`, `l`, `xl`, `xxl`, `xxxl`). Halo 2 draws none and has no object or
/// netgame flag for it: the placement is left out, named by its shape and
/// size ([`crate::h3_store_losses`]'s by-design list).
pub(crate) fn area_marker(name: &str) -> Option<String> {
    let (shape, size) = name.split_once('_')?;
    let shape = match shape {
        "box" => "box",
        "wall" => "wall (a flat box)",
        _ => return None,
    };
    matches!(size, "m" | "l" | "xl" | "xxl" | "xxxl").then(|| {
        format!(
            "an invisible multiplayer area marker ({name}: a {shape} volume of size {size} that Halo 3's game types attach rules to): Halo 2 draws nothing for it and has no object or netgame flag for it"
        )
    })
}

fn becomes(p: &Placement) -> Becomes {
    let Some(o) = &p.object else {
        return Becomes::Dropped("the placement names no tag".into());
    };
    let name = o.name();
    let lower = o.path.to_ascii_lowercase();
    match p.block {
        "weapons" | "equipment" | "vehicles" => Becomes::Item,
        "scenery" if lower.starts_with("objects\\multi\\") => {
            if name == "respawn_point" || name == "respawn_point_invisible" {
                return Becomes::Start(None);
            }
            if let Some(mode) = name.strip_suffix("_initial_spawn_point") {
                return match start_mode(mode) {
                    Some(m) => Becomes::Start(Some(m)),
                    None => Becomes::Dropped(format!("an initial spawn point of mode {mode:?}, which has no Halo 2 game type")),
                };
            }
            if name.ends_with("_respawn_zone") {
                return Becomes::Dropped(
                    "a respawn zone (a spawn influence volume): Halo 2's spawn chooser weighs starting locations by position and has no zones".into(),
                );
            }
            Becomes::Dropped("a multiplayer scenery object with no Halo 2 counterpart".into())
        }
        "crates" if lower.starts_with("objects\\multi\\") => match name.as_str() {
            "ctf_flag_spawn_point" => Becomes::Flag(flag_type::CTF_FLAG_SPAWN),
            "ctf_flag_return_area" => Becomes::Flag(flag_type::CTF_FLAG_RETURN),
            "assault_bomb_spawn_point" => Becomes::Flag(flag_type::ASSAULT_BOMB_SPAWN),
            "assault_bomb_goal_area" => Becomes::Flag(flag_type::ASSAULT_BOMB_RETURN),
            "oddball_ball_spawn_point" => Becomes::Flag(flag_type::ODDBALL_SPAWN),
            "territory_static" => Becomes::Territory,
            "koth_hill_static" => Becomes::Hill,
            "juggernaut_destination_static" => {
                Becomes::Dropped("a Juggernaut destination: Halo 2's Juggernaut has none, and no netgame flag".into())
            }
            "vip_destination_static" => {
                Becomes::Dropped("a VIP destination: Halo 2 has no VIP mode".into())
            }
            "infection_haven_static" => {
                Becomes::Dropped("an Infection haven: Halo 2 has no Infection mode".into())
            }
            other => match area_marker(other) {
                Some(what) => Becomes::Dropped(what),
                None => Becomes::Dropped("a multiplayer object with no Halo 2 netgame flag".into()),
            },
        },
        "scenery" | "machines" | "controls" | "crates" | "effect_scenery" | BSP_SCENERY | BSP_MACHINES | BSP_CONTROLS
        | BSP_CRATES => Becomes::Object,
        BSP_OTHER => Becomes::Dropped(format!(
            "a structure BSP object of group {}: only scenery, crates, machines and controls are placed",
            o.group
        )),
        "sound_scenery" => Becomes::SoundScenery,
        "giants" | "bipeds" => Becomes::Dropped(format!("a {} placement: Halo 3's units are slice 13", p.block)),
        other => Becomes::Dropped(format!("{other} placement: no conversion")),
    }
}

/// Why an AI character is not placed: it is a squad's unit, which Halo 3's
/// AI (tasks, `styl` styles, perception) drives, and no sandbox has a row
/// for it (`characters:` in `halo3.sandbox.yaml` are `none`).
pub fn character_loss(c: &CharacterUse, squads: usize) -> String {
    format!(
        "an AI character (a `char`, with its `styl` behaviour styles): named by {} fire team(s) and {} starting location(s) of the scenario's {squads} squad(s), placed only by AI squads whose tasks Halo 3's AI drives; Halo 3's AI is not converted, so no unit is placed",
        c.fire_teams, c.locations
    )
}

/// Why a creature is not placed: Halo 3's `crea` has no definition in
/// `h3-map` and no converter in `h3-convert` (Halo 2's `crea` is a different
/// tag, with its own AI-free movement and damage), so the tag itself does not
/// reach the store, and the flocks that release it are a loss of their own
/// ([`flock_loss`]).
pub fn creature_loss(c: &CreatureUse) -> String {
    format!(
        "a creature (a `crea`: an AI-free sentinel, bird or fish): named by {} flock(s); Halo 3's `crea` tag is not converted to a Halo 2 `crea`, so no creature is placed",
        c.flocks
    )
}

/// Why a flock is not placed: it is the boids Halo 3's flock simulation
/// releases from sources toward sinks. Halo 2's scenario has a `flocks` block
/// (`scnr.txt`), but its layout is mostly unnamed and no Halo 3 `flck` is
/// converted to Halo 2's flock tag, so no flock is written.
pub fn flock_loss(f: &FlockUse) -> String {
    let creatures = if f.creatures.is_empty() { "no creature".to_owned() } else { f.creatures.join(", ") };
    format!(
        "a flock (a `flck`): used by {} flock(s) of the scenario with {} source(s), {} sink(s) and up to {} boid(s) of {creatures}; Halo 3's `flck` is not converted to Halo 2's flock tag, so no flock is placed",
        f.flocks, f.sources, f.sinks, f.boids
    )
}

/// Why the scenario's `creatures` block is not placed: its count is read,
/// its elements are not (the block is three raw words in `scnr.txt`; the
/// element layout is in neither Assembly's plugin nor any disc map, which all
/// hold zero), and a `crea` is not converted ([`creature_loss`]).
pub fn creature_placements_loss(count: usize) -> String {
    format!(
        "{count} creature placement(s) in the scenario's `creatures` block: its element layout is not defined (every disc map holds none) and a Halo 3 `crea` is not converted, so none is placed"
    )
}

/// Whether `p` is placed as a Halo 2 object (scenery, effect scenery, a
/// machine, a control, a crate outside `objects\multi\`): what the import's
/// object steps convert first.
pub fn is_object(p: &Placement) -> bool {
    becomes(p) == Becomes::Object
}

/// Whether `p` is an `objects\multi\box_*` or `wall_*` crate: a solid
/// box that draws nothing. A multiplayer map keeps one or two of each for
/// its game types ([`area_marker`]); a campaign level places them to stop
/// the player, so there they are objects like any other.
pub fn is_unseen_wall(p: &Placement) -> bool {
    p.block == "crates"
        && p.object.as_ref().is_some_and(|o| o.path.to_ascii_lowercase().starts_with("objects\\multi\\") && area_marker(&o.name()).is_some())
}

/// Whether `p` is an effect scenery placement: placed as Halo 2 scenery on
/// the `scen` its own step makes ([`crate::effect_scenery`]), not the object
/// step's.
pub fn is_effect_scenery(p: &Placement) -> bool {
    p.block == "effect_scenery"
}

/// Halo 2's team for each of Halo 3's teams 0 to 7, kept by colour. Halo 3
/// numbers them red, blue, green, orange, purple, yellow, brown, pink;
/// Halo 2's eight (its starting locations' and netgame flags' `team`) run
/// red, blue, yellow, green, purple, orange, brown, pink
/// (docs/formats/game-markers/gametype-markers.md, "Colours"). Neutral is 8
/// in both.
const H2_TEAM: [u16; 8] = [0, 1, 3, 5, 4, 2, 6, 7];

/// Halo 2's team for a Halo 3 one: each of the eight teams by colour
/// ([`H2_TEAM`]), neutral as neutral; a number past neutral is a named
/// error.
fn h2_team(t: u16) -> std::result::Result<u16, String> {
    match t {
        NEUTRAL => Ok(NEUTRAL),
        0..=7 => Ok(H2_TEAM[t as usize]),
        n => Err(format!("team {n}: Halo 3's teams are 0 to 7 and neutral (8)")),
    }
}

/// The netgame equipment game-type slots for Halo 3 mode bits: every
/// engine (12) when the bits are 0 or name all seven Halo 2 modes, else
/// the engines' codes (`map::scenario_layout::game_types`), the last
/// repeated into the free slots. `Err` when the item is in no Halo 2 mode
/// or needs more than four slots.
pub fn item_slots(modes: u16) -> std::result::Result<[i16; 4], String> {
    // Halo 3 bit -> Halo 2 engine code: CTF 1, Slayer 2, Oddball 3, King of
    // the Hill 0, Juggernaut 7, Territories 8, Assault 9.
    const CODES: [(u16, i16); 7] = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 7), (5, 8), (6, 9)];
    let codes: Vec<i16> = CODES
        .iter()
        .filter(|(bit, _)| modes & (1 << bit) != 0)
        .map(|&(_, c)| c)
        .collect();
    if modes == 0 || codes.len() == CODES.len() {
        return Ok([game_types::ALL; 4]);
    }
    if codes.is_empty() {
        return Err(format!("modes {modes:#x}: only in modes Halo 2 lacks (VIP, Infection, target training)"));
    }
    if codes.len() > 4 {
        return Err(format!("modes {modes:#x}: {} Halo 2 modes, past the four game-type slots", codes.len()));
    }
    let mut out = [*codes.last().expect("one"); 4];
    out[..codes.len()].copy_from_slice(&codes);
    Ok(out)
}

/// A hill's corners: a box's four, else eight on its radius, at the hill's
/// height. `None` for a hill with no size.
pub fn hill_corners(p: &Placement, mp: &Mp) -> Option<Vec<[f32; 3]>> {
    let [w, l, ..] = mp.bounds;
    let (s, c) = p.rotation[0].sin_cos();
    let at = |x: f32, y: f32| [p.position[0] + x * c - y * s, p.position[1] + x * s + y * c, p.position[2]];
    if mp.shape == 3 {
        if w <= 0.0 || l <= 0.0 {
            return None;
        }
        let (hw, hl) = (w / 2.0, l / 2.0);
        return Some(vec![at(-hw, -hl), at(hw, -hl), at(hw, hl), at(-hw, hl)]);
    }
    if w <= 0.0 {
        return None;
    }
    Some(
        (0..8)
            .map(|k| {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                at(w * a.cos(), w * a.sin())
            })
            .collect(),
    )
}

fn put3(b: &mut Block, at: usize, v: [f32; 3]) {
    for (k, x) in v.iter().enumerate() {
        b.put_f32(at + 4 * k, *x);
    }
}

fn array(elements: Vec<Block>, stride: usize) -> Block {
    let mut out = Block::zeroed(elements.len() * stride);
    for (i, e) in elements.into_iter().enumerate() {
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    out
}

fn put_block(root: &mut Block, at: u32, stride: usize, elements: Vec<Block>) {
    if !elements.is_empty() {
        let n = elements.len() as u32;
        root.block(at, n, array(elements, stride));
    }
}

/// The scenario root a fresh level starts from: every field empty, the
/// null references of [`FRESH_NULL_REFS`], every other root tag reference
/// null.
pub fn fresh_root() -> Block {
    let mut root = Block::zeroed(ROOT);
    let schema = tags::schema::Schema::builtin();
    if let Some(s) = schema.groups.get(&FourCC(*b"scnr")) {
        for (&at, f) in &s.fields {
            if matches!(f, tags::schema::Field::TagRef) {
                root.put_u32(at as usize, u32::MAX).put_u32(at as usize + 4, u32::MAX);
            }
        }
    }
    for (at, g) in FRESH_NULL_REFS {
        root.put_u32(at as usize, u32::from_be_bytes(g))
            .put_u32(at as usize + 4, u32::MAX);
    }
    root
}

/// The `+0x290` element of a BSP: each cluster's background sound
/// (`+0x08`) and sound environment (`+0x10`) palette entry (-1 none, in the
/// first `i16` of 4 bytes), each cluster's centroid, the checksum.
fn cluster_datum(b: &BspRef) -> Block {
    let n = b.centroids.len();
    let sound = |k: usize| {
        let mut c = Block::zeroed(4 * n);
        for i in 0..n {
            let v = b.acoustics.clusters.get(i).map_or(-1, |p| p[k]);
            c.put_u16(4 * i, v as u16).put_u16(4 * i + 2, 0xffff);
        }
        c
    };
    let none = || {
        let mut c = Block::zeroed(4 * n);
        for k in 0..n {
            c.put_u16(4 * k, 0xffff).put_u16(4 * k + 2, 0xffff);
        }
        c
    };
    let mut e = Block::zeroed(CLUSTER_DATUM);
    e.put_u32(0, u32::from_be_bytes(*b"sbsp")).put_u32(4, u32::MAX);
    let mut centroids = Block::zeroed(0xc * n);
    for (k, p) in b.centroids.iter().enumerate() {
        put3(&mut centroids, 0xc * k, *p);
    }
    e.block(0x08, n as u32, sound(0))
        .block(0x10, n as u32, sound(1))
        .put_u32(0x18, b.checksum)
        .block(0x1c, n as u32, centroids)
        .block(0x24, n as u32, none())
        .block(0x2c, n as u32, none());
    e
}

/// The starting equipment: one entry, from the first starting profile, in
/// every game type, naming the collections of its primary and secondary
/// weapons. A weapon with no collection is named and its slot left empty;
/// a profile with neither weapon writes no entry. Halo 2's multiplayer maps
/// hold one entry, so a second profile is named; Halo 2's starting
/// equipment has no grenade counts (the game variant gives grenades), so
/// counts are named.
fn starting_equipment(
    src: &Source,
    level: &Level<'_>,
    refs: &mut Refs,
    misses: &mut Misses,
    none_key: &dyn Fn(&str) -> TagKey,
) -> Vec<Block> {
    let prefix = Game::Halo3.prefix();
    let key = || none_key("player_starting_profile");
    let Some(p) = src.profiles.first() else {
        return Vec::new();
    };
    if src.profiles.len() > 1 {
        misses.add(
            key(),
            format!(
                "{} starting profiles: Halo 2's multiplayer maps hold one starting equipment entry; the first is written",
                src.profiles.len()
            ),
            true,
        );
    }
    if p.grenades.iter().any(|&n| n != 0) {
        misses.add(
            key(),
            format!(
                "starting grenades {:?} (frag, plasma, spike, firebomb): Halo 2's starting equipment holds no counts",
                p.grenades
            ),
            false,
        );
    }
    let mut e = Block::zeroed(starting::LEN);
    for k in 0..4 {
        e.put_u16(starting::SLOTS + 2 * k, game_types::ALL as u16);
    }
    let mut any = false;
    for (k, at) in starting::COLLECTIONS.into_iter().enumerate() {
        let weapon = [&p.primary, &p.secondary].get(k).and_then(|w| w.as_ref());
        match weapon.map(|w| (w, (level.items)(w))) {
            Some((_, Ok(c))) => {
                e.tag_ref(at, refs.id(&c));
                any = true;
            }
            Some((w, Err(why))) => {
                misses.add(w.key(prefix), format!("a starting weapon not given: {why}"), true);
                e.put_u32(at as usize, u32::from_be_bytes(*b"itmc")).put_u32(at as usize + 4, u32::MAX);
            }
            None => {
                e.put_u32(at as usize, u32::from_be_bytes(*b"itmc")).put_u32(at as usize + 4, u32::MAX);
            }
        }
    }
    if any { vec![e] } else { Vec::new() }
}

/// Collects unmapped entries, one per (key, why, dropped).
#[derive(Default)]
struct Misses(BTreeMap<(TagKey, String, bool), usize>);

impl Misses {
    fn add(&mut self, key: TagKey, why: impl Into<String>, dropped: bool) {
        *self.0.entry((key, why.into(), dropped)).or_default() += 1;
    }

    fn into_vec(self) -> Vec<Unmapped> {
        self.0
            .into_iter()
            .map(|((key, why, dropped), count)| Unmapped { key, why, dropped, count })
            .collect()
    }
}

/// The fields of `mp` a written placement loses, each named.
fn lost_fields(mp: &Mp, flag: bool) -> Vec<String> {
    let mut out = Vec::new();
    if mp.symmetric != 0 {
        let s = if mp.symmetric == 1 { "symmetric" } else { "asymmetric" };
        out.push(format!("symmetric_placement {s}: Halo 2 has no such field"));
    }
    if mp.spawn_flags & 1 != 0 {
        out.push("spawn_flags unique_spawn: Halo 2 has no such flag".into());
    }
    if mp.spawn_flags & 2 != 0 {
        out.push("spawn_flags not_initially_placed: Halo 2 has no checked flag for it".into());
    }
    if mp.remap != 0 {
        out.push(format!("remapping_policy {}: Halo 2 has no such field (by design: Halo 2 has no remapping policy for a placed object)", mp.remap));
    }
    if mp.teleporter != 0 {
        out.push(format!("teleporter_channel {}: not a teleporter here", mp.teleporter));
    }
    if flag && mp.modes != 0 && mp.modes & 0x7f != 0x7f {
        out.push(format!("game_engine_flags {:#x}: a netgame flag is in every mode its type serves (by design: Halo 2's netgame flag has no per-mode flags; its type decides the modes that use it)", mp.modes));
    }
    out
}

/// The scenario's flocks as Halo 2 elements and the trigger volumes they
/// bound ([`crate::flocks`]). A flock is written when its creature
/// converted (`level.objects` gives its `crea`) and its `flck` read; any
/// other is left out, named, with the reason. What a written flock does not
/// carry is named under its `flck` (the target numbers) or the scenario
/// (the rest).
fn flock_blocks(
    src: &Source,
    level: &Level<'_>,
    refs: &mut Refs,
    misses: &mut Misses,
    none_key: &dyn Fn(&str) -> TagKey,
) -> (Vec<Block>, Vec<Block>) {
    let prefix = Game::Halo3.prefix();
    // Each creature a flock releases, converted once.
    let mut creatures: Vec<Option<std::result::Result<TagKey, String>>> = vec![None; src.creatures.len()];
    for f in &src.flocks {
        let Some(i) = f.creature.filter(|&i| i < src.creatures.len()) else { continue };
        if creatures[i].is_some() {
            continue;
        }
        let c = &src.creatures[i];
        creatures[i] = Some(match &c.object {
            None => Err("the creature palette entry names no tag".to_owned()),
            Some(o) => (level.objects)(o).and_then(|k| {
                if &k.group.0 == b"crea" {
                    Ok(k)
                } else {
                    Err(format!("converted as a {}, not a crea", FourCC(k.group.0)))
                }
            }),
        });
    }
    for (c, r) in src.creatures.iter().zip(&creatures) {
        if let (Some(Err(why)), Some(o)) = (r, &c.object) {
            misses.add(o.key(prefix), format!("a creature (a `crea`): {why}; its {} flock(s) are not placed", c.flocks), true);
        }
    }
    let usable: Vec<&Flock> = src
        .flocks
        .iter()
        .enumerate()
        .filter_map(|(n, f)| {
            let label = if f.name.is_empty() { format!("flock {n}") } else { format!("flock {n} ({})", f.name) };
            let key = none_key("flocks");
            let creature = f.creature.and_then(|i| creatures.get(i)).and_then(Option::as_ref);
            match creature {
                Some(Ok(_)) => {}
                Some(Err(_)) => {
                    misses.add(key, format!("{label}: its creature did not convert (named on the creature)"), true);
                    return None;
                }
                None => {
                    misses.add(key, format!("{label}: names no creature in the palette"), true);
                    return None;
                }
            }
            match f.palette.and_then(|i| src.flock_tags.get(i)).and_then(|t| t.params.as_ref()) {
                Some(Ok(_)) => Some(f),
                Some(Err(why)) => {
                    misses.add(key, format!("{label}: its flck did not read: {why}"), true);
                    None
                }
                None => {
                    misses.add(key, format!("{label}: its flck was not read"), true);
                    None
                }
            }
        })
        .collect();
    let owned: Vec<Flock> = usable.iter().map(|f| (*f).clone()).collect();
    let (volumes, volume_map, volume_losses) = flocks::volume_elements(&owned, &src.volumes, &|n| src.object_frame(n));
    for why in volume_losses {
        misses.add(none_key("flocks"), why, false);
    }
    let mut elements = Vec::new();
    for f in usable {
        let creature = f.creature.and_then(|i| creatures[i].as_ref()).and_then(|r| r.as_ref().ok());
        let tag = f.palette.and_then(|i| src.flock_tags.get(i));
        let params = tag.and_then(|t| t.params.as_ref()).and_then(|p| p.as_ref().ok());
        let volume = volume_map.iter().find(|&&(from, _)| from == f.volume).map_or(-1, |&(_, to)| to);
        let bsp = flocks::bsp_index(f, level.bsps.len());
        elements.push(flocks::element(f, creature.map(|k| refs.id(k)), params, volume, bsp));
        for why in flocks::element_losses(f, volume >= 0, bsp) {
            misses.add(none_key("flocks"), why, false);
        }
        if let (Some(t), Some(p)) = (tag, params) {
            let key = t.object.as_ref().map_or_else(|| none_key("flock_palette"), |o| o.key(prefix));
            for why in p.losses() {
                misses.add(key.clone(), why, false);
            }
        }
    }
    (elements, volumes)
}

/// Converts `src` into a Halo 2 multiplayer scenario (module docs).
pub fn convert(src: &Source, level: &Level<'_>) -> Result<Converted> {
    let prefix = Game::Halo3.prefix();
    let mut refs = Refs::new();
    let mut misses = Misses::default();
    let mut report = Report::default();
    let none_key = |block: &str| {
        TagKey::new(FourCC(*b"scnr"), format!("{prefix}{}\\{block}", src.path.to_ascii_lowercase()))
    };

    let start_of = |position: [f32; 3], facing: f32, team: u16, bsp: i16, modes: [u16; 4], phase: u16| {
        let mut b = Block::zeroed(layout_of(BlockKind::StartingLocations).stride as usize);
        put3(&mut b, 0, position);
        b.put_f32(0x0c, facing)
            .put_u16(start::TEAM, team)
            .put_u16(start::BSP, bsp.max(0) as u16);
        for (k, mode) in modes.into_iter().enumerate() {
            b.put_u16(start::GAME_TYPES + 2 * k, mode);
            b.put_u16(start::SPAWN_TYPES + 2 * k, phase);
        }
        b
    };
    let flag_of = |position: [f32; 3], facing: f32, ty: u16, team: u16, identifier: i16| {
        let mut b = Block::zeroed(layout_of(BlockKind::NetgameFlags).stride as usize);
        put3(&mut b, 0, position);
        b.put_f32(flag::FACING, facing)
            .put_u16(flag::TYPE, ty)
            .put_u16(flag::TEAM, team)
            .put_u16(flag::IDENTIFIER, identifier as u16)
            // Without them Halo 2 skips the stand, the bomb and the goal.
            .put_u16(flag::FLAGS as usize, flag::needed(ty, team));
        b
    };

    // Halo 3 spawns a match's players at the respawn points placed in the
    // level. The scenario's own list is left over from before the level was
    // finished (Construct's stand in its walls and off its edge), so it
    // counts only on a level that places none.
    let respawns = src.placements.iter().any(|p| {
        becomes(p) == Becomes::Start(None) && p.mp.as_ref().is_some_and(|mp| !respawn_modes(mp.modes).is_empty())
    });
    let own = if respawns { &[][..] } else { &src.starts[..] };
    let mut starts: Vec<Block> =
        own.iter().map(|s| start_of(s.position, s.facing, NEUTRAL, s.bsp, [start::ALL_GAMES; 4], 0)).collect();
    let mut flags: Vec<Block> = Vec::new();
    let mut items: Vec<Block> = Vec::new();
    let mut scenery = Placed::default();
    let mut machines = Placed::default();
    let mut controls = Placed::default();
    let mut crates = Placed::default();
    let mut sounds = Placed::default();

    sky_children::validate_bound(src)?;
    for p in &src.placements {
        if sky_children::bound(src, p) {
            continue;
        }
        let key = p.object.as_ref().map_or_else(|| none_key(p.block), |o| o.key(prefix));
        let how = becomes(p);
        if let Becomes::Dropped(why) = how {
            misses.add(key, why, true);
            continue;
        }
        if how == Becomes::SoundScenery {
            let object = p.object.as_ref().expect("a sound scenery placement has a tag");
            let (to, [distance, cone]) = match (level.sound_scenery)(object) {
                Ok(t) => t,
                Err(why) => {
                    misses.add(key, why, true);
                    continue;
                }
            };
            let unique = (scenery.placements.len()
                + machines.placements.len()
                + controls.placements.len()
                + crates.placements.len()
                + sounds.placements.len()) as u32;
            let slot = sounds.slot(refs.id(&to));
            let (b, lost) = sound_placement(p, slot, unique, distance, cone);
            sounds.placements.push(b);
            for why in lost.into_iter().chain(object_losses(p)) {
                misses.add(key.clone(), why, false);
            }
            continue;
        }
        if how == Becomes::Object {
            let object = p.object.as_ref().expect("an object placement has a tag");
            let to = match (level.objects)(object) {
                Ok(k) => k,
                Err(why) => {
                    misses.add(key, why, true);
                    continue;
                }
            };
            let unique = (scenery.placements.len()
                + machines.placements.len()
                + controls.placements.len()
                + crates.placements.len()
                + sounds.placements.len()) as u32;
            // The block is the converted object's group: a crate with no
            // shape to collide with is scenery ([`crate::objects::halo2_group`]).
            let (placed, ty, len) = match &to.group.0 {
                b"ctrl" => (&mut controls, object_type::CONTROL, CONTROL_PLACEMENT),
                b"scen" => (&mut scenery, object_type::SCENERY, SCENERY_PLACEMENT),
                b"bloc" => (&mut crates, object_type::CRATE, CRATE_PLACEMENT),
                b"mach" => (&mut machines, object_type::MACHINE, MACHINE_PLACEMENT),
                g => {
                    misses.add(key, format!("converted as a {}, which no object block places", FourCC(*g)), true);
                    continue;
                }
            };
            let slot = placed.slot(refs.id(&to));
            let mut b = object_placement(p, slot, unique, ty, len);
            let device = ty == object_type::MACHINE || ty == object_type::CONTROL;
            let lost = if device {
                device_fields(&mut b, p, src.device_groups.len(), ty == object_type::CONTROL)
            } else {
                Vec::new()
            };
            placed.placements.push(b);
            for why in object_losses(p).into_iter().chain(lost) {
                misses.add(key.clone(), why, false);
            }
            continue;
        }
        let Some(mp) = &p.mp else {
            misses.add(key, format!("{} placement with no multiplayer fields", p.block), true);
            continue;
        };
        let team = match h2_team(mp.team) {
            Ok(t) => t,
            Err(why) => {
                misses.add(key, why, true);
                continue;
            }
        };
        // Halo 3 keeps a second objective set for asymmetric games (one
        // attacker, one defender); Halo 2's modes read one set, the
        // symmetric one, so the asymmetric-only placements are left out.
        let objective = matches!(how, Becomes::Flag(_) | Becomes::Territory | Becomes::Hill);
        if objective && mp.symmetric == ASYMMETRIC_ONLY {
            misses.add(
                key,
                "symmetric_placement asymmetric: an objective of asymmetric games only; Halo 2's modes read one set, the symmetric one",
                true,
            );
            continue;
        }
        let facing = p.rotation[0];
        match how {
            Becomes::Start(mode) => {
                if let Some(mode) = mode {
                    starts.push(start_of(p.position, facing, team, p.bsp, [mode; 4], start::INITIAL_ONLY));
                } else {
                    let rows = respawn_modes(mp.modes);
                    if rows.is_empty() {
                        misses.add(key, format!("respawn mode mask {:#x} has no starting location type", mp.modes), true);
                        continue;
                    }
                    for modes in rows {
                        starts.push(start_of(p.position, facing, team, p.bsp, modes, 0));
                    }
                }
                report.start_teams.insert(team);
                for why in lost_fields(mp, false) {
                    misses.add(key.clone(), why, false);
                }
            }
            Becomes::Flag(ty) => {
                flags.push(flag_of(p.position, facing, ty, team, 0));
                *report.flags.entry(ty).or_default() += 1;
                report.flag_teams.entry(ty).or_default().insert(team);
                for why in lost_fields(mp, true) {
                    misses.add(key.clone(), why, false);
                }
            }
            Becomes::Territory => {
                flags.push(flag_of(p.position, facing, flag_type::TERRITORY, team, i16::from(mp.order)));
                *report.flags.entry(flag_type::TERRITORY).or_default() += 1;
                report.flag_teams.entry(flag_type::TERRITORY).or_default().insert(team);
                for why in lost_fields(mp, true) {
                    misses.add(key.clone(), why, false);
                }
            }
            Becomes::Hill => {
                let hill = mp.order;
                if !(0..=7).contains(&hill) {
                    misses.add(key, format!("hill {hill}: Halo 2 has hills 0 to 7"), true);
                    continue;
                }
                let Some(corners) = hill_corners(p, mp) else {
                    misses.add(key, format!("hill {hill} has no boundary size (shape {})", mp.shape), true);
                    continue;
                };
                let ty = flag_type::HILL + hill as u16;
                for c in corners {
                    flags.push(flag_of(c, facing, ty, team, 0));
                    *report.flags.entry(ty).or_default() += 1;
                    report.flag_teams.entry(ty).or_default().insert(team);
                }
                for why in lost_fields(mp, true) {
                    misses.add(key.clone(), why, false);
                }
            }
            Becomes::Item => {
                let object = p.object.as_ref().expect("an item has a tag");
                let to = match (level.items)(object) {
                    Ok(k) => k,
                    Err(why) => {
                        misses.add(key, why, true);
                        continue;
                    }
                };
                let slots = match item_slots(mp.modes) {
                    Ok(s) => s,
                    Err(why) => {
                        misses.add(key, why, true);
                        continue;
                    }
                };
                let mut b = Block::zeroed(layout_of(BlockKind::NetgameEquipment).stride as usize);
                let class = equipment_class(object, &to);
                b.bytes[item::CLASS] = class;
                for (k, s) in slots.iter().enumerate() {
                    b.put_u16(item::SLOTS + 2 * k, *s as u16);
                }
                b.put_u16(item::RESPAWN, mp.spawn_time as u16)
                    .put_u16(item::ABANDON, mp.abandon_time as u16);
                put3(&mut b, item::POSITION, stands(class, p.position));
                put3(&mut b, item::ORIENTATION, p.rotation);
                b.tag_ref(item::ITEM, refs.id(&to));
                items.push(b);
                if mp.shape != 0 {
                    misses.add(key.clone(), format!("boundary_shape {}: an item has none in Halo 2", mp.shape), false);
                }
                for why in lost_fields(mp, false) {
                    misses.add(key.clone(), why, false);
                }
            }
            Becomes::Dropped(_) | Becomes::Object | Becomes::SoundScenery => unreachable!("handled above"),
        }
    }

    // The AI characters: named, never placed (see [`CharacterUse`]).
    for c in &src.characters {
        let key = c.object.as_ref().map_or_else(|| none_key("character_palette"), |o| o.key(prefix));
        misses.add(key, character_loss(c, src.squads), true);
    }

    // The flocks and the creatures they release ([`crate::flocks`]); a
    // placed creature is named, never placed (see [`CreatureUse`]).
    let (flock_elements, volume_elements) = flock_blocks(src, level, &mut refs, &mut misses, &none_key);
    if src.creature_placements > 0 {
        misses.add(none_key("creatures"), creature_placements_loss(src.creature_placements), true);
    }

    let starting = starting_equipment(src, level, &mut refs, &mut misses, &none_key);

    let mut skies = Vec::new();
    for (k, sky) in src.skies.iter().enumerate() {
        let Some(o) = sky else {
            misses.add(none_key("skies"), format!("skies element {k} names no sky object"), true);
            continue;
        };
        match (level.skies)(o) {
            Ok(to) => {
                let mut e = Block::zeroed(SKY);
                e.tag_ref(0, refs.id(&to));
                skies.push(e);
            }
            Err(why) if src.sky_attachments.iter().any(|a| {
                a.sky_index == k && src.bound_sky_scenery.contains(&a.scenery_index)
            }) => return Err(invalid(format!("sky {} has bound scenery: {why}", o.path))),
            Err(why) => misses.add(o.key(prefix), format!("the sky: {why}"), true),
        }
    }

    let mut root = fresh_root();
    root.put_u16(SCENARIO_TYPE, 1);
    report.starts = starts.len();
    report.items = items.len();
    report.starting = starting.len();
    report.scenery = scenery.placements.len();
    report.scenery_palette = scenery.palette.len();
    report.machines = machines.placements.len();
    report.machine_palette = machines.palette.len();
    report.controls = controls.placements.len();
    report.control_palette = controls.palette.len();
    report.device_groups = src.device_groups.len();
    report.crates = crates.placements.len();
    report.crate_palette = crates.palette.len();
    report.sound_scenery = sounds.placements.len();
    report.sound_scenery_palette = sounds.palette.len();
    report.skies = skies.len();
    report.flocks = flock_elements.len();
    report.flock_volumes = volume_elements.len();
    put_block(&mut root, SKIES, SKY, skies);
    put_block(&mut root, flocks::TRIGGER_VOLUMES, flocks::TRIGGER_VOLUME, volume_elements);
    put_block(&mut root, flocks::FLOCKS, flocks::FLOCK, flock_elements);
    for (placed, kind) in [
        (scenery, BlockKind::Scenery),
        (machines, BlockKind::Machines),
        (crates, BlockKind::Crates),
        (sounds, BlockKind::SoundScenery),
    ] {
        let l = layout_of(kind);
        let pal = l.palette.as_ref().expect("an object block has a palette");
        let palette = placed
            .palette
            .iter()
            .map(|id| {
                let mut e = Block::zeroed(pal.stride as usize);
                e.tag_ref(0, *id);
                e
            })
            .collect();
        put_block(&mut root, pal.offset, pal.stride as usize, palette);
        put_block(&mut root, l.offset, l.stride as usize, placed.placements);
    }
    let palette = controls
        .palette
        .iter()
        .map(|id| {
            let mut e = Block::zeroed(CONTROL_PALETTE_STRIDE);
            e.tag_ref(0, *id);
            e
        })
        .collect();
    put_block(&mut root, CONTROL_PALETTE, CONTROL_PALETTE_STRIDE, palette);
    put_block(&mut root, CONTROLS, CONTROL_PLACEMENT, controls.placements);
    put_block(&mut root, DEVICE_GROUPS, DEVICE_GROUP, device_group_blocks(&src.device_groups));
    for (kind, list) in [
        (BlockKind::StartingLocations, starts),
        (BlockKind::NetgameFlags, flags),
        (BlockKind::NetgameEquipment, items),
        (BlockKind::StartingEquipment, starting),
    ] {
        let l = layout_of(kind);
        put_block(&mut root, l.offset, l.stride as usize, list);
    }

    write_world(&mut root, &mut refs, &src.path, level.bsps, level.fog.as_ref())?;
    report.unmapped = misses.into_vec();
    Ok(Converted {
        key: level.key.clone(),
        root,
        refs,
        report,
    })
}

/// Descriptors, cluster data, ambient palettes and atmosphere shared by both modes.
fn write_world(root: &mut Block, refs: &mut Refs, path: &str, bsps: &[BspRef], authored: Option<&Fog>) -> Result<()> {
    if bsps.is_empty() {
        return Err(invalid(format!("{}: the scenario names no structure BSP", path)));
    }
    let mut desc = Vec::new();
    for (k, b) in bsps.iter().enumerate() {
        let mut e = Block::zeroed(BSP);
        for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
            e.fixup(at, FixupKind::Bsp { section: k, field });
        }
        e.tag_ref(0x10, refs.id(&b.sbsp)).tag_ref(0x18, refs.id(&b.ltmp));
        desc.push(e);
    }
    put_block(root, BSPS, BSP, desc);
    put_block(root, CLUSTER_DATA, CLUSTER_DATUM, bsps.iter().map(cluster_datum).collect());
    // The ambient sound palettes (`+0x250`, `+0x258`): the first BSP's,
    // which the structure holds too. Halo 2 has one pair per scenario.
    let first = &bsps[0].acoustics;
    for (k, b) in bsps.iter().enumerate().skip(1) {
        if b.acoustics.backgrounds != first.backgrounds || b.acoustics.environments != first.environments {
            return Err(invalid(format!(
                "{}: structure BSP {k}'s acoustics palette is not the first's; Halo 2 has one per scenario",
                path
            )));
        }
    }
    let [bg, env] = first.palettes(|k| refs.id(k));
    for (at, p) in [(BACKGROUND_SOUNDS, bg), (SOUND_ENVIRONMENTS, env)] {
        if let Some((n, block)) = p {
            root.block(at, n, block);
        }
    }
    let points = bsps
        .iter()
        .map(|_| {
            let mut e = Block::zeroed(BSP_POINT);
            e.put_u32(0, u32::from_be_bytes(*b"sbsp")).put_u32(4, u32::MAX);
            e
        })
        .collect();
    put_block(root, BSP_POINTS, BSP_POINT, points);

    let stem = path.rsplit('\\').next().unwrap_or(path).to_ascii_lowercase();
    let fog = authored.map(|f| {
        let mut fog = Block::new(h1_assets::sky::atmosphere::element(f));
        fog.string_id(h1_assets::sky::atmosphere::layout::NAME as u32, &format!("{stem}_authored_fog"));
        fog
    });
    // A level without authored fog whose camera atmosphere has more than
    // one setting: the clusters name their slot (`+0x6f`), and each slot is
    // an element that draws no Halo 2 fog, marked by its fade distance
    // ([`h3_tags::shader::CAMERA_ELEMENT_FADE`]) so the game draws the
    // level under Halo 3's atmosphere. Halo 2 indexes the block unchecked.
    let slots = if authored.is_none() { bsps.iter().map(|b| b.camera_slots).max().unwrap_or(0) } else { 0 };
    let camera: Vec<Block> = (0..slots)
        .map(|k| {
            let mut e = h1_assets::sky::atmosphere::element(&Fog { color: [0.0; 3], max_density: 0.0, start_distance: 0.0, opaque_distance: 0.0 });
            let at = h1_assets::sky::atmosphere::layout::FADE_DISTANCE;
            e[at..at + 4].copy_from_slice(&h3_tags::shader::CAMERA_ELEMENT_FADE.to_le_bytes());
            let mut e = Block::new(e);
            e.string_id(h1_assets::sky::atmosphere::layout::NAME as u32, &format!("{stem}_camera_atmosphere_{k}"));
            e
        })
        .collect();
    let fog: Vec<Block> = fog.into_iter().chain(camera).collect();
    put_block(root, ATMOSPHERE, h1_assets::sky::atmosphere::LEN, fog);

    Ok(())
}

#[cfg(test)]
#[path = "scenario_tests.rs"]
mod tests;
