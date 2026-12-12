//! The level step of `h2 import halo3`: a Halo 3 map's scenario as a Halo 2
//! scenario in the store, and the level's entry under `<store>/halo3/levels/`
//! (docs/games/h3/scenario.md, "The import's level step").
//!
//! | Input | From |
//! |---|---|
//! | the level's content: `base`, `[fog]`, `[sky]`, `[clouds]` | `content/halo3/levels/<stem>.toml` ([`content_of`]) |
//! | the item rows | `content/halo3/sandboxes/halo3.sandbox.yaml`, `content/core/sandboxes/halo2.sandbox.yaml`, `content/halo1/sandboxes/halo1.sandbox.yaml` ([`Rows`]) |
//! | the base elements | the first start, netgame flag and netgame equipment entry of the base level's scenario in the store, `h2 tags extract` ([`read_bases`]) |
//! | the collections each item names | the store's `itmc` and `vehc` under `multiplayer\` ([`Collections`]) |
//! | the base map's copies of the shared Halo 2 tags | the base level's manifest ([`entry_variants`]) |
//! | the structure BSPs and their material keys | the import's structure step |
//! | the Halo 3 items to convert | the rows of `halo3.sandbox.yaml` the map holds ([`item_step`], docs/games/h3/weapons.md, docs/games/h3/vehicles.md) |
//! | the Halo 2 vehicles a Halo 3 vehicle is written over | the store, `h2 tags extract` ([`h3_convert::vehicles::VEHICLES`]) |
//!
//! It puts the material keys the structure BSPs name: a stored Halo 3
//! shader under each `rmsh` key, the materials a native family draws
//! ([`halo3_shader`]), and a copy of [`PLACEHOLDER`] under every other
//! material key the structure BSPs and objects name; then the scenario. It records each unmapped entry of the
//! conversion as a named error under its Halo 3 tag's key, and enters the
//! level with the native sandbox [`NATIVE`], reading the base map's copies.
//! A step that cannot run (no level content, no base, a structure BSP that
//! did not convert) refuses the level with a named error under the
//! scenario's key.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use std::path::Path;

use h1_assets::sky::h1::Fog;
use h1_store::key::Game;
use h1_store::{Built, Error as StoreError, LevelEntry, LevelKind, Outcome, Source, Store};
use h3_convert::arsenal;
use h3_convert::scenario::{self, Bases, BspRef, Level, Object, Report};
use h3_map::resource::MapSet;
use map::FourCC;
use map::build::Block;
use map::scenario_layout::{BlockKind, block as layout_of};
use tags::repo::{LooseTag, TagKey, TagRepo, TagSource, Value};
use workspace::sandbox::{Row, Sandbox};

use crate::h3_store_import::{CONVERTER, Counts};

/// A Halo 3 level's native sandbox: its items are Halo 2's, and a `halo1`
/// or `halo3` build swaps them by role (the level step converts Halo 3's
/// own items for the `halo3` one, [`item_step`]).
pub const NATIVE: &str = "halo2";

/// The Halo 2 shader each placeholder material key holds.
pub const PLACEHOLDER: &str = "shaders\\invalid";

/// The authored content of a Halo 3 level.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelContent {
    /// The retail Halo 2 level whose first start, flag and item element are
    /// the bases.
    pub base: String,
    /// The level's Halo 2 fog, `[fog]`; `None` without one: its surfaces
    /// then draw under Halo 3's own atmosphere (docs/games/h3/scenario.md,
    /// "Fog and the structure").
    pub fog: Option<Fog>,
    /// The sky's fallback object-lighting colour (`sky +0x34`), `[sky]`
    /// `fallback_color`.
    pub sky_fallback: [f32; 3],
    /// The level's volumetric cloud layer, `[clouds]`: a `sky-clouds`
    /// document's fields (`sky_clouds::SkyClouds`), a field
    /// left out keeping its default; `None` without one (no clouds). Its
    /// sun is the sky's ([`clouds_document`]).
    pub clouds: Option<sky_clouds::SkyClouds>,
}

/// The content of level `stem` from the checkout's `content` folder.
pub fn content_of(content: &Path, stem: &str) -> Result<LevelContent, String> {
    let path = content.join("halo3").join("levels").join(format!("{stem}.toml"));
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e} (the level's authored content)", path.display()))?;
    parse_content(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn number(v: &toml::Value) -> Option<f32> {
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64)).map(|f| f as f32)
}

/// A level's `[fog]` table: `color`, `density`, `start`, `opaque`.
fn parse_fog(fog: &toml::Table) -> Result<Fog, String> {
    if let Some(k) = fog
        .keys()
        .find(|k| !["color", "density", "start", "opaque"].contains(&k.as_str()))
    {
        return Err(format!("[fog]: unknown key {k}"));
    }
    let num = |k: &str| fog.get(k).and_then(number).ok_or_else(|| format!("[fog]: no number {k}"));
    let color: Vec<Option<f32>> = fog
        .get("color")
        .and_then(|v| v.as_array())
        .ok_or("[fog]: no color")?
        .iter()
        .map(number)
        .collect();
    let [Some(r), Some(g), Some(b)] = color[..] else {
        return Err("[fog]: color is three numbers".into());
    };
    let fog = Fog {
        color: [r, g, b],
        max_density: num("density")?,
        start_distance: num("start")?,
        opaque_distance: num("opaque")?,
    };
    if !(fog.max_density > 0.0 && fog.max_density <= 1.0) {
        return Err(format!("[fog]: density {} is not in (0, 1]", fog.max_density));
    }
    if fog.color.iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err("[fog]: a color channel is not in [0, 1]".into());
    }
    if !(fog.start_distance >= 0.0 && fog.start_distance < fog.opaque_distance) {
        return Err(format!(
            "[fog]: start {} is not below opaque {}",
            fog.start_distance, fog.opaque_distance
        ));
    }
    Ok(fog)
}

/// Reads a level content file: `base`, an optional `[fog]` (`color`,
/// `density`, `start`, `opaque`), `[sky]` (`fallback_color`) and an
/// optional `[clouds]` (the fields of a `sky-clouds` document), nothing
/// else.
pub fn parse_content(text: &str) -> Result<LevelContent, String> {
    let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    if let Some(k) = t.keys().find(|k| !["base", "fog", "sky", "clouds"].contains(&k.as_str())) {
        return Err(format!("unknown key {k}"));
    }
    let base = t
        .get("base")
        .and_then(|v| v.as_str())
        .ok_or("no base: the retail Halo 2 level whose elements the conversion writes over")?
        .to_ascii_lowercase();
    // No [fog]: the level's surfaces draw under Halo 3's own atmosphere.
    let fog = match t.get("fog") {
        None => None,
        Some(v) => Some(parse_fog(v.as_table().ok_or("[fog] is a table")?)?),
    };
    let sky = t
        .get("sky")
        .and_then(|v| v.as_table())
        .ok_or("no [sky]: the sky's authored fallback object-lighting colour")?;
    if let Some(k) = sky.keys().find(|k| k.as_str() != "fallback_color") {
        return Err(format!("[sky]: unknown key {k}"));
    }
    let fallback: Vec<Option<f32>> = sky
        .get("fallback_color")
        .and_then(|v| v.as_array())
        .ok_or("[sky]: no fallback_color")?
        .iter()
        .map(number)
        .collect();
    let [Some(r), Some(g), Some(b)] = fallback[..] else {
        return Err("[sky]: fallback_color is three numbers".into());
    };
    if [r, g, b].iter().any(|c| !(0.0..=1.0).contains(c)) {
        return Err("[sky]: a fallback_color channel is not in [0, 1]".into());
    }
    let clouds = match t.get("clouds") {
        None => None,
        Some(v) => {
            let c: sky_clouds::SkyClouds = v.clone().try_into().map_err(|e: toml::de::Error| format!("[clouds]: {e}"))?;
            c.check().map_err(|e| format!("[clouds]: {e}"))?;
            Some(c)
        }
    };
    Ok(LevelContent { base, fog, sky_fallback: [r, g, b], clouds })
}

/// The level's cloud layer as the store keeps it beside the entry
/// (`h1_store::CLOUDS_FILE`, docs/engine/native-render/post/clouds.md,
/// "The cloud tag"): `clouds` with its fallback sun (`sun_azimuth_deg`,
/// `sun_elevation_deg`) set to `sky_sun`, the sun the level's sky names
/// (docs/games/h3/dynamic-lighting.md, "The sun"). The renderer lights the
/// clouds by that sun itself whenever the level's bundle names it; the
/// fallback holds the same direction for a game without one. `None` when
/// the level has no `[clouds]`.
pub fn clouds_document(clouds: Option<sky_clouds::SkyClouds>, sky_sun: Option<[f32; 3]>) -> Option<String> {
    let mut c = clouds?;
    if let Some([x, y, z]) = sky_sun {
        c.sun_azimuth_deg = y.atan2(x).to_degrees().rem_euclid(360.0);
        c.sun_elevation_deg = z.clamp(-1.0, 1.0).asin().to_degrees();
    }
    Some(c.to_yaml())
}

/// The sandbox rows an import reads: Halo 3's (a Halo 3 tag's role), the
/// native sandbox's (the tag placed) and Halo 1's (the tag a `halo1` build
/// swaps in).
#[derive(Clone, Debug)]
pub struct Rows {
    pub halo3: Sandbox,
    pub halo2: Sandbox,
    pub halo1: Sandbox,
}

/// The sandbox files [`Rows::read`] reads, under the checkout's `content`.
pub const ROW_FILES: [&str; 3] = [
    "halo3/sandboxes/halo3.sandbox.yaml",
    "core/sandboxes/halo2.sandbox.yaml",
    "halo1/sandboxes/halo1.sandbox.yaml",
];

impl Rows {
    /// The three files of [`ROW_FILES`].
    pub fn read(content: &Path) -> Result<Self, String> {
        let one = |rel: &str| -> Result<Sandbox, String> {
            let p = content.join(rel);
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            Sandbox::parse(rel, &text).map_err(|e| e.to_string())
        };
        Ok(Self {
            halo3: one(ROW_FILES[0])?,
            halo2: one(ROW_FILES[1])?,
            halo1: one(ROW_FILES[2])?,
        })
    }

