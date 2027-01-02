//! Halo 3's global materials, ported (docs/games/h3/geometry.md, "Global
//! materials").
//!
//! A Halo 3 collision material, physics model material or vehicle friction
//! point names its substance by a global material name (a render method's
//! `global_material_name`; a terrain's four names are picked by the
//! collision material's own `global_material_index`). Halo 2 keeps the
//! substance as an `i16` index into its globals' materials (`matg +0x150`,
//! `0xb4` each; [`h1_convert::materials::global_materials`] lists the
//! names).
//!
//! The Halo 3 import ports every Halo 3 global material ([`read_globals`])
//! into a sheet the store keeps ([`h1_convert::materials::sheet`],
//! [`sheet_out`]): element `k` is Halo 3's material `k`, with its own name,
//! parent, armor names, physics (friction, restitution, density) and
//! sweeteners (each converted as an item's effects and sounds are), and the
//! Halo 3 fields Halo 2's element has no place for in an extension past
//! its retail bytes. A build appends the sheet's elements to its globals'
//! materials (`workspace::sandbox_globals::append_materials`), so Halo 3's
//! material `k` is the build's element `N + k`, `N` Halo 2's count.
//!
//! [`globals`] is the list a conversion indexes: Halo 2's names, then Halo
//! 3's. [`index`] finds a name's Halo 3 element first (the port), then a
//! [`TABLE`] alias or Halo 2's own name for the names Halo 3's globals do
//! not have; any other name is an error, never index 0.
//!
//! [`TABLE`] is also the alias a Halo 1 or Halo 2 build of a Halo 3 level
//! uses: each element `N + k` is then a copy of the Halo 2 material
//! [`alias`] names, so the indices the level's tags hold still resolve.

use std::io::{Read, Seek};

use h1_convert::materials::{GLOBAL_MATERIALS, sheet};
use h1_store::Refs;
use h3_map::tag::{Struct, TagRef};
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::build::{Block, Fixup, FixupKind};
use map::{FourCC, TagId};
use tags::repo::TagKey;

use crate::objects::Out;
use crate::{Result, invalid};

/// The Halo 2 material surfaces with no render method (or an empty name)
/// take.
pub const DEFAULT: &str = "default_material";

/// Halo 3 material name to the Halo 2 global material of the same
/// substance (the pairs the Halo 1 conversion makes for the same
/// substances: [`h1_convert::materials::MATERIALS`]). A conversion uses it
/// for names Halo 3's globals do not have; a Halo 1 or Halo 2 build of a
/// Halo 3 level uses it to pick the Halo 2 element each ported element
/// stands in for ([`alias`]).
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
    // Valhalla's: glass's impacts and sounds; whether a surface breaks is
    // the BSP surface's own flag, not the material's.
    ("hard_terrain_glass_unbreakable", "brittle_glass"),
    // The Mongoose's tires: rubber, as Halo 3's own `rubber` row.
    ("tough_inorganic_rubber_hum_tire_mongoose", "tough_inorganic_rubber"),
    // Halo 3's weapons name a bare `metal`; its rocket a `collision`
    // material: thin metal, as Halo 2's weapons.
    ("metal", "hard_metal_thin"),
    ("collision", "hard_metal_thin"),
    // Valhalla's trees, and the Shade's hull.
    ("tough_organic_wood_tree_dynamic", "tough_organic_wood"),
    ("hard_metal_thick_cov_shade", "hard_metal_thick"),
    // The material effects' (`foot`) surfaces Halo 3's globals do not list:
    // the same substance in Halo 2's globals (a soft sand and a plastic or
    // armour a soft hit lands on take Halo 2's tough ones; the Flood's
    // carrier form is Halo 2's own).
    ("soft_terrain_sand", "tough_terrain_sand"),
    ("soft_inorganic_plastic", "tough_inorganic_plastic"),
    ("soft_tough_armor", "tough_inorganic_armor_hum"),
    // The crewman's damage record on 020_base names a material absent
    // from that map's globals. Use the human armour family for that name.
    ("soft_tough_armor_hum_kevlar", "tough_inorganic_armor_hum"),
    ("soft_floodflesh_carrierform", "tough_floodflesh_carrierform"),
];

/// The Halo 2 global material for a Halo 3 name by [`TABLE`] or by Halo 2
/// having the name itself; an empty name is [`DEFAULT`].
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

/// The list a conversion indexes: Halo 2's global material names, in
/// order, then Halo 3's ([`read_globals`]), in order.
pub fn globals(halo2: &[String], halo3: &[Material]) -> Vec<String> {
    halo2.iter().cloned().chain(halo3.iter().map(|m| m.name.clone())).collect()
}

