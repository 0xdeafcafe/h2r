//! The level step of `h2 import halo3`: a Halo 3 map's scenario as a Halo 2
//! scenario in the store, and the level's entry under `<store>/halo3/levels/`
//! (docs/games/h3/scenario.md, "The import's level step").
//!
//! | Input | From |
//! |---|---|
//! | the level's content: `[fog]`, `[sky]`, `[clouds]` | `content/halo3/levels/<stem>.toml` ([`content_of`]) |
//! | the item rows | `content/halo3/sandboxes/halo3.sandbox.yaml`, `content/core/sandboxes/halo2.sandbox.yaml`, `content/halo1/sandboxes/halo1.sandbox.yaml` ([`Rows`]) |
//! | the collections each item names | the store's `itmc` and `vehc` under `multiplayer\` ([`Collections`]) |
//! | the structure BSPs and their material keys | the import's structure step |
//! | the Halo 3 items to convert | the rows of `halo3.sandbox.yaml` the map holds ([`item_step`], docs/games/h3/weapons.md, docs/games/h3/vehicles.md) |
//! | the Halo 2 vehicles a Halo 3 vehicle is written over | the store, `h2 tags extract` ([`h3_convert::vehicles::VEHICLES`]) |
//!
//! It puts the material keys the structure BSPs name: a stored Halo 3
//! shader under each `rmsh` key, the materials a native family draws
//! ([`halo3_shader`]), and a copy of [`PLACEHOLDER`] under every other
//! material key the structure BSPs and objects name; then the scenario. It records each unmapped entry of the
//! conversion as a named error under its Halo 3 tag's key, and enters the
//! level with the native sandbox [`NATIVE`] and only the variants this import wrote.
//! A step that cannot run (invalid level content, a structure BSP that
//! did not convert) refuses the level with a named error under the
//! scenario's key.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use std::path::Path;

use h1_assets::sky::h1::Fog;
use h1_store::key::Game;
use h1_store::{Built, Error as StoreError, LevelEntry, LevelKind, Outcome, Source, Store};
use h3_convert::arsenal;
use h3_convert::scenario::squad_starts::RIDES;
use h3_convert::scenario::{self, BspRef, Level, Object, Report};
use h3_map::resource::MapSet;
use map::FourCC;
use map::build::Block;
use tags::repo::{LooseTag, TagKey, TagSource, Value};
use workspace::sandbox::{Row, Sandbox};

use crate::h3_store_import::{CONVERTER, Counts, MAX_WORKERS, SourceReader};

#[path = "h3_store_mission.rs"]
mod mission;

/// A Halo 3 level's native sandbox: its items are Halo 2's, and a `halo1`
/// or `halo3` build swaps them by role (the level step converts Halo 3's
/// own items for the `halo3` one, [`item_step`]).
pub const NATIVE: &str = "halo2";

/// The Halo 2 shader each placeholder material key holds.
pub const PLACEHOLDER: &str = "shaders\\invalid";

/// The authored content of a Halo 3 level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelContent {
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
    /// The level's world, `[world]`: a `wrld` document's fields
    /// (`sky_light::world::SkyWorld`: `kind`, and the angles a kind takes),
    /// what the day cycle moves its sun by; `None` without one (the default
    /// planet). The store keeps it beside the entry (`h1_store::WORLD_FILE`).
    pub world: Option<sky_light::world::SkyWorld>,
}

