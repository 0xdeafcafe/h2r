//! A fresh campaign scenario ([`fresh_root`]) with Halo 1's own fields.
//!
//! | Field | Stride | Written |
//! |---|---|---|
//! | `+0x08` skies | 8 | Halo 1's skies, converted (`h1sky`) |
//! | `+0x340` atmosphere | `0xf4` | Halo 1's indoor fog, the first sky's fog B, when it has one ([`indoor_fog`]; `h1_assets::sky::atmosphere`); the skyless clusters name it |
//! | `+0x48` object names | `0x24` | Halo 1's names; each placement index mapped to the converted placement, or -1 |
//! | `+0x50`..`+0x330` object placements and palettes | per type (`tags::object::OBJECT_TYPES`) | emptied; weapons, equipment, vehicles, scenery and bipeds from Halo 1's |
//! | `+0xf8` player starting profiles | `0x44` | Halo 1's, weapons the converted tags ([`crate::profiles`]) |
//! | `+0x100` player starting locations | `0x34` | Halo 1's positions and facing, with the crashed pod starts at the hatch |
//! | `+0x108` trigger volumes | `0x44` | Halo 1's |
//! | `+0x130` BSP switch trigger volumes | `0xe` | Halo 1's (`h1::BSP_SWITCHES`), on its volumes and BSPs |
//! | AI fields (`crate::ai::convert::ScenarioBlocks`) | | Halo 1's AI, or empty |
//! | script fields (`crate::scripts::compile::field`) | | Halo 1's scripts, or empty |
//! | `+0x210` BSP descriptors | `0x44` | one per Halo 1 BSP, in Halo 1's order: its region (`FixupKind::Bsp`), `sbsp` and `ltmp` |
//! | `+0x250`, `+0x258` background sounds, sound environments | `0x64`, `0x48` | Halo 1's (`h1_convert::ambience`), the palettes the clusters name |
//! | `+0x290` cluster data | `0x34` | one per BSP: per cluster its background sound and sound environment (as the structure's cluster names them), its centroid; the BSP's checksum |
//! | `+0x388` per-BSP points | `0x10` | one per BSP, no points |

mod ai_weapons;

use tags::bytes::i16_at;
use std::collections::HashMap;

use h1_map::H1Map;
use map::build::{Block, BspField, FixupKind, TagPayload, TagSet};
use map::{FourCC, TagId};

use crate::{Options, Report, Result, invalid};

/// `scnr` root size (`tags/src/schema/layouts.txt`).
pub const ROOT: usize = 0x3e0;
/// Skies: 8-byte `sky ` references.
pub const SKIES: u32 = 0x08;
/// Object names (`scenario_edit::layout::OBJECT_NAMES`).
pub const OBJECT_NAMES: u32 = 0x48;
pub const OBJECT_NAME: usize = 0x24;
/// Player starting locations.
pub const STARTING_LOCATIONS: u32 = 0x100;
pub const STARTING_LOCATION: usize = 0x34;
/// Trigger volumes (`h1_convert::convert::TRIGGER_VOLUMES`).
pub const TRIGGER_VOLUMES: u32 = 0x108;
pub const TRIGGER_VOLUME: usize = 0x44;
/// BSP descriptors.
pub const BSPS: u32 = 0x210;
pub const BSP: usize = 0x44;
/// BSP switch trigger volumes: `i16` trigger volume, source BSP,
/// destination BSP, then four shorts retail mostly leaves -1
/// (`h2_bsp_switch_volumes`).
pub const BSP_SWITCHES: u32 = 0x130;
pub const BSP_SWITCH: usize = 0xe;
/// Cluster data, one element per BSP (every retail map has one per BSP):
/// an `sbsp` reference left null, per-cluster blocks of background sound
/// (`+0x08`), sound environment (`+0x10`), centroid (`+0x1c`, a point)
/// and two more indices (`+0x24`, `+0x2c`), each `0xffff` for none, and
/// the BSP's checksum at `+0x18` (`sbsp+0x08`).
pub const CLUSTER_DATA: u32 = 0x290;
pub const CLUSTER_DATUM: usize = 0x34;
/// Background sound and sound environment palettes
/// (`h1_convert::ambience`).
pub const BACKGROUND_SOUNDS: u32 = h1_convert::ambience::BACKGROUND_SOUNDS as u32;
pub const SOUND_ENVIRONMENTS: u32 = h1_convert::ambience::SOUND_ENVIRONMENTS as u32;
/// One element per BSP too: a null `sbsp` reference and a block of
/// points (`0xc`), often empty.
pub const BSP_POINTS: u32 = 0x388;
pub const BSP_POINT: usize = 0x10;

/// One converted BSP, as the scenario refers to it.
#[derive(Debug, Clone)]
pub struct BspSlot {
    /// Index into `TagSet::bsps`.
    pub section: usize,
    pub sbsp: TagId,
    pub ltmp: TagId,
    /// `sbsp+0x08`.
    pub checksum: u32,
    /// One per cluster.
    pub centroids: Vec<[f32; 3]>,
    /// Per cluster: background sound and sound environment (-1 none).
    pub sounds: Vec<[i16; 2]>,
}

/// The `+0x290` element of `b`.
fn cluster_datum(b: &BspSlot) -> Block {
    let n = b.centroids.len();
    let sound = |which: usize| {
        let mut c = Block::zeroed(4 * n);
        for k in 0..n {
            let v = b.sounds.get(k).map_or(-1, |s| s[which]);
            c.put_u16(4 * k, v as u16);
        }
        c
    };
    let none = || {
        let mut c = Block::zeroed(4 * n);
        for k in 0..n {
            c.put_u16(4 * k, 0xffff);
        }
        c
    };
    let mut e = Block::zeroed(CLUSTER_DATUM);
    e.put_u32(0, u32::from_be_bytes(*b"sbsp"))
        .put_u32(4, u32::MAX);
    let mut centroids = Block::zeroed(0xc * n);
    for (k, p) in b.centroids.iter().enumerate() {
        for (j, v) in p.iter().enumerate() {
            centroids.put_f32(0xc * k + 4 * j, *v);
        }
    }
    e.block(0x08, n as u32, sound(0))
        .block(0x10, n as u32, sound(1))
        .put_u32(0x18, b.checksum)
        .block(0x1c, n as u32, centroids)
        .block(0x24, n as u32, none())
        .block(0x2c, n as u32, none());
    e
}

/// Squad records reserved in the native campaign game-state allocation.
pub const MAX_SQUADS: usize = engine::campaign_squad_pool::LIMIT;
/// Squad groups the engine holds: the array at `0x002009ad` (`mov
/// ebx,64h`, `0x38` per datum), one datum per `+0x158` element. **E**.
pub const MAX_SQUAD_GROUPS: usize = 0x64;

/// Script tables: string data, scripts, globals, references, nodes.
pub const SCRIPT_FIELDS: [u32; 5] = [0x1b0, 0x1b8, 0x1c0, 0x1c8, 0x238];
// Every node the compiler may write has a bit in the runtime's syntax
// bitmap (engine::hs_syntax).
const _: () = assert!(crate::scripts::compile::MAX_NODES as u32 <= engine::hs_syntax::CAPACITY);
/// Palette element (`scenario_edit::layout`): a tag reference first.
pub const PALETTE: usize = 0x28;

/// Halo 1 scenario blocks read here (offset of the 12-byte block field,
/// element size). **S** (the editing kits' scenario layout), checked on
/// a30 by `a30_converts_onto_its_base` (V): every placement's palette
/// index is in range and the strides tile each block.
pub mod h1 {
    /// Object names: 32-byte name, `i16` object type, `i16` placement.
    pub const OBJECT_NAMES: (usize, usize) = (0x204, 0x24);
    /// Placement flags (`u16` at `+4` of every placement kind): bit 0, the
    /// object is not placed when the level loads, only when a script
    /// creates it. **V** (`h1_placement_flags`): set on a10's 67 cutscene
    /// bipeds (the x10 crew in space, Keyes, the hangar marines) and on
    /// none of its 41 fighting or set-dressing ones.
    pub const NOT_AUTOMATIC: u16 = 1;
    pub const BIPEDS: (usize, usize) = (0x228, 0x78);
    pub const BIPED_PALETTE: (usize, usize) = (0x234, 0x30);
    /// Placed biped vitality and unit flags. Bit 0 marks a corpse even
    /// when a script creates the biped later (a30's dead_marine_1..3).
    pub const BIPED_VITALITY: usize = 0x48;
    pub const BIPED_FLAGS: usize = 0x4c;
    pub const VEHICLES: (usize, usize) = (0x240, 0x78);
    pub const VEHICLE_PALETTE: (usize, usize) = (0x24c, 0x30);
    pub const EQUIPMENT: (usize, usize) = (0x258, 0x28);
    pub const EQUIPMENT_PALETTE: (usize, usize) = (0x264, 0x30);
    pub const WEAPONS: (usize, usize) = (0x270, 0x5c);
    pub const WEAPON_PALETTE: (usize, usize) = (0x27c, 0x30);
    pub const SCENERY: (usize, usize) = (0x210, 0x48);
    pub const SCENERY_PALETTE: (usize, usize) = (0x21c, 0x30);
    /// Devices. **V** (`every_device_placement_lands`): on all ten levels
    /// each block's elements tile it with these strides, every palette
    /// index is in range, and every power and position group is -1 or a
    /// device group.
    pub const MACHINES: (usize, usize) = (0x294, 0x40);
    pub const MACHINE_PALETTE: (usize, usize) = (0x2a0, 0x30);
    pub const CONTROLS: (usize, usize) = (0x2ac, 0x40);
    pub const CONTROL_PALETTE: (usize, usize) = (0x2b8, 0x30);
    pub const LIGHT_FIXTURES: (usize, usize) = h1_convert::fixture::PLACEMENTS;
    pub const LIGHT_FIXTURE_PALETTE: (usize, usize) = h1_convert::fixture::PALETTE;
    /// A device placement after the object fields: `i16` power group and
    /// position group (indices into the device groups, -1 none), `u32`
    /// device flags, then for machines and controls their own `u32` flags.
    /// Halo 2 has the same fields in the same order ([`H2_DEVICE_FIELDS`]).
    pub const DEVICE_POWER_GROUP: usize = 0x28;
    pub const DEVICE_POSITION_GROUP: usize = 0x2a;
    pub const DEVICE_FLAGS: usize = 0x2c;
    pub const DEVICE_OWN_FLAGS: usize = 0x30;
    /// BSP switch trigger volumes: `i16` trigger volume, source BSP,
    /// destination BSP, one more. **S** (`h1_bsp_switch_volumes`): on all
    /// ten levels the only root block whose elements read so, between
    /// BSPs adjacent in the level.
    pub const BSP_SWITCHES: (usize, usize) = (0x39c, 8);
}

/// The high word of the unique IDs given to converted placements
/// (`+0x28`: retail values are a per-level high word and a running low
/// word, V on the Halo 2 disc's campaign weapons).
pub const UNIQUE_ID_HIGH: u32 = 0x4831;

