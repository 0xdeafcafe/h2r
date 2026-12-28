//! Placed water: the surfaces an author lays on a level in Studio
//! (docs/engine/native-render/water.md, "Placed water").
//!
//! A `water` package item is one YAML document ([`Doc`]) of [`Placed`]
//! surfaces: a rectangle on the ground (`rect`, world units: x0, y0, x1,
//! y1), the height of its surface (`height`, world units) and its look
//! (`look`: a look of the level's own water, by name, or [`PLAIN`]). It
//! may also hold water with a mesh of its own (`crate::water_sheets`). The
//! item is scoped to maps by its `maps` like any package item
//! (`content::package::Kind::Water`, client scope: nothing the simulation
//! reads is in it).
//!
//! The game's loader reads the package stack ([`resolve_under`]) for the
//! map it loads and lays each surface into the level's water pack
//! ([`append`]): the same pack the renderer draws a Halo 3 level's water
//! from, and the one Halo 2's water is lifted into. Nothing here draws.
//! Studio writes the file ([`Doc::to_yaml`]) and asks the game to reload
//! the level's world; `game_render::water_authored` is the game's side.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE, Manifest, bare_map};
use serde::{Deserialize, Serialize};

use crate::water_pack::{Look, Pack, Surface, Vertex};
use crate::water_sheets::{MAX_SHEETS, Mirror, Sheet};

/// A water item's file name ends with this.
pub const SUFFIX: &str = ".water.yaml";
/// The folder of a package that holds the items' files.
pub const DIR: &str = "water";
/// The look every level offers: a flat, clear water with no maps of its
/// own. The loader makes it ([`append`]'s `plain`).
pub const PLAIN: &str = "plain";
/// The style of a water that is drawn as it was made. An entry with it says
/// somebody chose that; a water of the level's own with no entry is drawn as
/// [`usual_style`] has it, or as it was made (`level_water::surfaces::Unchosen`).
pub const ORIGINAL: &str = "original";

/// The style of a level's own water nobody chose one for, by the shader it is
/// drawn with: Halo 3's on Halo 2's water. Water converted from Halo 1 or
/// Halo 3 is its own game's already, and stays as it was made.
pub fn usual_style(look: &str) -> &'static str {
    let from = |prefix: &str| look.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    if from("halo1\\") || from("halo3\\") { ORIGINAL } else { "halo3" }
}
/// Most surfaces one document holds.
pub const MAX_SURFACES: usize = 64;
/// The least side of a rectangle, world units.
pub const MIN_SIDE: f32 = 0.05;
/// The furthest a coordinate or a height may be from the origin, world
/// units.
pub const LIMIT: f32 = 4096.0;
/// Texture coordinates a world unit (**S**: the bump's tile is the look's
/// own).
pub const UV_PER_UNIT: f32 = 0.5;

/// The file of `map`'s water in a package: `water/<map>.water.yaml`.
pub fn file_for(map: &str) -> String {
    format!("{DIR}/{}{SUFFIX}", bare_map(map))
}

/// One placed surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Names it in the document: letters, digits, `-` and `_`.
    pub id: String,
    /// `[x0, y0, x1, y1]`, world units; `x0 < x1` and `y0 < y1`.
    pub rect: [f32; 4],
    /// The surface's height, world units.
    pub height: f32,
    /// A look of the level's water by name, or [`PLAIN`].
    pub look: String,
}