/// The content of level `stem` from the checkout's `content` folder.
pub fn content_of(content: &Path, stem: &str) -> Result<LevelContent, String> {
    let path = content.join("halo3").join("levels").join(format!("{stem}.toml"));
    let text = match hostfs::read_to_string(&path) {
        Ok(text) => text,
        // Loose maps and mods supply their own atmosphere. Only the
        // additional fog, sky fill and cloud layer live in this file.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LevelContent::default()),
        Err(e) => return Err(format!("{}: {e} (the level's authored content)", path.display())),
    };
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

/// Reads a level content file: an optional `[fog]` (`color`,
/// `density`, `start`, `opaque`), `[sky]` (`fallback_color`), an optional
/// `[clouds]` (the fields of a `sky-clouds` document) and an optional
/// `[world]` (the fields of a `wrld` document), nothing else.
pub fn parse_content(text: &str) -> Result<LevelContent, String> {
    let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
    if let Some(k) = t.keys().find(|k| !["fog", "sky", "clouds", "world"].contains(&k.as_str())) {
        return Err(format!("unknown key {k}"));
    }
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
    let world = match t.get("world") {
        None => None,
        Some(v) => {
            let w: sky_light::world::SkyWorld = v.clone().try_into().map_err(|e: toml::de::Error| format!("[world]: {e}"))?;
            w.check().map_err(|e| format!("[world]: {e}"))?;
            Some(w)
        }
    };
    Ok(LevelContent { fog, sky_fallback: [r, g, b], clouds, world })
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
            let text = hostfs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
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

    /// The Halo 1 tag reached through a shared Halo 2 collection. Use the Halo 1 row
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
    placement_rows(rows, src, &BTreeMap::new())
}

fn placement_rows(
    rows: &Rows,
    src: &scenario::Source,
    ports: &BTreeMap<TagKey, TagKey>,
) -> (Vec<String>, Vec<(TagKey, String)>) {
    let objects: BTreeSet<&Object> = src
        .placements
        .iter()
        .filter(|p| matches!(p.block, "weapons" | "equipment" | "vehicles" | RIDES))
        .filter_map(|p| p.object.as_ref())
        .collect();
    let mut lines = Vec::new();
    let mut misses = Vec::new();
    for o in objects {
        let key = o.key(Game::Halo3.prefix());
        let Ok(role) = rows.role_of(o) else {
            continue;
        };
        let h2 = rows.halo2(o);
        // A dedicated collection keeps the source role. Report the CE
        // preference and its alias even before sandbox resolution.
        if ports.contains_key(&key)
            && let (Ok(h2), Ok(fallback)) = (&h2, Rows::row(&rows.halo1, role))
        {
            lines.push(format!("{key}: {role}: halo2 {h2}, halo1 {key} (fallback {fallback})"));
            continue;
        }
        let h1 = rows.halo1(o);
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
    src.placements.iter().filter(|p| matches!(p.block, "vehicles" | RIDES)).filter_map(|p| p.object.clone()).collect()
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
    /// Failed exports and unresolved placements, recorded as errors.
    pub unmapped: Vec<(TagKey, String)>,
    /// Each omission or approximation with the original tag and reason
    /// ([`crate::h3_store_losses`]).
    pub losses: Vec<(TagKey, String)>,
    /// Whether the level was entered.
    pub entered: bool,
    /// Why it was not, each named.
    pub refused: Vec<String>,
}

impl LevelStep {
    /// Preserve the original keys of optional losses. Only unresolved
    /// placements join the explicit failures collected during export.
    fn collect_diagnostics(
        &mut self,
        path: &str,
        report: &Report,
        halo1_misses: Vec<(TagKey, String)>,
        objects: Objects,
        item_losses: Vec<(TagKey, String)>,
    ) {
        let mut merged: BTreeMap<TagKey, Vec<String>> = BTreeMap::new();
        let mut lost: Vec<(TagKey, String)> = Vec::new();
        let notes = losses_key(path);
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
        for u in &report.unmapped {
            let what = if u.dropped { "not placed" } else { "placed without" };
            let n = if u.count == 1 { String::new() } else { format!(" (x{})", u.count) };
            note(u.key.clone(), format!("{what}{n}: {}", u.why));
        }
        for (k, why) in halo1_misses {
            note(k, why);
        }
        lost.extend(objects.losses);
        lost.extend(item_losses);
        lost.extend(self.native_losses.iter().cloned());
        self.losses = lost;
        self.unmapped.extend(merged.into_iter().map(|(k, whys)| (k, whys.join("; "))));
    }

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

/// The mission and script-selected zone read from the map being exported.
pub struct Campaign {
    pub mission: h3_map::campaign::Mission,
    pub opening: h3_map::campaign::Opening,
    /// A film level's named places, which the starts of `opening` are
    /// worked out from once its structures convert. `None` for a mission.
    pub film: Option<h3_map::campaign::Cutscene>,
    /// Authored automatic changes in order, each with a complete destination:
    /// the route the encounters linked by hand go.
    pub onward: Vec<h3_map::campaign::transition::Switch>,
    /// The other zone sets the mission is played in.
    pub reached: scenario::campaign::Reached,
    /// Empty when the source structure can be loaded directly.
    pub slots: Vec<h3_convert::structure::zone::ActiveSlot>,
}

impl Campaign {
    /// Read each source structure only once across all selected zones.
    pub fn required(&self) -> impl Iterator<Item = &h3_map::campaign::ZoneMember> {
        let mut seen = BTreeSet::new();
        let reached = self.reached.zones.iter().flat_map(|(_, members)| members);
        self.opening.members.iter().chain(self.onward.iter().flat_map(|s| &s.members)).chain(reached)
            .filter(move |m| seen.insert(m.bsp_index))
    }

    /// Direct openings already have their own slot zero in the source
    /// tag library. Multi-member openings need an assembled slot zero.
    pub fn direct_opening(&self) -> bool {
        self.opening.members.len() == 1 && self.goes_on()
    }

    /// Whether it has more zone sets than its opening.
    fn goes_on(&self) -> bool {
        !self.onward.is_empty() || !self.reached.zones.is_empty()
    }

    pub fn composed(&self) -> bool {
        self.goes_on() || self.opening.members.len() > 1
    }

    /// The zone sets joined into structures of their own, in the order the
    /// scenario has them.
    pub fn joined(&self) -> Vec<(usize, &[h3_map::campaign::ZoneMember])> {
        let opening = (!self.direct_opening()).then_some((self.opening.zone_index, self.opening.members.as_slice()));
        let onward = self.onward.iter().map(|s| (s.to, s.members.as_slice()));
        let reached = self.reached.zones.iter().map(|(zone, members)| (*zone, members.as_slice()));
        let all = opening.into_iter().chain(onward).chain(reached);
        all.filter(|(zone, _)| !self.reached.shared.contains_key(zone)).collect()
    }

    /// Takes the zone sets of `slots` that do not fit a scenario into others
    /// that have all of their rooms.
    pub fn fit(&mut self, slots: &mut Vec<h3_convert::structure::zone::ActiveSlot>) -> h3_convert::Result<()> {
        use scenario::campaign::Held;
        let held = |zone: usize, slots: usize| Held { zone, mask: self.mission.zones[zone].mask, slots };
        let direct = self.direct_opening().then(|| held(self.opening.zone_index, 1));
        let joined = slots.chunk_by(|a, b| a.zone == b.zone).map(|group| held(group[0].zone, group.len()));
        let held: Vec<_> = direct.into_iter().chain(joined).collect();
        self.reached.fit(&held, 1 + self.onward.len())?;
        slots.retain(|slot| !self.reached.shared.contains_key(&slot.zone));
        Ok(())
    }

    /// The structures of the route linked by hand, all of its zone sets'.
    /// `None` when one of them has become another's.
    fn linked(&self) -> Option<&[h3_convert::structure::zone::ActiveSlot]> {
        if self.onward.iter().any(|s| self.reached.shared.contains_key(&s.to)) {
            return None;
        }
        let past = |slot: &h3_convert::structure::zone::ActiveSlot| self.reached.zones.iter().any(|(zone, _)| *zone == slot.zone);
        let end = self.slots.iter().position(past).unwrap_or(self.slots.len());
        Some(&self.slots[..end])
    }

    /// Whether a later step reads the converted structure `bsp_index`
    /// itself: to join a zone, or to find a film level's floor.
    pub fn keeps(&self, bsp_index: usize) -> bool {
        (self.composed() || self.film.is_some()) && self.required().any(|m| m.bsp_index == bsp_index)
    }
}

/// What the level step is given.
pub struct LevelInputs<'a> {
    /// Independent map cursors for placement and library workers.
    pub open: &'a (dyn Fn() -> Result<MapSet<SourceReader>, String> + Sync),
    /// Root for the composed campaign texture pack.
    pub data: &'a Path,
    /// The texture packs this import wrote, totalled
    /// ([`crate::h3_store_packs`]).
    pub packs: &'a crate::h3_store_packs::PackFiles,
    /// Required for campaign and forbidden for multiplayer.
    pub campaign: Option<&'a Campaign>,
    /// The checkout's `content` folder.
    pub content: &'a Path,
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

pub(super) fn note_variant(variants: &mut BTreeMap<TagKey, String>, k: &TagKey, out: &Outcome) {
    match out {
        Outcome::Variant(v) | Outcome::Reused { variant: Some(v) } => {
            variants.insert(k.clone(), v.clone());
        }
        _ => {}
    }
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
            let _ = store.refuse_conversion(stem, std::slice::from_ref(k));
        }
        step.entered = false;
        step.refused.push(format!("{stem}: {why}"));
    }
    step
}

/// Keep source BSP indices through export. Only the scenario projects them
/// into the active zone, and no absent member can shift the rest down a slot.
pub fn scenario_bsps<T: Clone>(all: &[Option<T>], active: impl IntoIterator<Item = usize>) -> Result<Vec<T>, String> {
    active.into_iter().map(|n| {
        all.get(n).ok_or_else(|| format!("no structure BSP {n} in the source"))?
            .clone().ok_or_else(|| format!("structure BSP {n} did not convert (its error is listed)"))
    }).collect()
}

fn campaign_item(written: &BTreeMap<TagKey, Vec<u8>>, object: &Object) -> Result<TagKey, String> {
    let key = object.key(Game::Halo3.prefix());
    if !written.contains_key(&key) {
        return Err(format!("campaign item {key} was not exported from this mission"));
    }
    Ok(key)
}

#[derive(Clone, Copy, Debug)]
enum WeaponPort {
    Spiker,
    Hammer,
}

impl WeaponPort {
    fn for_role(role: &str) -> Option<Self> {
        match role {
            "weapon.spiker" => Some(Self::Spiker),
            "weapon.gravity.hammer" => Some(Self::Hammer),
            _ => None,
        }
    }
}

/// A role that shares a Halo 2 collection with a different weapon needs
/// its own key until the level build selects the weapons axis. Only use
/// the local export, including this map's variants. A failed conversion
/// can leave the root in the store with some of its children missing.
fn check_weapon_port(
    repo: &mut tags::repo::TagRepo,
    variants: &BTreeMap<TagKey, String>,
    key: &TagKey,
    port: WeaponPort,
) -> Result<(), String> {
    use tags::defs::{self, Defs, Target, Val};
    let mut view = h1_store::View::new(repo, variants);
    let graph = tags::repo::closure(&mut view, std::slice::from_ref(key)).map_err(|e| e.to_string())?;
    if let Some((missing, from)) = graph.missing.first_key_value() {
        return Err(format!("{from} requires missing {missing}"));
    }
    for tag in &graph.tags {
        if let Some(tree) = tag.tree()
            && let Some(raw) = tree.raws.iter().find(|r| !repo.has_raw(r))
        {
            return Err(format!("{} requires missing resource {}", tag.key, raw.hex()));
        }
    }
    let root = graph.get(key).ok_or_else(|| format!("missing {key}"))?;
    // A legacy Halo 2-format copy can contain all the damage keys but
    // would never run Halo 3's area-hit step.
    if matches!(port, WeaponPort::Hammer) && root.format() != tags::repo::TagFormat::Halo3 {
        return Err(format!("{key} lacks Halo 3 melee data"));
    }
    let def = Defs::builtin().group(key.group).ok_or("missing weapon definition")?;
    let weapon = defs::decode(def, root).map_err(|e| e.to_string())?;
    // A named conversion loss can also leave a null reference. A closure
    // by itself cannot distinguish that from a complete weapon.
    let required: &[(&str, &[u8; 4])] = match port {
        WeaponPort::Spiker => &[("barrels[0].projectile", b"proj")],
        WeaponPort::Hammer => &[
            ("n1st_hit_melee_damage", b"jpt!"),
            ("n2nd_hit_melee_damage", b"jpt!"),
            ("n3rd_hit_melee_damage", b"jpt!"),
            ("lunge_melee_damage", b"jpt!"),
        ],
    };
    for (field, group) in [
        ("item.obje.model", b"hlmt"),
        ("hud", b"nhdt"),
        ("first_person[0].model", b"mode"),
        ("first_person[0].animations", b"jmad"),
        ("first_person[1].model", b"mode"),
        ("first_person[1].animations", b"jmad"),
    ].into_iter().chain(required.iter().copied()) {
        if !matches!(weapon.at(field), Some(Val::Ref { target: Target::Key(k), .. }) if k.group.0 == *group) {
            return Err(format!("{key} lacks {field}"));
        }
    }
    Ok(())
}

fn multiplayer_item(
    rows: &Rows,
    collections: &Collections,
    ports: &BTreeMap<TagKey, TagKey>,
    o: &Object,
) -> Result<TagKey, String> {
    let key = o.key(Game::Halo3.prefix());
    if let Some(collection) = ports.get(&key) {
        return Ok(collection.clone());
    }
    match rows.halo2(o) {
        _ if rows.own_grenade(o) => collections.of(&key, None),
        Ok(h2) => collections.of(&h2, rows.halo2_variant(o)),
        Err(_) if rows.deployable(o).is_some() => collections.of(&key, None),
        Err(why) => Err(why),
    }
}

/// The Halo 2 scenario of `src`: a multiplayer level's, or a mission's with
/// the structure slots of its zones. The encounters linked by hand need the
/// ones of their `route` alone.
pub fn convert_scenario<R: Read + Seek>(
    map: &h3_map::H3Map<R>,
    campaign: Option<&Campaign>,
    src: &scenario::Source,
    level: &Level<'_>,
    route: bool,
) -> h3_convert::Result<scenario::Converted> {
    let Some(c) = campaign else { return scenario::convert(src, level) };
    if c.slots.is_empty() {
        return scenario::campaign::convert_with_source(map, &c.mission, &c.opening, src, level);
    }
    if !c.goes_on() {
        return scenario::campaign::convert_slots(map, &c.mission, &c.opening, src, level, &c.slots);
    }
    if route && !c.onward.is_empty() && let Some(slots) = c.linked() {
        return scenario::campaign::convert_route(map, &c.mission, &c.opening, src, level, slots, &c.onward);
    }
    scenario::campaign::convert_reached(map, &c.mission, &c.opening, src, level, &c.slots, &c.onward, &c.reached)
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
    let multiplayer;
    let scnr = match (source.level, inputs.campaign) {
        (LevelKind::Campaign, Some(campaign)) if campaign.mission.scenario.id == id => &campaign.mission.scenario,
        (LevelKind::Multiplayer, None) => {
            multiplayer = m.read_typed(id).map_err(|e| format!("reading {path}: {e}"))?;
            &multiplayer
        }
        _ => return Err(format!("{path}: source kind and campaign mission disagree")),
    };
    let mut src = scenario::read(m, &scnr.root, &path).map_err(|e| e.to_string())?;
    scenario::read_flock_params(m, &mut src);
    if inputs.campaign.is_some() {
        let vehicles = scenario::vehicle_palette(m, &scnr.root);
        src.placements.extend(scenario::squad_starts::ride_placements(&scnr.root, &vehicles));
    }
    step.unmapped.extend(environment_objects(set, &mut src, &scenario::placed_ids(&scnr.root)));
    if inputs.campaign.is_some() {
        src.door_tags = scenario::door_tags(&mut set.main, &src);
    }
    let mut env_losses = Vec::new();

    let (content, bsps) = if let Some(campaign) = inputs.campaign {
        if inputs.bsps.len() != campaign.mission.bsps.len() {
            return Err(format!("{path}: incomplete campaign structure index"));
        }
        let active = campaign.opening.members.iter().map(|m| m.bsp_index);
        // Use the source atmosphere. No authored Halo 2 fog, sky fill or cloud layer.
        let content = LevelContent::default();
        (content, scenario_bsps(inputs.bsps, active)?)
    } else {
        (content_of(inputs.content, &stem)?, scenario_bsps(inputs.bsps, 0..inputs.bsps.len())?)
    };
    let rows = Rows::read(inputs.content)?;

    // The objects and skies, before the placeholders: their render models
    // name more material keys.
    let mut children = BTreeMap::<Object, Vec<scenario::SkyAttachment>>::new();
    for row in &src.sky_attachments {
        if let Some(why) = &row.unsupported {
            env_losses.push((row.child.key(prefix), format!("sky attachment for scenery {}: {why}", row.scenery_index)));
            continue;
        }
        let parent = src.skies.get(row.sky_index).and_then(Option::as_ref)
            .ok_or_else(|| format!("{path}: scenery {} references absent sky {}", row.scenery_index, row.sky_index))?;
        children.entry(parent.clone()).or_default().push(row.clone());
    }
    let mut objects = object_step(store, source, set, inputs, &src, &children, content.sky_fallback, variants, step);
    src.bound_sky_scenery = std::mem::take(&mut objects.bound_sky_scenery);
    objects.losses.extend(env_losses);
    character_step(store, source, set, inputs.globals, inputs.particles, inputs.sounds, &src.placements, &mut objects, variants, step)?;
    // A mission is translated whole where Halo 2's builtins can be read.
    let halo2 = match (inputs.campaign, mission::halo2(store, inputs.data, source)) {
        (Some(_), Some(Ok(halo2))) => Some(halo2),
        (Some(_), Some(Err(why))) => {
            objects.losses.push((losses_key(&path),
                format!("the mission's own scripts are not translated, and only the encounters linked by hand play: {why}")));
            None
        }
        _ => None,
    };
    let mut films = None;
    if let (Some(campaign), Some(_)) = (inputs.campaign, &halo2) {
        if let Err(why) = mission::units(store, source, set, inputs, &mut objects, variants, step) {
            objects.losses.push((losses_key(&path), format!("the units of the mission's characters: {why}")));
        }
        mission::effects(store, source, set, inputs, campaign, &mut objects, variants, step);
        src.scripted_folders = h3_mission::folders(&campaign.mission).unwrap_or_default();
        films = Some(mission::films(store, source, set, campaign, &losses_key(&path), &mut objects, variants, step));
    } else if inputs.campaign.is_some() {
        objects.losses.push((losses_key(&path),
            "campaign AI orders, dialogue and music are not installed".into()));
    }
    if inputs.campaign.is_some_and(|c| c.film.is_some()) {
        objects.losses.push((losses_key(&path),
            "the film is not converted: the level can be walked, and its cutscene does not play".into()));
    }
    sound_scenery_step(store, source, set, inputs, &src, &mut objects, variants, step);
    effect_scenery_step(store, source, set, inputs, &src, &mut objects, variants, step);
    // The Halo 3 items the halo3 sandbox swaps in, after the objects: they
    // share its written keys, and their render models name material keys.
    let mut item_losses = item_step(store, source, set, inputs, &rows, &src, &mut objects, variants, step);
    // Halo 3's global materials, ported: the sheet a build appends to its
    // globals' materials, whose elements the indices above name.
    item_losses.extend(material_step(store, source, set, inputs, &mut objects, variants, step));
    // Unreferenced effects are available to other scenarios. Keep an
    // existing conversion if a placed object supplied additional context.
    let mut audio = |set: &mut MapSet<R>, id| exported_sound(inputs.sounds, set, id);
    let library = arsenal::effect_library(
        set, prefix, inputs.globals, Some(&mut audio), inputs.particles, |k| objects.written.contains_key(k),
    );
    objects.library_materials.extend(library.materials);
    objects.losses.extend(library.losses);
    step.unmapped.extend(library.errors);
    for tag in library.tags {
        if objects.written.contains_key(&tag.key) {
            continue;
        }
        let put = tag.to_store().map_err(|e| e.to_string()).and_then(|built| {
            let bytes = tags::repo::format::encode(&built.tag);
            store.put_built(source, CONVERTER, &built).map(|out| (out, bytes)).map_err(|e| e.to_string())
        });
        match put {
            Ok((out, bytes)) => {
                step.items.add(&out);
                note_variant(variants, &tag.key, &out);
                objects.written.insert(tag.key, bytes);
            }
            Err(e) => step.unmapped.push((tag.key, format!("library tag not stored: {e}"))),
        }
    }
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
    if let Some(campaign) = inputs.campaign && !campaign.slots.is_empty() {
        let methods: Vec<_> = step.object_methods.iter().cloned().collect();
        let base = u16::from(campaign.direct_opening());
        if base == 1 {
            let b = bsps.first().ok_or("missing direct opening structure")?;
            let initial = h3_convert::textures::pack(set, 0, b.checksum, &methods)
                .map_err(|e| format!("{stem}: direct opening pack: {e}"))?;
            let path = level_packs::texture_pack::path_for(inputs.data, &stem, 0);
            inputs.packs.write(&initial.pack, &path).map_err(|why| format!("{}: opening texture pack: {why}", b.ltmp))?;
            objects.losses.extend(initial.losses.into_iter().map(|why| (b.ltmp.clone(), format!("opening texture pack: {why}"))));
        }
        // Collision partitions of one zone share their render layout. A
        // subsequent zone owns a different set of texture dependencies.
        let mut first = 0;
        for slots in campaign.slots.chunk_by(|a, b| a.zone == b.zone) {
            let geometry = &slots[0].geometry;
            let mut pack = h3_convert::textures::pack_zone(set, geometry, &methods)
                .map_err(|e| format!("{stem}: zone texture pack: {e}"))?;
            if pack.pack.structure_checksum != geometry.structure.checksum {
                return Err(format!("{stem}: zone texture pack has the wrong structure checksum"));
            }
            for (i, slot) in slots.iter().enumerate() {
                let current = &slot.geometry;
                let index = first + i;
                if current.structure.materials != geometry.structure.materials ||
                    !current.members.iter().map(|m| &m.source).eq(geometry.members.iter().map(|m| &m.source)) {
                    return Err(format!("{stem}: mismatched render members in collision slot {index}"));
                }
                pack.pack.structure_checksum = current.structure.checksum;
                let path = level_packs::texture_pack::path_for(inputs.data, &stem, base + index as u16);
                inputs.packs.write(&pack.pack, &path)
                    .map_err(|why| format!("{}: texture pack of slot {}: {why}", current.structure.ltmp, base + index as u16))?;
            }
            first += slots.len();
            let k = geometry.structure.ltmp.clone();
            objects.losses.extend(pack.losses.into_iter().map(|why| (k.clone(), format!("zone texture pack: {why}"))));
        }
    }
    // Export shaders of unplaced objects without packing them into this
    // level's texture bundle. Another scenario can reach them by key.
    material_keys.append(&mut objects.library_materials);
    // A shader can exist without a model, or be used only with a BSP
    // lightmap. Keep its unbound form alongside the chart-specific copies.
    use h3_convert::shader::{Chart, GROUPS, chart_key};
    for group in GROUPS.into_iter().chain([h3_convert::decals::GROUP]) {
        for id in set.main.tags_of_group(h3_map::FourCc::new(group).expect("shader group")) {
            if let Some(path) = set.main.tag_name(id) {
                material_keys.insert(chart_key(prefix, path, Chart::None));
            }
        }
    }

    store_materials(store, source, set, &material_keys, variants, step)?;

    let mut ports = BTreeMap::new();
    let collections = if inputs.campaign.is_some() {
        None
    } else {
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
            note_variant(variants, &out.key, &put);
            wrote = true;
        }
        if wrote {
            collections = Collections::read(store.repo())?;
        }
        for (item, &port) in &objects.weapon_ports {
            match check_weapon_port(store.repo(), variants, item, port) {
                Ok(()) => {
                    let out = arsenal::weapon_collection(prefix, item).map_err(|e| e.to_string())?;
                    let built = out.to_store().map_err(|e| e.to_string())?;
                    let put = store.put_built(source, CONVERTER, &built).map_err(|e| e.to_string())?;
                    step.items.add(&put);
                    note_variant(variants, &out.key, &put);
                    ports.insert(item.clone(), out.key);
                }
                Err(why) => item_losses.push((item.clone(), format!("using the Halo 2 collection: {why}"))),
            }
        }
        Some(collections)
    };
    // A deployable has no Halo 2 tag to name: its placement names the collection the item step wrote
    // for it, which a `halo2` build drops and a `halo3` build places.
    let items = |o: &Object| {
        let Some(collections) = &collections else {
            return campaign_item(&objects.written, o);
        };
        multiplayer_item(&rows, collections, &ports, o)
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
        items: &items,
        objects: &placed,
        skies: &skies,
        sound_scenery: &sounds,
    };
    let laid = |route| convert_scenario(&set.main, inputs.campaign, &src, &level, route).map_err(|e| e.to_string());
    let mut c = laid(halo2.is_none())?;
    let route = halo2.is_some().then(|| laid(true));
    objects.losses.extend(crate::h3_store_plants::palette(store, source, set, &mut c, variants, step));
    let mut translated = false;
    if let (Some(campaign), Some(halo2)) = (inputs.campaign, &halo2) {
        let films = films.take().unwrap_or_default();
        match mission::write(store, source, set, inputs, campaign, halo2, films, &mut c, &mut objects, variants, step) {
            Ok(report) => {
                translated = true;
                objects.losses.push((losses_key(&path), format!("the mission as translated: {}", report.summary())));
                objects.losses.extend(report.losses.into_iter().map(|why| (losses_key(&path), why)));
            }
            Err(why) => {
                step.objects_failed += 1;
                step.unmapped.push((losses_key(&path),
                    format!("the mission is not translated, and only the encounters linked by hand play: {why}")));
                if let Some(route) = route {
                    c = route?;
                    objects.losses.extend(crate::h3_store_plants::palette(store, source, set, &mut c, variants, step));
                }
            }
        }
    }
    // The encounters linked by hand, for a mission that is not translated.
    let mut by_hand = inputs.campaign.filter(|_| !translated);
    if by_hand.is_some_and(|c| c.linked().is_none()) {
        by_hand = None;
        objects.losses.push((losses_key(&path),
            "nobody is in the mission: the encounters linked by hand need two zone sets that share their structures here".into()));
    }
    if let Some(campaign) = by_hand.filter(|c| source.stem == "020_base" && c.onward.len() == 2) {
        let install = encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Hangar)
            .and_then(|_| {
                let written = objects.written.keys().cloned().collect();
                scenario::campaign::schedule_hangar(&mut c, &set.main, &campaign.mission, &campaign.opening, &written)
                    .map_err(|e| e.to_string())
            });
        if let Err(why) = install {
            step.objects_failed += 1;
            step.unmapped.push((losses_key(&path), format!("Hangar A attack not scheduled: {why}")));
        } else {
            objects.losses.push((losses_key(&path), "Hangar A omits Marine encounters and orders, the crane Pelican, pilot physics and shadow toggles, recycling, music and dialogue. Loop 1 stops at the first return checkpoint.".into()));
        }
    }
    if let Some(campaign) = by_hand.filter(|_| source.stem == "070_waste") {
        let install = (|| -> Result<_, String> {
            if let Err(why) = encounter_characters(store, source, set, &mut objects, variants, step, Encounter::ArkBowl) {
                step.objects_failed += 1;
                step.unmapped.push((losses_key(&path), format!("Ark Bowl 1 character graph: {why}")));
            }
            let written = objects.written.keys().cloned().collect();
            let (candidate, graph, bowl_loss) = scenario::campaign::schedule_ark_flights(
                &c, set, &campaign.mission, &campaign.opening, &written,
            ).map_err(|e| e.to_string())?;
            let built = graph.to_store().map_err(|e| e.to_string())?;
            let bytes = tags::repo::format::encode(&built.tag);
            let out = store.put_built(source, CONVERTER, &built).map_err(|e| e.to_string())?;
            step.items.add(&out);
            note_variant(variants, &graph.key, &out);
            objects.written.insert(graph.key, bytes);
            if let Some(why) = bowl_loss {
                step.objects_failed += 1;
                step.unmapped.push((losses_key(&path), format!("Ark placements not scheduled from {why}")));
            } else {
                objects.losses.push((losses_key(&path), "Ark Bowl 1 patrols, wake and hold commands, watchtower boarding, orders and later waves remain unlinked. Bowl 2 omits turret orders, allied migration, music, the Legendary crystal side thread and onward dispatch".into()));
            }
            Ok(candidate)
        })();
        match install {
            Ok(candidate) => {
                c = candidate;
                objects.losses.push((losses_key(&path), "Ark Pelicans fly without pilots, riders, shunts or insertion dialogue".into()));
            }
            Err(why) => {
                step.objects_failed += 1;
                step.unmapped.push((losses_key(&path), format!("Ark Pelican flights not scheduled: {why}")));
            }
        }
    }
    if let Some(campaign) = by_hand.filter(|_| source.stem == "010_jungle") {
        let install = (|| -> Result<(), String> {
            use scenario::campaign::squads;
            use h3_map::campaign::squads::{read, read_jungle_walk};
            let allies = read(&set.main, &campaign.mission).map_err(|e| e.to_string())?;
            encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Crater)?;
            // Flight command scripts have no destination yet. Link the ground
            // encounter independently, with an explicit import loss for pilots.
            // Never commit a half-written squad palette or script table.
            let jungle = (|| -> Result<_, String> {
                let next = read_jungle_walk(&set.main, &campaign.mission).map_err(|e| e.to_string())?;
                let joined = squads::combine_ground(&allies, &next).map_err(|e| e.to_string())?;
                if campaign.onward.iter().any(|s| s.to == 4 && s.to_mask == 0x1c) {
                    let camp = (|| -> Result<_, String> {
                        let actors = h3_map::campaign::squads::read_grunt_camp(&set.main, &campaign.mission)
                            .map_err(|e| e.to_string())?;
                        let all = squads::combine_grunt_camp(&joined, &actors).map_err(|e| e.to_string())?;
                        encounter_characters(store, source, set, &mut objects, variants, step, Encounter::GruntCamp)?;
                        let written = objects.written.keys().cloned().collect();
                        let schedule = |actors: &h3_map::campaign::squads::Allies| -> Result<_, String> {
                            let mut candidate = c.clone();
                            let bindings = squads::write(&mut candidate, actors, &written).map_err(|e| e.to_string())?;
                            scenario::campaign::schedule_crater(&mut candidate, &set.main, &campaign.mission, &bindings)
                                .map_err(|e| e.to_string())?;
                            Ok((candidate, bindings.jungle_walk_losses()))
                        };
                        // Both Path A waves reuse the Crater and camp palettes.
                        // Retry the shorter schedule from the pristine scenario
                        // if any later source call, binding or link fails.
                        let next = if campaign.onward.iter().any(|s| s.to == 5 && s.to_mask == 0x1038) {
                            let linked = h3_map::campaign::squads::read_path_a(&set.main, &campaign.mission)
                                .map_err(|e| e.to_string())
                                .and_then(|actors| squads::combine_path_a(&all, &actors).map_err(|e| e.to_string()))
                                .and_then(|joined| {
                                    if campaign.onward.iter().any(|s| s.to == 6 && s.to_mask == 0x1470) {
                                        let station = h3_map::campaign::squads::read_substation(&set.main, &campaign.mission)
                                            .map_err(|e| e.to_string())
                                            .and_then(|actors| squads::combine_substation(&joined, &actors).map_err(|e| e.to_string()))
                                            .and_then(|station| {
                                                if campaign.onward.iter().any(|s| s.to == 7 && s.to_mask == 0x5e0) {
                                                    let path_b = h3_map::campaign::squads::read_path_b(&set.main, &campaign.mission)
                                                        .map_err(|e| e.to_string())
                                                        .and_then(|actors| squads::combine_path_b(&station, &actors).map_err(|e| e.to_string()))
                                                        .and_then(|actors| {
                                                            if campaign.onward.iter().any(|s| s.to == 9 && s.to_mask == 0x7c0) {
                                                                let ambush = h3_map::campaign::squads::read_ambush(&set.main, &campaign.mission)
                                                                    .map_err(|e| e.to_string())
                                                                    .and_then(|wave| squads::combine_ambush(&actors, &wave).map_err(|e| e.to_string()))
                                                                    .and_then(|all| schedule(&all));
                                                                match ambush {
                                                                    Ok(pair) => {
                                                                        objects.losses.push((losses_key(&path),
                                                                            "Brute Ambush omits the Johnson vignette, sq_ba_cov_02, sq_ba_grunt_03, Phantom, task-based reinforcements, orders and chapter presentation".into()));
                                                                        return Ok(pair);
                                                                    }
                                                                    Err(why) => {
                                                                        step.objects_failed += 1;
                                                                        step.unmapped.push((losses_key(&path), format!("Brute Ambush squads not scheduled: {why}")));
                                                                    }
                                                                }
                                                            }
                                                            schedule(&actors)
                                                        });
                                                    match path_b {
                                                        Ok(pair) => {
                                                            objects.losses.push((losses_key(&path),
                                                                "Path B AI objective changes, dialogue, navigation and music remain unlinked".into()));
                                                            return Ok(pair);
                                                        }
                                                        Err(why) => {
                                                            step.objects_failed += 1;
                                                            step.unmapped.push((losses_key(&path), format!("Path B squads not scheduled: {why}")));
                                                        }
                                                    }
                                                }
                                                schedule(&station)
                                            });
                                        match station {
                                            Ok(pair) => {
                                                objects.losses.push((losses_key(&path),
                                                    "Substation flights, airlift-dependent waves, patrols, target preferences, grenade permission, crates and chapter presentation remain unlinked".into()));
                                                return Ok(pair);
                                            }
                                            Err(why) => {
                                                step.objects_failed += 1;
                                                step.unmapped.push((losses_key(&path), format!("Substation squads not scheduled: {why}")));
                                            }
                                        }
                                    }
                                    schedule(&joined)
                                });
                            match linked {
                                Ok(pair) => {
                                    objects.losses.push((losses_key(&path),
                                        "Path A Brute slam, Marine pose and perception changes, target preferences and tactical orders remain unlinked".into()));
                                    Some(pair)
                                }
                                Err(why) => {
                                    step.objects_failed += 1;
                                    step.unmapped.push((losses_key(&path), format!("Path A squads not scheduled: {why}")));
                                    None
                                }
                            }
                        } else {
                            None
                        };
                        let (candidate, losses) = match next {
                            Some(pair) => pair,
                            None => schedule(&all)?,
                        };
                        for &why in losses {
                            objects.losses.push((losses_key(&path), why.to_owned()));
                        }
                        objects.losses.push((losses_key(&path),
                            "Grunt Camp patrol waypoints, sleeper perception and tactical orders remain unlinked".into()));
                        Ok(candidate)
                    })();
                    match camp {
                        Ok(candidate) => return Ok(candidate),
                        Err(why) => {
                            step.objects_failed += 1;
                            step.unmapped.push((losses_key(&path), format!("Grunt Camp squads not scheduled: {why}")));
                        }
                    }
                }
                encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Jungle)?;
                let mut candidate = c.clone();
                let written = objects.written.keys().cloned().collect();
                let bindings = squads::write(&mut candidate, &joined, &written).map_err(|e| e.to_string())?;
                scenario::campaign::schedule_crater(&mut candidate, &set.main, &campaign.mission, &bindings)
                    .map_err(|e| e.to_string())?;
                for &why in bindings.jungle_walk_losses() {
                    objects.losses.push((losses_key(&path), why.to_owned()));
                }
                Ok(candidate)
            })();
            match jungle {
                Ok(candidate) => {
                    c = candidate;
                    return Ok(());
                }
                Err(why) => {
                    step.objects_failed += 1;
                    step.unmapped.push((losses_key(&path), format!("Jungle Walk squads not scheduled: {why}")));
                }
            }
            let written = objects.written.keys().cloned().collect();
            let bindings = squads::write(&mut c, &allies, &written).map_err(|e| e.to_string())?;
            scenario::campaign::schedule_crater(&mut c, &set.main, &campaign.mission, &bindings)
                .map_err(|e| e.to_string())
        })();
        if let Err(why) = install {
            step.objects_failed += 1;
            step.unmapped.push((losses_key(&path), format!("crater encounter not scheduled: {why}")));
        }
    }
    if let Some(campaign) = by_hand.filter(|c| source.stem == "040_voi" && c.onward.len() >= 2) {
        encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Storm)?;
        let written = objects.written.keys().cloned().collect();
        scenario::campaign::schedule_storm(
            &mut c, &set.main, &campaign.mission, &campaign.opening, &written,
        ).map_err(|why| format!("Storm encounters: {why}"))?;
    }
    if let Some(campaign) = by_hand.filter(|_| source.stem == "120_halo") {
        for key in arsenal::control_room_gear(Game::Halo3.prefix()) {
            if !objects.written.contains_key(&key) {
                return Err(format!("Halo control room requires the exported item {key}"));
            }
        }
        encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Summit)?;
        encounter_characters(store, source, set, &mut objects, variants, step, Encounter::ControlRoom)?;
        let written = objects.written.keys().cloned().collect();
        scenario::campaign::schedule_summit(
            &mut c, &set.main, &campaign.mission, &campaign.opening,
            &campaign.onward, campaign.linked().unwrap_or_default(), &written,
        ).map_err(|why| format!("Halo summit: {why}"))?;
    }
    if let Some(campaign) = by_hand.filter(|_| source.stem == "100_citadel") {
        encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Tower)?;
        let written = objects.written.keys().cloned().collect();
        scenario::campaign::schedule_tower(
            &mut c, &set.main, &campaign.mission, &campaign.opening,
            &campaign.onward, campaign.linked().unwrap_or_default(), &written,
        ).map_err(|why| format!("first tower: {why}"))?;
    }
    let mut warehouse_linked = false;
    if let Some(campaign) = by_hand.filter(|_| source.stem == "050_floodvoi") {
        let install = (|| -> Result<(), String> {
            encounter_characters(store, source, set, &mut objects, variants, step, Encounter::Workertown)?;
            for (name, group) in [
                ("Marine reinforcements", Encounter::WorkertownMarines),
                ("infection swarm", Encounter::WorkertownInfection),
                ("Warehouse carrier", Encounter::WarehouseCarrier),
                ("Lakebed A combat forms", Encounter::Lakebed),
            ] {
                if let Err(why) = encounter_characters(store, source, set, &mut objects, variants, step, group) {
                    step.objects_failed += 1;
                    step.unmapped.push((losses_key(&path), format!("Floodgate {name}: {why}")));
                }
            }
            let written = objects.written.keys().cloned().collect();
            use scenario::campaign::WorkertownWaves::{Alley, Base, Infection, Marines};
            // Each branch is a strict superset of the preceding one. The
            // linker commits the squad palette and script table together.
            for waves in [Infection, Marines, Alley, Base] {
                let warehouse_error = if let Some(slot) = campaign.slots.first().filter(|s| s.zone == 1) {
                    match scenario::campaign::schedule_warehouse_actors(
                        &mut c, &set.main, &campaign.mission, &campaign.opening,
                        &slot.geometry.members, &written, waves,
                    ) {
                        Ok(omissions) => {
                            for why in omissions {
                                step.objects_failed += 1;
                                step.unmapped.push((losses_key(&path), why));
                            }
                            warehouse_linked = true;
                            return Ok(());
                        }
                        Err(why) => Some(why),
                    }
                } else {
                    None
                };
                match scenario::campaign::schedule_workertown_waves(
                    &mut c, &set.main, &campaign.mission, &campaign.opening, &written, waves,
                ) {
                    Ok(()) => {
                        if let Some(why) = warehouse_error {
                            step.objects_failed += 1;
                            step.unmapped.push((losses_key(&path),
                                format!("Warehouse Room A not scheduled: {why}")));
                        }
                        return Ok(());
                    }
                    Err(why) if waves == Base => return Err(why.to_string()),
                    Err(why) => objects.losses.push((losses_key(&path),
                        format!("Workertown {waves:?} waves not scheduled: {why}"))),
                }
            }
            Err("no Workertown actor selection".to_owned())
        })();
        if let Err(why) = install {
            step.objects_failed += 1;
            step.unmapped.push((losses_key(&path), format!("Workertown encounter not scheduled: {why}")));
        } else {
            objects.losses.push((losses_key(&path),
                "Workertown placement command scripts (including cs_wt_distance_mar and cs_wt_distance_01), task movement, the distance fire effect and dialogue are not linked. Alternate fireteam starts share a squad. Where installed, the timed swarm uses the authored dialogue timeout.".to_owned()));
        }
    }
    if let Some(campaign) = by_hand.filter(|_| source.stem == "050_floodvoi")
        && let Some(switch) = campaign.onward.first()
    {
        if !warehouse_linked {
            scenario::campaign::schedule_warehouse(
                &mut c, &set.main, &campaign.mission, &campaign.opening, &switch.members,
            ).map_err(|e| format!("Warehouse encounter: {e}"))?;
        }
        objects.losses.push((losses_key(&path),
            "Floodgate placement command scripts, reinforcements requiring dynamic task membership, objective movement outside the Workertown to Room A order, task priorities and individual goal preferences, Marine infection, elite insertion pods, phantoms, dialogue, music, insertion points, navigation prompts outside the Workertown exit branch and Floodship outro films are not linked".to_owned()));
    }
    let built = c.to_store().map_err(|e| e.to_string())?;
    let out = store
        .put_built(source, CONVERTER, &built)
        .map_err(|e| format!("{key}: {e}"))?;
    step.tags.add(&out);
    note_variant(variants, &key, &out);

    // Only unresolved placements and explicit export failures enter the
    // error ledger. The library also visits tags the scenario never uses,
    // so absence from the written set does not imply a failed conversion.
    let (lines, halo1_misses) = if inputs.campaign.is_some() {
        (Vec::new(), Vec::new())
    } else {
        placement_rows(&rows, &src, &ports)
    };
    step.rows = lines;
    step.collect_diagnostics(&path, &c.report, halo1_misses, objects, item_losses);
    // Each commit persists the full tag index. Publish the diagnostics
    // together, before add_level checks the scenario's closure.
    store.record_errors(&stem, step.unmapped.iter().map(|(k, why)| (k, why.as_str())))
        .map_err(|e| e.to_string())?;
    step.report = Some(c.report);

    let entry = LevelEntry {
        stem: stem.clone(),
        kind: source.level,
        source: source.kind,
        sandbox: if inputs.campaign.is_some() { "halo3" } else { NATIVE }.into(),
        scenario: key.clone(),
        variants: variants.clone(),
        info: h1_store::LevelInfo {
            teams: if inputs.campaign.is_some() {
                Vec::new()
            } else {
                step.report.as_ref().map(|r| r.game_type_teams().to_vec()).unwrap_or_default()
            },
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
            // The level's world (`[world]`); a level with none removes a
            // stale one and is the default planet.
            if let Err(e) = store.put_level_world(&stem, content.world.map(|w| w.to_yaml()).as_deref()) {
                eprintln!("{stem}: the world not written: {e}");
            }
            Ok(())
        }
        Err(StoreError::Errored { keys, .. }) => {
            let named: Vec<String> = keys.iter().map(|k| format!("the closure reaches {k}, which errored")).collect();
            Err(named.join("; "))
        }
        Err(StoreError::Missing { keys, .. }) => {
            let named: Vec<_> = keys.iter().map(|(k, by)| format!("the store has no {k} (named by {by})")).collect();
            store.record_errors(&stem, keys.iter().zip(&named).map(|((k, _), why)| (k, why.as_str())))
                .map_err(|e| e.to_string())?;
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
            match halo3_shader(&mut set.main, k) {
                Ok((b, lost)) => {
                    let out = store.put_built(source, CONVERTER, &b).map_err(|e| format!("{k}: {e}"))?;
                    step.native_shaders.add(&out);
                    note_variant(variants, k, &out);
                    step.native_losses.extend(lost.into_iter().map(|why| (k.clone(), why)));
                }
                Err(h3_convert::Error::Unsupported(why)) => step.native_losses.push((k.clone(), format!("not stored: {why}"))),
                Err(e) => step.unmapped.push((k.clone(), format!("shader not stored: {e}"))),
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

/// Import the campaign cast as shared assets. Each source owns every
/// resource index. Its scenario, structure and map list entry are unused.
pub(crate) fn ai_characters<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    units: &[h3_convert::characters::AiUnit],
    globals: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    sounds: &BTreeSet<TagKey>,
    step: &mut LevelStep,
) -> Result<(), String> {
    let mut out = Objects::default();
    let mut variants = BTreeMap::new();
    for unit in units {
        // Each failure is recorded under that role's biped. Continue with
        // independent roles and their materials even on a partial disc.
        if let Err(why) = unit_step(
            store, source, set, globals, &mut out, &mut variants, step,
            unit.role, unit.actor(), sounds, particles,
        ) {
            let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), unit.biped));
            step.unmapped.push((key, why));
        }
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

/// Export sandbox rows first so a library-only conversion cannot change
/// their shared dependencies. Aliases retain their row's equipment kind.
/// An unclassified equipment tag has no safe default and is reported.
fn item_exports(rows: &Rows, library: BTreeSet<Object>) -> Vec<(&str, TagKey, bool)> {
    let mut queue = Vec::new();
    let mut seen = BTreeSet::new();
    for (role, row) in &rows.halo3.roles {
        if let Row::Tag(p) = row && seen.insert(p.key.clone()) {
            queue.push((role.as_str(), p.key.clone(), true));
        }
    }
    for o in library {
        let key = o.key(Game::Halo3.prefix());
        if seen.insert(key.clone()) {
            queue.push((rows.role(&key).unwrap_or("unassigned"), key, false));
        }
    }
    queue
}

/// Export named items independently of the set of sandbox roles.
#[allow(clippy::too_many_arguments)]
fn item_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    rows: &Rows,
    src: &scenario::Source,
    objects: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Vec<(TagKey, String)> {
    let prefix = Game::Halo3.prefix();
    let mut losses = Vec::new();
    let library = library_objects(set, &["weap", "eqip", "vehi"]);
    let unit_only = inputs.campaign.map(|_| {
        let beam = (source.stem == "120_halo").then(|| {
            let [beam, _, _] = arsenal::control_room_gear(prefix);
            beam
        });
        arsenal::campaign_unit_weapons(src, prefix, beam)
    }).unwrap_or_default();
    for (role, key, in_sandbox) in item_exports(rows, library) {
        let key = &key;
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
                inputs.sounds,
                in_sandbox || inputs.campaign.is_some(),
                objects,
                variants,
                step,
                &mut losses,
            );
            match done {
                Ok(()) => step.items_converted += 1,
                Err(why) => {
                    step.items_failed += 1;
                    step.unmapped.push((key.clone(), format!("role {role}: not converted: {why}")));
                }
            }
            continue;
        }
        let unassigned = !in_sandbox && role == "unassigned";
        // A vehicle may already have exported its integrated weapon. It
        // has no pickup model and needs no second standalone conversion.
        if unassigned && objects.written.contains_key(key) {
            continue;
        }
        let kind = if unassigned && unit_only.contains(key) {
            Some(arsenal::ItemKind::UnitWeapon)
        } else if unassigned && key.group == FourCC(*b"eqip") {
            Some(arsenal::ItemKind::Equipment(arsenal::EquipmentKind::Uncharged))
        } else {
            item_kind(key.group, role)
        };
        let Some(kind) = kind else {
            step.unmapped.push((key.clone(), format!("role {role}: Halo 2 has no equipment of its kind; not converted")));
            step.items_failed += 1;
            continue;
        };
        let group = tags::defs::fourcc_text(key.group);
        let path = key.path.strip_prefix(prefix).unwrap_or(&key.path);
        let Some(id) = h3_map::FourCc::new(&group).and_then(|g| set.main.find_tag(path, g)) else {
            step.items_absent += 1;
            continue;
        };
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(inputs.sounds, set, id);
            arsenal::convert_item_with_particles(set, id, prefix, inputs.globals, kind, Some(&mut store_sound), inputs.particles)
        }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())));
        // A charged pickup without a role cannot be exported as an
        // uncharged library body. A placement still has to resolve below.
        if unassigned && let Err(why @ h3_convert::Error::EquipmentRoleRequired(_)) = &done
        {
            losses.push((key.clone(), format!("role {role}: not converted: {why}")));
            continue;
        }
        let result = done.map_err(|e| e.to_string()).and_then(|c| {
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
            objects.item_materials(in_sandbox || inputs.campaign.is_some()).extend(c.materials.iter().cloned());
            losses.extend(c.losses.iter().cloned());
            Ok(())
        });
        match result {
            Ok(()) => {
                if let Some(port) = WeaponPort::for_role(role)
                    && inputs.campaign.is_none()
                    && src.placements.iter().filter_map(|p| p.object.as_ref())
                        .chain(src.profiles.iter().flat_map(|p| p.primary.iter().chain(&p.secondary)))
                        .any(|o| o.key(prefix) == *key)
                {
                    objects.weapon_ports.insert(key.clone(), port);
                }
                step.items_converted += 1;
            }
            Err(why) => {
                step.items_failed += 1;
                step.unmapped.push((key.clone(), format!("role {role}: not converted: {why}")));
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
    let converted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(inputs.sounds, set, id);
        arsenal::convert_refs(set, prefix, inputs.globals, Some(&mut store_sound), &key, &wanted, inputs.particles)
    }))
    .unwrap_or_else(|_| {
        step.unmapped.push((key.clone(), "the sweeteners' conversion panicked: every slot left empty".into()));
        arsenal::Converted { keys: vec![None; wanted.len()], ..Default::default() }
    });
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
            Err(why) => step.unmapped.push((t.key.clone(), format!("a sweetener not stored: {why}"))),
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