/// What the scenario layers wrote.
#[derive(Debug, Default, Clone)]
pub struct ScenarioReport {
    /// BSP descriptors written (Halo 1's BSP count).
    pub bsps: usize,
    /// Halo 1's BSP switch trigger volumes written.
    pub bsp_switches: usize,
    /// Skies converted (Halo 1 tag names).
    pub skies: Vec<String>,
    /// Player starting locations written.
    pub starts: usize,
    /// Per placed kind: (kind, placed, Halo 1 placements, palette entries
    /// converted, palette entries).
    pub placements: Vec<(&'static str, usize, usize, usize, usize)>,
    /// Object tags added by `h1_objects` (models, collisions, animations,
    /// projectiles included).
    pub object_tags: usize,
    /// Sounds and looping sounds the objects' effects and attachments play
    /// (`h1_objects::convert::Tree::install_audio`), installed with the
    /// gestalt, and their sample bytes.
    pub object_sounds: usize,
    pub object_loops: usize,
    pub object_sound_bytes: u64,
    /// Of those, the sample bytes of the sounds only the rebuilt bipeds'
    /// dialogue plays.
    pub dialogue_bytes: u64,
    /// The converted player biped the campaign sandbox selects.
    pub player_biped: Option<String>,
    /// HUD pairs `boot::hud` switches between (owner, Halo 1 HUD, Halo 2
    /// HUD; docs/games/h1-runtime/hud.md), as this set's datums.
    pub hud_swaps: Vec<[TagId; 3]>,
    /// Where the player's Halo 1 HUD centres the motion sensor's blips
    /// (`h1_objects::h1hud::sensor_centre`), for `boot::hud_swap`.
    pub hud_sensor: Option<[i16; 2]>,
    /// The scenario's largest root fields, as (offset, bytes of the
    /// field's tree).
    pub fields: Vec<(u32, u64)>,
    /// Object names written.
    pub names: usize,
    /// Simulation table entries (fresh levels).
    pub simulation: usize,
    /// Halo 1 player starting profiles written.
    pub profiles: usize,
    /// Grenade types converted from the source globals.
    pub grenades: usize,
    /// AI: squads, zones, characters (and substitutions made).
    pub ai: Option<AiReport>,
    /// Scripts: scripts, globals, nodes, hooks resolved and left.
    pub scripts: Option<ScriptReport>,
}

#[derive(Debug, Default, Clone)]
pub struct AiReport {
    pub squad_groups: usize,
    pub squads: usize,
    pub zones: usize,
    pub orders: usize,
    pub characters: Vec<(String, String)>,
    pub notes: usize,
}

#[derive(Debug, Default, Clone)]
pub struct ScriptReport {
    pub scripts: usize,
    pub globals: usize,
    pub nodes: usize,
    pub hooks: usize,
    /// Hooks left `none`, by Halo 2 type name.
    pub unresolved: Vec<(String, usize)>,
    /// Hooks the level data, seat table and tag-name lookups resolve (the
    /// rest of `hooks` minus `unresolved` came from the other targets).
    pub resolved_by_level: usize,
    /// A few unresolved tokens per type.
    pub samples: Vec<(String, String)>,
    /// Distinct source sounds installed for the scripts.
    pub sounds: usize,
    pub missing_calls: usize,
    /// Halo 2 builtin indices the compiled scripts call, with their call
    /// counts: what the runtime must have a body for.
    pub builtin_calls: std::collections::BTreeMap<u16, usize>,
    /// Missing builtin calls and external globals, with their authored definition.
    pub missing_builtins: Vec<crate::scripts::compile::Unresolved>,
    pub missing_globals: Vec<crate::scripts::compile::Unresolved>,
    /// Stores into engine globals Halo 2 lacks, dropped.
    pub dropped_stores: Vec<crate::scripts::compile::Unresolved>,
    /// Calls stubbed because a cutscene flag, camera point, title or device
    /// group they name does not resolve (`crate::scripts::compile::INDEXED`).
    pub unindexed: Vec<String>,
    pub references: usize,
    pub references_resolved: usize,
    /// Squad groups the startup script places (Halo 1's initially created
    /// encounters).
    pub initial: Vec<String>,
    /// Animation graphs the cutscenes name (crate::cutscenes).
    pub graphs: crate::cutscenes::Graphs,
    /// Recorded animations written (Halo 2 `scnr +0x110`), and their event
    /// streams' bytes.
    pub recordings: usize,
    pub recording_bytes: usize,
    /// The streams' rewrite for Halo 2's player.
    pub recordings_rewritten: crate::recordings::Report,
}

impl std::fmt::Display for ScenarioReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "  BSPs: {}, BSP switch volumes: {}",
            self.bsps, self.bsp_switches
        )?;
        writeln!(f, "  skies: {:?}", self.skies)?;
        writeln!(f, "  player starts: {}", self.starts)?;
        for (k, placed, of, pal, pals) in &self.placements {
            writeln!(
                f,
                "  {k}: {placed} of {of} placed, {pal} of {pals} palette entries converted"
            )?;
        }
        writeln!(
            f,
            "  object tags added: {}, player biped: {:?}, names: {}",
            self.object_tags, self.player_biped, self.names
        )?;
        writeln!(
            f,
            "  object sounds: {}, looping sounds: {} ({:#x} sample bytes, {:#x} of dialogue)",
            self.object_sounds, self.object_loops, self.object_sound_bytes, self.dialogue_bytes
        )?;
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|(at, n)| format!("{at:#x} {n:#x}"))
            .collect();
        writeln!(f, "  scenario's largest fields: {}", fields.join(", "))?;
        if let Some(a) = &self.ai {
            writeln!(
                f,
                "  ai: {} squad groups, {} squads, {} zones, {} orders, {} notes",
                a.squad_groups, a.squads, a.zones, a.orders, a.notes
            )?;
            for (h1, h2) in &a.characters {
                writeln!(f, "    character {h1} -> {h2}")?;
            }
        }
        if let Some(s) = &self.scripts {
            writeln!(
                f,
                "  scripts: {} scripts, {} globals, {} nodes, {} hooks ({} left none: {:?}; {} by level data, seats and tag names), {} missing calls stubbed, {} of {} references resolved",
                s.scripts,
                s.globals,
                s.nodes,
                s.hooks,
                s.unresolved.iter().map(|u| u.1).sum::<usize>(),
                s.unresolved,
                s.resolved_by_level,
                s.missing_calls,
                s.references_resolved,
                s.references
            )?;
            writeln!(f, "    unresolved samples: {:?}", s.samples)?;
            for (label, uses) in [
                ("builtin", &s.missing_builtins),
                ("global", &s.missing_globals),
                ("global store (dropped)", &s.dropped_stores),
            ] {
                let sites: std::collections::BTreeSet<_> = uses.iter()
                    .map(|u| (u.definition.as_str(), u.name.as_str()))
                    .collect();
                for (script, name) in sites {
                    writeln!(f, "    {script}: missing {label} {name}")?;
                }
            }
            if !s.unindexed.is_empty() {
                writeln!(
                    f,
                    "    {} calls stubbed for an unresolved flag, camera point, title or device group: {:?}",
                    s.unindexed.len(),
                    s.unindexed
                )?;
            }
            writeln!(
                f,
                "    script sounds: {} converted",
                s.sounds
            )?;
            writeln!(
                f,
                "    placed at startup ({INITIAL_SCRIPT}): {:?}",
                s.initial
            )?;
            writeln!(
                f,
                "    recordings: {}, {} timed mode changes, {} weapon controls",
                s.recordings, s.recordings_rewritten.animation_events, s.recordings_rewritten.weapon_flags
            )?;
        }
        Ok(())
    }
}

/// Element bytes of a Halo 1 block, or nothing when the field is empty or
/// outside the tag.
pub(crate) fn h1_block(h1: &H1Map, (at, stride): (usize, usize)) -> Result<Vec<&[u8]>> {
    let scnr = h1.tag_data(h1.scenario())?;
    Ok(h1.tag_space().block_at(scnr, at, stride)?)
}

fn f32s<const N: usize>(b: &[u8], at: usize) -> [f32; N] {
    std::array::from_fn(|i| {
        f32::from_le_bytes(b[at + 4 * i..at + 4 * i + 4].try_into().expect("4"))
    })
}

fn name32(b: &[u8]) -> String {
    let end = b[..32].iter().position(|&c| c == 0).unwrap_or(32);
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// The two a30 starts sit on terrain below the cabin floor. The standing
/// spawn test rejects both. Raising them inside the cabin still leaves a
/// hatch too low for the 0.725 unit tall player. Move the pair down the
/// aisle together, keeping their separation, facing and order.
fn hatch_start(pod: &h1_convert::instances::Placement, start: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = start;
    let [px, py, pz] = pod.position;
    let [fx, fy, _] = pod.basis[0];
    let length = fx.hypot(fy);
    if length < 0.99 || (x - px).hypot(y - py) > 1.0 || (z - pz).abs() > 0.15 {
        return start;
    }
    // The rear lip ends 1.45 units behind the origin. The forward
    // start is 0.90 ahead of it. Leave 0.24 for the standing capsule
    // and follow the slope of the ground down to the mouth.
    let distance = (1.45 + 0.90 + 0.24) / length;
    [x - distance * fx, y - distance * fy, z - 0.08]
}

/// Concatenates fixed-size elements into one block child.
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

/// Replaces the block field `at` of `root` with `elements`.
fn put_block(root: &mut Block, at: u32, stride: usize, elements: Vec<Block>) {
    root.fixups.retain(|f| f.offset != at);
    root.bytes[at as usize..at as usize + 8].fill(0);
    if !elements.is_empty() {
        let n = elements.len() as u32;
        root.block(at, n, array(elements, stride));
    }
}

/// The scenario's atmosphere block (`h1_assets::sky::atmosphere`): one element,
/// Halo 1's indoor fog, or none.
pub const ATMOSPHERE: u32 = h1_assets::sky::atmosphere::SCENARIO_FIELD;
/// The name of that element.
pub const INDOOR_ATMOSPHERE: &str = "h1_indoor";

/// Halo 1's indoor fog: the fog B of the scenario's first sky, which Halo
/// 1 draws in every cluster naming no sky (E `0x000581a0`;
/// `h1_assets::sky::h1::Sky::indoor_fog`). `None` when the level has no sky or its
/// fog B has no density; a sky that does not read is an error naming it.
pub fn indoor_fog(h1: &H1Map) -> Result<Option<h1_assets::sky::h1::Fog>> {
    let Some(first) = h1.multiplayer()?.skies.into_iter().next() else {
        return Ok(None);
    };
    let tag = h1.tag(first.id)?;
    let sky = h1_assets::sky::h1::Sky::from_map(h1, tag).map_err(|e| {
        h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, format!("indoor fog: {e}"))
    })?;
    Ok(sky.indoor_fog())
}

/// Halo 2's device placement fields after the object fields (`+0x34`):
/// the same as Halo 1's at `+0x28` ([`h1::DEVICE_POWER_GROUP`]), 12 bytes
/// on. **V**: every machine placement on 01b, 03a, 05a and 08a and every
/// control placement on 01b holds -1 or an index below the device group
/// count at `+0x34` and `+0x36`, and device flags of 0 to 3 at `+0x38`.
pub const H2_DEVICE_FIELDS: usize = 0x34;

/// A placed kind: Halo 1 placements and palette and object type, Halo 2
/// object type, and whether it is a device.
struct Kind {
    label: &'static str,
    h1: (usize, usize),
    h1_palette: (usize, usize),
    h1_type: i16,
    h2_type: u16,
    device: Device,
}

#[derive(Clone, Copy, PartialEq)]
enum Device {
    No,
    /// Machines and controls: groups, device flags and their own flags.
    WithFlags,
    /// Light fixtures (placed as machines): groups and device flags.
    Fixture,
}

const KINDS: [Kind; 8] = [
    Kind {
        label: "weapons",
        h1: h1::WEAPONS,
        h1_palette: h1::WEAPON_PALETTE,
        h1_type: 2,
        h2_type: 2,
        device: Device::No,
    },
    Kind {
        label: "equipment",
        h1: h1::EQUIPMENT,
        h1_palette: h1::EQUIPMENT_PALETTE,
        h1_type: 3,
        h2_type: 3,
        device: Device::No,
    },
    Kind {
        label: "vehicles",
        h1: h1::VEHICLES,
        h1_palette: h1::VEHICLE_PALETTE,
        h1_type: 1,
        h2_type: 1,
        device: Device::No,
    },
    Kind {
        label: "scenery",
        h1: h1::SCENERY,
        h1_palette: h1::SCENERY_PALETTE,
        h1_type: 6,
        h2_type: 6,
        device: Device::No,
    },
    Kind {
        label: "bipeds",
        h1: h1::BIPEDS,
        h1_palette: h1::BIPED_PALETTE,
        h1_type: 0,
        h2_type: 0,
        device: Device::No,
    },
    Kind {
        label: "machines",
        h1: h1::MACHINES,
        h1_palette: h1::MACHINE_PALETTE,
        h1_type: 7,
        h2_type: 7,
        device: Device::WithFlags,
    },
    Kind {
        label: "controls",
        h1: h1::CONTROLS,
        h1_palette: h1::CONTROL_PALETTE,
        h1_type: 8,
        h2_type: 8,
        device: Device::WithFlags,
    },
    // Halo 2 has no lifi tags: fixtures join the machines (after them, in
    // both the palette and the placements).
    Kind {
        label: "light fixtures",
        h1: h1::LIGHT_FIXTURES,
        h1_palette: h1::LIGHT_FIXTURE_PALETTE,
        h1_type: 9,
        h2_type: 7,
        device: Device::Fixture,
    },
];

/// Source object groups an untyped script definition may name.
const OBJECT_GROUPS: [&[u8; 4]; 13] = [
    b"bipd", b"vehi", b"weap", b"eqip", b"garb", b"proj", b"scen", b"mach", b"ctrl", b"ssce",
    b"bloc", b"crea", b"lifi",
];

/// The Halo 1 player biped the objects layer converts.
pub const PLAYER_BIPED: &str = "characters\\cyborg\\cyborg";

/// The scenario root fields [`write`] replaces (or empties).
pub fn replaced_fields() -> Vec<u32> {
    use crate::ai::h2::layout as ai;
    let mut v = vec![
        SKIES,
        ATMOSPHERE,
        OBJECT_NAMES,
        STARTING_LOCATIONS,
        crate::profiles::H2.0,
        TRIGGER_VOLUMES,
        crate::cutscenes::H2_RECORDINGS,
        BSP_SWITCHES,
        BSPS,
        CLUSTER_DATA,
        BSP_POINTS,
        BACKGROUND_SOUNDS,
        SOUND_ENVIRONMENTS,
    ];
    for t in tags::object::OBJECT_TYPES.iter() {
        if let Some((at, pal, _)) = t.placement {
            v.extend([u32::from(at), u32::from(pal)]);
        }
    }
    v.extend(SCRIPT_FIELDS);
    v.extend(crate::scripts::level::H2_FIELDS);
    for (at, _) in [
        ai::SQUAD_GROUPS,
        ai::SQUADS,
        ai::ZONES,
        ai::CHARACTER_PALETTE,
        ai::SCRIPTING_DATA,
        ai::ORDERS,
    ] {
        v.push(at as u32);
    }
    v
}