    /// The role of a Halo 3 tag: the row of `halo3` that names it (its
    /// path or an `also`).
    pub fn role(&self, key: &TagKey) -> Option<&str> {
        self.halo3.roles.iter().find_map(|(role, row)| match row {
            Row::Tag(p) if p.key == *key || p.also.contains(key) => Some(role.as_str()),
            _ => None,
        })
    }

    fn row(s: &Sandbox, role: &str) -> Result<TagKey, String> {
        match s.role_row(role) {
            Some(Row::Tag(p)) => Ok(p.key.clone()),
            Some(Row::None) => Err(format!(
                "role {role}: {} has none for it (by design: the sandbox file lists none on purpose, with the reason beside the row)",
                s.file
            )),
            None => Err(format!("role {role}: {} has no row or alias for it", s.file)),
        }
    }

    fn role_of(&self, o: &Object) -> Result<&str, String> {
        self.role(&o.key(Game::Halo3.prefix()))
            .ok_or_else(|| format!("no row of {} names this tag", self.halo3.file))
    }

    /// The deployable kind of the item's role ([`arsenal::Deployable`]), for
    /// the equipment a unit deploys; `None` for any other item.
    pub fn deployable(&self, o: &Object) -> Option<arsenal::Deployable> {
        self.role_of(o).ok().and_then(arsenal::Deployable::of_role).filter(|d| d.deployed())
    }

    /// Whether the item is a Halo 3 spike or firebomb grenade pickup, which a level
    /// places through the collection the item step wrote for it.
    pub fn own_grenade(&self, o: &Object) -> bool {
        matches!(self.role_of(o), Ok("equipment.grenade.spike" | "equipment.grenade.firebomb"))
    }

    /// The Halo 2 tag an item placement places: what the conversion names.
    pub fn halo2(&self, o: &Object) -> Result<TagKey, String> {
        Self::row(&self.halo2, self.role_of(o)?)
    }

    /// The variant name the Halo 2 row of the item's role gives the placed
    /// object (the rocket warthog's `gauss`); `None` for a row with none.
    pub fn halo2_variant(&self, o: &Object) -> Option<&str> {
        match self.halo2.role_row(self.role_of(o).ok()?) {
            Some(Row::Tag(p)) => p.variant.as_deref(),
            _ => None,
        }
    }

    /// The Halo 1 tag a `halo1` build swaps in for the item: the Halo 1 row
    /// of the role the build reads off the Halo 2 tag placed (the first row
    /// of the Halo 2 file naming it, as `workspace::sandbox::resolve` keys
    /// them), which is not always the Halo 3 tag's own role.
    pub fn halo1(&self, o: &Object) -> Result<TagKey, String> {
        let h2 = self.halo2(o)?;
        let role = self
            .halo2
            .roles
            .iter()
            .find_map(|(role, row)| match row {
                Row::Tag(p) if p.key == h2 || p.also.contains(&h2) => Some(role.as_str()),
                _ => None,
            })
            .ok_or_else(|| format!("{h2}: no row of {} names it", self.halo2.file))?;
        Self::row(&self.halo1, role)
    }
}

/// The item rows of a converted scenario: per Halo 3 item tag placed, its
/// role and its Halo 2 and Halo 1 tags (each line the report prints), and
/// each item a `halo1` build does not place, as an unmapped entry.
pub fn item_rows(rows: &Rows, src: &scenario::Source) -> (Vec<String>, Vec<(TagKey, String)>) {
    let objects: BTreeSet<&Object> = src
        .placements
        .iter()
        .filter(|p| matches!(p.block, "weapons" | "equipment" | "vehicles"))
        .filter_map(|p| p.object.as_ref())
        .collect();
    let mut lines = Vec::new();
    let mut misses = Vec::new();
    for o in objects {
        let key = o.key(Game::Halo3.prefix());
        let Ok(role) = rows.role_of(o) else {
            continue;
        };
        let (h2, h1) = (rows.halo2(o), rows.halo1(o));
        let show = |r: &Result<TagKey, String>| match r {
            Ok(k) => k.to_string(),
            Err(_) => "-".to_owned(),
        };
        lines.push(format!("{key}: {role}: halo2 {}, halo1 {}", show(&h2), show(&h1)));
        if let (Ok(_), Err(why)) = (&h2, &h1) {
            misses.push((key, format!("not placed under the halo1 sandbox: {why}")));
        }
    }
    (lines, misses)
}

/// The vehicle objects a scenario places.
fn vehicle_rows(src: &scenario::Source) -> BTreeSet<Object> {
    src.placements.iter().filter(|p| p.block == "vehicles").filter_map(|p| p.object.clone()).collect()
}

/// The folder of the retail Halo 2 multiplayer collections
/// (`multiplayer\single_weapons\smg`, `multiplayer\powerups\...`).
pub const COLLECTIONS: &str = "multiplayer\\";

/// The retail Halo 2 collections (`itmc`, `vehc`) under [`COLLECTIONS`]
/// that hold one entry, by the tag of that entry. A Halo 3 item names the
/// collection of its Halo 2 tag: the netgame equipment spawner and the
/// starting equipment place nothing from a bare `weap` or `eqip`
/// (docs/games/h3/scenario.md, "Items: the sandbox rows").
#[derive(Clone, Debug, Default)]
pub struct Collections(BTreeMap<TagKey, Vec<(TagKey, String)>>);

impl Collections {
    /// The collections of `src`'s keys.
    pub fn read(src: &mut dyn TagSource) -> Result<Self, String> {
        let mut by: BTreeMap<TagKey, Vec<(TagKey, String)>> = BTreeMap::new();
        let mut keys: Vec<TagKey> = src
            .keys()
            .into_iter()
            .filter(|k| {
                matches!(&k.group.0, b"itmc" | b"vehc")
                    && (k.path.starts_with(COLLECTIONS) || k.path.starts_with(&format!("{}{COLLECTIONS}", Game::Halo3.prefix())))
            })
            .collect();
        keys.sort();
        for key in keys {
            let tag = src
                .read(&key)
                .map_err(|e| format!("{key}: {e}"))?
                .ok_or_else(|| format!("the store has no {key}"))?;
            if let Some((item, variant)) = Self::only_entry(&tag) {
                by.entry(item).or_default().push((key, variant));
            }
        }
        Ok(Self(by))
    }