/// Look up references only among this source's successful exports. A
/// stale file from a different level cannot satisfy a failed conversion.
fn exported_sound<R: Read + Seek>(
    sounds: &BTreeSet<TagKey>,
    set: &MapSet<R>,
    id: h3_map::TagId,
) -> Result<TagKey, String> {
    let group = set.main.tag_group(id).map_err(|e| e.to_string())?;
    let name = set.main.tag_name(id).ok_or_else(|| format!("unnamed sound {id:?}"))?;
    let group = if Some(group) == h3_map::FourCc::new("lsnd") {
        FourCC(*b"lsnd")
    } else if Some(group) == h3_map::FourCc::new("snd!") {
        FourCC(*b"snd!")
    } else {
        return Err(format!("{name}: unexpected sound group {group}"));
    };
    let key = h3_assets::sounds::key_or_prefixed(group, name);
    sounds.get(&key).cloned().ok_or_else(|| format!("{key} was not exported"))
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
    sounds: &BTreeSet<TagKey>,
    in_sandbox: bool,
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
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(sounds, set, id);
            h3_convert::vehicles::convert_vehicle_with(set, id, prefix, halo2, &mut templates, Some(&mut store_sound), particles)
        }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string())
    };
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
    objects.item_materials(in_sandbox).extend(c.object.materials.iter().cloned());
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
    /// Source scenery already present in a successfully stored sky model.
    bound_sky_scenery: BTreeSet<usize>,
    /// Per Halo 3 sound scenery placed: the Halo 2 `ssce` and the Halo 3
    /// tag's distance and cone angle bounds, or why there is none.
    pub sounds: BTreeMap<Object, Result<(TagKey, [[f32; 2]; 2]), String>>,
    /// The material keys the converted render models name.
    pub materials: BTreeSet<TagKey>,
    /// Materials only referenced by the rest of the exported library.
    library_materials: BTreeSet<TagKey>,
    /// Every key put, with the bytes it was put as.
    pub written: BTreeMap<TagKey, Vec<u8>>,
    /// Multiplayer pickups or starting weapons this map exported successfully.
    weapon_ports: BTreeMap<TagKey, WeaponPort>,
    /// What the converted chains leave out, by Halo 3 key.
    pub losses: Vec<(TagKey, String)>,
}