/// The element of `globals` ([`globals`]) a Halo 3 name takes: its last
/// match (Halo 3's own, ported, where Halo 3's globals have the name), else
/// the first match of its [`TABLE`] alias. An empty name is [`DEFAULT`].
pub fn index(name: &str, globals: &[String]) -> Option<i16> {
    let n = name.trim();
    let n = if n.is_empty() { DEFAULT } else { n };
    if let Some(i) = globals.iter().rposition(|g| g == n) {
        return i16::try_from(i).ok();
    }
    if let Some(to) = TABLE.iter().find(|(from, _)| from.eq_ignore_ascii_case(n)).map(|(_, to)| *to) {
        return globals.iter().position(|g| g == to).and_then(|i| i16::try_from(i).ok());
    }
    // A name cut short is the only one it begins: the ODST's says
    // `soft_organic_flesh_hum`.
    let mut begun = globals.iter().enumerate().filter(|(_, g)| n.len() >= CUT_NAME && g.starts_with(n));
    let (i, first) = begun.next()?;
    begun.all(|(_, g)| g == first).then_some(i).and_then(|i| i16::try_from(i).ok())
}

/// The fewest characters a cut name is known by.
const CUT_NAME: usize = 12;

/// The element ([`index`]) of every name in `names`, in order. Names with
/// none are one error naming each.
pub fn indices(names: &[&str], globals: &[String]) -> Result<Vec<i16>> {
    let mut out = Vec::with_capacity(names.len());
    let mut missing: Vec<String> = Vec::new();
    for &h3 in names {
        match index(h3, globals) {
            Some(i) => out.push(i),
            None => {
                let what = match TABLE.iter().find(|(from, _)| from.eq_ignore_ascii_case(h3.trim())) {
                    Some((_, to)) => format!("{h3:?} (Halo 2 {to:?} is not in the globals)"),
                    None => format!("{h3:?} (no global material)"),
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
        Err(invalid(format!("collision global materials with no global material: {}", missing.join(", "))))
    }
}

// ---- Halo 3's globals -------------------------------------------------------

/// Halo 3's sweetener fields (`h3_map` `defs/matg.txt`), in its order: the
/// index of each in [`Material::sweeteners`].
pub const SWEETENER_FIELDS: [&str; 17] = [
    "sound_sweetener_small",
    "sound_sweetener_medium",
    "sound_sweetener_large",
    "sound_sweetener_rolling",
    "sound_sweetener_grinding",
    "sound_sweetener_melee_small",
    "sound_sweetener_melee_medium",
    "sound_sweetener_melee_large",
    "effect_sweetener_small",
    "effect_sweetener_medium",
    "effect_sweetener_large",
    "effect_sweetener_rolling",
    "effect_sweetener_grinding",
    "effect_sweetener_melee",
    "water_ripple_small",
    "water_ripple_medium",
    "water_ripple_large",
];

/// Halo 2's fourteen sweetener slots ([`sheet::SWEETENERS`]), each with
/// the Halo 3 sweetener it takes: Halo 2's one melee sound takes Halo 3's
/// medium melee; the two unnamed slots take none.
pub const HALO2_SLOTS: [Option<usize>; sheet::SWEETENER_COUNT] =
    [Some(0), Some(1), Some(2), Some(3), Some(4), Some(6), None, Some(8), Some(9), Some(10), Some(11), Some(12), Some(13), None];

/// The extension's sweeteners ([`sheet::MORE_SWEETENERS`]): Halo 3's
/// melee small and large sounds and its three water ripples.
pub const MORE_SLOTS: [usize; sheet::MORE_SWEETENER_COUNT] = [5, 7, 14, 15, 16];

/// One Halo 3 global material as its globals hold it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub name: String,
    pub parent: String,
    /// Flammable, biomass, rad xfer interior.
    pub flags: u16,
    pub general_armor: String,
    pub specific_armor: String,
    pub physics_flags: u32,
    pub friction: f32,
    pub restitution: f32,
    pub density: f32,
    /// The first water drag element: drag k, q, e; super floater, floater,
    /// neutral, sinker, super sinker. `None` when the block is empty.
    pub water_drag: Option<[f32; 8]>,
    /// Water drag elements past the first (none on the retail sheets read).
    pub more_water_drag: usize,
    pub breakable_surface: Option<(FourCc, H3Id)>,
    /// [`SWEETENER_FIELDS`], in order.
    pub sweeteners: [Option<(FourCc, H3Id)>; 17],
    /// Halo 3's sweetener inheritance flags: a set bit keeps an empty slot
    /// empty instead of taking the parent's.
    pub inheritance: u32,
    pub material_effects: Option<(FourCc, H3Id)>,
    /// Each underwater proxy: the underwater material, the proxy material.
    pub underwater: Vec<(String, String)>,
}

fn sid<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<String> {
    let id = s.int(name).ok_or_else(|| invalid(format!("globals material: no field {name}")))? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    m.string_id(id)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("globals material {name}: string id {id:#x} not in the map's table")))
}

