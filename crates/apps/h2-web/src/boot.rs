//! The boot load (docs/apps/h2-web/web-play.md, "The boot load"): what the game
//! reads from the disc to reach the main menu, run in the browser over the
//! visitor's own files, one unit of work per [`Boot::step`] so the page can
//! show its progress.
//!
//! The stages, in order ([`STAGES`]):
//!
//! | Stage | One step | Reads |
//! |---|---|---|
//! | `fonts` | one font file | `font::Font::parse` and `validate`: every glyph decoded |
//! | `maps` | one map | `mainmenu.map` (needed), `shared.map` and `single_player_shared.map` (each when present): header and tag index; each map's bytes become its resource selector |
//! | `scenario` | the scenario | the main menu's scenario and globals, and the scenario's (BSP, lightmap) list |
//! | `structure` | one BSP | `tags::structure::StructureRender`, then every cluster's and instanced definition's section through `level_geo::store::StructureSections` (a wide twin's from its `wgeo` tag) |
//! | `lightmaps` | one BSP | `tags::structure::Lightmap`, its first group's buckets |
//! | `shaders` | one BSP | the BSP's material shaders and the bitmaps each names |
//! | `bitmaps` | up to [`BITMAPS_PER_STEP`] bitmaps | every `bitm` tag of the main menu, the scene's first: `assets::decode_image` on each image |
//!
//! The loads are the game's own: the readers in `tags` and `assets` that
//! the native world (`native-render/src/load.rs`) builds from. Nothing here
//! needs a browser: the page's files come in as `Read + Seek` streams
//! ([`Part`]), so the host tests run the stages over built maps.
//!
//! Only the main menu map is needed. A missing shared map skips its step;
//! a raw pointer into it then fails as a missing resource, counted, not
//! fatal. Every failure past the main menu's own index is a counted
//! [`Summary::problems`] entry, and the load carries on.

use map::{FourCC, Map, RawPointer, ResourceFile, TagId};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt::Display;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tags::geometry::{RawSource, TagView};
use level_geo::store::StructureSections;
use tags::structure::{Lightmap, StructureRender, load_bucket};

/// Bitmaps decoded per step: enough to move, few enough that a step stays
/// short on a large page.
pub const BITMAPS_PER_STEP: usize = 4;
/// Largest font file read whole (the retail fonts are under 1 MB).
pub const MAX_FONT_BYTES: u64 = 16 << 20;
/// Problems kept by text; the rest are counted.
pub const MAX_PROBLEMS: usize = 40;

const BITM: FourCC = FourCC(*b"bitm");
const SHAD: FourCC = FourCC(*b"shad");

/// One stage of the boot load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Fonts,
    Maps,
    Scenario,
    Structure,
    Lightmaps,
    Shaders,
    Bitmaps,
    Done,
}

/// Every stage, in the order they run ([`Stage::Done`] is not one).
pub const STAGES: [Stage; 7] = [
    Stage::Fonts,
    Stage::Maps,
    Stage::Scenario,
    Stage::Structure,
    Stage::Lightmaps,
    Stage::Shaders,
    Stage::Bitmaps,
];

impl Stage {
    fn next(self) -> Stage {
        match self {
            Stage::Fonts => Stage::Maps,
            Stage::Maps => Stage::Scenario,
            Stage::Scenario => Stage::Structure,
            Stage::Structure => Stage::Lightmaps,
            Stage::Lightmaps => Stage::Shaders,
            Stage::Shaders => Stage::Bitmaps,
            Stage::Bitmaps | Stage::Done => Stage::Done,
        }
    }

    /// Its position in [`STAGES`]; [`STAGES`]`.len()` for [`Stage::Done`].
    pub fn index(self) -> usize {
        STAGES.iter().position(|&s| s == self).unwrap_or(STAGES.len())
    }
}

/// A file the load reads: `length` bytes at `base` of `reader` (a loose
/// file at 0, or an entry of a disc image), named for the page.
#[derive(Clone)]
pub struct Part<R> {
    pub name: String,
    pub reader: R,
    pub base: u64,
    pub length: u64,
}

/// What the load is given. Only `mainmenu` is needed.
pub struct Sources<R> {
    pub mainmenu: Part<R>,
    pub shared: Option<Part<R>>,
    pub single_player_shared: Option<Part<R>>,
    pub fonts: Vec<Part<R>>,
}