impl Placed {
    /// The corners ordered, so `x0 < x1` and `y0 < y1`.
    pub fn normalised(mut self) -> Self {
        let r = self.rect;
        self.rect = [r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])];
        self
    }

    /// The rectangle's centre, world units.
    pub fn centre(&self) -> [f32; 3] {
        [(self.rect[0] + self.rect[2]) / 2.0, (self.rect[1] + self.rect[3]) / 2.0, self.height]
    }

    /// Whether the point `[x, y]` is over the rectangle.
    pub fn covers(&self, at: [f32; 2]) -> bool {
        at[0] >= self.rect[0] && at[0] <= self.rect[2] && at[1] >= self.rect[1] && at[1] <= self.rect[3]
    }

    /// The four corners of the surface, counter-clockwise seen from above.
    pub fn ring(&self) -> [[f32; 3]; 4] {
        let [x0, y0, x1, y1] = self.rect;
        let z = self.height;
        [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
    }

    fn check(&self) -> Result<(), String> {
        let id = &self.id;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("{id:?} cannot name a surface: letters, digits, '-' and '_'"));
        }
        if self.look.trim().is_empty() {
            return Err(format!("{id}: a look is needed (a look of the level's water, or {PLAIN:?})"));
        }
        if !self.rect.iter().chain([&self.height]).all(|v| v.is_finite() && v.abs() <= LIMIT) {
            return Err(format!("{id}: the rectangle and the height are numbers within {LIMIT} world units of the origin"));
        }
        let [x0, y0, x1, y1] = self.rect;
        if !(x1 - x0 >= MIN_SIDE && y1 - y0 >= MIN_SIDE) {
            return Err(format!("{id}: the rectangle is at least {MIN_SIDE} world units on each side, x0 and y0 first"));
        }
        Ok(())
    }
}

/// Where a water's shore comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShoreKind {
    /// Measured from the ground under it, where it is drawn as Halo 3's. Water
    /// that came with a painted shore keeps that one.
    #[default]
    Measured,
    /// As the water was made: the painted one, or none.
    Made,
    /// No shore at all, even where one was painted.
    None,
}

/// How water meets its bank (docs/engine/native-render/water.md, "The shore").
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shore {
    pub kind: ShoreKind,
    /// How much foam lies along it, 0 to 1.
    pub foam: f32,
    /// How far out that lies, world units.
    pub reach: f32,
    /// The depth at which hardly any of the bed shows, world units; as the
    /// water's look has it when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<f32>,
}

impl Default for Shore {
    fn default() -> Self {
        Self { kind: ShoreKind::Measured, foam: 0.8, reach: 1.5, clear: None }
    }
}

impl Shore {
    /// Why it cannot be used.
    pub fn check(&self) -> Result<(), String> {
        let within = |what: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && v >= lo && v <= hi { Ok(()) } else { Err(format!("{what} {v} is not between {lo} and {hi}")) }
        };
        within("foam at edges", self.foam, 0.0, 1.0)?;
        within("how far foam reaches", self.reach, 0.0, 20.0)?;
        self.clear.map_or(Ok(()), |clear| within("clear to", clear, 0.01, 1_000.0))
    }
}

/// A map's placed water: the document a `water` item holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Doc {
    #[serde(default)]
    pub surfaces: Vec<Placed>,
    /// Optional material presets by surface. A placed id follows its rectangle.
    /// A built-in id includes the BSP checksum so a replacement BSP cannot
    /// pick up a different surface's override by index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, String>,
    /// The shore of each water somebody chose one for, by the same keys. The
    /// rest have the usual one ([`Shore::default`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shores: BTreeMap<String, Shore>,
    /// Water with a mesh of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<Sheet>,
    /// The sky the sheets reflect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<Mirror>,
}