fn reference(s: &Struct, name: &str) -> Result<Option<(FourCc, H3Id)>> {
    let r: &TagRef = s.tag_ref(name).ok_or_else(|| invalid(format!("globals material: no reference {name}")))?;
    Ok((!r.datum.is_none()).then_some((r.group, r.datum)))
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name).ok_or_else(|| invalid(format!("globals material: no float {name}")))
}

/// How things move and float in water: the drag of the first global material
/// that has one. Only the waters have (`liquid_thin_water` and its four
/// kinds, all with the same numbers), never what a body is made of.
pub fn water_drag(materials: &[Material]) -> Option<[f32; 8]> {
    materials.iter().find_map(|m| m.water_drag)
}

/// Every global material of `m`'s globals (`matg`, `h3_map` `defs/matg.txt`),
/// in Halo 3's order.
pub fn read_globals<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<Material>> {
    let id = m.singleton(FourCc::new("matg").expect("fourcc")).map_err(|e| invalid(format!("the map's globals: {e}")))?;
    let tag = m.read_typed(id)?;
    let block = tag.root.block("materials").ok_or_else(|| invalid("the globals have no materials block"))?;
    let mut out = Vec::with_capacity(block.len());
    for e in block {
        let mut sweeteners = [None; 17];
        for (slot, name) in sweeteners.iter_mut().zip(SWEETENER_FIELDS) {
            *slot = reference(e, name)?;
        }
        let drag = e.block("water_drag_properties").unwrap_or_default();
        let water_drag = match drag.first() {
            Some(d) => {
                let mut v = [0f32; 8];
                for (x, n) in v.iter_mut().zip(["drag_k", "drag_q", "drag_e", "super_floater", "floater", "neutral", "sinker", "super_sinker"]) {
                    *x = float(d, n)?;
                }
                Some(v)
            }
            None => None,
        };
        let mut underwater = Vec::new();
        for p in e.block("underwater_proxies").unwrap_or_default() {
            underwater.push((sid(m, p, "underwater_material")?, sid(m, p, "proxy_material")?));
        }
        out.push(Material {
            name: sid(m, e, "name")?,
            parent: sid(m, e, "parent_name")?,
            flags: e.int("flags").unwrap_or(0) as u16,
            general_armor: sid(m, e, "general_armor")?,
            specific_armor: sid(m, e, "specific_armor")?,
            physics_flags: e.int("physics_flags").unwrap_or(0) as u32,
            friction: float(e, "friction")?,
            restitution: float(e, "restitution")?,
            density: float(e, "density")?,
            water_drag,
            more_water_drag: drag.len().saturating_sub(1),
            breakable_surface: reference(e, "breakable_surface")?,
            sweeteners,
            inheritance: e.int("sweetener_inheritance_flags").unwrap_or(0) as u32,
            material_effects: reference(e, "material_effects")?,
            underwater,
        });
    }
    Ok(out)
}

/// The position of each material's parent (`None`: no parent, or one the
/// globals lack).
fn parents(materials: &[Material]) -> Vec<Option<usize>> {
    materials
        .iter()
        .map(|m| {
            if m.parent.is_empty() || m.parent == m.name {
                None
            } else {
                materials.iter().position(|p| p.name == m.parent)
            }
        })
        .collect()
}

/// Gives each empty sweetener whose inheritance bit is clear its parent's
/// (the parent resolved first, up the chain), as Halo 3 reads them. A
/// chain that loops stops where it meets itself.
pub fn inherit(materials: &mut [Material]) {
    let up = parents(materials);
    let n = materials.len();
    let mut done = vec![false; n];
    fn resolve(i: usize, up: &[Option<usize>], m: &mut [Material], done: &mut [bool], depth: usize) {
        if done[i] || depth > m.len() {
            return;
        }
        done[i] = true;
        let Some(p) = up[i] else { return };
        resolve(p, up, m, done, depth + 1);
        let from = m[p].sweeteners;
        let keep = m[i].inheritance;
        for (k, slot) in m[i].sweeteners.iter_mut().enumerate() {
            if slot.is_none() && keep & (1 << k) == 0 {
                *slot = from[k];
            }
        }
    }
    for i in 0..n {
        resolve(i, &up, materials, &mut done, 0);
    }
}