/// Where the page holds a file: a loose file's handle, or a disc image's
/// handle and the file's path in it.
#[derive(Clone, Debug, Deserialize)]
pub struct Place {
    pub handle: u32,
    #[serde(default)]
    pub inside: Option<String>,
    #[serde(default)]
    pub name: String,
}

/// `h2w_boot_begin`'s argument.
#[derive(Clone, Debug, Deserialize)]
pub struct Spec {
    pub mainmenu: Place,
    #[serde(default)]
    pub shared: Option<Place>,
    #[serde(default)]
    pub single_player_shared: Option<Place>,
    /// Loose font files (a game folder's `maps/fonts/`).
    #[serde(default)]
    pub fonts: Vec<Place>,
    /// A disc image whose `/maps/fonts/` files are the fonts.
    #[serde(default)]
    pub fonts_in: Option<u32>,
}

/// What a step did: the stage it worked in, how far through it, and what
/// it read last. `finished` once every stage has run.
#[derive(Clone, Debug, Serialize)]
pub struct Progress {
    pub stage: Stage,
    /// [`Stage::index`].
    pub index: usize,
    pub done: usize,
    pub total: usize,
    pub detail: String,
    pub finished: bool,
}

/// One map as the load opened it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct MapLoaded {
    pub name: String,
    pub present: bool,
    pub tags: usize,
    pub bytes: u64,
}

/// What the load read, counted.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub maps: Vec<MapLoaded>,
    /// Font files parsed, and their glyphs decoded.
    pub fonts: usize,
    pub glyphs: u64,
    /// Files in the fonts folder that are not fonts (`font_table.txt`).
    pub font_tables: usize,
    /// Tags in the opened maps' indexes.
    pub tags_indexed: usize,
    /// Distinct main menu tags whose payload was read and decoded.
    pub tags_resolved: usize,
    pub scenario: String,
    pub bsps: usize,
    /// Cluster and instanced definition sections decoded, and those that
    /// did not.
    pub sections: usize,
    pub failed_sections: usize,
    pub vertices: u64,
    pub triangles: u64,
    /// Placed instances of instanced geometry.
    pub instances: usize,
    pub lightmaps: usize,
    pub lightmap_buckets: usize,
    pub shaders: usize,
    /// Bitmap tags queued, decoded and failed; their images decoded, and
    /// the RGBA bytes those came to.
    pub bitmaps: usize,
    pub bitmaps_decoded: usize,
    pub bitmaps_failed: usize,
    pub images: usize,
    pub texel_bytes: u64,
    /// Bytes read from the visitor's files, every stage.
    pub bytes_read: u64,
    pub problems: Vec<String>,
    /// Problems past [`MAX_PROBLEMS`].
    pub more_problems: usize,
}

/// A stream that counts the bytes read through it into a shared total.
#[derive(Clone)]
pub struct Counted<R> {
    inner: R,
    total: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.total.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Raw blocks through the load's resource files.
struct Raw<'a>(&'a mut assets::ResourceFiles);

impl RawSource for Raw<'_> {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0.read(p.file, p.offset, size).map_err(|e| match e {
            assets::Error::Map(e) => tags::Error::Map(e),
            assets::Error::Io(e) => tags::Error::Map(e.into()),
            assets::Error::MissingResource(f) => tags::Error::MissingResource(f),
            _ => tags::Error::Invalid("raw block read rejected"),
        })
    }
}

fn text(e: impl Display) -> String {
    e.to_string()
}