/// Null tag references a fresh scenario root holds, as retail writes
/// them: the group, then datum -1. **V** on 05a, 03a and Coagulation.
pub const FRESH_NULL_REFS: [(u32, [u8; 4]); 4] = [
    (0x000, *b"sbsp"),
    (0x1f8, *b"unic"),
    (0x208, *b"hmt "),
    (0x320, *b"sfx+"),
];

/// Empty campaign root. All blocks and scalars start at zero, and every
/// root reference starts null. [`FRESH_NULL_REFS`] keeps the group words
/// expected by the loader. [`write`] populates the level's blocks and
/// the builder fills the simulation table after selecting the tag closure.
/// See docs/games/h1/campaign/campaign-levels.md, "Built from scratch".
pub fn fresh_root() -> Block {
    let mut root = Block::zeroed(ROOT);
    let schema = tags::schema::Schema::builtin();
    for (&at, f) in &schema.groups[&FourCC(*b"scnr")].fields {
        if matches!(f, tags::schema::Field::TagRef) {
            root.put_u32(at as usize, u32::MAX)
                .put_u32(at as usize + 4, u32::MAX);
        }
    }
    for (at, g) in FRESH_NULL_REFS {
        root.put_u32(at as usize, u32::from_be_bytes(g))
            .put_u32(at as usize + 4, u32::MAX);
    }
    root
}