impl Objects {
    fn object_materials(&mut self, group: &str, placed: bool, campaign: bool) -> &mut BTreeSet<TagKey> {
        // A squad's character can spawn a creature without a placement or flock.
        self.item_materials(placed || (campaign && group == "crea"))
    }

    fn item_materials(&mut self, in_sandbox: bool) -> &mut BTreeSet<TagKey> {
        if in_sandbox { &mut self.materials } else { &mut self.library_materials }
    }
}

/// Reads each structure BSP's `environment_objects`
/// ([`scenario::read_environment_objects`]) into `src`'s placements, after
/// the scenario's own, so the object step converts what they name and the
/// scenario places them (docs/games/h3/objects.md, "Placements"). An object
/// whose `unique_id` is in `placed` is the scenario's own. A BSP that cannot
/// be read is a loss under its key; its objects are not placed.
pub fn environment_objects<R: Read + Seek>(
    set: &mut MapSet<R>,
    src: &mut scenario::Source,
    placed: &BTreeSet<u32>,
) -> Vec<(TagKey, String)> {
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
            .and_then(|tag| scenario::read_environment_objects(&set.main, &tag.root, n as i16, placed).map_err(|e| e.to_string()));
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

/// Every named source tag of a supported object class, whether the
/// current scenario places it or not.
fn library_objects<R: Read + Seek>(set: &MapSet<R>, groups: &[&str]) -> BTreeSet<Object> {
    let mut objects = BTreeSet::new();
    for &group in groups {
        let code = h3_map::FourCc::new(group).expect("object group");
        for id in set.main.tags_of_group(code) {
            if let Some(path) = set.main.tag_name(id) {
                objects.insert(Object { group: group.to_owned(), path: path.to_owned() });
            }
        }
    }
    objects
}

/// Export placed objects first so an alternate conversion of a shared
/// dependency cannot replace the copy the scenario actually uses.
#[allow(clippy::too_many_arguments)]
fn object_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    src: &scenario::Source,
    children: &BTreeMap<Object, Vec<scenario::SkyAttachment>>,
    sky_fallback: [f32; 3],
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Objects {
    let prefix = Game::Halo3.prefix();
    let mut out = Objects::default();
    let mut wanted: BTreeSet<Object> =
        src.placements.iter().filter(|p| scenario::is_object(p) && !scenario::is_effect_scenery(p)).filter_map(|p| p.object.clone()).collect();
    if inputs.campaign.is_some() {
        wanted.extend(src.placements.iter().filter(|p| scenario::is_unseen_wall(p)).filter_map(|p| p.object.clone()));
    }
    // The creatures the scenario's flocks release (`h3_convert::flocks`).
    wanted.extend(
        src.flocks
            .iter()
            .filter_map(|f| f.creature)
            .filter_map(|i| src.creatures.get(i))
            .filter_map(|c| c.object.clone()),
    );
    let skies: BTreeSet<Object> = src.skies.iter().flatten().cloned().collect();
    let mut library = library_objects(set, &["scen", "mach", "ctrl", "bloc", "crea"]);
    library.retain(|o| !wanted.contains(o) && !skies.contains(o));
    let jobs = wanted.into_iter().map(|o| (o, false, true))
        .chain(skies.into_iter().map(|o| (o, true, true)))
        .chain(library.into_iter().map(|o| (o, false, false)));
    let (globals, sounds, particles) = (inputs.globals, inputs.sounds, inputs.particles);
    let mut layouts = h3_convert::objects::ModelLayouts::default();
    let of_play = crate::h3_store_props::of_play(set);
    // The same ordered queue as the Halo 1 export. Only the writer can
    // select a shared model's first layout or commit a store variant.
    let Ok(()) = h1_import::workers::ordered_init(
        jobs.collect::<Vec<_>>(),
        MAX_WORKERS,
        inputs.open,
        |reader, (o, sky, placed)| {
            let mut local = h3_convert::objects::ModelLayouts::default();
            let prepared = reader.as_mut().ok().map(|reader| {
                prepare_object(reader, &o, sky, children, sky_fallback, globals, sounds, particles, &mut local)
            });
            (o, sky, placed, local, prepared)
        },
        |(o, sky, placed, local, prepared)| {
            // A shared model can require a second collision layout. Only
            // rebind that chain, or use the warm map if no cursor opened.
            let done = match prepared {
                Some(done) if layouts.accept(local) => done,
                _ => prepare_object(set, &o, sky, children, sky_fallback, globals, sounds, particles, &mut layouts),
            };
            let result = done.and_then(|(c, bound)| {
                for t in &c.tags {
                    let mut built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
                    crate::h3_store_props::own_names(&mut built, &of_play);
                    let (key, bytes) = (built.tag.key.clone(), tags::repo::format::encode(&built.tag));
                    if let Some(had) = out.written.get(&key) {
                        if *had != bytes {
                            if !bound.is_empty() {
                                return Err(format!("{key}: conflicting attached sky model"));
                            }
                            out.losses.push((
                                key,
                                "converted two ways (by two objects); the first is kept".into(),
                            ));
                        }
                        continue;
                    }
                    let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{key}: {e}"))?;
                    step.objects.add(&put);
                    note_variant(variants, &key, &put);
                    out.written.insert(key, bytes);
                }
                out.bound_sky_scenery.extend(bound);
                let materials = out.object_materials(&o.group, placed, inputs.campaign.is_some());
                materials.extend(c.materials.iter().cloned());
                out.losses.extend(c.losses.iter().cloned());
                Ok(c.key)
            });
            if result.is_ok() {
                step.objects_converted += 1;
            } else {
                step.objects_failed += 1;
            }
            if !placed {
                if let Err(why) = result {
                    step.unmapped.push((o.key(prefix), format!("object export: {why}")));
                }
            } else if sky {
                out.skies.insert(o, result);
            } else {
                out.placed.insert(o, result);
            }
            Ok::<_, std::convert::Infallible>(())
        },
    );
    out
}

#[allow(clippy::too_many_arguments)]
fn prepare_object<R: Read + Seek>(
    set: &mut MapSet<R>,
    o: &Object,
    sky: bool,
    children: &BTreeMap<Object, Vec<scenario::SkyAttachment>>,
    sky_fallback: [f32; 3],
    globals: &[String],
    sounds: &BTreeSet<TagKey>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    layouts: &mut h3_convert::objects::ModelLayouts,
) -> Result<(h3_convert::objects::Object, BTreeSet<usize>), String> {
    let prefix = Game::Halo3.prefix();
    let id = h3_map::FourCc::new(&o.group).and_then(|g| set.main.find_tag(&o.path, g));
    match id {
        None => Err(format!("{}: not in the map", o.key(prefix))),
        Some(id) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if sky {
                let rows = children.get(o).map_or(&[][..], Vec::as_slice);
                h3_convert::objects::convert_sky_with_children(set, id, prefix, sky_fallback, rows)
            } else {
                let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(sounds, set, id);
                h3_convert::objects::convert_level_object(
                    set, id, prefix, globals, Some(&mut store_sound), particles, layouts,
                ).map(|object| (object, BTreeSet::new()))
            }
        }))
        .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
        .map_err(|e| e.to_string()),
    }
}