fn word(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(u32::MAX, |w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// The scenario's (BSP, lightmap) pairs: `scnr+0x210`, stride `0x44`, BSP
/// at `+0x14`, lightmap at `+0x1c` (as `native-render/src/load.rs`'s
/// `scenario_bsps` reads them; docs/formats/tags/structure-bsp.md).
pub fn scenario_bsps<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<(TagId, Option<TagId>)>, String> {
    let scenario = map.scenario().ok_or("the main menu has no scenario")?.clone();
    let location = scenario.location.ok_or("the scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id).map_err(text)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0x218).map_err(text)?, 0x210, 0x44)
        .map_err(text)?
        .into_iter()
        .map(|b| {
            let lightmap = word(b, 0x1c);
            (TagId(word(b, 0x14)), (lightmap != u32::MAX).then_some(TagId(lightmap)))
        })
        .collect())
}

/// Per BSP material, its shader: `sbsp+0xa4`, stride `0x20`, shader at
/// `+0xc` (`native-render/src/load.rs`, `bsp_shaders`).
pub fn bsp_shaders<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Vec<TagId>, String> {
    let location = map.tag(bsp).map_err(text)?.location.ok_or("the BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp).map_err(text)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0xac).map_err(text)?, 0xa4, 0x20)
        .map_err(text)?
        .into_iter()
        .map(|e| TagId(word(e, 0xc)))
        .collect())
}

/// A shader's bitmaps in parameter order: `shad +0x20`, the compiled
/// postprocess (first element, `0x7c` bytes), whose `+4` block lists the
/// bitmap parameters (`0xc` bytes, datum first; `native-render/src/load.rs`,
/// `shader_bitmaps`; docs/formats/tags/shader-instances.md).
pub fn shader_bitmaps<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Result<Vec<TagId>, String> {
    let tag = map.tag(shader).map_err(text)?;
    if tag.group != SHAD {
        return Err("not a shader".into());
    }
    let address = tag.location.ok_or("the shader has no payload")?.address;
    let bytes = map.read_tag_bytes(shader).map_err(text)?;
    let view = TagView::new(&bytes, address);
    let root = view.at(0, 0x54).map_err(text)?;
    let post = view.block(root, 0x20, 0x7c).map_err(text)?;
    let post = post.first().ok_or("no compiled postprocess")?;
    Ok(view
        .block(post, 4, 0xc)
        .map_err(text)?
        .iter()
        .map(|b| TagId(word(b, 0)))
        .filter(|id| *id != TagId::NULL)
        .collect())
}

/// The fonts of a disc image: every file under `/maps/fonts/`, as parts.
pub fn image_fonts<R: Read + Seek + Clone>(image: R) -> Result<Vec<Part<R>>, String> {
    let mut disc = xiso::Xiso::open(image.clone()).map_err(text)?;
    let partition = disc.partition_offset();
    let entries = disc.entries().map_err(text)?;
    Ok(entries
        .into_iter()
        .filter(|e| !e.is_dir && e.path.to_ascii_lowercase().starts_with("/maps/fonts/"))
        .map(|e| Part {
            name: e.path.rsplit('/').next().unwrap_or(&e.path).to_owned(),
            reader: image.clone(),
            base: partition + u64::from(e.sector) * xiso::SECTOR,
            length: u64::from(e.size),
        })
        .collect())
}

/// The boot load over one set of sources, a stage at a time.
pub struct Boot<R> {
    stage: Stage,
    done: usize,
    fonts: Vec<Part<R>>,
    /// mainmenu, shared, single_player_shared, in the order they open.
    maps: [(&'static str, Option<Part<R>>); 3],
    menu: Option<Map<Counted<R>>>,
    files: assets::ResourceFiles,
    bsps: Vec<(TagId, Option<TagId>)>,
    /// The scene's bitmaps (lightmap pages, shader parameters), queued
    /// ahead of the rest.
    scene_bitmaps: Vec<TagId>,
    bitmaps: Vec<TagId>,
    resolved: HashSet<TagId>,
    read: Arc<AtomicU64>,
    summary: Summary,
}

impl<R: Read + Seek + Clone + Send + 'static> Boot<R> {
    pub fn new(sources: Sources<R>) -> Self {
        Self {
            stage: STAGES[0],
            done: 0,
            fonts: sources.fonts,
            maps: [
                ("mainmenu", Some(sources.mainmenu)),
                ("shared", sources.shared),
                ("single_player_shared", sources.single_player_shared),
            ],
            menu: None,
            files: assets::ResourceFiles::new(),
            bsps: Vec::new(),
            scene_bitmaps: Vec::new(),
            bitmaps: Vec::new(),
            resolved: HashSet::new(),
            read: Arc::new(AtomicU64::new(0)),
            summary: Summary::default(),
        }
    }

    fn counted(&self, reader: R) -> Counted<R> {
        Counted { inner: reader, total: Arc::clone(&self.read) }
    }

    fn problem(&mut self, what: impl Display) {
        if self.summary.problems.len() < MAX_PROBLEMS {
            self.summary.problems.push(what.to_string());
        } else {
            self.summary.more_problems += 1;
        }
    }

    /// Units of work in the current stage.
    fn total(&self) -> usize {
        match self.stage {
            Stage::Fonts => self.fonts.len(),
            Stage::Maps => self.maps.len(),
            Stage::Scenario => 1,
            Stage::Structure | Stage::Lightmaps | Stage::Shaders => self.bsps.len(),
            Stage::Bitmaps => self.bitmaps.len(),
            Stage::Done => 0,
        }
    }

    fn progress(&self, detail: String) -> Progress {
        Progress {
            stage: self.stage,
            index: self.stage.index(),
            done: self.done,
            total: self.total(),
            detail,
            finished: self.stage == Stage::Done,
        }
    }

    /// Whether every stage has run.
    pub fn finished(&self) -> bool {
        self.stage == Stage::Done
    }

    /// Moves to the next stage, preparing its work.
    fn advance(&mut self) {
        self.stage = self.stage.next();
        self.done = 0;
        if self.stage == Stage::Bitmaps {
            let mut queued = HashSet::new();
            let menu = self.menu.as_ref();
            let is_bitmap = |id: &TagId| menu.and_then(|m| m.tag(*id).ok()).is_some_and(|t| t.group == BITM);
            let scene = self.scene_bitmaps.iter().copied().filter(is_bitmap);
            let rest = menu.into_iter().flat_map(|m| m.tags().iter().filter(|t| t.group == BITM).map(|t| t.id));
            self.bitmaps = scene.chain(rest).filter(|id| queued.insert(*id)).collect();
            self.summary.bitmaps = self.bitmaps.len();
        }
    }

    /// Runs one unit of the current stage (moving past stages with nothing
    /// to do) and says what it did. An error is fatal: the main menu map
    /// did not open. Once finished, every call answers the last progress.
    pub fn step(&mut self) -> Result<Progress, String> {
        while self.stage != Stage::Done && self.done >= self.total() {
            self.advance();
        }
        let (detail, units) = match self.stage {
            Stage::Done => (String::new(), 0),
            Stage::Fonts => (self.font(), 1),
            Stage::Maps => (self.map()?, 1),
            Stage::Scenario => (self.scenario(), 1),
            Stage::Structure => (self.structure(), 1),
            Stage::Lightmaps => (self.lightmap(), 1),
            Stage::Shaders => (self.shaders(), 1),
            Stage::Bitmaps => self.bitmap_batch(),
        };
        self.done += units;
        Ok(self.progress(detail))
    }

    /// Steps until finished.
    pub fn run(&mut self) -> Result<Summary, String> {
        while !self.finished() {
            self.step()?;
        }
        Ok(self.summary())
    }

    /// What the load has read so far.
    pub fn summary(&self) -> Summary {
        Summary {
            tags_resolved: self.resolved.len(),
            bytes_read: self.read.load(Ordering::Relaxed),
            ..self.summary.clone()
        }
    }

    fn font(&mut self) -> String {
        let part = self.fonts[self.done].clone();
        let name = part.name.clone();
        let result = (|| -> Result<Option<u32>, String> {
            if part.length > MAX_FONT_BYTES {
                return Err(format!("{} bytes is larger than a font", part.length));
            }
            let mut r = self.counted(part.reader.clone());
            r.seek(SeekFrom::Start(part.base)).map_err(text)?;
            let mut bytes = vec![0u8; part.length as usize];
            r.read_exact(&mut bytes).map_err(text)?;
            if name.to_ascii_lowercase().ends_with(".txt") {
                return Ok(None);
            }
            let parsed = font::Font::parse(&bytes).map_err(text)?;
            parsed.validate().map(Some).map_err(text)
        })();
        match result {
            Ok(Some(glyphs)) => {
                self.summary.fonts += 1;
                self.summary.glyphs += u64::from(glyphs);
                format!("{name}: {glyphs} glyphs")
            }
            Ok(None) => {
                self.summary.font_tables += 1;
                format!("{name}: the font table")
            }
            Err(e) => {
                self.problem(format!("font {name}: {e}"));
                format!("{name}: not read")
            }
        }
    }

    fn map(&mut self) -> Result<String, String> {
        let (which, part) = (self.maps[self.done].0, self.maps[self.done].1.clone());
        let file = format!("{which}.map");
        let Some(part) = part else {
            self.summary.maps.push(MapLoaded { name: file.clone(), ..Default::default() });
            return Ok(format!("{file}: not on this disc, skipped"));
        };
        let opened = Map::from_region(self.counted(part.reader.clone()), part.base, part.length);
        let map = match opened {
            Ok(m) => m,
            Err(e) if which == "mainmenu" => return Err(format!("{file} did not open: {e}")),
            Err(e) => {
                self.problem(format!("{file}: {e}"));
                self.summary.maps.push(MapLoaded { name: file.clone(), ..Default::default() });
                return Ok(format!("{file}: did not open, skipped"));
            }
        };
        let tags = map.tags().len();
        self.summary.tags_indexed += tags;
        self.summary.maps.push(MapLoaded { name: file.clone(), present: true, tags, bytes: part.length });
        let selectors: &[ResourceFile] = match which {
            "mainmenu" => &[ResourceFile::Local, ResourceFile::MainMenu],
            "shared" => &[ResourceFile::Shared],
            _ => &[ResourceFile::SinglePlayerShared],
        };
        for &s in selectors {
            let reader = self.counted(part.reader.clone());
            self.files.set_reader(s, reader, part.base, part.length);
        }
        if which == "mainmenu" {
            self.menu = Some(map);
        }
        Ok(format!("{file}: {tags} tags"))
    }

    fn scenario(&mut self) -> String {
        let Some(menu) = self.menu.as_mut() else {
            return "no main menu".into();
        };
        let mut read = Vec::new();
        for id in [menu.scenario().map(|t| t.id), menu.globals().map(|t| t.id)].into_iter().flatten() {
            if menu.read_tag_bytes(id).is_ok() {
                read.push(id);
            }
        }
        let name = menu.scenario().and_then(|t| t.name.clone()).unwrap_or_default();
        let bsps = scenario_bsps(menu);
        self.resolved.extend(read);
        self.summary.scenario = name.clone();
        match bsps {
            Ok(b) => {
                self.summary.bsps = b.len();
                self.bsps = b;
                format!("{name}: {} BSP{}", self.bsps.len(), if self.bsps.len() == 1 { "" } else { "s" })
            }
            Err(e) => {
                self.problem(format!("scenario: {e}"));
                format!("{name}: its BSP list did not read")
            }
        }
    }

    fn structure(&mut self) -> String {
        let i = self.done;
        let (bsp_id, _) = self.bsps[i];
        let Some(menu) = self.menu.as_mut() else {
            return String::new();
        };
        let name = menu.tag(bsp_id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("BSP {i}"));
        let bsp = match StructureRender::read(menu, bsp_id) {
            Ok(b) => b,
            Err(e) => {
                self.problem(format!("{name}: {e}"));
                return format!("{name}: did not read");
            }
        };
        // A wide twin's sections are its `wgeo` tag's (docs/engine/wide-geometry.md).
        let store = match StructureSections::read(menu, &mut Raw(&mut self.files), bsp_id) {
            Ok(s) => s,
            Err(e) => {
                self.problem(format!("{name}: {e}"));
                return format!("{name}: its sections did not read");
            }
        };
        self.resolved.insert(bsp_id);
        let materials = Some(bsp.material_count as usize);
        let mut raw = Raw(&mut self.files);
        let (mut sections, mut failed, mut vertices, mut triangles) = (0usize, 0usize, 0u64, 0u64);
        let mut first_error = None;
        let owners = bsp
            .clusters
            .iter()
            .enumerate()
            .map(|(i, c)| (false, i, &c.geometry))
            .chain(bsp.instance_definitions.iter().enumerate().map(|(i, d)| (true, i, &d.geometry)));
        for (definition, i, g) in owners {
            let loaded = if definition {
                store.definition(i, g, &mut raw, materials)
            } else {
                store.cluster(i, g, &mut raw, materials)
            };
            match loaded {
                Ok(Some(s)) => {
                    sections += 1;
                    vertices += s.vertex_count() as u64;
                    triangles += (s.indices.len() / 3) as u64;
                }
                Ok(None) => {}
                Err(e) => {
                    failed += 1;
                    first_error.get_or_insert_with(|| e.to_string());
                }
            }
        }
        self.summary.sections += sections;
        self.summary.failed_sections += failed;
        self.summary.vertices += vertices;
        self.summary.triangles += triangles;
        self.summary.instances += bsp.instances.len();
        if let Some(e) = first_error {
            self.problem(format!("{name}: {failed} sections did not decode, the first: {e}"));
        }
        format!(
            "{name}: {} clusters, {} instances, {vertices} vertices, {triangles} triangles",
            bsp.clusters.len(),
            bsp.instances.len()
        )
    }

    fn lightmap(&mut self) -> String {
        let (bsp_id, lightmap) = self.bsps[self.done];
        let Some(menu) = self.menu.as_mut() else {
            return String::new();
        };
        let name = menu.tag(bsp_id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("BSP {}", self.done));
        let Some(id) = lightmap else {
            return format!("{name}: unlit");
        };
        let l = match Lightmap::read(menu, id) {
            Ok(l) => l,
            Err(e) => {
                self.problem(format!("{name}'s lightmap: {e}"));
                return format!("{name}: its lightmap did not read");
            }
        };
        self.resolved.insert(id);
        self.summary.lightmaps += 1;
        // The engine reads the first group (`native-render/src/load.rs`).
        let Some(group) = l.groups.first() else {
            return format!("{name}: a lightmap with no groups");
        };
        if let Some(b) = group.bitmap {
            self.scene_bitmaps.push(b);
        }
        let mut raw = Raw(&mut self.files);
        let mut loaded = 0usize;
        let mut first_error = None;
        for b in &group.buckets {
            match load_bucket(b, &mut raw) {
                Ok(Some(_)) => loaded += 1,
                Ok(None) => {}
                Err(e) => {
                    first_error.get_or_insert_with(|| e.to_string());
                }
            }
        }
        self.summary.lightmap_buckets += loaded;
        if let Some(e) = first_error {
            self.problem(format!("{name}'s lightmap buckets: {e}"));
        }
        format!("{name}: {} palettes, {loaded} of {} buckets", group.palettes.len(), group.buckets.len())
    }

    fn shaders(&mut self) -> String {
        let (bsp_id, _) = self.bsps[self.done];
        let Some(menu) = self.menu.as_mut() else {
            return String::new();
        };
        let name = menu.tag(bsp_id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("BSP {}", self.done));
        let shaders = match bsp_shaders(menu, bsp_id) {
            Ok(s) => s,
            Err(e) => {
                self.problem(format!("{name}'s materials: {e}"));
                return format!("{name}: its materials did not read");
            }
        };
        let mut seen = HashSet::new();
        let mut bitmaps = 0usize;
        let mut errors = Vec::new();
        for id in shaders.into_iter().filter(|id| *id != TagId::NULL) {
            if !seen.insert(id) {
                continue;
            }
            match shader_bitmaps(menu, id) {
                Ok(b) => {
                    bitmaps += b.len();
                    self.scene_bitmaps.extend(b);
                    self.resolved.insert(id);
                }
                Err(e) => errors.push(e),
            }
        }
        self.summary.shaders += seen.len();
        if let Some(e) = errors.first() {
            self.problem(format!("{name}: {} shaders did not read, the first: {e}", errors.len()));
        }
        format!("{name}: {} shaders naming {bitmaps} bitmaps", seen.len())
    }

    fn bitmap_batch(&mut self) -> (String, usize) {
        let from = self.done;
        let to = (from + BITMAPS_PER_STEP).min(self.bitmaps.len());
        let mut last = String::new();
        for k in from..to {
            let id = self.bitmaps[k];
            last = self.bitmap(id);
        }
        (last, to - from)
    }

    fn bitmap(&mut self, id: TagId) -> String {
        let Some(menu) = self.menu.as_mut() else {
            return String::new();
        };
        let name = menu.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("bitmap {:#010x}", id.0));
        let bitmap = match tags::DecodedTag::read(menu, id).map(|t| t.data) {
            Ok(tags::TagData::Bitmap(b)) => b,
            Ok(_) => {
                self.summary.bitmaps_failed += 1;
                self.problem(format!("{name}: not a bitmap"));
                return name;
            }
            Err(e) => {
                self.summary.bitmaps_failed += 1;
                self.problem(format!("{name}: {e}"));
                return name;
            }
        };
        self.resolved.insert(id);
        let mut first_error = None;
        for image in &bitmap.images {
            match assets::decode_image(image, &mut self.files) {
                Ok(d) => {
                    self.summary.images += 1;
                    self.summary.texel_bytes += d.levels.iter().map(|l| l.rgba.len() as u64).sum::<u64>();
                }
                Err(e) => {
                    first_error.get_or_insert_with(|| e.to_string());
                }
            }
        }
        match first_error {
            None => self.summary.bitmaps_decoded += 1,
            Some(e) => {
                self.summary.bitmaps_failed += 1;
                self.problem(format!("{name}: {e}"));
            }
        }
        name
    }
}

#[cfg(test)]
mod tests;