impl Doc {
    /// Reads a document and checks it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = if text.trim().is_empty() {
            Self::default()
        } else {
            serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?
        };
        doc.check()?;
        Ok(doc)
    }

    /// The document as the file holds it.
    pub fn to_yaml(&self) -> Result<String, String> {
        serde_yaml_ng::to_string(self).map_err(|e| e.to_string())
    }

    /// Refuses a document the loader would not take: a bad surface, a
    /// repeated id, or more than [`MAX_SURFACES`].
    pub fn check(&self) -> Result<(), String> {
        if self.surfaces.len() > MAX_SURFACES {
            return Err(format!("{} surfaces: a document holds at most {MAX_SURFACES}", self.surfaces.len()));
        }
        let known = |id: &str| {
            if let Some(s) = id.strip_prefix("placed:") {
                return self.get(s).is_some();
            }
            id.strip_prefix("bsp:").and_then(|s| s.split_once(':')).is_some_and(|(sum, index)| {
                sum.len() == 8
                    && sum.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && index.parse::<u32>().is_ok_and(|i| i.to_string() == index)
            })
        };
        for (id, shore) in &self.shores {
            if !known(id) {
                return Err(format!("invalid water shore for surface {id:?}"));
            }
            shore.check().map_err(|why| format!("{id}: {why}"))?;
        }
        for (id, style) in &self.styles {
            if !known(id) || style.is_empty() || !style.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(format!("invalid water style {style:?} for surface {id:?}"));
            }
        }
        for (i, s) in self.surfaces.iter().enumerate() {
            s.check()?;
            if self.surfaces[..i].iter().any(|o| o.id == s.id) {
                return Err(format!("{}: two surfaces have this id", s.id));
            }
        }
        if self.sheets.len() > MAX_SHEETS {
            return Err(format!("{} sheets: a document holds at most {MAX_SHEETS}", self.sheets.len()));
        }
        for (i, s) in self.sheets.iter().enumerate() {
            s.check()?;
            if self.sheets[..i].iter().any(|o| o.id == s.id) {
                return Err(format!("{}: two sheets have this id", s.id));
            }
        }
        if let Some(sky) = &self.sky {
            sky.bytes()?;
        }
        Ok(())
    }

    /// The surface called `id`.
    pub fn get(&self, id: &str) -> Option<&Placed> {
        self.surfaces.iter().find(|s| s.id == id)
    }

    /// The first `water-<n>` no surface has.
    pub fn next_id(&self) -> String {
        (1..).map(|n| format!("water-{n}")).find(|id| self.get(id).is_none()).unwrap_or_default()
    }

    /// The document with a surface added: `id` (else the next free one),
    /// its corners ordered. Answers the id.
    pub fn add(&self, id: Option<&str>, rect: [f32; 4], height: f32, look: &str) -> Result<(Self, String), String> {
        let id = id.map_or_else(|| self.next_id(), str::to_owned);
        let mut next = self.clone();
        next.surfaces.push(Placed { id: id.clone(), rect, height, look: look.to_owned() }.normalised());
        next.check()?;
        Ok((next, id))
    }

    /// The document with surface `id` changed: each given field replaces
    /// the surface's.
    pub fn set(&self, id: &str, rect: Option<[f32; 4]>, height: Option<f32>, look: Option<&str>) -> Result<Self, String> {
        let at = self.surfaces.iter().position(|s| s.id == id).ok_or_else(|| format!("no surface {id:?}"))?;
        let mut next = self.clone();
        let s = &mut next.surfaces[at];
        if let Some(r) = rect {
            s.rect = r;
        }
        if let Some(h) = height {
            s.height = h;
        }
        if let Some(l) = look {
            s.look = l.to_owned();
        }
        next.surfaces[at] = next.surfaces[at].clone().normalised();
        next.check()?;
        Ok(next)
    }

    /// The document less surface `id`.
    pub fn remove(&self, id: &str) -> Result<Self, String> {
        let at = self.surfaces.iter().position(|s| s.id == id).ok_or_else(|| format!("no surface {id:?}"))?;
        let mut next = self.clone();
        next.surfaces.remove(at);
        next.styles.remove(&format!("placed:{id}"));
        next.shores.remove(&format!("placed:{id}"));
        Ok(next)
    }

    /// The topmost surface over `[x, y]`: the last one laid that covers it.
    pub fn pick(&self, at: [f32; 2]) -> Option<&Placed> {
        self.surfaces.iter().rev().find(|s| s.covers(at))
    }
}

/// What reading the package stack for one map gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    /// Every item's surfaces and sheets, in the stack's order; a later one
    /// of the same id replaces the earlier, and the last sky counts.
    pub doc: Doc,
    /// `<package>:<source>` of each item read.
    pub from: Vec<String>,
    /// Why a package or an item did not read; the item is skipped.
    pub problems: Vec<String>,
}