    /// The tag a collection's one entry names, and its variant name (empty
    /// for none); `None` for another count.
    fn only_entry(tag: &LooseTag) -> Option<(TagKey, String)> {
        let tree = tag.tree()?;
        let root = tree.nodes.first()?;
        let child = root.fields.iter().find_map(|(at, v)| match v {
            Value::Block(i) if *at == 0 => Some(*i as usize),
            _ => None,
        })?;
        let entries = tree.nodes.get(child)?;
        if entries.count != 1 {
            return None;
        }
        let mut refs = entries.fields.iter().filter_map(|(_, v)| match v {
            Value::Ref(k) => Some(k.clone()),
            _ => None,
        });
        let item = refs.next()?;
        if refs.next().is_some() {
            return None;
        }
        let variant = entries
            .fields
            .iter()
            .find_map(|(_, v)| match v {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_default();
        Some((item, variant))
    }

    /// The collection holding `item` alone, with the variant the placement
    /// takes (`variant`, the sandbox row's; `None` is the entry with no
    /// variant). Several collections hold one tag when they differ by the
    /// entry's variant (the warthog: `single_vehicles\warthog` and
    /// `warthog_gauss`, whose entry names the `gauss` variant): the one
    /// whose entry carries the variant is it, and with no variant the one
    /// with none, or else the one named for the tag's own folder. None, or
    /// more than one still left, is an error naming them.
    pub fn of(&self, item: &TagKey, variant: Option<&str>) -> Result<TagKey, String> {
        let all = self.0.get(item).map(Vec::as_slice).unwrap_or(&[]);
        let want = variant.unwrap_or("");
        let last = |p: &str| p.rsplit('\\').next().unwrap_or("").to_owned();
        let own = last(&item.path);
        let mut left: Vec<&(TagKey, String)> = all.iter().filter(|(_, v)| v.eq_ignore_ascii_case(want)).collect();
        if left.is_empty() && variant.is_none() {
            left = all.iter().collect();
        }
        if left.len() > 1 {
            let named: Vec<_> = left.iter().copied().filter(|(k, _)| last(&k.path) == own).collect();
            if !named.is_empty() {
                left = named;
            }
        }
        match left.as_slice() {
            [(one, _)] => Ok(one.clone()),
            [] if variant.is_some() && !all.is_empty() => Err(format!(
                "{item}: no collection holds it alone with variant {want:?} ({})",
                all.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>().join(", ")
            )),
            [] => Err(format!("{item}: no collection under {COLLECTIONS} holds it alone")),
            many => Err(format!(
                "{item}: {} collections hold it alone ({})",
                many.len(),
                many.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>().join(", ")
            )),
        }
    }
}

/// The base elements: the first start, netgame flag and netgame equipment
/// entry of `base`'s scenario in the store at `root`.
pub fn read_bases(root: &Path, base: &str) -> Result<Bases, String> {
    let extracted = TagRepo::open(root).is_ok_and(|r| r.has_manifest(base));
    if !extracted {
        return Err(format!(
            "the store has no {base}, the level's base (content: base): run h2 tags extract"
        ));
    }
    let mut repo = TagRepo::for_map(root, base).map_err(|e| format!("{base}: {e}"))?;
    let key = repo
        .manifest(base)
        .map_err(|e| format!("{base}: {e}"))?
        .scenario
        .ok_or_else(|| format!("{base}: its manifest names no scenario"))?;
    let tag = TagSource::read(&mut repo, &key)
        .map_err(|e| format!("{key}: {e}"))?
        .ok_or_else(|| format!("the store has no {key}"))?;
    bases_of(&tag)
}

/// [`read_bases`] of a scenario tag. A base element names no tag (but the
/// item reference the conversion writes) and no block; its string IDs are
/// kept as fixups.
pub fn bases_of(tag: &LooseTag) -> Result<Bases, String> {
    let key = &tag.key;
    let tree = tag.tree().ok_or_else(|| format!("{key}: an alias, not a tree"))?;
    let root = tree.nodes.first().ok_or_else(|| format!("{key}: no root"))?;
    let element = |kind: BlockKind, what: &str, item_ref: Option<u32>| -> Result<Block, String> {
        let l = layout_of(kind);
        let child = root
            .fields
            .iter()
            .find_map(|(at, v)| match v {
                Value::Block(i) if *at == l.offset => Some(*i as usize),
                _ => None,
            })
            .ok_or_else(|| format!("{key}: no {what} (+{:#x})", l.offset))?;
        let node = tree
            .nodes
            .get(child)
            .ok_or_else(|| format!("{key}: {what}: node {child} past the tree"))?;
        let stride = l.stride as usize;
        if node.count == 0 || node.size != l.stride || node.bytes.len() < stride {
            return Err(format!(
                "{key}: {what}: {} elements of {:#x} bytes, not one or more of {stride:#x}",
                node.count, node.size
            ));
        }
        let mut b = Block::new(node.bytes[..stride].to_vec());
        for (at, v) in node.fields.iter().filter(|(at, _)| (*at as usize) < stride) {
            match v {
                Value::String(s) => {
                    b.string_id(*at, s);
                }
                Value::Ref(_) if item_ref.is_some_and(|r| (r..r + 8).contains(at)) => {}
                other => {
                    return Err(format!(
                        "{key}: the first {what} has {other:?} at +{at:#x}: a base names no tag and no block"
                    ));
                }
            }
        }
        Ok(b)
    };
    Ok(Bases {
        start: element(BlockKind::StartingLocations, "starting location", None)?,
        flag: element(BlockKind::NetgameFlags, "netgame flag", None)?,
        item: element(BlockKind::NetgameEquipment, "netgame equipment entry", Some(scenario::item::ITEM))?,
    })
}

/// What the level step did.
#[derive(Clone, Debug, Default)]
pub struct LevelStep {
    /// The scenario's key, once read.
    pub scenario: Option<TagKey>,
    /// The conversion's report: what it wrote and each unmapped entry.
    pub report: Option<Report>,
    /// Per Halo 3 item tag placed: its role and its Halo 2 and Halo 1 tags.
    pub rows: Vec<String>,
    /// The placeholder shaders put.
    pub shaders: Counts,
    /// The Halo 3 shaders a native family draws, put (`rmsh` keys,
    /// [`halo3_shader`]).
    pub native_shaders: Counts,
    /// Each native shader's bitmap the store lacks, and each that did not
    /// convert: key and why.
    pub native_losses: Vec<(TagKey, String)>,
    /// The render method paths (no `halo3\` prefix, no chart) of the
    /// native shaders the object models name: their maps join each BSP's
    /// texture pack (docs/games/h3/materials.md, "Object materials").
    pub object_methods: BTreeSet<String>,
    /// The object and sky tags put (`scen`, `mach`, `bloc`, `hlmt`, `mode`, `coll`, `phmo`, `jmad`, `sky `).
    pub objects: Counts,
    /// Objects and skies converted, and those that did not convert.
    pub objects_converted: usize,
    pub objects_failed: usize,
    /// The Halo 3 item tags put (`weap`, `eqip`, `proj`, `jpt!` and their
    /// `hlmt`, `mode`, `coll`, `jmad`; [`item_step`]).
    pub items: Counts,
    /// Halo 3 global materials ported into the sheet ([`material_step`]).
    pub materials_ported: usize,
    /// Halo 3 sandbox rows converted, not converted, and not in the map.
    pub items_converted: usize,
    pub items_failed: usize,
    pub items_absent: usize,
    /// The scenario put.
    pub tags: Counts,
    /// The unmapped entries recorded as errors, one per key, merged.
    pub unmapped: Vec<(TagKey, String)>,
    /// The same entries one loss each: the tag it concerns (the shader, the
    /// object, the placed tag) and its reason, unmerged
    /// ([`crate::h3_store_losses`]).
    pub losses: Vec<(TagKey, String)>,
    /// Whether the level was entered.
    pub entered: bool,
    /// Why it was not, each named.
    pub refused: Vec<String>,
}

impl LevelStep {
    /// The line the import prints.
    pub fn line(&self) -> String {
        let Some(r) = &self.report else {
            return "level refused".to_owned();
        };
        let state = if self.entered { "entered" } else { "refused" };
        format!(
            "level {state}: {} starts, {} netgame flags, {} items, {} starting equipment; {} scenery ({} objects), {} machines ({} objects), {} crates ({} objects), {} sound scenery ({} ssce), {} skies; {} objects or skies converted, {} not; {} object tags; {} Halo 3 items converted, {} not, {} not in the map; {} item tags; {} Halo 3 global materials ported; {} placements not placed, {} unmapped tag(s); {} placeholder shaders, {} native Halo 3 shaders",
            r.starts,
            r.flag_count(),
            r.items,
            r.starting,
            r.scenery,
            r.scenery_palette,
            r.machines,
            r.machine_palette,
            r.crates,
            r.crate_palette,
            r.sound_scenery,
            r.sound_scenery_palette,
            r.skies,
            self.objects_converted,
            self.objects_failed,
            self.objects.new + self.objects.reused + self.objects.variant,
            self.items_converted,
            self.items_failed,
            self.items_absent,
            self.items.new + self.items.reused + self.items.variant,
            self.materials_ported,
            r.dropped(),
            self.unmapped.len(),
            self.shaders.new + self.shaders.reused + self.shaders.variant,
            self.native_shaders.new + self.native_shaders.reused + self.native_shaders.variant
        )
    }
}

/// What the level step is given.
pub struct LevelInputs<'a> {
    /// The checkout's `content` folder.
    pub content: &'a Path,
    /// The store's root (`<data>/tags`).
    pub root: &'a Path,
    /// The structure BSPs, in the scenario's order; `None` for one that did
    /// not convert.
    pub bsps: &'a [Option<BspRef>],
    /// The material keys the structure BSPs name.
    pub materials: &'a BTreeSet<TagKey>,
    /// The global material names a conversion indexes, in order: Halo 2's,
    /// then the map's Halo 3 ones (`h3_convert::materials::globals`).
    pub globals: &'a [String],
    /// How many of `globals` are Halo 2's: the build's element of Halo 3
    /// material `k` is this plus `k`.
    pub halo2_materials: usize,
    /// Halo 2's compiled particle stems the items' effects are built on
    /// (`None`: their particle systems are left out, named).
    pub particles: Option<&'a [h1_objects::particles::ParticleShader]>,
    /// The map's Halo 3 global materials, as read
    /// (`h3_convert::materials::read_globals`).
    pub halo3_materials: &'a [h3_convert::materials::Material],
    /// The sound keys the sounds step stored (`lsnd`, `snd!`, `snde`): a
    /// sound scenery attaches only a looping sound it holds.
    pub sounds: &'a BTreeSet<TagKey>,
    /// What the disc says of the level for the map list (its names and
    /// descriptions: [`crate::h3_store_info`]); the entry also takes the teams
    /// per game type from the converted scenario.
    pub info: &'a h1_store::LevelInfo,
}

fn note_variant(variants: &mut BTreeMap<TagKey, String>, k: &TagKey, out: &Outcome) {
    match out {
        Outcome::Variant(v) | Outcome::Reused { variant: Some(v) } => {
            variants.insert(k.clone(), v.clone());
        }
        _ => {}
    }
}

/// The variants a level entry names: every key the base map `base` holds
/// as a variant (its manifest), then the import's own (`own`), which win.
///
/// The build on load reads the main file of any key the entry does not
/// name, and a key's main file is the first map's copy in extraction order:
/// `mainmenu`'s for the keys the menu shares. Its globals, multiplayer
/// globals (no runtime lists) and player HUD are the menu's stubs, and no
/// multiplayer game starts on them. The base, a retail multiplayer map,
/// holds the copies a multiplayer level reads.
pub fn entry_variants(
    root: &Path,
    base: &str,
    own: &BTreeMap<TagKey, String>,
) -> Result<BTreeMap<TagKey, String>, String> {
    let repo = TagRepo::open(root).map_err(|e| format!("{base}: {e}"))?;
    let m = repo
        .manifest(base)
        .map_err(|e| format!("{base}, the level's base: its manifest: {e}"))?;
    let mut out: BTreeMap<TagKey, String> = m.tags.into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
    out.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
    Ok(out)
}

/// The level step for the map of `set`. `variants` holds the keys the
/// import's earlier steps stored as variants; the entry records them.
pub fn level<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    variants: &mut BTreeMap<TagKey, String>,
) -> LevelStep {
    let mut step = LevelStep::default();
    if let Err(why) = convert_and_enter(store, source, set, inputs, variants, &mut step) {
        let stem = &source.stem;
        if let Some(k) = &step.scenario {
            let _ = store.record_error(stem, k, &why);
            let _ = store.refuse_level(stem, std::slice::from_ref(k));
        }
        step.entered = false;
        step.refused.push(format!("{stem}: {why}"));
    }
    step
}