/// Exports all sound scenery and resolves each placement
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
    let placed: BTreeSet<Object> =
        src.placements.iter().filter(|p| p.block == "sound_scenery").filter_map(|p| p.object.clone()).collect();
    let mut wanted = library_objects(set, &["ssce"]);
    wanted.extend(placed.iter().cloned());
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
        if !placed.contains(&o) && let Err(why) = &result {
            step.unmapped.push((o.key(prefix), format!("object export: {why}")));
        }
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
    let placed: BTreeSet<Object> =
        src.placements.iter().filter(|p| scenario::is_effect_scenery(p)).filter_map(|p| p.object.clone()).collect();
    let mut wanted = library_objects(set, &["efsc"]);
    wanted.extend(placed.iter().cloned());
    if wanted.is_empty() {
        return;
    }
    let effe = h3_map::FourCc::new("effe").expect("fourcc");
    for o in wanted {
        let read = h3_map::FourCc::new(&o.group)
            .and_then(|g| set.main.find_tag(&o.path, g))
            .ok_or_else(|| format!("{}: not in the map", o.key(prefix)))
            .and_then(|id| h3_convert::effect_scenery::read(&mut set.main, id, prefix).map_err(|e| e.to_string()));
        let result = read.and_then(|s| {
            let refs: Vec<(h3_map::FourCc, h3_map::TagId)> = s.effects.iter().map(|(_, id)| (effe, *id)).collect();
            let converted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(inputs.sounds, set, id);
                arsenal::convert_refs(set, prefix, inputs.globals, Some(&mut store_sound), &s.key, &refs, inputs.particles)
            }))
            .map_err(|_| format!("{}: the effect's conversion panicked", s.key))?;
            let materials = if placed.contains(&o) { &mut out.materials } else { &mut out.library_materials };
            materials.extend(converted.materials.iter().cloned());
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
        if !placed.contains(&o) && let Err(why) = &result {
            step.unmapped.push((o.key(prefix), format!("object export: {why}")));
        }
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
/// placeholders. The `halo3` sandbox's player rows name the `bipd`s. A
/// mission gets the Chief, its squads' units and the bodies it places.
#[allow(clippy::too_many_arguments)]
fn character_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    particles: Option<&[h1_objects::particles::ParticleShader]>,
    sounds: &BTreeSet<TagKey>,
    placements: &[scenario::Placement],
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    use h3_convert::characters::{Character, CHIEF, CRATER_ACTORS, ELITE, SPARTAN};
    let player = match source.level {
        LevelKind::Campaign => {
            let chief = unit_step(store, source, set, halo2, out, variants, step, "the Chief", Character::Player(&CHIEF), sounds, particles);
            let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), CHIEF.biped));
            stand_in(store, source, out, key, chief)?;
            if source.stem == "020_base" {
                for actor in h3_convert::characters::JUNGLE_ACTORS.into_iter().chain([h3_convert::characters::JACKAL_ACTOR]) {
                    unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles)?;
                }
            } else if source.stem == "070_waste" {
                for actor in h3_convert::characters::JUNGLE_ACTORS.into_iter()
                    .chain([h3_convert::characters::JACKAL_ACTOR, h3_convert::characters::HUNTER_ACTOR])
                {
                    let _ = unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles);
                }
            } else if source.stem == "040_voi" {
                for actor in h3_convert::characters::STORM_ACTORS {
                    unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles)?;
                }
            } else if source.stem == "120_halo" {
                for actor in h3_convert::characters::SUMMIT_ACTORS.into_iter()
                    .chain(h3_convert::characters::CONTROL_ROOM_ACTORS)
                {
                    unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles)?;
                }
            } else if source.stem == "100_citadel" {
                for actor in h3_convert::characters::TOWER_ACTORS {
                    unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles)?;
                }
            } else if source.stem == "050_floodvoi" {
                for actor in h3_convert::characters::WORKERTOWN_ACTORS.into_iter()
                    .chain(h3_convert::characters::WORKERTOWN_REINFORCEMENTS)
                    .chain(h3_convert::characters::FLOODGATE_ACTORS)
                {
                    let _ = unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles);
                }
            } else if source.stem == "010_jungle" {
                // Actor losses are named by unit_step. An incomplete squad must not be
                // installed, but it does not prevent the playable opening from exporting.
                for actor in CRATER_ACTORS.into_iter().chain(h3_convert::characters::JUNGLE_ACTORS)
                    .chain([h3_convert::characters::JACKAL_ACTOR]) {
                    let _ = unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles);
                }
            }
            // A body that does not convert costs its placements alone.
            for actor in placed_only(placements, &out.losses) {
                let _ = unit_step(store, source, set, halo2, out, variants, step, actor.biped(), actor, sounds, particles);
            }
            Ok(())
        }
        LevelKind::Multiplayer => {
            for (who, p) in [("the Spartan", SPARTAN), ("the Elite", ELITE)] {
                let _ = unit_step(store, source, set, halo2, out, variants, step, who, Character::Player(&p), sounds, particles);
            }
            Ok(())
        }
    };
    let globals = globals_step(store, source, set, halo2, particles, sounds, out, variants, step);
    // Both sheets are required to publish the campaign player. Multiplayer
    // keeps its own per-character losses for alternate sandbox selections.
    if source.level == LevelKind::Campaign {
        let key = TagKey::new(FourCC(*b"matg"), format!("{}globals\\globals", Game::Halo3.prefix()));
        player.and(stand_in(store, source, out, key, globals))?;
    }
    Ok(())
}