/// Writes the scenario layers into the level's fresh scenario.
/// `bsps[k]` is Halo 1 BSP `k`, converted.
pub fn write(
    h1: &H1Map,
    set: &mut TagSet,
    bsps: &[BspSlot],
    pathfinding: &[tags::pathfinding::PathfindingData],
    structures: &[crate::structure::Prepared],
    sounds: &h1_convert::ambience::Installed,
    base: &h1_objects::base::Base,
    opts: &Options,
    level_text: &h1_assets::text::scenario::LevelText,
    report: &mut Report,
) -> Result<()> {
    let Some(entry) = set.tag_mut(set.scenario) else {
        return Err(invalid("missing campaign scenario"));
    };
    let TagPayload::Built(mut root) = std::mem::replace(&mut entry.payload, TagPayload::Empty) else {
        return Err(invalid("expected a fresh campaign scenario"));
    };
    let rep = &mut report.scenario;
    level_text.write(&mut root);

    // The loader fills these descriptors from the converted BSP sections.
    let mut desc = Vec::new();
    for slot in bsps {
        let mut b = Block::zeroed(BSP);
        for (at, field) in [
            (0, BspField::FileOffset),
            (4, BspField::Size),
            (8, BspField::Address),
        ] {
            b.fixup(
                at,
                FixupKind::Bsp {
                    section: slot.section,
                    field,
                },
            );
        }
        b.tag_ref(0x10, slot.sbsp).tag_ref(0x18, slot.ltmp);
        desc.push(b);
    }
    rep.bsps = bsps.len();
    put_block(
        &mut root,
        CLUSTER_DATA,
        CLUSTER_DATUM,
        bsps.iter().map(cluster_datum).collect(),
    );
    let points = bsps
        .iter()
        .map(|_| {
            let mut e = Block::zeroed(BSP_POINT);
            e.put_u32(0, u32::from_be_bytes(*b"sbsp"))
                .put_u32(4, u32::MAX);
            e
        })
        .collect();
    put_block(&mut root, BSP_POINTS, BSP_POINT, points);
    for (at, stride, entries, entry) in [
        (
            BACKGROUND_SOUNDS,
            h1_convert::ambience::BACKGROUND_SOUND,
            &sounds.backgrounds,
            h1_convert::ambience::background_entry as fn(&str, TagId) -> Vec<u8>,
        ),
        (
            SOUND_ENVIRONMENTS,
            h1_convert::ambience::SOUND_ENVIRONMENT,
            &sounds.environments,
            h1_convert::ambience::environment_entry,
        ),
    ] {
        let elements = entries
            .iter()
            .map(|(n, id)| {
                let mut e = Block::new(entry(n, *id));
                e.tag_ref(0x20, *id);
                e
            })
            .collect();
        put_block(&mut root, at, stride, elements);
    }
    put_block(&mut root, BSPS, BSP, desc);

    // Skies.
    let mp = h1.multiplayer()?;
    let mut skies = Vec::new();
    let sky_templates = h1_convert::sky_shaders::SkyTemplates {
        library: base.model_shader.library.clone(),
    };
    for r in &mp.skies {
        let tag = h1.tag(r.id)?;
        // Each material names a copy of a base sky shader drawing Halo 1's
        // bitmaps (h1_convert::sky_shaders).
        let id = h1_convert::sky::Sky::from_map(h1, tag)?.install(set, &sky_templates)?;
        let mut e = Block::zeroed(8);
        e.tag_ref(0, id);
        skies.push(e);
        rep.skies.push(tag.name.clone());
    }
    put_block(&mut root, SKIES, 8, skies);

    // Halo 1's indoor fog as atmosphere element 0, which the skyless
    // clusters name (`structure::Prepared::atmosphere`).
    let atmosphere = indoor_fog(h1)?
        .map(|f| {
            let mut e = Block::new(h1_assets::sky::atmosphere::element(&f));
            e.string_id(h1_assets::sky::atmosphere::layout::NAME as u32, INDOOR_ATMOSPHERE);
            e
        })
        .into_iter()
        .collect();
    put_block(&mut root, ATMOSPHERE, h1_assets::sky::atmosphere::LEN, atmosphere);

    let h1_names = h1_block(h1, h1::OBJECT_NAMES)?;
    let wreck = h1_names
        .iter()
        .find(|row| i16_at(row, 0x20) == 6 && name32(row) == "pod_of_death");
    let cabin = if let Some(row) = wreck {
        let props = h1_block(h1, h1::SCENERY)?;
        let origin = props.get(i16_at(row, 0x22) as usize).map(|row| f32s::<3>(row, 8));
        structures
            .iter()
            .flat_map(|bsp| &bsp.instances.placements)
            .find(|p| p.collidable && Some(p.position) == origin)
    } else {
        None
    };
    let mut points: Vec<([f32; 3], f32)> = mp
        .starting_locations
        .iter()
        .map(|s| (cabin.map_or(s.position, |pod| hatch_start(pod, s.position)), s.facing))
        .collect();
    if points.is_empty() {
        return Err(invalid("the Halo 1 level has no player starting location"));
    }
    // Co-op seats each need a start (docs/live/coop/live-coop.md, "Halo 1").
    if points.len() < MIN_STARTS {
        let ground = start_ground(points[0].0, structures.iter().map(|s| &s.collision))
            .ok_or_else(|| invalid("no collision BSP contains the Halo 1 co-op start at eye height"))?;
        let missing = pad_start_points(&mut points, MIN_STARTS, &ground);
        if missing > 0 {
            return Err(invalid(format!(
                "the Halo 1 level has no walkable floor near its start for {missing} co-op start(s)"
            )));
        }
    }
    let starts: Vec<Block> = points
        .iter()
        .map(|(position, facing)| {
            let mut b = Block::zeroed(STARTING_LOCATION);
            for (k, v) in position.iter().enumerate() {
                b.put_f32(4 * k, *v);
            }
            b.put_f32(0xc, *facing);
            b
        })
        .collect();
    rep.starts = starts.len();
    put_block(&mut root, STARTING_LOCATIONS, STARTING_LOCATION, starts);

    // Start every placement block empty before installing Halo 1 objects.
    for t in tags::object::OBJECT_TYPES.iter() {
        if let Some((at, _, _)) = t.placement {
            put_block(&mut root, u32::from(at), 0, Vec::new());
        }
    }
    let ai_src = crate::ai::h1::H1Ai::read(h1).map_err(|e| invalid(format!("ai: {e}")))?;
    let mut weapon_palette = Vec::new();
    let mut kit = crate::roster::Loadout::default();
    let source_tables = (opts.ai || opts.scripts.is_some())
        .then(|| crate::scripts::Tables::read(h1))
        .transpose()
        .map_err(|e| invalid(format!("AI script references: {e}")))?;
    let script_tags = source_tables.as_ref().filter(|_| opts.scripts.is_some());
    let placed = if opts.objects {
        // Device groups are written with the scripts' level data;
        // without them a placement's group index would dangle.
        let groups = opts.scripts.is_some();
        h1_map::phase::time("objects", || {
            place_objects(
                h1,
                structures,
                set,
                base,
                &mut root,
                rep,
                &mut report.dropped,
                groups,
                opts.devices,
                opts.ai.then_some(&ai_src),
                script_tags,
                &mut kit,
                &mut weapon_palette,
            )
        })?
    } else if opts.ai {
        let mut conv = h1_objects::convert::Converter::new(h1, base);
        let roster = crate::roster::prepare(h1, &ai_src, &mut conv, script_tags)?;
        let ids = conv
            .tree
            .install(set)
            .map_err(|e| invalid(format!("AI objects: {e}")))?;
        kit = crate::roster::install(set, &ids, roster)?;
        HashMap::new()
    } else {
        HashMap::new()
    };
    level_text.write_control_prompts(
        set,
        placed
            .iter()
            .filter_map(|(&(kind, from), &(_, to))| (kind == 8).then_some((from, to))),
    );
    let names: Vec<Block> = h1_names
        .iter()
        .map(|e| {
            let mut b = Block::zeroed(OBJECT_NAME);
            b.bytes[..32].copy_from_slice(&e[..32]);
            b.bytes[31] = 0;
            let ty = i16_at(e, 0x20);
            let at = i16_at(e, 0x22);
            // A converted prop or device can change its object kind.
            let (ty, to) = placed.get(&(ty, at)).copied().unwrap_or((ty, -1));
            b.put_u16(0x20, ty as u16);
            b.put_u16(0x22, to as u16);
            b
        })
        .collect();
    rep.names = names.len();
    let names_placed: Vec<bool> = names.iter().map(|b| i16_at(&b.bytes, 0x22) >= 0).collect();
    put_block(&mut root, OBJECT_NAMES, OBJECT_NAME, names);

    // Halo 1 trigger volumes in source order.
    let mut volumes: Vec<Block> = Vec::new();
    let h1_volumes = crate::scenario::trigger_volumes(h1)?;
    for v in &h1_volumes {
        let mut b = Block::zeroed(TRIGGER_VOLUME);
        b.string_id(0, &v.name);
        b.put_u16(4, 0xffff);
        b.put_u32(8, 0);
        for (k, x) in v
            .forward
            .iter()
            .chain(&v.up)
            .chain(&v.position)
            .chain(&v.extents)
            .enumerate()
        {
            b.put_f32(0xc + 4 * k, *x);
        }
        b.put_u16(0x40, 0xffff);
        volumes.push(b);
    }
    put_block(&mut root, TRIGGER_VOLUMES, TRIGGER_VOLUME, volumes);

    // BSP switch trigger volumes: Halo 1's, on its volumes and BSPs (same
    // indices).
    let switches: Vec<Block> = h1_block(h1, h1::BSP_SWITCHES)?
        .iter()
        .map(|e| {
            let mut b = Block::zeroed(BSP_SWITCH);
            b.put_u16(0, i16_at(e, 0) as u16);
            b.put_u16(2, i16_at(e, 2) as u16);
            b.put_u16(4, i16_at(e, 4) as u16);
            for at in [6, 8, 0xa, 0xc] {
                b.put_u16(at, 0xffff);
            }
            b
        })
        .collect();
    rep.bsp_switches = switches.len();
    put_block(&mut root, BSP_SWITCHES, BSP_SWITCH, switches);

    // AI.
    let mut retained = ai_src.clone();
    let mut ai_options = crate::ai::convert::Options::default();
    let mut requests = Vec::new();
    let mut selection = None;
    let mut unscripted_indices = None;
    let mut generated_starts = std::collections::HashSet::new();
    if let Some(tables) = source_tables.as_ref().filter(|_| opts.ai) {
        if let Some(scripts) = opts.scripts {
            ai_options.first_command_script = Some(u16::try_from(tables.scripts.len()).map_err(|_| invalid("too many scripts"))?);
            requests = crate::scripts::aicontrol::requests(tables, &scripts.catalog);
        }
        let subjects = opts.scripts.map(|scripts| {
            crate::scripts::aicontrol::retained_subjects(tables, &scripts.catalog)
        });
        let roster = crate::squad_roster::prepare(
            &mut retained, tables, &requests, &mut ai_options,
            subjects.as_ref().and_then(|s| s.follow_encounters.as_ref()),
            opts.scripts.is_some(),
        )?;
        if opts.scripts.is_none() {
            let live = |ai: &crate::ai::h1::H1Ai| {
                ai.encounters.iter().flat_map(|e| &e.squads)
                    .filter(|q| !q.starting_locations.is_empty())
                    .count()
            };
            let left = live(&ai_src).saturating_sub(live(&retained));
            if left > 0 {
                report.dropped.push(format!(
                    "ai: {left} squads only the scripts create, left out (converted without scripts)"
                ));
            }
        }
        if let Some(subjects) = subjects {
            let groups = retained.encounters.len() + ai_options.platoon_groups.len();
            let selected = crate::ai_control_roster::prepare(
                &ai_src,
                &mut retained,
                &roster,
                &subjects,
                &requests,
                groups,
            )?;
            generated_starts = selected.generated_starts.iter().copied().collect();
            selection = Some((selected, subjects));
        } else {
            unscripted_indices = Some(roster.indices);
            generated_starts = roster.generated;
        }
    }
    let weapons = if opts.ai {
        let tags: Vec<_> = ai_src
            .actor_palette
            .iter()
            .map(|v| v.as_ref().and_then(|v| kit.weapon(&v.name)).flatten())
            .collect();
        Some(ai_weapons::install(&mut root, weapon_palette, &tags)?)
    } else {
        None
    };
    let mut plan = h1_map::phase::time("ai", || {
        crate::ai::convert::convert_for_map(&retained, &ai_options, pathfinding, weapons.as_deref())
    })
    .map_err(|e| invalid(format!("{} AI: {e}", h1.header().name)))?;
    let mut ai_control = if let Some((retained, _)) = &selection {
        crate::ai::control::prepare_with_indices(
            &ai_src, &mut plan, &ai_options, &requests, retained.squad_indices.clone(),
        )
    } else if let Some(indices) = unscripted_indices {
        crate::ai::control::prepare_with_indices(&ai_src, &mut plan, &ai_options, &requests, indices)
    } else {
        crate::ai::control::prepare(&ai_src, &mut plan, &ai_options, &requests)
    }
    .map_err(|e| invalid(format!("{} AI roster: {e}", h1.header().name)))?;
    if opts.ai && opts.scripts.is_some() {
        ai_control.bind_script_indices(&plan);
    }
    if let Some((retained, subjects)) = &selection {
        crate::ai::control::install_teleport_starts(
            &ai_src, &mut ai_control, subjects.teleport_subjects.as_ref(),
        );
        crate::ai::control::install_automatic_destinations(
            &ai_src, &mut plan, &ai_options, &mut ai_control,
            &retained.overflow_hosts, subjects.follow_encounters.as_ref(),
        ).map_err(|error| invalid(format!("AI migration orders: {error}")))?;
    }
    if opts.scripts.is_some_and(|scripts| {
        scripts.target.builtins.get("ai_magically_see_players")
            .is_some_and(|builtin| builtin.index == h1_tags::ai_slots::CONTROL)
    }) {
        for &squad in ai_control.combat_timers.keys() {
            plan.ai.squads[usize::from(squad)].delay = 0.0;
        }
    }
    if opts.ai {
        for (i, bsp) in structures.iter().enumerate() {
            let floors = crate::ai::floors::Floors::new(&bsp.pathfinding);
            for &index in &generated_starts {
                let squad = &mut plan.ai.squads[index];
                let zone = &plan.ai.zones[squad.initial_zone as usize];
                let encounter = &ai_src.encounters[squad.initial_zone as usize];
                if zone.manual_bsp as usize == i && encounter.flags & 0x20 == 0 {
                    for start in &mut squad.starting_locations {
                        start.position = floors.ground_point(start.position).ok_or_else(|| {
                            invalid(format!("no ground sector for {}", squad.name))
                        })?;
                    }
                }
            }
            for (zone, enc) in plan.ai.zones.iter_mut().zip(&ai_src.encounters) {
                if zone.manual_bsp as usize == i && enc.flags & 0x20 == 0 {
                    floors
                        .bind(zone, |p| {
                            let leaf = h1_convert::query::leaf_at(&bsp.collision, p)?;
                            i16::try_from(*bsp.sound_leaves.get(leaf)?).ok()
                        })
                        .map_err(|e| invalid(format!("ai: {e}")))?;
                }
            }
        }
    }
    if opts.ai
        && !engine::campaign_squad_pool::holds(plan.ai.squads.len(), plan.ai.squad_groups.len())
    {
        return Err(invalid(format!(
            "ai: {} squads and {} squad groups, the native campaign squad and group pools cannot hold them",
            plan.ai.squads.len(),
            plan.ai.squad_groups.len()
        )));
    }
    if opts.ai && opts.scripts.is_some()
        && source_tables.as_ref().is_some_and(|t| !t.commands.timing.is_empty())
    {
        let squads = retained.encounters.iter().flat_map(|e| &e.squads);
        for (src, dst) in squads.zip(&mut plan.ai.squads) {
            let locations = src.starting_locations.iter().zip(&mut dst.starting_locations);
            for (i, (source, target)) in locations.enumerate() {
                let variant = if source.actor >= 0 { source.actor } else { src.actor };
                if variant >= 0 {
                    target.name = set.intern(&crate::scripts::commands::placement_name(variant, i))?;
                }
            }
        }
    }
    let (characters, chars) = crate::ai_control_characters::resolve(
        h1, set, &plan, &mut ai_control, opts.ai, opts.ai && opts.scripts.is_some(),
    )?;
    let mut characters = characters.into_iter();
    let blocks = plan
        .blocks_with_characters(|_| characters.next())
        .map_err(|e| invalid(format!("ai: {e}")))?;
    if opts.ai {
        blocks
            .apply(&mut root)
            .map_err(|e| invalid(format!("ai: {e}")))?;
        rep.ai = Some(AiReport {
            squad_groups: plan.ai.squad_groups.len(),
            squads: plan.ai.squads.len(),
            zones: plan.ai.zones.len(),
            orders: plan.orders().count(),
            characters: chars,
            notes: plan.notes.len(),
        });
    } else {
        for (at, count, data) in blocks.fields {
            put_block(&mut root, at, 0, Vec::new());
            if opts.scripts.is_some() && at as usize == crate::ai::h2::layout::SCRIPTING_DATA.0 && count > 0 {
                root.block(at, count, data);
            }
        }
    }

    // Recordings also drive gameplay outside cinematics.
    let command_recording = opts.scripts.is_some() && ai_src.command_lists.iter()
        .any(|list| list.atoms.iter().any(|atom| atom.kind == 14));
    let mut recordings = if opts.cutscene_data || command_recording {
        crate::cutscenes::read_recordings(h1)?
    } else {
        Vec::new()
    };
    let rewritten = crate::recordings::for_halo2(&mut recordings)?;
    put_block(
        &mut root,
        crate::cutscenes::H2_RECORDINGS,
        crate::cutscenes::H2_RECORDING_LEN,
        crate::cutscenes::recordings_block(&recordings)?,
    );

    // Scripts.
    match opts.scripts {
        Some(s) => {
            let names: Vec<String> = h1_names.iter().map(|e| name32(e)).collect();
            let volume_names: Vec<&str> = h1_volumes.iter().map(|v| v.name.as_str()).collect();
            let (squads, groups): (&[String], &[String]) = if opts.ai {
                (&plan.squad_names, &plan.group_names)
            } else {
                (&[], &[])
            };
            // Encounters Halo 1 creates at load (encounter flag bit 0, "not
            // initially created", clear): their squad groups, placed by a
            // startup script.
            let initial: Vec<String> = if opts.ai {
                ai_src
                    .encounters
                    .iter()
                    .filter(|e| e.flags & 1 == 0)
                    .map(|e| e.name.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let _scripts = h1_map::phase::start("scripts");
            rep.scripts = Some(install_scripts(
                h1,
                source_tables.as_ref().expect("read for the scripts layer"),
                s,
                set,
                &mut root,
                &Targets {
                    names: &names,
                    placed: &names_placed,
                    volumes: &volume_names,
                    squads,
                    groups,
                },
                &initial,
                &ai_control,
                &ai_src.conversations,
                &if opts.ai {
                    crate::ai::conversations::SpeakerScopes::from_plan(
                        &plan,
                        &ai_control,
                        &ai_src.conversations,
                    )
                    .map_err(|e| invalid(format!("{} AI conversations: {e}", h1.header().name)))?
                } else {
                    Default::default()
                },
                opts.cutscene_data && opts.cutscene_graphs,
                &recordings,
                rewritten,
                crate::cutscenes::policy(opts, &h1.header().name.to_ascii_lowercase()),
                level_text,
            )?);
        }
        None => {
            for at in SCRIPT_FIELDS {
                put_block(&mut root, at, 0, Vec::new());
            }
        }
    }

    let mut fields: Vec<(u32, u64)> = root
        .fixups
        .iter()
        .filter_map(|f| match &f.kind {
            FixupKind::Block { child, .. } | FixupKind::Data(child) => {
                Some((f.offset, child.tree_len()))
            }
            _ => None,
        })
        .collect();
    fields.sort_by_key(|f| std::cmp::Reverse(f.1));
    fields.truncate(12);
    rep.fields = fields;
    set.tag_mut(set.scenario)
        .ok_or_else(|| invalid("no scenario"))?
        .payload = TagPayload::Built(root);
    Ok(())
}


/// Converts the palettes' objects, installs them, and writes the
/// placements. Returns, per (Halo 1 object type, Halo 1 placement), the
/// Halo 2 object type and placement index (a light fixture becomes a
/// machine). `device_groups`: the level's device groups are written, so
/// device placements may index them. `devices`: which devices are
/// placed ([`crate::Devices`]).
fn place_objects(
    h1: &H1Map,
    structures: &[crate::structure::Prepared],
    set: &mut TagSet,
    base: &h1_objects::base::Base,
    root: &mut Block,
    rep: &mut ScenarioReport,
    dropped: &mut Vec<String>,
    device_groups: bool,
    devices: crate::Devices,
    ai: Option<&crate::ai::h1::H1Ai>,
    scripts: Option<&crate::scripts::Tables>,
    kit: &mut crate::roster::Loadout,
    weapon_palette: &mut Vec<TagId>,
) -> Result<HashMap<(i16, i16), (i16, i16)>> {
    let mut conv = h1_objects::convert::Converter::new(h1, base);
    conv.options.unit_hud_draw_colour = true;
    let roster = ai
        .map(|src| crate::roster::prepare(h1, src, &mut conv, scripts))
        .transpose()?
        .unwrap_or_default();
    let mut palettes = Vec::new();
    for k in &KINDS {
        let mut pal = Vec::new();
        let left_out = match k.device {
            Device::No => false,
            Device::Fixture => devices != crate::Devices::All,
            Device::WithFlags => devices == crate::Devices::None,
        };
        if left_out {
            let n = h1_block(h1, k.h1)?.len();
            if n > 0 {
                dropped.push(format!("{}: {n} left out to fit ({devices:?})", k.label));
            }
            palettes.push(None);
            continue;
        }
        for e in h1_block(h1, k.h1_palette)? {
            let r = h1_map::TagRef::read(e, 0).ok_or_else(|| invalid("palette reference"))?;
            let got = if r.id.is_none() {
                None
            } else {
                let tag = h1.tag(r.id)?;
                Some(conv.object(tag).map_err(|e| {
                    h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e)
                })?)
            };
            pal.push(got);
        }
        palettes.push(Some(pal));
    }
    let mut fixture_variants = HashMap::new();
    if devices == crate::Devices::All {
        let palette = h1_block(h1, h1::LIGHT_FIXTURE_PALETTE)?;
        for (index, row) in h1_block(h1, h1::LIGHT_FIXTURES)?.into_iter().enumerate() {
            let slot = i16_at(row, 0) as usize;
            let id = palette
                .get(slot)
                .and_then(|row| h1_map::TagRef::read(row, 0))
                .filter(|r| !r.id.is_none())
                .ok_or_else(|| {
                    h1_convert::Error::no_rebuild(
                        &h1.header().name,
                        format!("light fixture {index}"),
                        format!("invalid palette slot {slot}"),
                    )
                })?
                .id;
            let tag = h1.tag(id)?;
            let lighting = h1_convert::fixture::Lighting::read(row)
                .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e))?;
            if let Some(lighting) = lighting {
                let id = conv
                    .fixture(tag, Some(lighting))
                    .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e))?;
                fixture_variants.insert(index, id);
            }
        }
    }
    // Starting profiles' weapons, through the same converter.
    let profiles = crate::profiles::read(h1)?;
    let mut profile_weapons = HashMap::new();
    for w in profiles
        .iter()
        .flat_map(|p| p.weapons.iter().filter_map(|w| w.0))
    {
        let tag = h1.tag(w)?;
        let id = conv
            .object(tag)
            .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e))?;
        profile_weapons.insert(w, id);
    }
    // The players' first-person arms: Halo 1's, which Halo 1's
    // first-person graphs name node for node (the engine binds them by
    // name).
    if let Some(id) = h1_convert::globals::h1_first_person_hands(h1)
        .map_err(|e| invalid(format!("first-person arms: {e}")))?
    {
        conv.first_person_arms(id).map_err(|e| {
            h1_convert::Error::no_rebuild(
                &h1.header().name,
                h1.tag(id).map_or("first-person arms", |t| &t.name),
                e,
            )
        })?;
    }
    // Convert the player and grenade dependencies. The sandbox binds them
    // into its gameplay globals when the exported scenario is built.
    if let Some(t) = h1.find(h1_map::Group::new(b"bipd"), PLAYER_BIPED) {
        conv.object(t)
            .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &t.name, e))?;
        rep.player_biped = Some(t.name.clone());
    }
    let grenades =
        h1_convert::globals::h1_grenades(h1).map_err(|e| invalid(format!("grenades: {e}")))?;
    rep.grenades = grenades.len();
    for g in grenades {
        for id in [g.equipment, g.projectile].into_iter().flatten() {
            let tag = h1.tag(id)?;
            conv.object(tag)
                .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &tag.name, e))?;
        }
    }
    if let Some(tables) = scripts {
        for r in &tables.references {
            if r.id.is_none() {
                continue;
            }
            let t = h1.tag(r.id)?;
            let group = FourCC(t.group.0.to_be_bytes());
            match &group.0 {
                b"effe" => {
                    conv.effect(t)
                        .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &t.name, e))?;
                }
                b"jpt!" => {
                    conv.damage(t.id)
                        .map_err(|e| h1_convert::Error::no_rebuild(&h1.header().name, &t.name, e))?;
                }
                b"bipd" | b"vehi" | b"mach" | b"weap" | b"scen" => {
                    conv.object(t).map_err(|e| {
                        h1_convert::Error::no_rebuild(&h1.header().name, &t.name, e)
                    })?;
                }
                _ => {} // Sounds, actor variants and animation graphs have dedicated installers.
            }
        }
    }
    rep.dialogue_bytes = conv.dialogue_bytes;
    let mut tree = std::mem::take(&mut conv.tree);
    if let Some(reason) = &tree.model_shader_error {
        return Err(invalid(reason.clone()));
    }
    rep.object_tags = tree.tags.len();
    let hud_swaps = std::mem::take(&mut tree.hud_swaps);
    // The sounds the objects' effects and attachments play, with the
    // gestalt, before the tags that name them.
    rep.object_sounds = tree.sounds.len();
    rep.object_loops = tree.loops.len();
    let raw_before: u64 = set.raw.iter().map(|r| r.bytes.len() as u64).sum();
    tree.try_install_audio(set).map_err(|e| invalid(format!("object audio: {e}")))?;
    rep.object_sound_bytes = set.raw.iter().map(|r| r.bytes.len() as u64).sum::<u64>() - raw_before;
    dropped.extend(tree.audio_notes.drain(..).map(|n| format!("object sounds: {n}")));
    rep.hud_sensor = tree.hud_sensor;
    let ids = tree
        .install(set)
        .map_err(|e| invalid(format!("objects: {e}")))?;
    *kit = crate::roster::install(set, &ids, roster)?;
    let real = |t: TagId| ids[(t.0 & 0xffff) as usize];
    // A pair may include an exported Halo 2 HUD key.
    let resolve = |t: TagId| h1_objects::convert::local_index(t).map_or(t, |k| ids[k]);
    rep.hud_swaps = hud_swaps
        .iter()
        .map(|s| [resolve(s.owner), resolve(s.halo1), resolve(s.halo2)])
        .collect();
    let palette_id = |t: &TagId| real(*t);
    let profile_blocks =
        crate::profiles::elements(&profiles, |w| profile_weapons.get(&w).map(palette_id));
    rep.profiles = profile_blocks.len();
    let (at, stride) = crate::profiles::H2;
    put_block(root, at, stride, profile_blocks);

    let mut placed = HashMap::new();
    let mut unique = 0u32;
    let groups = if device_groups {
        h1_block(h1, crate::scripts::level::h1::DEVICE_GROUPS)?.len()
    } else {
        0
    };
    // Keep each source palette's indices and add entries to the output
    // palette of any prop whose native Halo 2 object kind differs.
    let mut blocks: Vec<PlacementBlock> = Vec::new();
    for (k, pal) in KINDS.iter().zip(&palettes) {
        let first = placement_block(&mut blocks, k.h2_type).palette.len();
        let Some(pal) = pal else {
            let count = h1_block(h1, k.h1)?.len();
            rep.placements.push((k.label, 0, count, 0, 0));
            continue;
        };
        let mut targets = Vec::with_capacity(pal.len());
        for (i, p) in pal.iter().enumerate() {
            let id = p.as_ref().map(palette_id);
            let group = id.and_then(|id| set.tag(id)).map(|tag| tag.group.0);
            let ty = placement_type(k.h2_type, group);
            let source = placement_block(&mut blocks, k.h2_type);
            source
                .palette
                .push(palette_entry(if ty == k.h2_type { id } else { None }));
            if ty == k.h2_type {
                targets.push(id.map(|_| (ty, first + i)));
            } else {
                let dest = placement_block(&mut blocks, ty);
                targets.push(Some((ty, dest.palette.len())));
                dest.palette.push(palette_entry(id));
            }
        }
        if k.h2_type == 2 {
            weapon_palette.extend(
                pal.iter()
                    .map(|p| p.as_ref().map_or(TagId::NULL, palette_id)),
            );
        }
        let converted = targets.iter().flatten().count();
        let src = h1_block(h1, k.h1)?;
        let mut n = 0;
        let mut variant_palette = HashMap::new();
        for (i, e) in src.iter().enumerate() {
            let p = i16_at(e, 0);
            let entry =
                h1_convert::placements::placement_entry(&h1.header().name, k.label, i, p, &targets)?;
            let Some((ty, palette)) = entry.copied().flatten() else {
                continue;
            };
            let palette = if k.device == Device::Fixture
                && let Some(id) = fixture_variants.get(&i)
            {
                let dest = placement_block(&mut blocks, ty);
                *variant_palette.entry(*id).or_insert_with(|| {
                    let slot = dest.palette.len();
                    dest.palette.push(palette_entry(Some(real(*id))));
                    slot
                })
            } else {
                palette
            };
            let def = tags::object::OBJECT_TYPES[usize::from(ty)];
            let (_, _, stride) = def.placement.expect("placeable");
            let mut b = Block::zeroed(usize::from(stride));
            b.put_u16(0, palette as u16);
            b.put_u16(2, i16_at(e, 2) as u16);
            // Halo 1's "not placed automatically" is Halo 2's "not at start".
            b.put_u32(4, u32::from(i16_at(e, 4) as u16 & h1::NOT_AUTOMATIC));
            for (j, v) in f32s::<6>(e, 8).iter().enumerate() {
                b.put_f32(8 + 4 * j, *v);
            }
            b.put_u32(0x28, UNIQUE_ID_HIGH << 16 | unique);
            unique += 1;
            let origin = scenery_origin(k.h1_type, e, structures.iter().map(|s| s.bounds));
            b.put_u16(0x2c, origin as u16);
            b.bytes[0x2e] = ty as u8;
            b.bytes[0x2f] = 1;
            b.put_u16(0x32, 0xffff);
            if k.h1_type == 6
                && let Some(variant) = structures.iter().find_map(|s| s.scenery_variants.get(&i))
            {
                b.string_id(0x34, variant);
            }
            if k.h1_type == 0 {
                write_biped_placement(&mut b, e);
            } else if k.device != Device::No {
                write_device(&mut b, e, k.device, groups);
            }
            let out = &mut placement_block(&mut blocks, ty).placements;
            placed.insert((k.h1_type, i as i16), (ty as i16, out.len() as i16));
            out.push(b);
            n += 1;
        }
        rep.placements
            .push((k.label, n, src.len(), converted, pal.len()));
    }
    for PlacementBlock {
        object_type,
        palette,
        placements,
    } in blocks
    {
        let ty = tags::object::OBJECT_TYPES[usize::from(object_type)];
        let (at, pal_at, stride) = ty.placement.expect("placeable");
        put_block(root, u32::from(pal_at), PALETTE, palette);
        put_block(root, u32::from(at), usize::from(stride), placements);
    }
    Ok(placed)
}