fn convert_and_enter<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    let stem = source.stem.clone();
    let prefix = Game::Halo3.prefix();
    let m = &mut set.main;
    let id = m
        .singleton(h3_map::FourCc::new("scnr").expect("fourcc"))
        .map_err(|e| format!("the map's scenario: {e}"))?;
    let path = m.tag_name(id).ok_or("the scenario has no name")?.to_owned();
    let key = TagKey::new(FourCC(*b"scnr"), format!("{prefix}{}", path.to_ascii_lowercase()));
    step.scenario = Some(key.clone());
    let scnr = m.read_typed(id).map_err(|e| format!("reading {path}: {e}"))?;
    let mut src = scenario::read(m, &scnr.root, &path).map_err(|e| e.to_string())?;
    scenario::read_flock_params(m, &mut src);
    let env_losses = environment_objects(set, &mut src);

    let content = content_of(inputs.content, &stem)?;
    let rows = Rows::read(inputs.content)?;
    let bases = read_bases(inputs.root, &content.base)?;
    let mut bsps = Vec::new();
    for (n, b) in inputs.bsps.iter().enumerate() {
        bsps.push(
            b.clone()
                .ok_or_else(|| format!("structure BSP {n} did not convert (its error is listed)"))?,
        );
    }

    // The objects and skies, before the placeholders: their render models
    // name more material keys.
    let mut objects = object_step(store, source, set, inputs, &src, content.sky_fallback, variants, step);
    objects.losses.extend(env_losses);
    character_step(store, source, set, inputs.globals, inputs.particles, &mut objects, variants, step);
    sound_scenery_step(store, source, set, inputs, &src, &mut objects, variants, step);
    effect_scenery_step(store, source, set, inputs, &src, &mut objects, variants, step);
    // The Halo 3 items the halo3 sandbox swaps in, after the objects: they
    // share its written keys, and their render models name material keys.
    let mut item_losses = item_step(store, source, set, inputs, &rows, &mut objects, variants, step);
    // Halo 3's global materials, ported: the sheet a build appends to its
    // globals' materials, whose elements the indices above name.
    item_losses.extend(material_step(store, source, set, inputs, &mut objects, variants, step));
    // The map's leaf systems (`lswd`) and muffins (`mffn`): Halo 2 has no
    // form that carries either, so each is a named loss, not a silent skip
    // (h3_convert::ambient).
    objects.losses.extend(h3_convert::ambient::losses(&mut set.main, prefix));
    // A level without its sheet cannot build (its collision and models
    // index past Halo 2's materials): refuse it here, saying why, rather
    // than enter a level the loader then fails on.
    let sheet = h3_convert::materials::sheet_key();
    if !objects.written.contains_key(&sheet) {
        let why: Vec<&str> = item_losses
            .iter()
            .filter(|(k, w)| *k == sheet && (w.starts_with("the sheet is not stored") || w.starts_with("not ported")))
            .map(|(_, w)| w.as_str())
            .collect();
        return Err(format!(
            "the global materials sheet ({}) was not written: {}; fix the cause and run h2 import halo3 --force",
            sheet.path,
            if why.is_empty() { "no reason recorded".to_owned() } else { why.join("; ") }
        ));
    }
    let mut material_keys = inputs.materials.clone();
    material_keys.extend(objects.materials.iter().cloned());
    step.object_methods = object_methods(&objects.materials);

    store_materials(store, source, set, &material_keys, variants, step)?;

    let mut collections = Collections::read(store.repo())?;
    // A vehicle Halo 2's multiplayer collections do not hold alone (the
    // Covenant turret, the Shade's and every turret's Halo 2 stand-in) is
    // placed through a one-entry collection the import writes for it.
    let mut wrote = false;
    for o in vehicle_rows(&src) {
        let Ok(h2) = rows.halo2(&o) else { continue };
        if &h2.group.0 != b"vehi" || rows.halo2_variant(&o).is_some() || collections.of(&h2, None).is_ok() {
            continue;
        }
        let out = arsenal::vehicle_collection(Game::Halo3.prefix(), &h2).map_err(|e| format!("{h2}: {e}"))?;
        let built = out.to_store().map_err(|e| format!("{}: {e}", out.key))?;
        let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", out.key))?;
        step.items.add(&put);
        wrote = true;
    }
    if wrote {
        collections = Collections::read(store.repo())?;
    }
    // A deployable has no Halo 2 tag to name: its placement names the collection the item step wrote
    // for it, which a `halo2` build drops and a `halo3` build places.
    let items = |o: &Object| match rows.halo2(o) {
        // The spike and firebomb pickups: the Halo 2 row is the plasma grenade, which a `halo2`
        // build swaps the pickup's collection back to.
        _ if rows.own_grenade(o) => collections.of(&o.key(Game::Halo3.prefix()), None),
        Ok(h2) => collections.of(&h2, rows.halo2_variant(o)),
        Err(why) => match rows.deployable(o) {
            Some(_) => collections.of(&o.key(Game::Halo3.prefix()), None),
            None => Err(why),
        },
    };
    let placed = |o: &Object| {
        objects.placed.get(o).cloned().unwrap_or_else(|| Err("the object step did not reach it".into()))
    };
    let skies = |o: &Object| {
        objects.skies.get(o).cloned().unwrap_or_else(|| Err("the object step did not reach it".into()))
    };
    let sounds = |o: &Object| {
        objects.sounds.get(o).cloned().unwrap_or_else(|| Err("the sound scenery step did not reach it".into()))
    };
    let level = Level {
        key: key.clone(),
        bsps: &bsps,
        fog: content.fog,
        bases: &bases,
        items: &items,
        objects: &placed,
        skies: &skies,
        sound_scenery: &sounds,
    };
    let c = scenario::convert(&src, &level).map_err(|e| e.to_string())?;
    let built = c.to_store().map_err(|e| e.to_string())?;
    let out = store
        .put_built(source, CONVERTER, &built)
        .map_err(|e| format!("{key}: {e}"))?;
    step.tags.add(&out);
    note_variant(variants, &key, &out);

    // Each unmapped entry is a named error under its Halo 3 tag's key: the
    // level does not reach those keys, so they refuse nothing. A key the
    // object step wrote (a placed scenery object, its model) is one the
    // level reaches: its entries go under the scenario's `objects` key
    // instead, each naming the tag ([`losses_key`]).
    let (lines, halo1_misses) = item_rows(&rows, &src);
    step.rows = lines;
    let mut merged: BTreeMap<TagKey, Vec<String>> = BTreeMap::new();
    let mut lost: Vec<(TagKey, String)> = Vec::new();
    let notes = losses_key(&path);
    let mut note = |k: TagKey, why: String| {
        lost.push((k.clone(), why.clone()));
        // A by-design difference is a loss in `losses.txt`, not an error.
        if crate::h3_store_losses::is_by_design(&why) {
            return;
        }
        if objects.written.contains_key(&k) {
            merged.entry(notes.clone()).or_default().push(format!("{k}: {why}"));
        } else {
            merged.entry(k).or_default().push(why);
        }
    };
    for u in &c.report.unmapped {
        let what = if u.dropped { "not placed" } else { "placed without" };
        let n = if u.count == 1 { String::new() } else { format!(" (x{})", u.count) };
        note(u.key.clone(), format!("{what}{n}: {}", u.why));
    }
    for (k, why) in halo1_misses {
        note(k, why);
    }
    for (k, why) in &objects.losses {
        note(k.clone(), why.clone());
    }
    // The items: no level reaches them but a halo3 build, so their losses
    // go under the scenario's `items` key, each naming the tag; an item
    // that did not convert is an error under its own key (its sandbox row
    // is then unavailable, and named so).
    let items = items_key(&path);
    for (k, why) in item_losses {
        lost.push((k.clone(), why.clone()));
        if crate::h3_store_losses::is_by_design(&why) {
            continue;
        }
        if objects.written.contains_key(&k) {
            merged.entry(items.clone()).or_default().push(format!("{k}: {why}"));
        } else {
            merged.entry(k).or_default().push(why);
        }
    }
    // A native shader's key is one the level reaches: its losses go under
    // the scenario's `objects` key, each naming the shader.
    for (k, why) in &step.native_losses {
        lost.push((k.clone(), why.clone()));
        merged.entry(notes.clone()).or_default().push(format!("{k}: {why}"));
    }
    step.losses = lost;
    for (k, whys) in merged {
        let why = whys.join("; ");
        store.record_error(&stem, &k, &why).map_err(|e| e.to_string())?;
        step.unmapped.push((k, why));
    }
    step.report = Some(c.report);

    let entry = LevelEntry {
        stem: stem.clone(),
        kind: LevelKind::Multiplayer,
        source: source.kind,
        sandbox: NATIVE.into(),
        scenario: key.clone(),
        variants: entry_variants(inputs.root, &content.base, variants)?,
        info: h1_store::LevelInfo {
            teams: step.report.as_ref().map(|r| r.game_type_teams().to_vec()).unwrap_or_default(),
            ..inputs.info.clone()
        },
    };
    match store.add_level(entry) {
        Ok(()) => {
            step.entered = true;
            // The level's cloud layer (`[clouds]`), lit by the sky's sun; a
            // level with none removes a stale one. What does not read is
            // named, as the Halo 1 import names its clouds; the level stands.
            let sun = match content.clouds {
                None => Ok(None),
                Some(_) => h3_convert::lighting::sky_sun(set, &scnr.root, 0).map_err(|e| e.to_string()).and_then(|s| s.map(|s| Some(s.direction))),
            };
            if let Err(why) = &sun {
                eprintln!("{stem}: the clouds' sun: {why}; they keep the [clouds] azimuth and elevation");
            }
            if let Err(e) = store.put_level_clouds(&stem, clouds_document(content.clouds, sun.ok().flatten()).as_deref()) {
                eprintln!("{stem}: the cloud layer not written: {e}");
            }
            Ok(())
        }
        Err(StoreError::Errored { keys, .. }) => {
            let named: Vec<String> = keys.iter().map(|k| format!("the closure reaches {k}, which errored")).collect();
            Err(named.join("; "))
        }
        Err(StoreError::Missing { keys, .. }) => {
            let mut named = Vec::new();
            for (k, by) in keys {
                let text = format!("the store has no {k} (named by {by})");
                let _ = store.record_error(&stem, &k, &text);
                named.push(text);
            }
            Err(named.join("; "))
        }
        Err(e) => Err(e.to_string()),
    }
}

fn store_materials<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    material_keys: &BTreeSet<TagKey>,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    // The placeholder shaders: the structure's and the objects' material
    // keys, each a copy of Halo 2's invalid shader.
    let invalid = TagKey::new(FourCC(*b"shad"), PLACEHOLDER);
    let shader = TagSource::read(store.repo(), &invalid)
        .map_err(|e| format!("{invalid}: {e}"))?
        .ok_or_else(|| format!("the store has no {invalid}, the placeholder material: run h2 tags extract"))?;
    let tree = shader.tree().ok_or_else(|| format!("{invalid}: an alias, not a tree"))?;
    let mut templates: Vec<TagKey> = Vec::new();
    for n in &tree.nodes {
        for (_, v) in &n.fields {
            if let Value::Ref(k) = v
                && !Game::Halo3.owns(k)
                && !templates.contains(k)
            {
                templates.push(k.clone());
            }
        }
    }
    for k in material_keys {
        if k.group == h3_tags::shader::GROUP {
            let built = halo3_shader(&mut set.main, k);
            match built.and_then(|(b, lost)| {
                let out = store.put_built(source, CONVERTER, &b).map_err(|e| format!("{k}: {e}"))?;
                Ok((out, lost))
            }) {
                Ok((out, lost)) => {
                    step.native_shaders.add(&out);
                    note_variant(variants, k, &out);
                    step.native_losses.extend(lost.into_iter().map(|why| (k.clone(), why)));
                }
                Err(why) => step.native_losses.push((k.clone(), format!("not stored: {why}"))),
            }
            continue;
        }
        let built = Built {
            tag: LooseTag { key: k.clone(), body: shader.body.clone() },
            raws: Vec::new(),
            templates: templates.clone(),
        };
        let out = store
            .put_built(source, CONVERTER, &built)
            .map_err(|e| format!("{k}: {e}"))?;
        step.shaders.add(&out);
        note_variant(variants, k, &out);
    }

    Ok(())
}