/// The units a mission places by hand that its squads did not bring. Every
/// unit tried, converted or not, has a line in `losses` under its biped.
fn placed_only(
    placements: &[scenario::Placement],
    losses: &[(TagKey, String)],
) -> Vec<h3_convert::characters::Character<'static>> {
    let bodies = placements.iter()
        .filter(|p| p.block == "bipeds")
        .filter_map(|p| p.object.as_ref())
        .map(|o| o.path.as_str());
    let mut actors = h3_convert::characters::placed_actors(bodies);
    actors.retain(|a| {
        let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), a.biped()));
        !losses.iter().any(|(k, _)| *k == key)
    });
    actors
}

/// A film level need not hold the player's body or sheet, or hold all of
/// them. The missions' own, once in the store, serve it: the loss is named
/// and the level goes on. A mission must convert its own.
fn stand_in(
    store: &mut Store,
    source: &Source,
    out: &mut Objects,
    key: TagKey,
    made: Result<(), String>,
) -> Result<(), String> {
    let Err(why) = made else { return Ok(()) };
    if !h3_map::campaign::cutscene_level(&source.stem) {
        return Err(why);
    }
    let held = TagSource::read(store.repo(), &key).map_err(|e| format!("{key}: {e}"))?;
    if held.is_none() {
        return Err(format!("{why}; no imported mission supplies {key} either"));
    }
    out.losses.push((key, format!("{why}; the one an imported mission wrote is used")));
    Ok(())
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
    sounds: &BTreeSet<TagKey>,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    use h3_convert::player_globals::convert_globals_with;
    let prefix = Game::Halo3.prefix();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(sounds, set, id);
        convert_globals_with(set, prefix, halo2, Some(&mut store_sound), particles)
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
        out.materials.extend(o.materials.iter().cloned());
        out.losses.extend(o.losses.iter().cloned());
        Ok(())
    });
    match &result {
        Ok(()) => step.objects_converted += 1,
        Err(why) => {
            step.objects_failed += 1;
            out.losses.push((
                TagKey::new(FourCC(*b"matg"), format!("{prefix}globals\\globals")),
                format!("the player globals sheet not converted: {why}"),
            ));
        }
    }
    result.map_err(|why| format!("the player globals sheet not converted: {why}"))
}