/// H2's automatic pass (0xd59f0, 0xd5a70) keeps scenery with no origin
/// resident across BSPs. On c10 that puts both swamps and every interior
/// in the object pool before the insertion. Let the BSP pass (0xd57e4)
/// create ordinary scenery when its structure loads. A named or scripted
/// placement can be referenced from another BSP. Leave ambiguous origins
/// global too, including scenery at a transition shared by two structures.
fn scenery_origin(ty: i16, row: &[u8], bounds: impl Iterator<Item = [f32; 6]>) -> i16 {
    if ty != 6 || i16_at(row, 2) != -1 || i16_at(row, 4) as u16 & h1::NOT_AUTOMATIC != 0 {
        return -1;
    }
    let position = f32s::<3>(row, 8);
    let mut matches = bounds.enumerate().filter(|(_, b)| contains_placement(*b, position));
    match (matches.next(), matches.next()) {
        (Some((index, _)), None) => i16::try_from(index).unwrap_or(-1),
        _ => -1,
    }
}

/// Active structure membership for scenery residency and collision instances.
pub(crate) fn contains_placement(bounds: [f32; 6], position: [f32; 3]) -> bool {
    position.iter().enumerate().all(|(i, &x)| bounds[2 * i] <= x && x <= bounds[2 * i + 1])
}

struct PlacementBlock {
    object_type: u16,
    palette: Vec<Block>,
    placements: Vec<Block>,
}

fn placement_block(blocks: &mut Vec<PlacementBlock>, ty: u16) -> &mut PlacementBlock {
    let slot = match blocks.iter().position(|b| b.object_type == ty) {
        Some(i) => i,
        None => {
            blocks.push(PlacementBlock {
                object_type: ty,
                palette: Vec::new(),
                placements: Vec::new(),
            });
            blocks.len() - 1
        }
    };
    &mut blocks[slot]
}

fn palette_entry(id: Option<TagId>) -> Block {
    let mut entry = Block::zeroed(PALETTE);
    entry.tag_ref(0, id.unwrap_or(TagId::NULL));
    entry
}

fn placement_type(source_type: u16, group: Option<[u8; 4]>) -> u16 {
    // Only the scripted vehicle props can change groups here. Keep
    // devices' existing mapping, which also controls their placement fields.
    if source_type == 1 {
        match group.as_ref() {
            Some(b"bloc") => return 11,
            Some(b"scen") => return 6,
            _ => {}
        }
    }
    source_type
}

/// The Halo 2 unit initializer (0xc42e0) checks the dead flag separately
/// from body vitality. Zero vitality alone is the default for live units.
fn write_biped_placement(b: &mut Block, e: &[u8]) {
    use tags::bytes::{f32_at, u32_at};
    b.put_f32(0x4c, f32_at(e, h1::BIPED_VITALITY));
    b.put_u32(0x50, u32_at(e, h1::BIPED_FLAGS) & 1);
}

/// The device fields of a placement ([`H2_DEVICE_FIELDS`]) from Halo 1's
/// element `e` ([`h1::DEVICE_POWER_GROUP`]). A group index past the
/// level's `groups` device groups is none (-1); none is on the disc.
fn write_device(b: &mut Block, e: &[u8], device: Device, groups: usize) {
    let group = |at| {
        let g = i16_at(e, at);
        if g >= 0 && (g as usize) < groups {
            g
        } else {
            -1
        }
    };
    b.put_u16(H2_DEVICE_FIELDS, group(h1::DEVICE_POWER_GROUP) as u16);
    b.put_u16(
        H2_DEVICE_FIELDS + 2,
        group(h1::DEVICE_POSITION_GROUP) as u16,
    );
    b.put_u32(
        H2_DEVICE_FIELDS + 4,
        u32::from_le_bytes(
            e[h1::DEVICE_FLAGS..h1::DEVICE_FLAGS + 4]
                .try_into()
                .unwrap(),
        ),
    );
    if device == Device::WithFlags {
        b.put_u32(
            H2_DEVICE_FIELDS + 8,
            u32::from_le_bytes(
                e[h1::DEVICE_OWN_FLAGS..h1::DEVICE_OWN_FLAGS + 4]
                    .try_into()
                    .unwrap(),
            ),
        );
    }
}

/// A Halo 1 trigger volume.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerVolume {
    pub name: String,
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub position: [f32; 3],
    pub extents: [f32; 3],
}

