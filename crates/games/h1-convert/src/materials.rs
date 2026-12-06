//! Halo 1 surface substances and their Halo 2 globals material indices.

use map::{FourCC, Map};
use std::io::{Read, Seek};
use tags::object::Metadata;

/// Halo 1's material types in the order of its responses, each with the
/// Halo 2 global material its response is written for: the Halo 2
/// material of the same substance and, where Halo 2 has one, the same
/// character. Every name is one of the base's global materials (V:
/// `weapon_rebuild_disc` on every base).
pub const MATERIALS: [(&str, &str); 33] = [
    ("dirt", "tough_terrain_dirt"),
    ("sand", "tough_terrain_sand"),
    ("stone", "hard_terrain_stone"),
    ("snow", "soft_terrain_snow"),
    ("wood", "tough_organic_wood"),
    ("metal (hollow)", "hard_metal_thin"),
    ("metal (thin)", "hard_metal_thin"),
    ("metal (thick)", "hard_metal_thick"),
    ("rubber", "tough_inorganic_rubber"),
    ("glass", "brittle_glass"),
    ("force field", "energy_shield_thick_for"),
    ("grunt", "soft_organic_flesh_grunt"),
    ("hunter armor", "hard_metal_thick_cov_hunter"),
    ("hunter skin", "soft_organic_flesh_hunter"),
    ("elite", "soft_organic_flesh_elite"),
    ("jackal", "soft_organic_flesh_jackal"),
    ("jackal energy shield", "energy_shield_thick_cov_jackal"),
    ("engineer skin", "soft_organic_flesh"),
    ("engineer force field", "energy_shield_thin"),
    ("flood combat form", "tough_floodflesh_combatform"),
    ("flood carrier form", "tough_floodflesh_carrierform"),
    ("cyborg armor", "hard_metal_thin_hum_masterchief"),
    ("cyborg energy shield", "energy_shield_thin_hum_masterchief"),
    ("human armor", "tough_inorganic_armor_hum"),
    ("human skin", "soft_organic_flesh_human"),
    ("sentinel", "hard_metal_thin_for_sentinel"),
    ("monitor", "hard_metal_thin_for_monitor"),
    ("plastic", "tough_inorganic_plastic"),
    ("water", "liquid_thin_water"),
    ("leaves", "soft_organic_plant_leafy"),
    ("elite energy shield", "energy_shield_thin_cov_elite"),
    ("ice", "hard_terrain_ice"),
    ("hunter shield", "hard_metal_solid_cov_hunter"),
];

/// `matg +0x150`: the global materials block; elements of `0xb4`, the
/// name a string ID at `+0`. V: on the disc's maps every projectile
/// material response's material index (`proj +0x19c` element `+0x10`) is
/// the position of its name here (`tests/weapon_rebuild_disc.rs`).
pub const GLOBAL_MATERIALS: usize = 0x150;
pub const GLOBAL_MATERIAL_SIZE: usize = 0xb4;

/// The global material names of `map`'s globals (none without globals).
/// Globals whose material block or a name does not read are an error,
/// not empty names.
pub fn global_materials<R: Read + Seek>(
    map: &mut Map<R>,
    meta: &Metadata,
) -> std::result::Result<Vec<String>, String> {
    let Some(t) = map.tags().iter().find(|t| t.group == FourCC(*b"matg")) else {
        return Ok(Vec::new());
    };
    let at = t
        .location
        .map(|l| l.address)
        .ok_or_else(|| "base globals: no metadata".to_owned())?;
    let word = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().expect("4"));
    let head = meta
        .slice(at, (GLOBAL_MATERIALS + 8) as u64)
        .map_err(|e| format!("base globals: materials block: {e}"))?;
    let (n, first) = (
        word(head, GLOBAL_MATERIALS),
        word(head, GLOBAL_MATERIALS + 4),
    );
    let strings = map.strings();
    (0..n)
        .map(|i| {
            let b = meta
                .slice(first + i * GLOBAL_MATERIAL_SIZE as u32, 4)
                .map_err(|e| format!("base globals: material {i}: {e}"))?;
            strings
                .get((word(b, 0) & 0xffff) as usize)
                .cloned()
                .flatten()
                .ok_or_else(|| format!("base globals: material {i}: name does not resolve"))
        })
        .collect()
}