/// A character or biped built from loose fields. Keep every external
/// template dependency visible to fresh scenario assembly.
fn character_tag(tag: LooseTag) -> Result<Built, String> {
    let tree = tag.tree().ok_or_else(|| format!("{}: an alias, not a tree", tag.key))?;
    if !tree.raws.is_empty() {
        return Err(format!("{}: {} unexpected raw resources in a character definition", tag.key, tree.raws.len()));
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
    Ok(Built { tag, raws: Vec::new(), templates })
}

enum Encounter {
    /// Every character the mission names.
    Palette,
    Hangar,
    ArkBowl,
    Storm,
    Crater,
    Jungle,
    GruntCamp,
    Workertown,
    WorkertownMarines,
    WorkertownInfection,
    WarehouseCarrier,
    Lakebed,
    Summit,
    ControlRoom,
    Tower,
}

/// Export each encounter's complete character graph separately from its units.
fn encounter_characters<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
    encounter: Encounter,
) -> Result<(), String> {
    let units = out.written.keys()
        .filter(|k| [*b"bipd", *b"crea", *b"vehi"].map(FourCC).contains(&k.group))
        .cloned().collect();
    let export = match encounter {
        Encounter::Palette => h3_convert::characters::ai::palette,
        Encounter::Hangar => h3_convert::characters::ai::hangar,
        Encounter::ArkBowl => h3_convert::characters::ai::ark_bowl,
        Encounter::Summit => h3_convert::characters::ai::summit,
        Encounter::ControlRoom => h3_convert::characters::ai::control_room,
        Encounter::Tower => h3_convert::characters::ai::tower,
        Encounter::Storm => h3_convert::characters::ai::storm,
        Encounter::Crater => h3_convert::characters::ai::sierra,
        Encounter::Jungle => h3_convert::characters::ai::jungle_walk,
        Encounter::GruntCamp => h3_convert::characters::ai::grunt_camp,
        Encounter::Workertown => h3_convert::characters::ai::workertown,
        Encounter::WorkertownMarines => h3_convert::characters::ai::workertown_reinforcements,
        Encounter::WarehouseCarrier => h3_convert::characters::ai::warehouse_carrier,
        Encounter::Lakebed => h3_convert::characters::ai::lakebed,
        Encounter::WorkertownInfection => h3_convert::characters::ai::workertown_infection,
    };
    let graph = export(&mut set.main, Game::Halo3.prefix(), &units, &mut |key| {
        let tag = TagSource::read(store.repo(), key).map_err(|e| format!("{key}: {e}"))?
            .ok_or_else(|| format!("missing exported character template {key}"))?;
        Ok(LooseTag { key: key.clone(), body: tag.body.clone() })
    }).map_err(|e| e.to_string())?;
    let tags = graph.tags.into_iter().map(character_tag).collect::<Result<Vec<_>, _>>()?;
    // No partial graph can satisfy squad dependencies.
    for b in &tags {
        let put = store.put_built(source, CONVERTER, b).map_err(|e| format!("{}: {e}", b.tag.key))?;
        step.objects.add(&put);
        note_variant(variants, &b.tag.key, &put);
    }
    for b in tags {
        out.written.insert(b.tag.key.clone(), tags::repo::format::encode(&b.tag));
    }
    out.losses.extend(graph.losses);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn unit_step<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    halo2: &[String],
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
    who: &str,
    unit: h3_convert::characters::Character<'_>,
    sounds: &BTreeSet<TagKey>,
    particles: Option<&[h1_objects::particles::ParticleShader]>,
) -> Result<(), String> {
    use h3_convert::characters::{convert_character, spartan_biped};
    let prefix = Game::Halo3.prefix();
    let bipd = TagKey::new(FourCC(*b"bipd"), format!("{prefix}{}", unit.biped()));
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut store_sound = |set: &mut MapSet<R>, id| exported_sound(sounds, set, id);
        convert_character(set, prefix, halo2, unit, Some(&mut store_sound), particles)
    }))
    .unwrap_or_else(|_| Err(h3_convert::Error::Invalid("the conversion panicked".into())))
    .map_err(|e| e.to_string());
    let result = done.and_then(|c| {
        // The bipd uses a Halo 2 behaviour template: read it first, so
        // a store without it puts none of the chain.
        let player = TagKey::new(FourCC(*b"bipd"), unit.halo2_template());
        let template = TagSource::read(store.repo(), &player)
            .map_err(|e| format!("{player}: {e}"))?
            .ok_or_else(|| format!("the store has no {player}, {who}'s biped template: run h2 tags extract"))?;
        let template = LooseTag { key: player.clone(), body: template.body.clone() };
        let (tag, lost) = spartan_biped(&template, &c.biped).map_err(|e| e.to_string())?;
        let biped = character_tag(tag)?;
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
        out.materials.extend(c.object.materials.iter().cloned());
        out.losses.extend(c.object.losses.iter().cloned());
        out.losses.extend(lost.into_iter().map(|l| (bipd.clone(), l)));
        out.losses.push((
            bipd.clone(),
            format!(
                "Halo 2's {} supplies the character shapes. Movement, melee damage and body materials use the converted Halo 3 fields.{}",
                unit.halo2_template(),
                if matches!(unit, h3_convert::characters::Character::Player(_)) {
                    " The player model draws the default variant."
                } else {
                    ""
                }
            ),
        ));
        Ok(())
    });
    match &result {
        Ok(()) => step.objects_converted += 1,
        Err(why) => {
            step.objects_failed += 1;
            out.losses.push((bipd, format!("{who}'s biped, models and graphs not converted: {why}")));
        }
    }
    result.map_err(|why| format!("{who} not converted: {why}"))
}