/// Halo 1 trigger volumes ([`h1_volumes::FIELD`]).
pub fn trigger_volumes(h1: &H1Map) -> Result<Vec<TriggerVolume>> {
    Ok(h1_block(h1, h1_volumes::FIELD)?
        .iter()
        .map(|e| TriggerVolume {
            name: name32(&e[4..]),
            forward: f32s(e, 0x30),
            up: f32s(e, 0x3c),
            position: f32s(e, 0x48),
            extents: f32s(e, 0x54),
        })
        .collect())
}

/// Where Halo 1 keeps trigger volumes.
pub mod h1_volumes {
    /// Field offset and element size: `scnr+0x360`, `0x60` each, the
    /// name at `+4`. **V** on a30: the only `0x60`-stride block of
    /// printable names that the scripts' trigger volume tokens name;
    /// the frame (forward and up unit vectors, position, extents from
    /// `+0x30`) is checked by `h1_trigger_volumes_read`.
    pub const FIELD: (usize, usize) = (0x360, 0x60);
}

/// What script hooks resolve against.
/// The startup script that places the encounters Halo 1 creates at load.
pub const INITIAL_SCRIPT: &str = "h1_initial_encounters";

pub struct Targets<'a> {
    /// Object names, in the scenario's order.
    pub names: &'a [String],
    /// Whether each of `names` points at a converted placement (a name
    /// whose palette entry did not convert points at -1).
    pub placed: &'a [bool],
    /// Halo 1 trigger volume names, in order.
    pub volumes: &'a [&'a str],
    /// The converted AI's squad and squad group names (empty when the AI
    /// isn't written).
    pub squads: &'a [String],
    pub groups: &'a [String],
}

/// Halo 2 teams by Halo 1 name (the first six agree, S).
const TEAMS: [&str; 6] = [
    "default", "player", "human", "covenant", "flood", "sentinel",
];
/// Halo 1 difficulty names in Halo 2's order.
const DIFFICULTIES: [[&str; 2]; 4] = [
    ["easy", "easy"],
    ["normal", "normal"],
    ["hard", "heroic"],
    ["impossible", "legendary"],
];

/// The data word a hook gets, by the encodings retail Halo 2 scripts use
/// (V, every atom of these types in 05a and 03a, printed by the survey
/// test): object and unit names, `short`, team and difficulty values are
/// `0xffff0000 | index`; trigger volumes are the bare index; an AI squad is
/// its index and a squad group `0x40000000 | index`. Names match without
/// case, as HaloScript's do.
pub fn hook_value(h: &crate::scripts::compile::Hook, t: &Targets) -> Option<u32> {
    let short = |i: usize| Some(0xffff_0000 | (i as u32 & 0xffff));
    if h.token == "none" {
        return Some(u32::MAX);
    }
    match h.type_name.as_str() {
        "object_name" | "unit_name" | "vehicle_name" | "weapon_name" | "device_name"
        | "scenery_name" | "object" | "unit" | "vehicle" => short(
            t.names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&h.token))?,
        ),
        "trigger_volume" => t
            .volumes
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&h.token))
            .map(|i| i as u32),
        // Adapter defaults read `<builtin>:<value>`.
        "short" => short(h.token.rsplit(':').next()?.trim().parse::<i16>().ok()? as u16 as usize),
        "team" => short(
            TEAMS
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&h.token))?,
        ),
        "game_difficulty" => short(
            DIFFICULTIES
                .iter()
                .position(|n| n.iter().any(|n| n.eq_ignore_ascii_case(&h.token)))?,
        ),
        "ai" => {
            let token = &h.token;
            if let Some(i) = t.squads.iter().position(|q| q.eq_ignore_ascii_case(token)) {
                return Some(i as u32);
            }
            let group = |g: &str| {
                t.groups
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(g))
                    .map(|i| 0x4000_0000 | i as u32)
            };
            group(token)
        }
        _ => None,
    }
}

fn install_scripts(
    h1: &H1Map,
    t: &crate::scripts::Tables,
    s: &crate::Scripting,
    set: &mut TagSet,
    root: &mut Block,
    targets: &Targets,
    initial: &[String],
    ai_control: &crate::ai::control::Control,
    conversations: &[crate::ai::conversations::Conversation],
    speaker_scopes: &crate::ai::conversations::SpeakerScopes,
    cutscene_graphs: bool,
    recordings: &[crate::cutscenes::Recording],
    rewritten: crate::recordings::Report,
    cutscenes: crate::scripts::compile::Cutscenes,
    level_text: &h1_assets::text::scenario::LevelText,
) -> Result<ScriptReport> {
    use crate::scripts::compile::{Missing, compile_scenario};
    let refs: Vec<String> = t
        .references
        .iter()
        .enumerate()
        .map(|(i, r)| {
            h1.tag(r.id).map(|t| t.name.clone()).map_err(|e| {
                h1_convert::Error::no_rebuild(&h1.header().name, format!("script reference {i}"), e).into()
            })
        })
        .collect::<Result<_>>()?;
    // Level data the scripts name (cutscene flags, camera points, titles,
    // device groups), in h1scripts. For a name it lacks, a call naming one
    // is stubbed: the engine indexes these blocks unchecked
    // (`crate::scripts::compile::INDEXED`).
    let level =
        crate::scripts::level::Level::read(h1).map_err(|e| invalid(format!("scripts: {e}")))?;
    let resolves = |ty: &str, token: &str| {
        // An object name handed to a builtin that does not check for none
        // (`crate::scripts::compile::NONE_UNSAFE`) must name a placement.
        if crate::scripts::compile::OBJECT_NAME_TYPES.contains(&ty) {
            return targets
                .names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(token))
                .is_some_and(|i| targets.placed.get(i).copied().unwrap_or(false));
        }
        level
            .resolve(&crate::scripts::compile::Hook {
                slot: 0,
                h2_type: 0,
                type_name: ty.to_owned(),
                h1_type: String::new(),
                token: token.to_owned(),
            })
            .is_some()
    };
    let mut c = compile_scenario(
        t,
        &s.catalog,
        &s.table,
        &s.target,
        Missing::Stub,
        cutscenes,
        &resolves,
        &refs,
        Some(ai_control),
        Some((conversations, speaker_scopes)),
    )
    .map_err(|e| invalid(format!("scripts: {e}")))?;
    crate::scripts::compile::add_startup_placements(&mut c, &s.target, INITIAL_SCRIPT, initial)
        .map_err(|e| invalid(format!("scripts: {e}")))?;
    // The limits the running game will load these scripts under
    // (engine::hs_pool::limits): a level they do not fit is refused here,
    // by the same rule the load refuses it with.
    let limits = engine::hs_pool::limits(c.globals.len() as u32)
        .ok_or_else(|| invalid("scenario globals exceed HaloScript storage"))?;
    let need = hs::vm::Need {
        syntax_nodes: c.nodes.len(),
        globals: c.globals.len(),
        scheduled: c.scripts.iter().filter(|s| u16::from_le_bytes([s[32], s[33]]) <= 2).count(),
    };
    limits.admit_need(need).map_err(|e| invalid(format!("scripts: {e}")))?;
    if let Some(op) = s.catalog.index_of("cinematic_screen_effect_set_video")
        && t.nodes.iter().any(|n| n.live() && !n.atom() && !n.script_call() && n.opcode() == op)
    {
        crate::cutscenes::install_video(h1, set, &mut c)?;
    }
    let sounds = install_named_sounds(h1, set, &c)?;
    // Animation graphs the cutscenes name, and their animation names
    // (crate::cutscenes).
    let graphs = if cutscene_graphs {
        crate::cutscenes::install_graphs(h1, set, &c)?
    } else {
        crate::cutscenes::install_graph_hooks(h1, set, c.hooks.iter().filter(|h| {
            h.h1_type == crate::scripts::commands::ANIMATION_GRAPH
        }))?
    };
    let mut interned = HashMap::new();
    for h in c.hooks.iter().filter(|h| h.type_name == "string_id") {
        let text = match h.h1_type.as_str() {
            crate::scripts::compile::ANIMATION_NAME => Some(crate::cutscenes::animation_name(&graphs, h)),
            crate::scripts::compile::SEAT_NAME => Some(h1_assets::models::names::mode_name(&h.token)),
            // An unknown pose requests the default mode. Halo 1 performs
            // the same reset when its pose lookup returns -1.
            crate::scripts::compile::SEAT_POSE => s
                .catalog
                .has_unit_pose(&h.token)
                .then(|| h1_assets::models::names::unit_mode(&h.token)),
            _ => Some(h.token.clone()),
        };
        // The same text can be a marker, a vehicle seat or an animation
        // mode. Resolve by atom slot so these uses keep their own values.
        let id = match &text {
            Some(text) => set.intern(text)?,
            None => 0,
        };
        interned.insert(h.slot, (id, text));
    }
    for (&slot, (_, text)) in &interned {
        if let Some(text) = text {
            c.name_string(slot, text);
        }
    }
    let profiles = if c.hooks.iter().any(|h| h.type_name == "starting_profile") {
        crate::profiles::read(h1)?
    } else {
        Vec::new()
    };
    // The seat-mapping table, in h1scripts.
    let seats = crate::scripts::seats::Table::build(
        c.hooks
            .iter()
            .filter(|h| h.type_name == "unit_seat_mapping")
            .map(|h| h.token.as_str()),
        &crate::scripts::seats::units(set),
    );
    let blocks = level.blocks(level_text.chapter_text_ids())
        .map_err(|e| invalid(format!("script level data: {e}")))?;
    for (at, stride, elements) in blocks {
        put_block(root, at, stride, elements);
    }
    let (at, stride) = crate::scripts::seats::MAPPINGS;
    put_block(root, at, stride, seats.elements());
    let free_characters = crate::actor_control::install(h1, set, &c.hooks)?;
    let tags_by_name: HashMap<(FourCC, String), TagId> = set
        .slots
        .iter()
        .filter_map(|s| {
            let t = s.tag.as_ref()?;
            let name = s.name.as_ref()?;
            (set.converted(t.group, name) == Some(t.id))
                .then(|| ((t.group, name.to_ascii_lowercase()), t.id))
        })
        .collect();
    let mut resolved_by_level = 0;
    let left = c.resolve_hooks(|h| {
        match h.type_name.as_str() {
            "long" if h.h1_type == "actor_variant" => free_characters.get(&h.token).map(|id| id.0),
            "string_id" => interned.get(&h.slot).map(|(id, _)| *id),
            "hud_message" => level_text.message_index(&h.token),
            "hud_corner" => crate::scripts::hud::corner(&h.token),
            "starting_profile" => crate::profiles::script_index(&profiles, &h.token),
            "sound" if h.token.eq_ignore_ascii_case("none") => Some(TagId::NULL.0),
            "sound" => sounds.get(&h.token.to_ascii_lowercase()).map(|id| id.0),
            _ if h.h1_type == "command_voice_tag" => tags_by_name
                .get(&(FourCC(*b"udlg"), h.token.to_ascii_lowercase()))
                .map(|id| id.0),
            _ if hook_value(h, targets).is_some() => hook_value(h, targets),
            "unit_seat_mapping" => seats.values.get(&h.token).copied(),
            "cutscene_recording" => crate::cutscenes::recording_index(recordings, &h.token),
            // An object definition: the converted tag of that name.
            "object_definition" => {
                let name = h.token.to_ascii_lowercase();
                let mut sources = h1.tags().iter().filter(|tag| {
                    tag.name.eq_ignore_ascii_case(&name)
                        && OBJECT_GROUPS.contains(&&tag.group.0.to_be_bytes())
                });
                let source = sources.next()?;
                if sources.next().is_some() {
                    return None;
                }
                let group = FourCC(source.group.0.to_be_bytes());
                let dest = match &group.0 {
                    b"lifi" => FourCC(*b"mach"),
                    b"vehi" => {
                        FourCC(h1_objects::scripted_props::replacement_group(&name).unwrap_or(group.0))
                    }
                    _ => group,
                };
                set.converted(dest, &name).map(|id| id.0)
            }
            ty => level.resolve(h).or_else(|| {
                let g = crate::scripts::level::tag_group(ty)?;
                tags_by_name
                    .get(&(g, h.token.to_ascii_lowercase()))
                    .map(|id| id.0)
            }),
        }
        .inspect(|_| {
            resolved_by_level += usize::from(
                !matches!(h.type_name.as_str(), "string_id" | "sound")
                    && hook_value(h, targets).is_none(),
            );
        })
    });
    if let Some(h) = left.iter().find(|h| h.h1_type == crate::scripts::commands::ANIMATION_GRAPH) {
        return Err(invalid(format!("AI command {} {} could not be installed", h.type_name, h.token)));
    }
    if let Some(hook) = left.iter().find(|h| h.type_name == "hud_message") {
        return Err(invalid(format!("HUD message {:?} is missing", hook.token)));
    }
    if let Some(h) = left.iter().find(|h| {
        !h.token.eq_ignore_ascii_case("none")
            && (h.type_name == "object_definition"
                || h.h1_type == "command_voice_tag"
                || crate::scripts::level::tag_group(&h.type_name).is_some())
            && h.h1_type != "command_unit_graph_candidate"
    }) {
        return Err(h1_convert::Error::no_rebuild(
            &h1.header().name,
            &h.token,
            format!("script atom {}", h.type_name),
        )
        .into());
    }
    let mut unresolved: Vec<(String, usize)> = Vec::new();
    let mut samples: Vec<(String, String)> = Vec::new();
    for h in &left {
        match unresolved.iter_mut().find(|u| u.0 == h.type_name) {
            Some(u) => u.1 += 1,
            None => unresolved.push((h.type_name.clone(), 1)),
        }
        if samples.iter().filter(|s| s.0 == h.type_name).count() < 3
            && !samples.iter().any(|s| s.1 == h.token)
        {
            samples.push((h.type_name.clone(), h.token.clone()));
        }
    }
    let mut resolved = 0;
    let mut missing_character = None;
    let mut missing_weapon = None;
    for at in SCRIPT_FIELDS {
        put_block(root, at, 0, Vec::new());
    }
    c.install(root, |group, name| {
        let source = FourCC(group.0.to_be_bytes());
        // By group and name: a converted weapon, its model and its
        // animation graph share one Halo 1 path, so a name alone picked
        // whichever slot came last (a10's perception rows named a `jmad`
        // for a weapon).
        let dest = match &source.0 {
            b"actv" => FourCC(*b"char"),
            b"lifi" => FourCC(*b"mach"),
            b"vehi" => {
                FourCC(h1_objects::scripted_props::replacement_group(name).unwrap_or(source.0))
            }
            _ => reference_group(group),
        };
        let id = if source == FourCC(*b"char") {
            // Compiler-generated references identify a concrete character selected by the AI plan.
            let id = ai_control
                .uncover
                .iter()
                .find(|(_, rule)| rule.character == name)
                .map(|(&id, _)| TagId(id));
            if id.is_none() {
                missing_character = Some(name.to_owned());
            }
            id
        } else if source == FourCC(*b"snd!") {
            sounds.get(&name.to_ascii_lowercase()).copied()
        } else {
            let id = set.converted(dest, name);
            // A weapon row of the perception table: the runtime finds the
            // rows by their place at the end of the references, so a
            // dropped one would shift every row after it.
            if id.is_none()
                && dest == FourCC(*b"weap")
                && ai_control.weapon_reports.contains_key(name)
            {
                missing_weapon = Some(name.to_owned());
            }
            id
        };
        let r = id.and_then(|id| set.tag(id).map(|t| (t.group, id)));
        resolved += usize::from(r.is_some());
        r
    })
    .map_err(|e| invalid(format!("{}: {e}", h1.header().name)))?;
    if let Some(name) = missing_character {
        return Err(h1_convert::Error::no_rebuild(
            &h1.header().name,
            &name,
            "script AI character reference",
        )
        .into());
    }
    if let Some(name) = missing_weapon {
        return Err(h1_convert::Error::no_rebuild(
            &h1.header().name,
            &name,
            "script AI weapon reference",
        )
        .into());
    }
    let mut builtin_calls = std::collections::BTreeMap::new();
    for n in c.nodes.iter().filter(|n| n.live() && !n.atom() && !n.script_call()) {
        *builtin_calls.entry(n.opcode()).or_default() += 1;
    }
    Ok(ScriptReport {
        builtin_calls,
        scripts: c.scripts.len(),
        globals: c.globals.len(),
        nodes: c.nodes.len(),
        hooks: c.hooks.len(),
        unresolved,
        resolved_by_level,
        samples,
        sounds: sounds.len(),
        missing_calls: c.missing.len(),
        missing_builtins: c.missing,
        missing_globals: c.missing_globals,
        dropped_stores: c.dropped_stores,
        unindexed: c
            .unindexed
            .iter()
            .map(|u| format!("{}: {}", u.definition, u.name))
            .collect(),
        references: c.references.len(),
        references_resolved: resolved,
        initial: initial.to_vec(),
        graphs,
        recordings: recordings.len(),
        recording_bytes: recordings.iter().map(|r| r.stream.len()).sum(),
        recordings_rewritten: rewritten,
    })
}