/// The water of `map` over the package folders `stack`, first to load
/// first: each `water` item whose `maps` take the map.
pub fn resolve(stack: &[PathBuf], map: &str) -> Resolved {
    let map = bare_map(map);
    let mut out = Resolved::default();
    for dir in stack {
        let manifest = hostfs::read_to_string(dir.join(MANIFEST_FILE))
            .map_err(|e| e.to_string())
            .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
        let manifest = match manifest {
            Ok(m) => m,
            Err(e) => {
                out.problems.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let id = manifest.package.id.clone();
        for item in &manifest.items {
            if item.kind != Kind::Water || !item.maps.takes(&map) {
                continue;
            }
            let Some(source) = item.source.as_deref() else {
                out.problems.push(format!("{id}: a water item has no source"));
                continue;
            };
            let read = hostfs::read_to_string(dir.join(source)).map_err(|e| e.to_string()).and_then(|t| Doc::parse(&t));
            match read {
                Ok(doc) => {
                    for s in doc.surfaces {
                        // A new rectangle with a reused id owns its own appearance.
                        out.doc.styles.remove(&format!("placed:{}", s.id));
                        out.doc.shores.remove(&format!("placed:{}", s.id));
                        out.doc.surfaces.retain(|o| o.id != s.id);
                        out.doc.surfaces.push(s);
                    }
                    out.doc.styles.extend(doc.styles);
                    out.doc.shores.extend(doc.shores);
                    for s in doc.sheets {
                        out.doc.sheets.retain(|o| o.id != s.id);
                        out.doc.sheets.push(s);
                    }
                    out.doc.sky = doc.sky.or(out.doc.sky);
                    out.from.push(format!("{id}:{source}"));
                }
                Err(e) => out.problems.push(format!("{id}:{source}: {e}")),
            }
        }
    }
    out
}

/// [`resolve`] over the packages under `data_root`
/// (`crate::lightmap_recipe::packages_under`).
pub fn resolve_under(data_root: &Path, map: &str) -> Resolved {
    resolve(&crate::lightmap_recipe::packages_under(data_root), map)
}

/// The renderer's surface for `placed` under look `look` (an index into
/// the pack's looks): a flat quad facing up, lit by no page.
pub fn surface_of(placed: &Placed, look: u16) -> Surface {
    let vertex = |p: [f32; 3]| Vertex {
        position: p,
        uv: [p[0] * UV_PER_UNIT, p[1] * UV_PER_UNIT],
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0],
        binormal: [0.0, -1.0, 0.0],
        lightmap: [0.0, 0.0],
        water: [0.0; 9],
    };
    Surface { look, page: -1, cluster: 0, vertices: placed.ring().map(vertex).to_vec(), triangles: vec![[0, 1, 2], [0, 2, 3]] }
}

/// What [`append`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Appended {
    /// Surfaces laid into the pack.
    pub added: usize,
    /// Surfaces left out, each with why.
    pub skipped: Vec<String>,
}