/// Import the campaign cast as shared assets. The donor owns every
/// resource index. Its scenario, structure and map list entry are unused.
pub(crate) fn ai_characters<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    globals: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    step: &mut LevelStep,
) -> Result<(), String> {
    let mut out = Objects::default();
    let mut sounds = ItemSounds::new(set).ok();
    let mut variants = BTreeMap::new();
    for unit in h3_convert::characters::AI_UNITS {
        character_unit_step(
            store, source, set, globals, &mut out, &mut variants, step,
            unit.role, CharacterUnit::Ai(unit), sounds.as_mut(), particles,
        );
    }
    step.losses.extend(out.losses);
    store_materials(store, source, set, &out.materials, &mut variants, step)
}

/// The render method paths of the native shaders among `keys` (group
/// `rmsh`): the path without the `halo3\` prefix and the chart suffix.
pub fn object_methods(keys: &BTreeSet<TagKey>) -> BTreeSet<String> {
    let prefix = Game::Halo3.prefix();
    keys.iter()
        .filter(|k| k.group == h3_tags::shader::GROUP)
        .filter_map(|k| h3_convert::shader::Chart::split(&k.path).map(|(base, _)| base.strip_prefix(prefix).unwrap_or(base).to_owned()))
        .collect()
}

/// The key the losses of tags the level reaches are recorded under: the
/// scenario's path and `objects`, as a `scnr` the level never names.
pub fn losses_key(scenario: &str) -> TagKey {
    TagKey::new(FourCC(*b"scnr"), format!("{}{}\\objects", Game::Halo3.prefix(), scenario.to_ascii_lowercase()))
}

/// The key the losses of the converted Halo 3 items are recorded under:
/// the scenario's path and `items`, as a `scnr` the level never names.
pub fn items_key(scenario: &str) -> TagKey {
    TagKey::new(FourCC(*b"scnr"), format!("{}{}\\items", Game::Halo3.prefix(), scenario.to_ascii_lowercase()))
}

/// What a Halo 3 sandbox row converts as: a weapon, a grenade of Halo 2's
/// type by its role, a red or blue powerup, or Halo 3's own equipment (the
/// deployables, the custom powerup; [`arsenal::Deployable`]); `None` for
/// equipment with no conversion (Halo 3's spike and firebomb grenades, which
/// the globals' table converts).
pub fn item_kind(group: FourCC, role: &str) -> Option<arsenal::ItemKind> {
    use arsenal::{EquipmentKind, ItemKind};
    match (&group.0, role) {
        (b"weap", _) => Some(ItemKind::Weapon),
        (b"eqip", "equipment.grenade.frag") => Some(ItemKind::Equipment(EquipmentKind::Grenade(0))),
        (b"eqip", "equipment.grenade.plasma") => Some(ItemKind::Equipment(EquipmentKind::Grenade(1))),
        (b"eqip", "equipment.grenade.spike") => Some(ItemKind::Equipment(EquipmentKind::Grenade(2))),
        (b"eqip", "equipment.grenade.firebomb") => Some(ItemKind::Equipment(EquipmentKind::Grenade(3))),
        (b"eqip", "equipment.over.shield" | "equipment.camouflage") => Some(ItemKind::Equipment(EquipmentKind::Powerup)),
        // The deployables and the custom powerup: Halo 3's own equipment, run by `h3_sim::equipment`.
        (b"eqip", role) => arsenal::Deployable::of_role(role).map(|d| ItemKind::Equipment(EquipmentKind::Deployable(d))),
        _ => None,
    }
}

/// Converts the weapon, equipment or vehicle ([`vehicle_item`]) of each row
/// of the Halo 3 sandbox file the map holds ([`h3_convert::arsenal`]) and
/// puts its tags: what a build
/// for the `halo3` sandbox swaps in. A key the object step or an earlier
/// item wrote is put once, as there. Returns the losses by Halo 3 key; an
/// item that does not convert is one, under its row's key.
#[allow(clippy::too_many_arguments)]
fn item_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    rows: &Rows,
    objects: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Vec<(TagKey, String)> {
    let prefix = Game::Halo3.prefix();
    let mut losses = Vec::new();
    let mut sounds = match ItemSounds::new(set) {
        Ok(s) => Some(s),
        Err(why) => {
            let at = step.scenario.as_ref().map_or_else(|| TagKey::new(FourCC(*b"scnr"), source.stem.clone()), |k| items_key(k.path.strip_prefix(prefix).unwrap_or(&k.path)));
            losses.push((at, format!("item sounds not converted: {why}")));
            None
        }
    };
    for (role, row) in &rows.halo3.roles {
        let Row::Tag(p) = row else { continue };
        let key = &p.key;
        if key.group == FourCC(*b"vehi") {
            let path = key.path.strip_prefix(prefix).unwrap_or(&key.path);
            let Some(id) = h3_map::FourCc::new("vehi").and_then(|g| set.main.find_tag(path, g)) else {
                step.items_absent += 1;
                continue;
            };
            let done = vehicle_item(
                store,
                source,
                set,
                inputs.globals,
                inputs.particles,
                key,
                id,
                sounds.as_mut(),
                objects,
                variants,
                step,
                &mut losses,
            );
            match done {
                Ok(()) => step.items_converted += 1,
                Err(why) => {
                    step.items_failed += 1;
                    losses.push((key.clone(), format!("role {role}: not converted: {why}")));
                }
            }
            continue;
        }
        let Some(kind) = item_kind(key.group, role) else {
            losses.push((key.clone(), format!("role {role}: Halo 2 has no equipment of its kind; not converted")));
            step.items_failed += 1;
            continue;
        };
        let group = tags::defs::fourcc_text(key.group);
        let path = key.path.strip_prefix(prefix).unwrap_or(&key.path);
        let Some(id) = h3_map::FourCc::new(&group).and_then(|g| set.main.find_tag(path, g)) else {
            step.items_absent += 1;
            continue;
        };
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match sounds.as_mut() {
            Some(s) => {
                let mut store_sound = |set: &mut MapSet<R>, id| s.convert(set, id);
                arsenal::convert_item_with_particles(set, id, prefix, inputs.globals, kind, Some(&mut store_sound), inputs.particles)
            }
            None => arsenal::convert_item_with_particles(set, id, prefix, inputs.globals, kind, None, inputs.particles),
        }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string());
        if let Some(s) = sounds.as_mut()
            && let Err(why) = s.flush(store, source, objects, step)
        {
            losses.push((key.clone(), format!("role {role}: its sounds: {why}")));
        }
        let result = done.and_then(|c| {
            if c.key != *key {
                return Err(format!("converted as {}, not the row's key", c.key));
            }
            for t in &c.tags {
                let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
                let bytes = tags::repo::format::encode(&built.tag);
                if let Some(had) = objects.written.get(&t.key) {
                    if *had != bytes {
                        losses.push((t.key.clone(), "converted two ways (by two items); the first is kept".into()));
                    }
                    continue;
                }
                let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
                step.items.add(&put);
                note_variant(variants, &t.key, &put);
                objects.written.insert(t.key.clone(), bytes);
            }
            objects.materials.extend(c.materials.iter().cloned());
            losses.extend(c.losses.iter().cloned());
            Ok(())
        });
        match result {
            Ok(()) => step.items_converted += 1,
            Err(why) => {
                step.items_failed += 1;
                losses.push((key.clone(), format!("role {role}: not converted: {why}")));
            }
        }
    }
    losses
}

/// Ports the map's Halo 3 global materials (`h3_convert::materials`; docs/games/h3/geometry.md,
/// "Global materials"): each material's sweeteners inherited down its
/// parents, converted as the items' effects and sounds are, and the sheet
/// (`halo3\globals\materials`) a build appends to its globals' materials
/// put. Returns the losses by key; the sheet's own are under its key.
fn material_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    objects: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Vec<(TagKey, String)> {
    use h3_convert::materials as mats;
    let key = mats::sheet_key();
    let prefix = Game::Halo3.prefix();
    let mut losses = Vec::new();
    let mut materials = inputs.halo3_materials.to_vec();
    mats::inherit(&mut materials);
    let mut wanted: Vec<(h3_map::FourCc, h3_map::TagId)> = Vec::new();
    for m in &materials {
        for r in m.sweeteners.iter().flatten() {
            // A water ripple (`rwrd`) is read by the map's ripple pack (`h3_convert::water::ripples`),
            // which carries each liquid material's three sizes; the sheet's slot stays empty.
            if r.0.to_string() == "rwrd" {
                continue;
            }
            if !wanted.contains(r) {
                wanted.push(*r);
            }
        }
    }
    losses.push((
        key.clone(),
        "the water ripple sweeteners (`rwrd`) are not in the sheet's slots (by design: the map's ripple pack carries each liquid material's ripples, `h3_convert::water::ripples`)".into(),
    ));
    let mut sounds = match ItemSounds::new(set) {
        Ok(s) => Some(s),
        Err(why) => {
            losses.push((key.clone(), format!("the sweeteners' sounds not converted: {why}")));
            None
        }
    };
    let converted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match sounds.as_mut() {
        Some(s) => {
            let mut store_sound = |set: &mut MapSet<R>, id| s.convert(set, id);
            arsenal::convert_refs(set, prefix, inputs.globals, Some(&mut store_sound), &key, &wanted, inputs.particles)
        }
        None => arsenal::convert_refs(set, prefix, inputs.globals, None, &key, &wanted, inputs.particles),
    }))
    .unwrap_or_else(|_| {
        losses.push((key.clone(), "the sweeteners' conversion panicked: every slot left empty".into()));
        arsenal::Converted { keys: vec![None; wanted.len()], ..Default::default() }
    });
    if let Some(s) = sounds.as_mut()
        && let Err(why) = s.flush(store, source, objects, step)
    {
        losses.push((key.clone(), format!("the sweeteners' sounds: {why}")));
    }
    losses.extend(converted.losses.iter().cloned());
    // The sweeteners' stored models name shaders the level stores too.
    objects.materials.extend(converted.materials.iter().cloned());
    for t in &converted.tags {
        let put = t.to_store().map_err(|e| format!("{}: {e}", t.key)).and_then(|built| {
            let bytes = tags::repo::format::encode(&built.tag);
            if objects.written.contains_key(&t.key) {
                return Ok(None);
            }
            let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
            Ok(Some((put, bytes)))
        });
        match put {
            Ok(Some((put, bytes))) => {
                step.items.add(&put);
                note_variant(variants, &t.key, &put);
                objects.written.insert(t.key.clone(), bytes);
            }
            Ok(None) => {}
            Err(why) => losses.push((key.clone(), format!("a sweetener not stored: {why}"))),
        }
    }
    // A sweetener whose tag did not store is left empty: the sheet names
    // only stored keys.
    let mut stored = |k: &TagKey| objects.written.contains_key(k) || TagSource::read(store.repo(), k).ok().flatten().is_some();
    let keys: Vec<Option<TagKey>> = converted.keys.iter().map(|k| k.clone().filter(|k| stored(k))).collect();
    let mut slot = |r: (h3_map::FourCc, h3_map::TagId)| wanted.iter().position(|w| *w == r).and_then(|i| keys[i].clone());
    let halo2 = &inputs.globals[..inputs.halo2_materials.min(inputs.globals.len())];
    match mats::port(&materials, halo2, &mut slot) {
        Ok((ported, lost)) => {
            losses.extend(lost.into_iter().map(|why| (key.clone(), why)));
            let out = mats::sheet_out(&ported);
            let put = out.to_store().map_err(|e| e.to_string()).and_then(|built| {
                let bytes = tags::repo::format::encode(&built.tag);
                store.put_built(source, CONVERTER, &built).map(|p| (p, bytes)).map_err(|e| e.to_string())
            });
            match put {
                Ok((put, bytes)) => {
                    step.items.add(&put);
                    note_variant(variants, &key, &put);
                    objects.written.insert(key.clone(), bytes);
                    step.materials_ported = ported.len();
                }
                Err(why) => losses.push((key.clone(), format!("the sheet is not stored: {why}"))),
            }
        }
        Err(e) => losses.push((key.clone(), format!("not ported: {e}"))),
    }
    losses
}