/// The Halo 2 group of the tag converted from a Halo 1 tag of `group`, as
/// a script reference names it: Halo 1's animation graphs, models and
/// shaders are Halo 2's `jmad`, `mode` and `shad`; every other group keeps
/// its four characters.
fn reference_group(group: h1_map::Group) -> FourCC {
    let g = group.0.to_be_bytes();
    FourCC(match &g {
        b"antr" => *b"jmad",
        b"mod2" | b"mode" => *b"mode",
        // A shader stored as it is keeps its group (`h1_convert::h1_shaders`).
        b"senv" | b"soso" | b"sotr" | b"schi" | b"scex" | b"swat" | b"sgla" | b"smet"
        | b"spla"
            if h1_convert::h1_shaders::is_native(&g) =>
        {
            g
        }
        b"shdr" | b"senv" | b"soso" | b"sotr" | b"schi" | b"scex" | b"swat" | b"sgla"
        | b"smet" | b"spla" => *b"shad",
        _ => g,
    })
}

/// Resolves every non-null sound atom and explicit sound reference before
/// installing the script. The gestalt and map writers check their format limits.
fn install_named_sounds(
    h1: &H1Map,
    set: &mut TagSet,
    c: &crate::scripts::compile::Compiled,
) -> Result<HashMap<String, TagId>> {
    let snd = h1_assets::sounds::h1::SND;
    let wanted = c
        .hooks
        .iter()
        .filter(|h| h.type_name == "sound")
        .map(|h| h.token.as_str())
        .chain(
            c.references
                .iter()
                .filter(|(g, _)| *g == snd)
                .map(|(_, n)| n.as_str()),
        );
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for name in wanted.filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none")) {
        let mut matches = h1
            .tags()
            .iter()
            .filter(|tag| tag.group == snd && tag.name.eq_ignore_ascii_case(name));
        let error = |why| h1_convert::Error::no_rebuild(&h1.header().name, name, why);
        let tag = matches
            .next()
            .ok_or_else(|| error("script sound is missing"))?;
        if matches.next().is_some() {
            return Err(error("script sound is ambiguous").into());
        }
        if seen.insert(tag.id) {
            names.push(tag.name.clone());
        }
    }
    let installed = h1_assets::sounds::convert::install_source_sounds(h1, set, names)
        .map_err(|e| invalid(format!("{}: script sounds: {e}", h1.header().name)))?;
    Ok(installed
        .into_iter()
        .map(|(name, id)| (name.to_ascii_lowercase(), id))
        .collect())
}

/// The scenario's simulation table (`+0x3d8`, a datum each): the object,
/// projectile and damage tags the game may name over the network. Retail
/// lists only these groups (**V**: 05a's 446 entries, 03a's 454,
/// Coagulation's 350).
pub const SIMULATION_TABLE: u32 = 0x3d8;
pub const SIMULATION_GROUPS: [&[u8; 4]; 13] = [
    b"bipd", b"bloc", b"crea", b"ctrl", b"eqip", b"garb", b"jpt!", b"mach", b"proj", b"scen",
    b"ssce", b"vehi", b"weap",
];

/// Writes the simulation table of a fresh level from the tags `set` holds,
/// in index order. Returns the entries.
pub fn write_simulation_table(set: &mut TagSet) -> usize {
    let list: Vec<Block> = set
        .slots
        .iter()
        .filter_map(|s| s.tag.as_ref())
        .filter(|t| SIMULATION_GROUPS.iter().any(|g| t.group == FourCC(**g)))
        .map(|t| {
            let mut b = Block::zeroed(4);
            b.put_u32(0, t.id.0);
            b
        })
        .collect();
    let n = list.len();
    let id = set.scenario;
    if let Some(TagPayload::Built(root)) = set.tag_mut(id).map(|t| &mut t.payload) {
        put_block(root, SIMULATION_TABLE, 4, list);
    }
    n
}

/// The fewest player starts a converted level carries: one per co-op seat
/// of a four-player session.
pub const MIN_STARTS: usize = 4;

/// What the start padding asks of the level's collision.
pub trait Ground {
    /// The first solid below `from`, searching `depth` down, or `None` when
    /// there is none in reach or `from` is inside solid.
    fn floor_below(&self, from: [f32; 3], depth: f32) -> Option<Floor>;
    /// Whether solid stands between `a` and `b`.
    fn blocked(&self, a: [f32; 3], b: [f32; 3]) -> bool;
}

/// A downward ray's hit: the surface height, and the z of its unit normal
/// (1 is flat floor, 0 a wall).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    pub z: f32,
    pub normal_z: f32,
}

/// The converted collision BSP as [`Ground`].
pub struct CollisionGround<'a>(pub &'a tags::collision::Bsp);

impl Ground for CollisionGround<'_> {
    fn floor_below(&self, from: [f32; 3], depth: f32) -> Option<Floor> {
        let to = [from[0], from[1], from[2] - depth];
        let (f, n) = h1_convert::query::first_hit_normal(self.0, from, to)?;
        (f > 0.0).then(|| Floor {
            z: from[2] - depth * f as f32,
            normal_z: n[2],
        })
    }
    fn blocked(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        h1_convert::query::first_hit(self.0, a, b).is_some()
    }
}

/// Height above the floor the padding's rays run at.
const PAD_EYE: f32 = 0.3;

fn pad_eye([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x, y, z + PAD_EYE]
}

// The authored feet can be just below the floor (c40). Select the BSP
// containing the open end of the visibility ray used by pad_start_points.
fn start_ground<'a>(
    origin: [f32; 3],
    mut bsps: impl Iterator<Item = &'a tags::collision::Bsp>,
) -> Option<CollisionGround<'a>> {
    bsps.find(|bsp| h1_convert::query::leaf_at(*bsp, pad_eye(origin)).is_some())
        .map(CollisionGround)
}

/// How far above start 0 the downward ray begins, and how far it reaches
/// from there to count as standing on that floor.
const PAD_DROP_FROM: f32 = 1.0;
const PAD_DROP_REACH: f32 = 2.0;
/// A floor takes a start when its surface normal is at least this upright
/// (about 45 degrees of slope).
const PAD_MIN_NORMAL_Z: f32 = 0.7;
/// Headroom a standing start needs: nothing solid within this above the floor.
const PAD_STAND: f32 = 0.7;
/// Support: rays this far to each side (x and y) down onto the spot must
/// meet floor within [`PAD_SUPPORT_Z`] of the spot's height.
const PAD_SUPPORT: f32 = 0.25;
const PAD_SUPPORT_Z: f32 = 0.3;
/// Closest two padded starts may be (a body's width, about 0.6).
const PAD_APART: f32 = 0.5;
/// Ring radii tried, and angles per ring.
const PAD_RADII: [f32; 8] = [0.6, 1.2, 1.8, 2.4, 3.0, 4.0, 5.0, 6.0];
const PAD_ANGLES: usize = 16;

/// Pads `points` (position, facing) to `min` entries with starts near
/// start 0, each on walkable floor: candidates run on rings of growing
/// radius at 16 angles; one is taken when a ray down from 1 unit above
/// start 0's height meets floor within 2 units whose normal has z of at
/// least 0.7, nothing solid stands within 0.7 above that point, rays 0.25
/// to each side (x and y) also meet floor within 0.3 of its height, no wall
/// lies between it and start 0, and it is 0.5 clear of every start so far.
/// The point takes the floor's height. Halo 1 world units are about three metres. Returns
/// how many starts are still missing (0 when padded).
pub fn pad_start_points(points: &mut Vec<([f32; 3], f32)>, min: usize, ground: &dyn Ground) -> usize {
    let Some(&(origin, facing)) = points.first() else {
        return 0;
    };
    'ring: for radius in PAD_RADII {
        for k in 0..PAD_ANGLES {
            if points.len() >= min {
                break 'ring;
            }
            let angle = facing + k as f32 * std::f32::consts::TAU / PAD_ANGLES as f32;
            let at = [
                origin[0] + radius * angle.cos(),
                origin[1] + radius * angle.sin(),
            ];
            let top = [at[0], at[1], origin[2] + PAD_DROP_FROM];
            let Some(floor) = ground.floor_below(top, PAD_DROP_REACH) else {
                continue;
            };
            if floor.normal_z < PAD_MIN_NORMAL_Z {
                continue;
            }
            let z = floor.z;
            let spot = [at[0], at[1], z];
            // Room to stand: the ray starts a hair above the floor.
            if ground.blocked([spot[0], spot[1], z + 0.02], [spot[0], spot[1], z + PAD_STAND]) {
                continue;
            }
            let supported = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                .iter()
                .all(|(dx, dy)| {
                    let from = [
                        spot[0] + dx * PAD_SUPPORT,
                        spot[1] + dy * PAD_SUPPORT,
                        z + PAD_SUPPORT_Z,
                    ];
                    ground
                        .floor_below(from, 2.0 * PAD_SUPPORT_Z)
                        .is_some_and(|f| (f.z - z).abs() <= PAD_SUPPORT_Z)
                });
            if !supported {
                continue;
            }
            if ground.blocked(pad_eye(origin), pad_eye(spot)) {
                continue;
            }
            let clear = points.iter().all(|(q, _)| {
                (q[0] - spot[0]).hypot(q[1] - spot[1]) >= PAD_APART
            });
            if clear {
                points.push((spot, facing));
            }
        }
    }
    min.saturating_sub(points.len())
}