/// The Halo 2 global material ported material `at` stands on: its own
/// name's ([`halo2_name`]), else its parent's, up the chain, else
/// [`DEFAULT`]. Every name it gives is one of `halo2`'s, or [`DEFAULT`].
pub fn alias(at: usize, materials: &[Material], halo2: &[String]) -> String {
    let up = parents(materials);
    let mut i = Some(at);
    for _ in 0..=materials.len() {
        let Some(k) = i else { break };
        if let Some(to) = halo2_name(&materials[k].name, halo2)
            && halo2.iter().any(|n| n == to)
        {
            return to.to_owned();
        }
        i = up[k];
    }
    DEFAULT.to_owned()
}

// ---- the sheet --------------------------------------------------------------

/// A Halo 3 material as the sheet holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ported {
    pub material: Material,
    /// Its element in a build's globals: Halo 2's count plus `halo3_index`.
    pub index: i16,
    pub halo3_index: i16,
    /// The Halo 2 material it stands on ([`alias`]).
    pub alias: String,
    /// Halo 2's sweetener slots ([`HALO2_SLOTS`]), each converted tag's key.
    pub sweeteners: [Option<TagKey>; sheet::SWEETENER_COUNT],
    /// The extension's ([`MORE_SLOTS`]).
    pub more: [Option<TagKey>; sheet::MORE_SWEETENER_COUNT],
    /// The first underwater proxy as build indices, `-1` none.
    pub underwater: [i16; 2],
}

/// Ports `materials` (Halo 3's, inherited: [`inherit`]) after Halo 2's
/// `halo2` names. `slot` gives the converted key of a sweetener's tag (or
/// `None`, named by the caller). Returns the elements and what each leaves
/// out, by name.
pub fn port(
    materials: &[Material],
    halo2: &[String],
    slot: &mut dyn FnMut((FourCc, H3Id)) -> Option<TagKey>,
) -> Result<(Vec<Ported>, Vec<String>)> {
    let n = halo2.len();
    if n + materials.len() > i16::MAX as usize {
        return Err(invalid(format!(
            "{n} Halo 2 and {} Halo 3 global materials: past the i16 index",
            materials.len()
        )));
    }
    let at = |name: &str| materials.iter().position(|m| m.name == name).map_or(-1, |k| (n + k) as i16);
    let mut out = Vec::with_capacity(materials.len());
    let mut losses = Vec::new();
    for (k, m) in materials.iter().enumerate() {
        let alias = alias(k, materials, halo2);
        let mut sweeteners: [Option<TagKey>; sheet::SWEETENER_COUNT] = Default::default();
        for (to, from) in sweeteners.iter_mut().zip(HALO2_SLOTS) {
            if let Some(r) = from.and_then(|f| m.sweeteners[f]) {
                *to = slot(r);
            }
        }
        let mut more: [Option<TagKey>; sheet::MORE_SWEETENER_COUNT] = Default::default();
        for (to, from) in more.iter_mut().zip(MORE_SLOTS) {
            if let Some(r) = m.sweeteners[from] {
                *to = slot(r);
            }
        }
        if m.breakable_surface.is_some() {
            losses.push(format!("{}: its breakable surface (bsdt) is not converted: Halo 2's {alias}'s stands", m.name));
        }
        if m.material_effects.is_some() {
            losses.push(format!(
                "{}: its material effects (foot) are not converted: Halo 2's {alias}'s stand (by design: each object's own material effects carry Halo 3's, converted with the object; the global material keeps Halo 2's)",
                m.name
            ));
        }
        if m.more_water_drag > 0 {
            losses.push(format!("{}: {} water drag elements past the first left out", m.name, m.more_water_drag));
        }
        if m.underwater.len() > 1 {
            losses.push(format!("{}: {} underwater proxies past the first left out", m.name, m.underwater.len() - 1));
        }
        let underwater = match m.underwater.first() {
            Some((u, p)) => [at(u), at(p)],
            None => [-1, -1],
        };
        out.push(Ported {
            material: m.clone(),
            index: (n + k) as i16,
            halo3_index: k as i16,
            alias,
            sweeteners,
            more,
            underwater,
        });
    }
    Ok((out, losses))
}