/// The sounds the Halo 3 items and their effects name (firing, reloading,
/// detonation, pickup), each converted once per map as the sound step
/// converts the ambient ones (`h3_assets::sounds::sound_to_store`) and held
/// until [`ItemSounds::flush`] puts them, beside the item that names them.
/// A converter names a sound's key only once it converted, so a build
/// never reaches a missing sound (`h3_convert::arsenal::Sounds`).
pub struct ItemSounds {
    play: h3_map::resource::Play,
    zone: h3_map::resource::Zone,
    gestalt: h3_map::sound::Gestalt,
    pages: h3_map::bitmap::Pages,
    /// Each sound tried: its key, or why it did not convert.
    done: BTreeMap<h3_map::TagId, Result<TagKey, String>>,
    /// Each sound a looping sound named, tried (path: converted), so a sound
    /// two looping sounds share converts once.
    loop_done: std::collections::HashMap<String, bool>,
    /// Converted and not yet put.
    pending: h3_assets::store::MemorySink,
}

impl ItemSounds {
    /// Reads the map's resource tables and sound gestalt.
    pub fn new<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Self, String> {
        let play = set.main.play().map_err(|e| format!("the map's play tag: {e}"))?;
        let zone = set.main.zone().map_err(|e| format!("the map's zone tag: {e}"))?;
        let gestalt = h3_map::sound::Gestalt::read(&mut set.main).map_err(|e| format!("the sound gestalt: {e}"))?;
        Ok(Self {
            play,
            zone,
            gestalt,
            pages: Default::default(),
            done: BTreeMap::new(),
            loop_done: Default::default(),
            pending: Default::default(),
        })
    }

    /// Converts the sound `id` (once) and holds it: its key, or why not. A
    /// looping sound (`lsnd`, a vehicle's engine loop) converts with the
    /// sounds it names (`h3_assets::sounds::looping_to_store`).
    pub fn convert<R: Read + Seek>(&mut self, set: &mut MapSet<R>, id: h3_map::TagId) -> Result<TagKey, String> {
        if let Some(r) = self.done.get(&id) {
            return r.clone();
        }
        let mut ctx =
            h3_assets::store::Ctx { sink: &mut self.pending, set, play: &self.play, zone: &self.zone, pages: &mut self.pages };
        let gestalt = &self.gestalt;
        let looping = ctx.set.main.tag_group(id).ok() == h3_map::FourCc::new("lsnd");
        let loop_done = &mut self.loop_done;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if looping {
                h3_assets::sounds::looping_to_store(&mut ctx, gestalt, id, loop_done)
                    .and_then(|s| s.key.ok_or_else(|| h3_assets::Error::Invalid("the looping sound was not stored".into())))
            } else {
                h3_assets::sounds::sound_to_store(&mut ctx, gestalt, id).map(|s| s.key)
            }
        }))
        .unwrap_or_else(|_| Err(h3_assets::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string());
        self.done.insert(id, r.clone());
        r
    }

    /// Puts every sound converted since the last flush, each once.
    pub fn flush(&mut self, store: &mut Store, source: &Source, objects: &mut Objects, step: &mut LevelStep) -> Result<(), String> {
        for b in std::mem::take(&mut self.pending.tags) {
            let k = b.tag.key.clone();
            if objects.written.contains_key(&k) {
                continue;
            }
            let put = store.put_built(source, CONVERTER, &b).map_err(|e| format!("{k}: {e}"))?;
            step.items.add(&put);
            objects.written.insert(k, tags::repo::format::encode(&b.tag));
        }
        Ok(())
    }
}

/// Converts the Halo 3 vehicle `id` of the row `key`
/// ([`h3_convert::vehicles::convert_vehicle`]): each `vehi` (the vehicle and
/// every vehicle its variants attach, a warthog's turrets) is written over
/// the Halo 2 vehicle of its kind read from the store, and put with its
/// chain. A key already put is put once, as in [`item_step`]; the
/// template references a `vehi` keeps (its HUD, effects, sounds) are its
/// templates.
#[allow(clippy::too_many_arguments)]
fn vehicle_item<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    key: &TagKey,
    id: h3_map::TagId,
    mut sounds: Option<&mut ItemSounds>,
    objects: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
    losses: &mut Vec<(TagKey, String)>,
) -> Result<(), String> {
    let prefix = Game::Halo3.prefix();
    let c = {
        let repo = store.repo();
        let mut templates = |k: &TagKey| -> Result<LooseTag, String> {
            let t = TagSource::read(repo, k)
                .map_err(|e| format!("{k}: {e}"))?
                .ok_or_else(|| format!("the store has no {k}, a vehicle template: run h2 tags extract"))?;
            Ok(LooseTag { key: k.clone(), body: t.body.clone() })
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match sounds.as_deref_mut() {
            Some(s) => {
                let mut store_sound = |set: &mut MapSet<R>, id| s.convert(set, id);
                h3_convert::vehicles::convert_vehicle_with(set, id, prefix, halo2, &mut templates, Some(&mut store_sound), particles)
            }
            None => h3_convert::vehicles::convert_vehicle_with(set, id, prefix, halo2, &mut templates, None, particles),
        }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string())
    };
    if let Some(s) = sounds {
        s.flush(store, source, objects, step).map_err(|why| format!("its sounds: {why}"))?;
    }
    let c = c?;
    if c.object.key != *key {
        return Err(format!("converted as {}, not the row's key", c.object.key));
    }
    let mut built = Vec::new();
    for t in &c.object.tags {
        built.push(t.to_store().map_err(|e| format!("{}: {e}", t.key))?);
    }
    for tag in &c.vehicles {
        let tree = tag.tree().ok_or_else(|| format!("{}: an alias, not a tree", tag.key))?;
        if !tree.raws.is_empty() {
            return Err(format!("{}: {} raw resources; a vehicle template holds none", tag.key, tree.raws.len()));
        }
        let mut templates: Vec<TagKey> = Vec::new();
        for n in &tree.nodes {
            for (_, v) in &n.fields {
                if let Value::Ref(k) = v
                    && !Game::Halo3.owns(k)
                    && !templates.contains(k)
                {
                    templates.push(k.clone());
                }
            }
        }
        built.push(Built { tag: tag.clone(), raws: Vec::new(), templates });
    }
    for b in &built {
        let k = &b.tag.key;
        let bytes = tags::repo::format::encode(&b.tag);
        if let Some(had) = objects.written.get(k) {
            if *had != bytes {
                losses.push((k.clone(), "converted two ways (by two items); the first is kept".into()));
            }
            continue;
        }
        let put = store.put_built(source, CONVERTER, b).map_err(|e| format!("{k}: {e}"))?;
        step.items.add(&put);
        note_variant(variants, k, &put);
        objects.written.insert(k.clone(), bytes);
    }
    objects.materials.extend(c.object.materials.iter().cloned());
    losses.extend(c.object.losses.iter().cloned());
    Ok(())
}

/// What the object step made.
#[derive(Debug, Default)]
pub struct Objects {
    /// Per Halo 3 object placed: the Halo 2 object its palette names, or
    /// why it has none.
    pub placed: BTreeMap<Object, Result<TagKey, String>>,
    /// Per sky object: the Halo 2 `sky `, or why there is none.
    pub skies: BTreeMap<Object, Result<TagKey, String>>,
    /// Per Halo 3 sound scenery placed: the Halo 2 `ssce` and the Halo 3
    /// tag's distance and cone angle bounds, or why there is none.
    pub sounds: BTreeMap<Object, Result<(TagKey, [[f32; 2]; 2]), String>>,
    /// The material keys the converted render models name.
    pub materials: BTreeSet<TagKey>,
    /// Every key put, with the bytes it was put as.
    pub written: BTreeMap<TagKey, Vec<u8>>,
    /// What the converted chains leave out, by Halo 3 key.
    pub losses: Vec<(TagKey, String)>,
}