/// Halo 3's global materials as a store sheet (docs/games/h3/geometry.md,
/// "Global materials"): a `matg` whose materials block (`+0x150`) holds one
/// element per Halo 3 global material, in Halo 3's order. Each element is
/// Halo 2's `0xb4` element ([`GLOBAL_MATERIAL_SIZE`]) followed by
/// [`sheet::EXTENSION`] bytes of Halo 3 fields Halo 2's element has no
/// place for. A build appends the first `0xb4` bytes of every element to
/// its globals' materials block (`workspace::sandbox_globals::append_materials`):
/// the engine strides the block by `0xb4` (E `0x00182b90`: `index * 0xb4`
/// after a bound check against the block's count), so the extension stays
/// in the sheet.
pub mod sheet {
    use super::GLOBAL_MATERIAL_SIZE;

    /// The sheet's key path (group `matg`), as the Halo 3 import stores it.
    pub const PATH: &str = "halo3\\globals\\materials";

    /// Halo 2's element fields a ported element sets; every other byte is
    /// the Halo 2 material it stands on ([`ALIAS`]).
    pub const NAME: usize = 0x00;
    pub const PARENT_NAME: usize = 0x04;
    pub const GENERAL_ARMOR: usize = 0x10;
    pub const SPECIFIC_ARMOR: usize = 0x14;
    /// Physics: friction, restitution, density (f32 each). The havok
    /// contact callback reads `+0x1c` and `+0x20` by index (E `0x00182b90`).
    pub const FRICTION: usize = 0x1c;
    pub const RESTITUTION: usize = 0x20;
    pub const DENSITY: usize = 0x24;
    /// The fourteen sweetener references (8 bytes each): sound small,
    /// medium, large, rolling, grinding, melee, (unnamed); effect small,
    /// medium, large, rolling, grinding, melee, (unnamed).
    pub const SWEETENERS: usize = 0x38;
    pub const SWEETENER_COUNT: usize = 14;
    /// The sweeteners' inheritance flags (u32).
    pub const INHERITANCE: usize = 0xa8;

    /// The extension's size, past every retail byte of the element.
    pub const EXTENSION: usize = 0x60;
    /// The sheet's element stride.
    pub const ELEMENT: usize = GLOBAL_MATERIAL_SIZE + EXTENSION;
    /// i16: the element's index in a build's globals materials block (Halo
    /// 2's count plus the Halo 3 index): what collision, models and
    /// vehicles name.
    pub const INDEX: usize = 0xb4;
    /// i16: the material's index in Halo 3's own globals.
    pub const HALO3_INDEX: usize = 0xb6;
    /// String ID: the Halo 2 global material the element stands on, whose
    /// bytes it keeps where Halo 3 gives no value, and which a Halo 1 or
    /// Halo 2 build appends in its place.
    pub const ALIAS: usize = 0xb8;
    /// u16: Halo 3's material flags (flammable, biomass, rad xfer interior).
    pub const HALO3_FLAGS: usize = 0xbc;
    /// u32: Halo 3's physics flags.
    pub const PHYSICS_FLAGS: usize = 0xc0;
    /// f32 x 8: the water drag element (drag k, q, e; super floater,
    /// floater, neutral, sinker, super sinker).
    pub const WATER_DRAG: usize = 0xc4;
    /// Sweeteners Halo 2's element has no slot for (8 bytes each): sound
    /// melee small, sound melee large, water ripple small, medium, large.
    pub const MORE_SWEETENERS: usize = 0xe4;
    pub const MORE_SWEETENER_COUNT: usize = 5;
    /// u32: Halo 3's sweetener inheritance flags, in its own bit order.
    pub const HALO3_INHERITANCE: usize = 0x10c;
    /// i16 x 2: the first underwater proxy (underwater material, proxy
    /// material) as build indices, `-1` for none.
    pub const UNDERWATER: usize = 0x110;
}
