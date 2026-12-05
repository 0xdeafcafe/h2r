//! Halo 3 collision materials as Halo 2 global materials
//! (docs/tools/h3/geometry.md, "Collision materials").
//!
//! A Halo 3 collision material names its substance through its render
//! method's `global_material_name` (a terrain's four names are picked by the
//! collision material's own `global_material_index`). Halo 2 keeps the
//! substance as an index into its globals' materials (`sbsp` collision
//! material `+0x08`; [`h1convert::materials::global_materials`] lists the
//! names). [`TABLE`] pairs the names that differ; a name Halo 2's globals
//! also have maps to itself; every other name is an error, never index 0.

use crate::{Result, invalid};

/// The Halo 2 material surfaces with no render method (or an empty name)
/// take.
pub const DEFAULT: &str = "default_material";

/// Halo 3 material name to the Halo 2 global material of the same
/// substance (the pairs the Halo 1 conversion makes for the same
/// substances: [`h1convert::materials::MATERIALS`]).
pub const TABLE: &[(&str, &str)] = &[
    ("default_material", DEFAULT),
    ("dirt", "tough_terrain_dirt"),
    ("sand", "tough_terrain_sand"),
    ("stone", "hard_terrain_stone"),
    ("snow", "soft_terrain_snow"),
    ("ice", "hard_terrain_ice"),
    ("wood", "tough_organic_wood"),
    ("metal_hollow", "hard_metal_thin"),
    ("metal_thin", "hard_metal_thin"),
    ("metal_thick", "hard_metal_thick"),
    ("rubber", "tough_inorganic_rubber"),
    ("plastic", "tough_inorganic_plastic"),
    ("glass", "brittle_glass"),
    ("water", "liquid_thin_water"),
    ("leaves", "soft_organic_plant_leafy"),
    ("force_field", "energy_shield_thick_for"),
    // Halo 3 variants with no Halo 2 namesake: the same family and
    // faction, the nearest thickness Halo 2 has. `hard_metal_*_cov_hunter`
    // and `_for_*` are character-specific in Halo 2, so a bare faction
    // variant takes the generic thin/thick metal.
    // Electric glass (energy-lit panes): Halo 2's glass is the nearest
    // brittle surface; it has no electric variant.
    ("brittle_elec_cov", "brittle_glass"),
    ("brittle_elec_for", "brittle_glass"),
    // An unbreakable pane is still glass for sound and impact.
    ("brittle_glass_for_unbreakable", "brittle_glass"),
    // Thick glass: Halo 2 has one glass material.
    ("brittle_glass_thick", "brittle_glass"),
    // Solid Forerunner metal: heavier than thin, so thick.
    ("hard_metal_solid_for", "hard_metal_thick"),
    ("hard_metal_thick_for", "hard_metal_thick"),
];

/// The Halo 2 global material name for a Halo 3 one: the table's, else
/// `h3` itself when `halo2` (Halo 2's global material names) has it. An
/// empty name is [`DEFAULT`].
pub fn halo2_name<'a>(h3: &'a str, halo2: &[String]) -> Option<&'a str> {
    let h3 = h3.trim();
    if h3.is_empty() {
        return Some(DEFAULT);
    }
    TABLE
        .iter()
        .find(|(from, _)| from.eq_ignore_ascii_case(h3))
        .map(|(_, to)| *to)
        .or_else(|| halo2.iter().any(|n| n == h3).then_some(h3))
}

/// The index in `halo2` of every Halo 3 name in `names`, in order. Names
/// with no Halo 2 material, or whose Halo 2 material the globals lack, are
/// one error naming each.
pub fn indices(names: &[&str], halo2: &[String]) -> Result<Vec<i16>> {
    let mut out = Vec::with_capacity(names.len());
    let mut missing: Vec<String> = Vec::new();
    for &h3 in names {
        let to = halo2_name(h3, halo2);
        let at = to.and_then(|to| halo2.iter().position(|n| n == to));
        match at {
            Some(i) => out.push(i as i16),
            None => {
                let what = match to {
                    Some(to) => format!("{h3:?} (Halo 2 {to:?} is not in the globals)"),
                    None => format!("{h3:?} (no Halo 2 material)"),
                };
                if !missing.contains(&what) {
                    missing.push(what);
                }
                out.push(-1);
            }
        }
    }
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(invalid(format!(
            "collision global materials with no Halo 2 global material: {}",
            missing.join(", ")
        )))
    }
}