/// Reads each structure BSP's `environment_objects`
/// ([`scenario::read_environment_objects`]) into `src`'s placements, after
/// the scenario's own, so the object step converts what they name and the
/// scenario places them (docs/games/h3/objects.md, "Placements"). A BSP that
/// cannot be read is a loss under its key; its objects are not placed.
fn environment_objects<R: Read + Seek>(set: &mut MapSet<R>, src: &mut scenario::Source) -> Vec<(TagKey, String)> {
    use h3_convert::structure;
    let prefix = Game::Halo3.prefix();
    let sbsp = h3_map::FourCc::new("sbsp").expect("fourcc");
    let mut losses = Vec::new();
    let names = match structure::bsp_names(set) {
        Ok(n) => n,
        Err(e) => {
            let key = TagKey::new(FourCC(*b"scnr"), format!("{prefix}{}", src.path.to_ascii_lowercase()));
            losses.push((key, format!("the structure BSPs' environment objects not read: {e}")));
            return losses;
        }
    };
    for (n, name) in names.iter().enumerate() {
        let read = set
            .main
            .find_tag(name, sbsp)
            .ok_or_else(|| "not in the map".to_owned())
            .and_then(|id| set.main.read_typed(id).map_err(|e| e.to_string()))
            .and_then(|tag| scenario::read_environment_objects(&set.main, &tag.root, n as i16).map_err(|e| e.to_string()));
        match read {
            Ok(placements) => src.placements.extend(placements),
            Err(why) => {
                let key = structure::key(prefix, FourCC(*b"sbsp"), name);
                losses.push((key, format!("its environment objects not read: {why}")));
            }
        }
    }
    losses
}

/// Converts every object a scenery, machine, control or crate placement names, and
/// every sky, and puts their tags ([`h3_convert::objects`]). A tag key two
/// objects share is put once; a second, different conversion of it is a
/// named loss and the first stays.
#[allow(clippy::too_many_arguments)]
fn object_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    src: &scenario::Source,
    sky_fallback: [f32; 3],
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Objects {
    let prefix = Game::Halo3.prefix();
    let mut out = Objects::default();
    let mut wanted: BTreeSet<Object> =
        src.placements.iter().filter(|p| scenario::is_object(p) && !scenario::is_effect_scenery(p)).filter_map(|p| p.object.clone()).collect();
    // The creatures the scenario's flocks release (`h3_convert::flocks`).
    wanted.extend(
        src.flocks
            .iter()
            .filter_map(|f| f.creature)
            .filter_map(|i| src.creatures.get(i))
            .filter_map(|c| c.object.clone()),
    );
    let skies: BTreeSet<Object> = src.skies.iter().flatten().cloned().collect();
    let jobs = wanted.into_iter().map(|o| (o, false)).chain(skies.into_iter().map(|o| (o, true)));
    // The sounds machines and controls play, stored once per map as the
    // items' are (docs/engine/sim-objects/devices.md, slice 5).
    let mut sounds = ItemSounds::new(set).ok();
    for (o, sky) in jobs {
        let id = h3_map::FourCc::new(&o.group).and_then(|g| set.main.find_tag(&o.path, g));
        let done = match id {
            None => Err(format!("{}: not in the map", o.key(prefix))),
            Some(id) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if sky {
                    h3_convert::objects::convert_sky(set, id, prefix, sky_fallback)
                } else {
                    match sounds.as_mut() {
                        Some(s) => {
                            let mut store_sound = |set: &mut MapSet<R>, id| s.convert(set, id);
                            h3_convert::objects::convert_object_with(set, id, prefix, inputs.globals, Some(&mut store_sound), inputs.particles)
                        }
                        None => h3_convert::objects::convert_object_with(set, id, prefix, inputs.globals, None, inputs.particles),
                    }
                }
            }))
            .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
            .map_err(|e| e.to_string()),
        };
        if let Some(s) = sounds.as_mut()
            && let Err(why) = s.flush(store, source, &mut out, step)
        {
            out.losses.push((o.key(prefix), format!("device sounds: {why}")));
        }
        let result = done.and_then(|c| {
            for t in &c.tags {
                let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
                let bytes = tags::repo::format::encode(&built.tag);
                if let Some(had) = out.written.get(&t.key) {
                    if *had != bytes {
                        out.losses.push((
                            t.key.clone(),
                            "converted two ways (by two objects); the first is kept".into(),
                        ));
                    }
                    continue;
                }
                let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
                step.objects.add(&put);
                note_variant(variants, &t.key, &put);
                out.written.insert(t.key.clone(), bytes);
            }
            out.materials.extend(c.materials.iter().cloned());
            out.losses.extend(c.losses.iter().cloned());
            Ok(c.key)
        });
        if result.is_ok() {
            step.objects_converted += 1;
        } else {
            step.objects_failed += 1;
        }
        if sky {
            out.skies.insert(o, result);
        } else {
            out.placed.insert(o, result);
        }
    }
    out
}

/// Converts every sound scenery a placement names
/// ([`h3_convert::sound_scenery`]): the Halo 2 `ssce` attaching the looping
/// sound the sounds step stored, put like an object (its key joins
/// [`Objects::written`], so its losses go under the scenario's `objects`
/// key).
#[allow(clippy::too_many_arguments)]
fn sound_scenery_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    src: &scenario::Source,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    let prefix = Game::Halo3.prefix();
    let wanted: BTreeSet<Object> =
        src.placements.iter().filter(|p| p.block == "sound_scenery").filter_map(|p| p.object.clone()).collect();
    for o in wanted {
        let result = h3_map::FourCc::new(&o.group)
            .and_then(|g| set.main.find_tag(&o.path, g))
            .ok_or_else(|| format!("{}: not in the map", o.key(prefix)))
            .and_then(|id| h3_convert::sound_scenery::read(&mut set.main, id, prefix).map_err(|e| e.to_string()))
            .and_then(|s| {
                let c = h3_convert::sound_scenery::convert(&s, prefix, &|k| inputs.sounds.contains(k))
                    .map_err(|e| e.to_string())?;
                let built = c.out.to_store().map_err(|e| format!("{}: {e}", c.out.key))?;
                let bytes = tags::repo::format::encode(&built.tag);
                if !out.written.contains_key(&c.out.key) {
                    let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", c.out.key))?;
                    step.objects.add(&put);
                    note_variant(variants, &c.out.key, &put);
                    out.written.insert(c.out.key.clone(), bytes);
                }
                out.losses.extend(c.losses.into_iter().map(|why| (s.key.clone(), why)));
                Ok((c.out.key, [s.distance, s.cone]))
            });
        if result.is_ok() {
            step.objects_converted += 1;
        } else {
            step.objects_failed += 1;
        }
        out.sounds.insert(o, result);
    }
}

/// Converts every effect scenery a placement names
/// ([`h3_convert::effect_scenery`]): the effect each attaches, converted as
/// an item's effects are (its sounds stored, its particles planned, its
/// beams carried by projectiles), then the Halo 2 `scen` that attaches them,
/// put like an object (its key joins [`Objects::written`], so its losses go
/// under the scenario's `objects` key) and placed as scenery. An effect with
/// no part Halo 2 plays leaves nothing to attach: the placement is dropped
/// with that reason.
#[allow(clippy::too_many_arguments)]
fn effect_scenery_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    src: &scenario::Source,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    let prefix = Game::Halo3.prefix();
    let wanted: BTreeSet<Object> =
        src.placements.iter().filter(|p| scenario::is_effect_scenery(p)).filter_map(|p| p.object.clone()).collect();
    if wanted.is_empty() {
        return;
    }
    let effe = h3_map::FourCc::new("effe").expect("fourcc");
    let mut sounds = ItemSounds::new(set).ok();
    for o in wanted {
        let read = h3_map::FourCc::new(&o.group)
            .and_then(|g| set.main.find_tag(&o.path, g))
            .ok_or_else(|| format!("{}: not in the map", o.key(prefix)))
            .and_then(|id| h3_convert::effect_scenery::read(&mut set.main, id, prefix).map_err(|e| e.to_string()));
        let result = read.and_then(|s| {
            let refs: Vec<(h3_map::FourCc, h3_map::TagId)> = s.effects.iter().map(|(_, id)| (effe, *id)).collect();
            let converted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match sounds.as_mut() {
                Some(snd) => {
                    let mut store_sound = |set: &mut MapSet<R>, id| snd.convert(set, id);
                    arsenal::convert_refs(set, prefix, inputs.globals, Some(&mut store_sound), &s.key, &refs, inputs.particles)
                }
                None => arsenal::convert_refs(set, prefix, inputs.globals, None, &s.key, &refs, inputs.particles),
            }))
            .map_err(|_| format!("{}: the effect's conversion panicked", s.key))?;
            if let Some(snd) = sounds.as_mut()
                && let Err(why) = snd.flush(store, source, out, step)
            {
                out.losses.push((s.key.clone(), format!("the effect's sounds: {why}")));
            }
            out.materials.extend(converted.materials.iter().cloned());
            out.losses.extend(converted.losses.iter().cloned());
            for t in &converted.tags {
                let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
                if out.written.contains_key(&t.key) {
                    continue;
                }
                let bytes = tags::repo::format::encode(&built.tag);
                let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
                step.objects.add(&put);
                note_variant(variants, &t.key, &put);
                out.written.insert(t.key.clone(), bytes);
            }
            let c = h3_convert::effect_scenery::convert(&s, &converted.keys).map_err(|e| e.to_string())?;
            let built = c.out.to_store().map_err(|e| format!("{}: {e}", c.out.key))?;
            let bytes = tags::repo::format::encode(&built.tag);
            if !out.written.contains_key(&c.out.key) {
                let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", c.out.key))?;
                step.objects.add(&put);
                note_variant(variants, &c.out.key, &put);
                out.written.insert(c.out.key.clone(), bytes);
            }
            out.losses.extend(c.losses.into_iter().map(|why| (s.key.clone(), why)));
            Ok(c.out.key)
        });
        if result.is_ok() {
            step.objects_converted += 1;
        } else {
            step.objects_failed += 1;
        }
        out.placed.insert(o, result);
    }
}

/// The multiplayer player characters, the Spartan and the Elite
/// ([`h3_convert::characters::convert_player`]: each one's `bipd` written
/// over Halo 2's of its kind from the store (`characters::spartan_biped`),
/// its `hlmt`, `coll`, `phmo`, third-person and first-person models, its
/// graph and the first-person weapon graphs), put like an object's chain
/// into `out`: their keys join [`Objects::written`], so their losses go
/// under the scenario's `objects` key, and their material keys join the
/// placeholders. The `halo3` sandbox's player rows name the `bipd`s.
#[allow(clippy::too_many_arguments)]
fn character_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    use h3_convert::characters::{ELITE, SPARTAN};
    // The sounds the biped's footsteps and landings play, stored once per
    // map as the items' are.
    let mut sounds = ItemSounds::new(set).ok();
    for (who, p) in [("the Spartan", SPARTAN), ("the Elite", ELITE)] {
        character_unit_step(store, source, set, halo2, out, variants, step, who, CharacterUnit::Player(&p), sounds.as_mut(), particles);
    }
    globals_step(store, source, set, halo2, particles, sounds.as_mut(), out, variants, step);
}

