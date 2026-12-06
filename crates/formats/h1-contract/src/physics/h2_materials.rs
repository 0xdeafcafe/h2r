//! The Halo 1 material type a Halo 2 structure surface counts as
//! (docs/rewrites/h1-physics.md, "Collision queries").
//!
//! Halo 1 scales a mass point's ground contact by the surface's material
//! type, a row of [`super::materials`]. A Halo 1 map keeps its own types
//! exactly; a Halo 2 structure's surface names a Halo 2 global material,
//! and [`H2_MATERIAL_TYPES`] maps that material's name to a Halo 1 type.
//! The table is data (**Design**): the first row whose key the name
//! contains wins, and a name no row matches has no type, which the caller
//! reports as a named gap.

/// Halo 1's material types, `matg`'s 32 material rows in order.
pub mod types {
    pub const DIRT: u16 = 0;
    pub const SAND: u16 = 1;
    pub const STONE: u16 = 2;
    pub const SNOW: u16 = 3;
    pub const WOOD: u16 = 4;
    pub const METAL_HOLLOW: u16 = 5;
    pub const METAL_THIN: u16 = 6;
    pub const METAL_THICK: u16 = 7;
    pub const RUBBER: u16 = 8;
    pub const GLASS: u16 = 9;
    pub const FORCE_FIELD: u16 = 10;
    pub const GRUNT: u16 = 11;
    pub const HUNTER_ARMOR: u16 = 12;
    pub const HUNTER_SKIN: u16 = 13;
    pub const ELITE: u16 = 14;
    pub const JACKAL: u16 = 15;
    pub const JACKAL_ENERGY_SHIELD: u16 = 16;
    pub const ENGINEER_SKIN: u16 = 17;
    pub const ENGINEER_FORCE_FIELD: u16 = 18;
    pub const FLOOD_COMBAT_FORM: u16 = 19;
    pub const FLOOD_CARRIER_FORM: u16 = 20;
    pub const CYBORG_ARMOR: u16 = 21;
    pub const CYBORG_ENERGY_SHIELD: u16 = 22;
    pub const HUMAN_ARMOR: u16 = 23;
    pub const HUMAN_SKIN: u16 = 24;
    pub const SENTINEL: u16 = 25;
    pub const MONITOR: u16 = 26;
    pub const PLASTIC: u16 = 27;
    pub const WATER: u16 = 28;
    pub const LEAVES: u16 = 29;
    pub const ELITE_ENERGY_SHIELD: u16 = 30;
    pub const ICE: u16 = 31;
}

use types::*;

/// Halo 2 global material name keyword, then the Halo 1 type. Order
/// matters: the more specific keyword comes first.
pub const H2_MATERIAL_TYPES: &[(&str, u16)] = &[
    ("ice", ICE),
    ("snow", SNOW),
    ("water", WATER),
    ("liquid", WATER),
    ("sand", SAND),
    ("dirt", DIRT),
    ("mud", DIRT),
    ("grass", DIRT),
    ("gravel", STONE),
    ("rock", STONE),
    ("stone", STONE),
    ("concrete", STONE),
    ("cement", STONE),
    ("woodfloor", WOOD),
    ("underbrush", LEAVES),
    ("hard_terrain", STONE),
    ("terrain", DIRT),
    ("wood", WOOD),
    ("tree", WOOD),
    // The flesh and armour Halo 1's own types name: the pairs of
    // `h1convert::materials::MATERIALS`, read the other way.
    ("flesh_human", HUMAN_SKIN),
    ("flesh_elite", ELITE),
    ("flesh_grunt", GRUNT),
    ("flesh_jackal", JACKAL),
    ("flesh_hunter", HUNTER_SKIN),
    ("floodflesh_combatform", FLOOD_COMBAT_FORM),
    ("floodflesh_carrierform", FLOOD_CARRIER_FORM),
    ("armor_hum", HUMAN_ARMOR),
    ("leaves", LEAVES),
    ("foliage", LEAVES),
    ("plant", LEAVES),
    ("glass", GLASS),
    ("rubber", RUBBER),
    ("tire", RUBBER),
    ("plastic", PLASTIC),
    ("cloth", PLASTIC),
    ("energy_shield", FORCE_FIELD),
    ("force_field", FORCE_FIELD),
    ("forerunner", METAL_THICK),
    ("metal_hollow", METAL_HOLLOW),
    ("hollow", METAL_HOLLOW),
    ("metal_thin", METAL_THIN),
    ("thin", METAL_THIN),
    ("metal", METAL_THICK),
];

/// The Halo 1 type of the Halo 2 global material `name`, `None` when no
/// row matches. A keyword matches whole `_`-separated words of the name
/// (`metal_thin` in `hard_metal_thin_hum`), so `thin` is not found inside
/// `something`.
pub fn h1_type(name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    let words: Vec<&str> = name.split('_').collect();
    H2_MATERIAL_TYPES
        .iter()
        .find(|(key, _)| {
            let key: Vec<&str> = key.split('_').collect();
            words.windows(key.len()).any(|w| w == key.as_slice())
        })
        .map(|&(_, t)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_map_by_the_first_matching_keyword() {
        assert_eq!(h1_type("soft_terrain_snow"), Some(SNOW));
        assert_eq!(h1_type("hard_metal_thin_hum"), Some(METAL_THIN));
        assert_eq!(h1_type("hard_metal_thick"), Some(METAL_THICK));
        assert_eq!(h1_type("soft_terrain_dirt"), Some(DIRT));
        assert_eq!(h1_type("liquid_water"), Some(WATER));
        assert_eq!(h1_type("something_else"), None);
        // A liquid is not thin metal; stone on terrain is stone.
        assert_eq!(h1_type("liquid_thin"), Some(WATER));
        assert_eq!(h1_type("hard_terrain_stone"), Some(STONE));
        assert_eq!(h1_type("tough_terrain_gravel"), Some(STONE));
        assert_eq!(h1_type("hard_terrain"), Some(STONE));
        assert_eq!(h1_type("tough_terrain_woodfloor"), Some(WOOD));
        assert_eq!(h1_type("soft_organic_flesh_grunt"), Some(GRUNT));
        assert!(H2_MATERIAL_TYPES.iter().all(|&(_, t)| usize::from(t) < super::super::materials::TYPES));
    }
}