#[cfg(test)]
mod start_pad_tests {
    use super::*;

    #[test]
    #[ignore = "reads H1_ISO"]
    fn snow_missions_fit_four_starts_on_their_own_floor() {
        let file = std::fs::File::open(std::env::var_os("H1_ISO").expect("set H1_ISO")).unwrap();
        let mut iso = xiso::Xiso::open(std::io::BufReader::new(file)).unwrap();
        let disc = h1_map::disc::Disc::open(&mut iso).unwrap();
        for name in ["b40", "c40"] {
            let map = disc.read_map(&mut iso, name).unwrap();
            let mut points: Vec<_> = map
                .multiplayer()
                .unwrap()
                .starting_locations
                .iter()
                .map(|s| (s.position, s.facing))
                .collect();
            let mut bsps = Vec::new();
            for r in map.structure_bsps().unwrap() {
                let src = map.structure_bsp(&r).unwrap().collision_bsps().unwrap();
                bsps.push(h1_convert::collision::convert(&src[0]).unwrap());
            }
            let origin = points[0].0;
            let ground = start_ground(origin, bsps.iter()).unwrap();
            assert_eq!(pad_start_points(&mut points, MIN_STARTS, &ground), 0, "{name}");
            assert_eq!(points.len(), MIN_STARTS);
        }
    }

    /// Flat floor at `z` inside a disc of `reach` around the origin, with an
    /// optional wall plane at `x = wall`.
    struct Stub {
        z: f32,
        reach: f32,
        wall: Option<f32>,
        /// The floor's normal z.
        normal_z: f32,
        /// A ceiling plane at this height.
        ceiling: Option<f32>,
        /// Floor exists only where x is at most this.
        ledge_x: Option<f32>,
    }

    impl Ground for Stub {
        fn floor_below(&self, from: [f32; 3], depth: f32) -> Option<Floor> {
            let in_reach = (from[0] - 10.0).hypot(from[1] - 20.0) <= self.reach
                && self.ledge_x.is_none_or(|l| from[0] <= l);
            (in_reach && self.z <= from[2] && from[2] - self.z <= depth)
                .then_some(Floor { z: self.z, normal_z: self.normal_z })
        }
        fn blocked(&self, a: [f32; 3], b: [f32; 3]) -> bool {
            self.wall.is_some_and(|w| (a[0] - w) * (b[0] - w) < 0.0)
                || self.ceiling.is_some_and(|c| (a[2] - c) * (b[2] - c) < 0.0)
        }
    }

    fn open() -> Stub {
        Stub { z: 3.0, reach: 100.0, wall: None, normal_z: 1.0, ceiling: None, ledge_x: None }
    }

    #[test]
    fn a_single_start_pads_to_four_on_the_floor() {
        let mut p = vec![([10.0, 20.0, 3.0], 1.25)];
        assert_eq!(pad_start_points(&mut p, MIN_STARTS, &open()), 0);
        assert_eq!(p.len(), 4);
        for (i, (pos, f)) in p.iter().enumerate().skip(1) {
            assert_eq!(*f, 1.25);
            assert_eq!(pos[2], 3.0);
            for (j, (q, _)) in p.iter().enumerate().take(i) {
                assert!((pos[0] - q[0]).hypot(pos[1] - q[1]) >= PAD_APART, "{i} and {j}");
            }
        }
        assert_eq!(p[0], ([10.0, 20.0, 3.0], 1.25));
    }

    #[test]
    fn points_over_a_drop_or_behind_a_wall_are_rejected() {
        // Floor only within 1.5 of start 0: the 0.6 and 1.2 rings fit, not 1.8+.
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let near = Stub { reach: 1.5, ..open() };
        assert_eq!(pad_start_points(&mut p, 40, &near), 40 - p.len());
        for (pos, _) in &p {
            assert!((pos[0] - 10.0).hypot(pos[1] - 20.0) <= 1.5 + 1e-4);
        }
        // A wall at x = 10.4 keeps every pad on start 0's side.
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let walled = Stub { wall: Some(10.4), ..open() };
        assert_eq!(pad_start_points(&mut p, 6, &walled), 0);
        assert!(p.iter().all(|(pos, _)| pos[0] < 10.4));
        // Floor too far below (more than 2 under the ray's start) is no ground.
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let pit = Stub { z: -5.0, ..open() };
        assert_eq!(pad_start_points(&mut p, 4, &pit), 3);
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn a_steep_surface_is_no_floor() {
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let steep = Stub { normal_z: 0.5, ..open() };
        assert_eq!(pad_start_points(&mut p, 4, &steep), 3);
        assert_eq!(p.len(), 1);
        // 0.7 is walkable.
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        assert_eq!(pad_start_points(&mut p, 4, &Stub { normal_z: 0.7, ..open() }), 0);
    }

    #[test]
    fn a_start_under_a_low_ceiling_is_rejected() {
        // Solid 0.5 above the floor: no room to stand (0.7).
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let low = Stub { ceiling: Some(3.5), ..open() };
        assert_eq!(pad_start_points(&mut p, 4, &low), 3);
        assert_eq!(p.len(), 1);
        // 0.9 above is enough.
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let ok = Stub { ceiling: Some(3.9), ..open() };
        assert_eq!(pad_start_points(&mut p, 4, &ok), 0);
    }

    #[test]
    fn a_start_on_a_ledge_with_no_floor_beside_it_is_rejected() {
        let mut p = vec![([10.0, 20.0, 3.0], 0.0)];
        let ledge = Stub { ledge_x: Some(10.5), ..open() };
        pad_start_points(&mut p, 40, &ledge);
        assert!(p.len() > 1, "the far side of start 0 has floor");
        for (pos, _) in p.iter().skip(1) {
            assert!(pos[0] + PAD_SUPPORT <= 10.5, "{pos:?} hangs over the edge");
        }
    }

    #[test]
    fn enough_starts_are_left_alone_and_none_stay_none() {
        let mut p = vec![([10.0, 20.0, 3.0], 0.0); 5];
        assert_eq!(pad_start_points(&mut p, MIN_STARTS, &open()), 0);
        assert_eq!(p.len(), 5);
        let mut none: Vec<([f32; 3], f32)> = Vec::new();
        assert_eq!(pad_start_points(&mut none, MIN_STARTS, &open()), 0);
        assert!(none.is_empty());
    }
}

#[cfg(test)]
mod hatch_tests {
    use super::hatch_start;

    #[test]
    fn hatch_starts_keep_spacing_and_leave_distant_players_alone() {
        let pod = h1_convert::instances::Placement {
            definition: 0,
            collidable: true,
            basis: [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
            position: [0.; 3],
            scale: 1.,
            sphere: ([0.; 3], 2.),
        };
        let a = hatch_start(&pod, [0., -0.9, 0.05]);
        let b = hatch_start(&pod, [0., 0., 0.]);
        assert!((a[1] - 1.69).abs() < 0.001);
        assert!((b[1] - a[1] - 0.9).abs() < 0.001);
        assert!((a[2] - b[2] - 0.05).abs() < 0.001);
        for outside in [[0., -3., 0.], [0., 0., 1.]] {
            assert_eq!(hatch_start(&pod, outside), outside);
        }
    }
}

#[cfg(test)]
mod biped_placement_tests {
    use super::{Block, h1, write_biped_placement};
    use tags::bytes::{f32_at, u32_at};

    #[test]
    fn biped_placement_keeps_death_independent_of_vitality_and_creation_time() {
        for (automatic, vitality, flags) in [
            (true, 0.0_f32, 1_u32),
            (false, 0.0, 1),
            (false, 0.0, 0),
            (true, 3.0, 1),
            (false, 3.0, 0),
            (true, 0.5, 4),
        ] {
            let mut source = [0; h1::BIPEDS.1];
            let timing = if automatic { 0 } else { h1::NOT_AUTOMATIC };
            source[4..6].copy_from_slice(&timing.to_le_bytes());
            source[0x48..0x4c].copy_from_slice(&vitality.to_le_bytes());
            source[0x4c..0x50].copy_from_slice(&flags.to_le_bytes());
            let mut dest = Block::zeroed(0x54);
            dest.put_u32(4, timing.into());
            write_biped_placement(&mut dest, &source);
            assert_eq!(u32_at(&dest.bytes, 4), u32::from(timing));
            assert_eq!(f32_at(&dest.bytes, 0x4c), vitality);
            assert_eq!(u32_at(&dest.bytes, 0x50), flags & 1);
        }
    }
}

#[cfg(test)]
mod scenery_tests {
    use super::{h1, scenery_origin};

    const WEST: [f32; 6] = [-2., 0., -1., 1., -1., 1.];
    const EAST: [f32; 6] = [0., 2., -1., 1., -1., 1.];

    fn origin(ty: i16, name: i16, flags: u16, x: f32) -> i16 {
        let mut row = [0; h1::SCENERY.1];
        row[2..4].copy_from_slice(&name.to_le_bytes());
        row[4..6].copy_from_slice(&flags.to_le_bytes());
        row[8..12].copy_from_slice(&x.to_le_bytes());
        scenery_origin(ty, &row, [WEST, EAST].into_iter())
    }

    #[test]
    fn only_unique_origins_stream_with_their_bsp() {
        assert_eq!(origin(6, -1, 0, -1.), 0);
        assert_eq!(origin(6, -1, 0, 1.), 1);
        assert_eq!(origin(6, -1, 0, 0.), -1);
        assert_eq!(origin(6, -1, 0, 3.), -1);
    }

    #[test]
    fn named_scripted_and_mobile_placements_keep_their_scope() {
        assert_eq!(origin(6, 0, 0, 1.), -1);
        assert_eq!(origin(6, -1, h1::NOT_AUTOMATIC, 1.), -1);
        assert_eq!(origin(1, -1, 0, 1.), -1);
    }
}

#[cfg(test)]
mod script_sound_tests {
    use super::*;
    use h1_map::testing::{self, Spec};
    use crate::scripts::compile::{Compiled, Hook};

    fn source(sound_names: &[&'static str]) -> H1Map {
        let mut sound = vec![0; h1_assets::sounds::h1::HEADER_LEN];
        testing::put(&mut sound, 0x7c, u32::MAX);
        let specs = sound_names.iter().map(|&name| Spec {
            group: b"snd!",
            parent: None,
            name,
            data: Some(sound.clone()),
        });
        H1Map::from_decompressed(
            testing::build_with_extra_tags(&testing::Opts::default(), specs.collect()).file,
        )
        .unwrap()
    }

    fn atom(token: &str) -> Hook {
        Hook {
            slot: 0,
            h2_type: h1_tags::conversation::SOUND,
            type_name: "sound".to_owned(),
            h1_type: "sound".to_owned(),
            token: token.to_owned(),
        }
    }

    #[test]
    fn atoms_and_explicit_references_install_in_the_same_gestalt() {
        let h1 = source(&["voice", "door", "alarm"]);
        let mut set = TagSet::new(map::CacheType::Campaign, "tiny", "tiny");
        let c = Compiled {
            hooks: vec![atom("VOICE"), atom("door"), atom("none")],
            references: vec![
                (h1_assets::sounds::h1::SND, "alarm".to_owned()),
                (h1_assets::sounds::h1::SND, "voice".to_owned()),
            ],
            ..Default::default()
        };
        let installed = install_named_sounds(&h1, &mut set, &c).unwrap();
        assert_eq!(installed.len(), 3);
        for name in ["voice", "door", "alarm"] {
            assert_eq!(
                installed.get(name).copied(),
                set.converted(FourCC(*b"snd!"), name),
                "{name}",
            );
        }
    }

    #[test]
    fn a_sound_name_must_resolve_to_exactly_one_source() {
        for (names, reason) in [(&[][..], "missing"), (&["voice", "Voice"][..], "ambiguous")] {
            let h1 = source(names);
            let mut set = TagSet::new(map::CacheType::Campaign, "tiny", "tiny");
            let c = Compiled {
                hooks: vec![atom("voice")],
                ..Default::default()
            };
            let error = install_named_sounds(&h1, &mut set, &c)
                .unwrap_err()
                .to_string();
            assert!(error.contains(h1.header().name.as_str()), "{error}");
            assert!(error.contains("voice") && error.contains(reason), "{error}");
        }
    }
}