/// Lays `doc`'s surfaces into `pack`, each under the look of the pack
/// that has its name; [`PLAIN`] is made by `plain` and added to the pack
/// the first time a surface asks for it. A surface whose look the pack
/// lacks is left out and named.
pub fn append(pack: &mut Pack, doc: &Doc, plain: &dyn Fn() -> Look) -> Appended {
    let mut out = Appended::default();
    for s in &doc.surfaces {
        let at = match pack.looks.iter().position(|l| l.name == s.look) {
            Some(i) => i,
            None if s.look == PLAIN => {
                pack.looks.push(plain());
                pack.looks.len() - 1
            }
            None => {
                out.skipped.push(format!("{}: the level has no water look {:?}", s.id, s.look));
                continue;
            }
        };
        let Ok(look) = u16::try_from(at) else {
            out.skipped.push(format!("{}: the pack has too many looks", s.id));
            continue;
        };
        pack.surfaces.push(surface_of(s, look));
        out.added += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::water_pack::{MAPS, MapRef, Options, param};

    fn look(name: &str) -> Look {
        Look {
            name: name.into(),
            options: Options { global_shape: 0, foam: 0, reflection: 0, refraction: 0, bank_alpha: 0, watercolor: 0, no_dynamic_lights: false, cube_reflection: false },
            params: [0.0; param::COUNT],
            maps: [MapRef::default(); MAPS],
        }
    }

    fn empty_pack(looks: &[&str]) -> Pack {
        Pack { structure_checksum: 7, looks: looks.iter().map(|n| look(n)).collect(), surfaces: Vec::new(), underwater: Vec::new(), ripples: None }
    }

    #[test]
    fn a_document_round_trips_through_its_yaml() {
        let doc = Doc::default().add(None, [4.0, 3.0, 0.0, 1.0], 2.5, "plain").unwrap().0;
        assert_eq!(doc.surfaces[0].rect, [0.0, 1.0, 4.0, 3.0], "the corners are ordered");
        assert_eq!(doc.surfaces[0].id, "water-1");
        assert_eq!(Doc::parse(&doc.to_yaml().unwrap()).unwrap(), doc);
        assert_eq!(Doc::parse("").unwrap(), Doc::default());
    }

    #[test]
    fn style_changes_preserve_the_look_and_cannot_leak_into_reused_ids() {
        let (mut doc, id) = Doc::default().add(None, [0., 0., 2., 2.], 1., "lake").unwrap();
        let key = format!("placed:{id}");
        doc.styles.insert(key.clone(), "pool".into());
        doc.styles.insert("bsp:abcdef12:0".into(), "river".into());
        let saved = Doc::parse(&doc.to_yaml().unwrap()).unwrap();
        assert_eq!(saved, doc);
        assert_eq!(saved.get(&id).unwrap().look, "lake");
        let removed = saved.remove(&id).unwrap();
        assert!(!removed.styles.contains_key(&key));
        assert_eq!(removed.styles["bsp:abcdef12:0"], "river");
        assert!(Doc::parse("styles: {'placed:missing': pool}").is_err());
        assert!(Doc::parse("styles: {'bsp:123:0': pool}").is_err());
    }

    #[test]
    fn a_shore_goes_through_its_document_and_away_with_its_water() {
        let (mut doc, id) = Doc::default().add(None, [0., 0., 2., 2.], 1., "lake").unwrap();
        let key = format!("placed:{id}");
        assert!(!doc.to_yaml().unwrap().contains("shores"), "one nobody chose is not written");
        doc.shores.insert(key.clone(), Shore { kind: ShoreKind::None, clear: Some(2.0), ..Shore::default() });
        doc.shores.insert("bsp:abcdef12:0".into(), Shore { foam: 0.25, ..Shore::default() });
        assert_eq!(Doc::parse(&doc.to_yaml().unwrap()).unwrap(), doc);
        assert_eq!(doc.remove(&id).unwrap().shores.len(), 1);
        assert_eq!(Doc::parse("shores: {'bsp:abcdef12:0': {kind: made}}").unwrap().shores["bsp:abcdef12:0"].kind, ShoreKind::Made);
        for bad in ["{'placed:missing': {}}", "{'bsp:abcdef12:0': {foam: 2}}", "{'bsp:abcdef12:0': {clear: 0}}", "{'bsp:abcdef12:0': {kind: sandy}}"] {
            assert!(Doc::parse(&format!("shores: {bad}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_bad_surface_is_refused_by_name() {
        let doc = Doc::default();
        assert!(doc.add(Some("a b"), [0.0, 0.0, 1.0, 1.0], 0.0, "plain").is_err());
        assert!(doc.add(None, [0.0, 0.0, 0.0, 1.0], 0.0, "plain").unwrap_err().contains("water-1"));
        assert!(doc.add(None, [0.0, 0.0, 1.0, 1.0], f32::NAN, "plain").is_err());
        assert!(doc.add(None, [0.0, 0.0, 1.0, 1.0], 0.0, " ").is_err());
        let one = doc.add(Some("pond"), [0.0, 0.0, 1.0, 1.0], 0.0, "plain").unwrap().0;
        assert!(one.add(Some("pond"), [2.0, 2.0, 3.0, 3.0], 0.0, "plain").is_err());
        assert!(Doc::parse("surfaces: [{id: a, rect: [0, 0, 1, 1], height: 0, look: plain, extra: 1}]").is_err());
    }

    #[test]
    fn set_remove_and_pick_work_on_ids() {
        let (doc, a) = Doc::default().add(None, [0.0, 0.0, 4.0, 4.0], 1.0, "plain").unwrap();
        let (doc, b) = doc.add(None, [2.0, 2.0, 6.0, 6.0], 2.0, "plain").unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("water-1", "water-2"));
        assert_eq!(doc.pick([3.0, 3.0]).map(|s| s.id.as_str()), Some("water-2"), "the last laid is on top");
        assert_eq!(doc.pick([1.0, 1.0]).map(|s| s.id.as_str()), Some("water-1"));
        assert!(doc.pick([9.0, 9.0]).is_none());
        let raised = doc.set("water-1", None, Some(5.0), Some("lake")).unwrap();
        assert_eq!((raised.get("water-1").unwrap().height, raised.get("water-1").unwrap().look.as_str()), (5.0, "lake"));
        assert!(doc.set("nope", None, Some(1.0), None).is_err());
        let gone = doc.remove("water-1").unwrap();
        assert_eq!(gone.surfaces.len(), 1);
        assert_eq!(gone.next_id(), "water-1", "a freed id is the next one");
    }

    #[test]
    fn a_surface_is_a_flat_quad_facing_up_with_two_triangles() {
        let p = Placed { id: "p".into(), rect: [0.0, 0.0, 2.0, 1.0], height: 3.0, look: "plain".into() };
        let s = surface_of(&p, 4);
        assert_eq!((s.look, s.page, s.vertices.len(), s.triangles.len()), (4, -1, 4, 2));
        assert!(s.vertices.iter().all(|v| v.position[2] == 3.0 && v.normal == [0.0, 0.0, 1.0]));
        // Counter-clockwise from above: the first triangle's signed area is positive.
        let [a, b, c] = s.triangles[0].map(|i| s.vertices[i as usize].position);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(area > 0.0, "{area}");
        assert_eq!(s.bounds(), Some(([0.0, 0.0, 3.0], [2.0, 1.0, 3.0])));
    }

    #[test]
    fn append_finds_looks_by_name_makes_plain_once_and_names_what_it_skips() {
        let doc = Doc::default()
            .add(None, [0.0, 0.0, 1.0, 1.0], 0.0, "lake").unwrap().0
            .add(None, [2.0, 0.0, 3.0, 1.0], 0.0, PLAIN).unwrap().0
            .add(None, [4.0, 0.0, 5.0, 1.0], 0.0, PLAIN).unwrap().0
            .add(None, [6.0, 0.0, 7.0, 1.0], 0.0, "ocean").unwrap().0;
        let mut pack = empty_pack(&["lake"]);
        let done = append(&mut pack, &doc, &|| look(PLAIN));
        assert_eq!(done.added, 3);
        assert_eq!(done.skipped.len(), 1);
        assert!(done.skipped[0].contains("ocean"), "{:?}", done.skipped);
        assert_eq!(pack.looks.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["lake", PLAIN]);
        assert_eq!(pack.surfaces.iter().map(|s| s.look).collect::<Vec<_>>(), [0, 1, 1]);
    }

    #[test]
    fn the_package_stack_gives_the_items_that_take_the_map() {
        let dir = std::env::temp_dir().join(format!("water-authored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("water")).unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"pond\"\nname = \"Pond\"\n\n[[item]]\nkind = \"water\"\nsource = \"water/coagulation.water.yaml\"\nmaps = [\"coagulation\"]\n",
        )
        .unwrap();
        let doc = Doc::default().add(None, [0.0, 0.0, 1.0, 1.0], 1.0, PLAIN).unwrap().0;
        std::fs::write(dir.join("water/coagulation.water.yaml"), doc.to_yaml().unwrap()).unwrap();
        let got = resolve(std::slice::from_ref(&dir), "maps\\Coagulation.map");
        assert_eq!((got.doc.clone(), got.from.clone(), got.problems.clone()), (doc, vec!["pond:water/coagulation.water.yaml".to_owned()], Vec::new()));
        assert_eq!(resolve(std::slice::from_ref(&dir), "lockout").doc, Doc::default(), "another map takes none");
        assert_eq!(file_for("maps\\Coagulation.map"), "water/coagulation.water.yaml");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