fn put_i16(b: &mut [u8], at: usize, v: i16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// One sheet element ([`sheet::ELEMENT`] bytes) at `base` of `bytes`, its
/// string IDs and references added to `fixups`. Bytes Halo 3 gives no value
/// for are zero: a build keeps the alias's there.
pub fn write_element(p: &Ported, base: usize, bytes: &mut [u8], fixups: &mut Vec<Fixup>, refs: &mut Refs) {
    let m = &p.material;
    let b = &mut bytes[base..base + sheet::ELEMENT];
    let mut string = |at: usize, s: &str| {
        if !s.is_empty() {
            fixups.push(Fixup { offset: (base + at) as u32, kind: FixupKind::StringId(s.to_owned()) });
        }
    };
    string(sheet::NAME, &m.name);
    string(sheet::PARENT_NAME, &m.parent);
    string(sheet::GENERAL_ARMOR, &m.general_armor);
    string(sheet::SPECIFIC_ARMOR, &m.specific_armor);
    string(sheet::ALIAS, &p.alias);
    put_f32(b, sheet::FRICTION, m.friction);
    put_f32(b, sheet::RESTITUTION, m.restitution);
    put_f32(b, sheet::DENSITY, m.density);
    // Halo 3's inheritance is resolved ([`inherit`]): every slot is the
    // material's own, so Halo 2's flags stay clear.
    put_u32(b, sheet::INHERITANCE, 0);
    put_i16(b, sheet::INDEX, p.index);
    put_i16(b, sheet::HALO3_INDEX, p.halo3_index);
    put_u16(b, sheet::HALO3_FLAGS, m.flags);
    put_u32(b, sheet::PHYSICS_FLAGS, m.physics_flags);
    if let Some(d) = m.water_drag {
        for (i, v) in d.iter().enumerate() {
            put_f32(b, sheet::WATER_DRAG + 4 * i, *v);
        }
    }
    put_u32(b, sheet::HALO3_INHERITANCE, m.inheritance);
    put_i16(b, sheet::UNDERWATER, p.underwater[0]);
    put_i16(b, sheet::UNDERWATER + 2, p.underwater[1]);
    let slots = p
        .sweeteners
        .iter()
        .enumerate()
        .map(|(i, k)| (sheet::SWEETENERS + 8 * i, k))
        .chain(p.more.iter().enumerate().map(|(i, k)| (sheet::MORE_SWEETENERS + 8 * i, k)));
    for (at, k) in slots {
        let id = k.as_ref().map_or(TagId::NULL, |k| refs.id(k));
        fixups.push(Fixup { offset: (base + at) as u32, kind: FixupKind::TagRef(id) });
    }
}

/// The size of a Halo 2 globals tag's root (`tag-defs-data/defs/matg.txt`).
pub const MATG_ROOT: usize = 0x284;

/// The sheet's root length: the group's root in the tag store's Halo 3
/// format, whose engine extension area the store requires a root to reach
/// (`h1_store::Store::put`); never below [`MATG_ROOT`]. The extension's
/// bytes are zero: the sheet's data is the materials block.
pub fn sheet_root_len() -> usize {
    tags::defs::Defs::builtin()
        .group(FourCC(*b"matg"))
        .map_or(MATG_ROOT, |d| d.root_len(tags::repo::TagFormat::Halo3) as usize)
        .max(MATG_ROOT)
}

/// The sheet's root: a globals root whose materials block holds `ported`,
/// [`sheet::ELEMENT`] bytes each.
pub fn sheet_root(ported: &[Ported], refs: &mut Refs) -> Block {
    let mut bytes = vec![0u8; ported.len() * sheet::ELEMENT];
    let mut fixups = Vec::new();
    for (k, p) in ported.iter().enumerate() {
        write_element(p, k * sheet::ELEMENT, &mut bytes, &mut fixups, refs);
    }
    let mut child = Block::new(bytes);
    child.fixups = fixups;
    let mut root = Block::zeroed(sheet_root_len());
    root.fixups.push(Fixup {
        offset: GLOBAL_MATERIALS as u32,
        kind: FixupKind::Block { count: ported.len() as u32, child },
    });
    root
}

/// The sheet's key ([`sheet::PATH`]).
pub fn sheet_key() -> TagKey {
    TagKey::new(FourCC(*b"matg"), sheet::PATH.to_owned())
}

/// The sheet as a tag for the store.
pub fn sheet_out(ported: &[Ported]) -> Out {
    let mut refs = Refs::new();
    let root = sheet_root(ported, &mut refs);
    Out { key: sheet_key(), root, raw: Vec::new(), refs }
}

#[cfg(test)]
#[path = "materials_tests.rs"]
mod tests;