/// The scenario's view of a converted structure BSP: its keys, checksum,
/// one centroid per Halo 2 cluster (the middle of the cluster's bounds) and
/// its ambient sound.
pub fn bsp_ref(c: &h3_convert::structure::Converted) -> BspRef {
    c.into()
}

/// The stored Halo 3 shader of material key `k` (group `rmsh`, its path
/// the render method's with a chart suffix, [`h3_convert::shader::Chart`]),
/// read from the map, and what it draws as a simpler option (named)
/// (docs/games/h3/materials.md, "The stored material"). Its maps are keys
/// into the BSP's texture pack, not tags: the built map carries none.
pub fn halo3_shader<R: Read + Seek>(m: &mut h3_map::H3Map<R>, k: &TagKey) -> h3_convert::Result<(Built, Vec<String>)> {
    use h3_convert::Error;
    use h3_convert::shader::{self as sh, Chart};
    let prefix = Game::Halo3.prefix();
    let (base, chart) = Chart::split(&k.path).ok_or_else(|| Error::Invalid("no chart in the key".into()))?;
    let path = base.strip_prefix(prefix).unwrap_or(base);
    // A scenario decal's material: its decal system's render method
    // (docs/games/h3/decals.md).
    if sh::find(m, path).is_none()
        && let Some(id) = h3_convert::decals::find(m, path)
    {
        let (stored, lost) = h3_convert::decals::stored(m, id, chart)?;
        let root = Block::new(stored.shader.to_bytes());
        let built = Built::new_in(Game::Halo3, k.clone(), &root, &[], None, &h1_store::Refs::new(), None)?;
        return Ok((built, lost));
    }
    // A set of plants drawn as geometry (docs/games/h3/plants.md).
    if sh::find(m, path).is_none()
        && let Some(id) = h3_convert::plants::field::find(m, path)
    {
        let set = h3_convert::plants::set(m, id)?;
        let stored = h3_convert::plants::field::stored(m, &set, chart)?;
        let root = Block::new(stored.shader.to_bytes());
        let built = Built::new_in(Game::Halo3, k.clone(), &root, &[], None, &h1_store::Refs::new(), None)?;
        return Ok((built, Vec::new()));
    }
    let id = sh::find(m, path).ok_or_else(|| Error::Invalid(format!("no render method, decal or plants {path} in the map")))?;
    let rm = sh::read(m, id)?;
    let family = sh::family_for(&rm.group.to_string(), &rm.picks)
        .map_err(|why| Error::Unsupported(format!("no native family ({why})")))?;
    let mut stored = sh::stored(family, &rm.picks, &rm.params, chart);
    let drawn = h3_convert::atmosphere::drawn(m, id)?;
    let atmosphere_lost = drawn.lost;
    stored.shader.atmosphere = drawn.atmosphere;
    stored.shader.camera_atmospheres = drawn.camera;
    let root = Block::new(stored.shader.to_bytes());
    let lost = sh::approximations_of(rm.group, &rm.picks).into_iter().chain(sh::value_approximations(&rm.params)).map(str::to_owned).chain(atmosphere_lost).collect();
    let built = Built::new_in(Game::Halo3, k.clone(), &root, &[], None, &h1_store::Refs::new(), None)?;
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