/// The player globals sheet ([`h3_convert::player_globals::convert_globals`]:
/// the `matg`'s player information, player control, falling damage and
/// damage table, with the falling damage's `jpt!`), put like an object's
/// chain into `out`. Its keys join [`Objects::written`], so its losses go
/// under the scenario's `objects` key.
#[allow(clippy::too_many_arguments)]
fn globals_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    mut sounds: Option<&mut ItemSounds>,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    use h3_convert::player_globals::convert_globals_with;
    let prefix = Game::Halo3.prefix();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match sounds.as_deref_mut() {
        Some(s) => {
            let mut store_sound = |set: &mut MapSet<R>, id| s.convert(set, id);
            convert_globals_with(set, prefix, halo2, Some(&mut store_sound), particles)
        }
        None => convert_globals_with(set, prefix, halo2, None, particles),
    }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string());
    let result = done.and_then(|o| {
        for t in &o.tags {
            let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
            let bytes = tags::repo::format::encode(&built.tag);
            if let Some(had) = out.written.get(&t.key) {
                if *had != bytes {
                    out.losses.push((t.key.clone(), "converted two ways (by two items); the first is kept".into()));
                }
                continue;
            }
            let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
            step.objects.add(&put);
            note_variant(variants, &t.key, &put);
            out.written.insert(t.key.clone(), bytes);
        }
        if let Some(s) = sounds.as_deref_mut() {
            s.flush(store, source, out, step).map_err(|why| format!("its sounds: {why}"))?;
        }
        out.materials.extend(o.materials.iter().cloned());
        out.losses.extend(o.losses.iter().cloned());
        Ok(())
    });
    match result {
        Ok(()) => step.objects_converted += 1,
        Err(why) => {
            step.objects_failed += 1;
            out.losses.push((
                TagKey::new(FourCC(*b"matg"), format!("{prefix}globals\\globals")),
                format!("the player globals sheet not converted: {why}"),
            ));
        }
    }
}

#[derive(Clone, Copy)]
enum CharacterUnit<'a> {
    Player(&'a h3_convert::characters::Player),
    Ai(&'a h3_convert::characters::AiUnit),
}

#[allow(clippy::too_many_arguments)]
fn character_unit_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
    who: &str,
    unit: CharacterUnit<'_>,
    mut sounds: Option<&mut ItemSounds>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) {
    use h3_convert::characters::{convert_ai_with, convert_player_with, spartan_biped};
    let prefix = Game::Halo3.prefix();
    let (path, template_path) = match unit {
        CharacterUnit::Player(p) => (p.biped, p.halo2_template),
        CharacterUnit::Ai(p) => (p.biped, p.halo2_template),
    };
    let bipd = TagKey::new(FourCC(*b"bipd"), format!("{prefix}{path}"));
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut store_sound = sounds.as_deref_mut().map(|s| {
            move |set: &mut MapSet<R>, id| s.convert(set, id)
        });
        let sound = store_sound.as_mut().map(|f| f as &mut arsenal::Sounds<'_, R>);
        match unit {
            CharacterUnit::Player(p) => convert_player_with(set, prefix, halo2, p, sound, particles),
            CharacterUnit::Ai(p) => convert_ai_with(set, prefix, halo2, p, sound, particles),
        }
    }))
    .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
    .map_err(|e| e.to_string());
    let result = done.and_then(|c| {
        // The bipd is written over the matching Halo 2 biped: read it first, so
        // a store without it puts none of the chain.
        let player = TagKey::new(FourCC(*b"bipd"), template_path);
        let template = TagSource::read(store.repo(), &player)
            .map_err(|e| format!("{player}: {e}"))?
            .ok_or_else(|| format!("the store has no {player}, {who}'s biped template: run h2 tags extract"))?;
        let template = LooseTag { key: player.clone(), body: template.body.clone() };
        let (tag, lost) = spartan_biped(&template, &c.biped).map_err(|e| e.to_string())?;
        let tree = tag.tree().ok_or_else(|| format!("{}: an alias, not a tree", tag.key))?;
        if !tree.raws.is_empty() {
            return Err(format!("{player}: {} raw resources; a biped template holds none", tree.raws.len()));
        }
        let mut templates: Vec<TagKey> = Vec::new();
        for n in &tree.nodes {
            for (_, v) in &n.fields {
                if let Value::Ref(k) = v
                    && !Game::Halo3.owns(k)
                    && !templates.contains(k)
                {
                    templates.push(k.clone());
                }
            }
        }
        let biped = Built { tag, raws: Vec::new(), templates };
        for t in &c.object.tags {
            let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
            let bytes = tags::repo::format::encode(&built.tag);
            if let Some(had) = out.written.get(&t.key) {
                if *had != bytes {
                    out.losses.push((t.key.clone(), "converted two ways (by two characters); the first is kept".into()));
                }
                continue;
            }
            let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
            step.objects.add(&put);
            note_variant(variants, &t.key, &put);
            out.written.insert(t.key.clone(), bytes);
        }
        let bytes = tags::repo::format::encode(&biped.tag);
        let put = store.put_built(source, CONVERTER, &biped).map_err(|e| format!("{bipd}: {e}"))?;
        step.objects.add(&put);
        note_variant(variants, &bipd, &put);
        out.written.insert(bipd.clone(), bytes);
        if let Some(s) = sounds.as_deref_mut() {
            s.flush(store, source, out, step).map_err(|why| format!("its sounds: {why}"))?;
        }
        out.materials.extend(c.object.materials.iter().cloned());
        out.losses.extend(c.object.losses.iter().cloned());
        out.losses.extend(lost.into_iter().map(|l| (bipd.clone(), l)));
        out.losses.push((bipd.clone(), match unit {
            CharacterUnit::Player(_) => format!(
                "written over Halo 2's {template_path}: character shapes, HUD and starting weapons come from the template. The default armour variant draws."
            ),
            CharacterUnit::Ai(_) => format!(
                "AI body over {template_path}: the scenario character supplies squad behaviour and rank."
            ),
        }));
        Ok(())
    });
    match result {
        Ok(()) => step.objects_converted += 1,
        Err(why) => {
            step.objects_failed += 1;
            out.losses.push((bipd, format!("{who}'s biped, models and graphs not converted: {why}")));
        }
    }
}

/// The scenario's view of a converted structure BSP: its keys, checksum,
/// one centroid per Halo 2 cluster (the middle of the cluster's bounds) and
/// its ambient sound.
pub fn bsp_ref(c: &h3_convert::structure::Converted) -> BspRef {
    BspRef {
        sbsp: c.sbsp.clone(),
        ltmp: c.ltmp.clone(),
        checksum: c.checksum,
        centroids: c
            .sections
            .iter()
            .map(|s| {
                let b = s.bounds();
                [(b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0, (b[4] + b[5]) / 2.0]
            })
            .collect(),
        acoustics: c.acoustics.clone(),
        camera_slots: c.camera_slots,
    }
}

/// The stored Halo 3 shader of material key `k` (group `rmsh`, its path
/// the render method's with a chart suffix, [`h3_convert::shader::Chart`]),
/// read from the map, and what it draws as a simpler option (named)
/// (docs/games/h3/materials.md, "The stored material"). Its maps are keys
/// into the BSP's texture pack, not tags: the built map carries none.
pub fn halo3_shader<R: Read + Seek>(m: &mut h3_map::H3Map<R>, k: &TagKey) -> Result<(Built, Vec<String>), String> {
    use h3_convert::shader::{self as sh, Chart};
    let prefix = Game::Halo3.prefix();
    let (base, chart) = Chart::split(&k.path).ok_or_else(|| format!("{k}: no chart in the key"))?;
    let path = base.strip_prefix(prefix).unwrap_or(base);
    // A scenario decal's material: its decal system's render method
    // (docs/games/h3/decals.md).
    if sh::find(m, path).is_none()
        && let Some(id) = h3_convert::decals::find(m, path)
    {
        let (stored, lost) = h3_convert::decals::stored(m, id, chart).map_err(|why| format!("{k}: {why}"))?;
        let root = Block::new(stored.shader.to_bytes());
        let built = Built::new_in(Game::Halo3, k.clone(), &root, &[], None, &h1_store::Refs::new(), None).map_err(|e| format!("{k}: {e}"))?;
        return Ok((built, lost));
    }
    let id = sh::find(m, path).ok_or_else(|| format!("{k}: no rmsh, rmtr, rmhg or decs {path} in the map"))?;
    let family = sh::family_of(m, id).map_err(|why| format!("{k}: no native family ({why})"))?;
    let rm = sh::read(m, id).map_err(|e| format!("{k}: {e}"))?;
    let mut stored = sh::stored(family, &rm.picks, &rm.params, chart);
    let drawn = h3_convert::atmosphere::drawn(m, id).map_err(|e| format!("{k}: {e}"))?;
    let atmosphere_lost = drawn.lost;
    stored.shader.atmosphere = drawn.atmosphere;
    stored.shader.camera_atmospheres = drawn.camera;
    let root = Block::new(stored.shader.to_bytes());
    let lost = sh::approximations_of(rm.group, &rm.picks).into_iter().chain(sh::value_approximations(&rm.params)).map(str::to_owned).chain(atmosphere_lost).collect();
    let built = Built::new_in(Game::Halo3, k.clone(), &root, &[], None, &h1_store::Refs::new(), None).map_err(|e| format!("{k}: {e}"))?;
    Ok((built, lost))
}

/// The material keys of a converted structure BSP: its render and
/// collision materials.
pub fn material_keys(c: &h3_convert::structure::Converted) -> impl Iterator<Item = TagKey> + '_ {
    c.materials
        .iter()
        .map(|m| m.key.clone())
        .chain(c.collision_materials.iter().filter_map(|m| m.key.clone()))
}

#[cfg(test)]
#[path = "h3_store_level_tests.rs"]
mod tests;
