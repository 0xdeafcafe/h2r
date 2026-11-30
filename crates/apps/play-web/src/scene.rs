//! The scene the browser draws (docs/apps/play-web/web-scene.md, "How it works"):
//! every structure BSP of a map's scenario as one vertex and index list,
//! grouped into draws by base map, lightmap page and blend, with the
//! textures decoded to RGBA8.
//!
//! The reads are the game's own: `h2_web::boot`'s scenario, material and
//! shader readers (copies of `native-render/src/load.rs`'s), the section and
//! lightmap decoders in `tags`, and `assets`' resource reads and bitmap
//! decodes. Nothing here needs a browser, so the host tests load a built map
//! through it.
//!
//! What it leaves out, for now: the shader templates' own programs (a
//! material is its base map times its lightmap page, doubled), base map
//! scales, detail maps, per-vertex lighting, the sky and the scenario's
//! objects.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};

use h2_web::boot::{Part, bsp_shaders, scenario_bsps, shader_bitmaps};
use map::{Map, RawPointer, ResourceFile, TagId};
use serde::Serialize;
use tags::geometry::{RawSource, Section};
use tags::structure::{LightmapGroup, LightmapRenderInfo, StructureRender, load_bucket};

/// Part kind of transparent geometry (`native-render/src/load.rs`,
/// `PART_TRANSPARENT`; docs/formats/tags/structure-bsp.md).
pub const PART_TRANSPARENT: u16 = 4;
/// Largest texture side kept: larger top levels are dropped for the next
/// level down, which keeps the decoded scene's memory bounded.
pub const MAX_TEXTURE: u32 = 2048;
/// Problems kept by text; the rest are counted.
pub const MAX_PROBLEMS: usize = 40;
/// Texture 0: what a material with no base map samples.
pub const WHITE: u32 = 0;
/// Texture 1: what an unlit surface samples for its lightmap. Half grey,
/// which the doubled modulation turns into the base map as it is.
pub const UNLIT: u32 = 1;

/// One vertex as the renderer reads it (`render::VERTEX_ATTRIBUTES`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub lightmap_uv: [f32; 2],
}

/// An RGBA8 picture with its mip chain, largest first, each level half the
/// last (at least 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub levels: Vec<Vec<u8>>,
}

impl Texture {
    /// A 1 by 1 picture of one colour.
    pub fn solid(rgba: [u8; 4]) -> Self {
        Self { width: 1, height: 1, levels: vec![rgba.to_vec()] }
    }

    /// A decoded image's first face (and first slice) as a chain: levels in
    /// order, the leading ones over `max` dropped, stopping at the first
    /// that is not half the last or whose bytes do not fit its size.
    pub fn from_levels(levels: Vec<assets::Level>, max: u32) -> Option<Self> {
        let mut levels: Vec<_> = levels.into_iter().filter(|l| l.face == 0 && l.depth <= 1).collect();
        levels.sort_by_key(|l| l.level);
        let mut levels = levels.into_iter().skip_while(|l| l.width > max || l.height > max).peekable();
        let first = levels.peek()?;
        let (width, height) = (first.width, first.height);
        let mut out = Vec::new();
        let (mut w, mut h) = (width, height);
        for l in levels {
            if l.width != w || l.height != h || l.rgba.len() != (w as usize) * (h as usize) * 4 {
                break;
            }
            out.push(l.rgba);
            if w == 1 && h == 1 {
                break;
            }
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        (!out.is_empty() && width > 0 && height > 0).then_some(Self { width, height, levels: out })
    }

    /// Every level's texels through a P8 page's palette (`A8R8G8B8` words;
    /// P8 decodes with the index in every channel), as
    /// `native-render/src/load.rs`'s `expand_page` reads them.
    pub fn through_palette(mut self, palette: &[u32; 256]) -> Self {
        for level in &mut self.levels {
            for px in level.chunks_exact_mut(4) {
                let c = palette[usize::from(px[0])];
                px.copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]);
            }
        }
        self
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(Vec::len).sum()
    }
}

/// A run of `count` indices from `first` drawn with one base map and one
/// lightmap page (indices into [`Scene::textures`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub first: u32,
    pub count: u32,
    pub base_map: u32,
    pub lightmap: u32,
    /// Drawn after the opaque draws, blended by the base map's alpha.
    pub transparent: bool,
}

/// What the load read, counted, for the page.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub scenario: String,
    pub bsps: usize,
    pub sections: usize,
    pub failed_sections: usize,
    pub instances: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub draws: usize,
    pub base_maps: usize,
    pub lightmap_pages: usize,
    pub texture_bytes: usize,
    pub problems: Vec<String>,
    pub more_problems: usize,
}

/// The scene, ready to upload.
#[derive(Clone, Debug)]
pub struct Scene {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// The opaque draws, then the transparent ones.
    pub draws: Vec<Draw>,
    /// [`WHITE`] and [`UNLIT`] first.
    pub textures: Vec<Texture>,
    /// The drawn vertices' box, `(min, max)`.
    pub bounds: ([f32; 3], [f32; 3]),
    pub stats: Stats,
}

/// What a load reads: the map whose scenario it draws, and the shared maps
/// its raw pointers may name (each when present).
pub struct Sources<R> {
    pub map: Part<R>,
    pub shared: Option<Part<R>>,
    pub single_player_shared: Option<Part<R>>,
}

/// How a section is placed: rows are where local x, y and z go, then the
/// translation (`native-render/src/world.rs`, `Placement`, unscaled as the
/// structure draw places an instance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
}

impl Placement {
    pub const IDENTITY: Self = Self { basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], position: [0.0; 3] };

    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let mut out = self.position;
        for (axis, row) in self.basis.iter().enumerate() {
            for k in 0..3 {
                out[k] += p[axis] * row[k];
            }
        }
        out
    }
}

/// Raw blocks through the load's resource files (as `h2_web::boot`'s).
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

/// Whether a bitmap's tag name reads as a base (diffuse) map: the name rule
/// of `native-render/src/load.rs`'s `is_base_map_name`, a stand-in until
/// each shader template's own program draws its material.
pub fn is_base_map_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let last = lower.rsplit('\\').next().unwrap_or(&lower);
    let folders = ["default_bitmaps", "rasterizer", "detail_maps", "reflection_maps", "cube"];
    let words = [
        "_cc", "change_color", "change_colour", "color_change", "colour_change", "bump", "_bmp", "detail", "reflection",
        "cube", "fade", "normal", "illum", "self", "specular", "mask",
    ];
    !(lower.split('\\').any(|c| folders.contains(&c)) || words.iter().any(|w| last.contains(w)))
}

/// The page a cluster's or instance's render info names: none for page
/// `-1` (unlit); palette `-1` is a colour page.
fn page_key(info: Option<&LightmapRenderInfo>) -> Option<(usize, Option<u8>)> {
    let info = info?;
    Some((usize::try_from(info.bitmap_index).ok()?, u8::try_from(info.palette_index).ok()))
}

fn tag_name<R: Read + Seek>(map: &Map<R>, id: TagId, what: &str) -> String {
    map.tag(id).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("{what} {:#010x}", id.0))
}

/// One BSP's lightmap: its first group (the one the engine reads) when it
/// matches the BSP, the group's bitmap's images, and the pages decoded so
/// far.
struct Lighting {
    group: LightmapGroup,
    images: Vec<tags::Image>,
    pages: HashMap<(usize, Option<u8>), u32>,
}

struct Builder {
    vertices: Vec<Vertex>,
    triangles: BTreeMap<(bool, u32, u32), Vec<u32>>,
    textures: Vec<Texture>,
    /// Texture of each shader's base map, and of each bitmap.
    shaders: HashMap<TagId, u32>,
    bitmaps: HashMap<TagId, u32>,
    min: [f32; 3],
    max: [f32; 3],
    stats: Stats,
}

impl Builder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            triangles: BTreeMap::new(),
            textures: vec![Texture::solid([255; 4]), Texture::solid([128, 128, 128, 255])],
            shaders: HashMap::new(),
            bitmaps: HashMap::new(),
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
            stats: Stats::default(),
        }
    }

    fn problem(&mut self, what: impl std::fmt::Display) {
        if self.stats.problems.len() < MAX_PROBLEMS {
            self.stats.problems.push(what.to_string());
        } else {
            self.stats.more_problems += 1;
        }
    }

    fn texture(&mut self, t: Texture) -> u32 {
        self.stats.texture_bytes += t.bytes();
        self.textures.push(t);
        (self.textures.len() - 1) as u32
    }

    /// A bitmap's first image as a texture, decoded once.
    fn bitmap<R: Read + Seek>(&mut self, map: &mut Map<R>, files: &mut assets::ResourceFiles, id: TagId) -> Option<u32> {
        if let Some(&t) = self.bitmaps.get(&id) {
            return Some(t);
        }
        let name = tag_name(map, id, "bitmap");
        let decoded = match tags::DecodedTag::read(map, id).map(|t| t.data) {
            Ok(tags::TagData::Bitmap(b)) => match b.images.first() {
                Some(image) => assets::decode_image(image, files).map_err(|e| e.to_string()),
                None => Err("no images".into()),
            },
            Ok(_) => Err("not a bitmap".into()),
            Err(e) => Err(e.to_string()),
        };
        let texture = match decoded.map(|d| Texture::from_levels(d.levels, MAX_TEXTURE)) {
            Ok(Some(t)) => t,
            Ok(None) => {
                self.problem(format!("{name}: no 2D level to draw"));
                return None;
            }
            Err(e) => {
                self.problem(format!("{name}: {e}"));
                return None;
            }
        };
        let t = self.texture(texture);
        self.bitmaps.insert(id, t);
        Some(t)
    }

    /// A material's base map: the first bitmap of its shader whose name
    /// reads as one, else [`WHITE`].
    fn base_map<R: Read + Seek>(&mut self, map: &mut Map<R>, files: &mut assets::ResourceFiles, shader: TagId) -> u32 {
        if shader == TagId::NULL {
            return WHITE;
        }
        if let Some(&t) = self.shaders.get(&shader) {
            return t;
        }
        let base = match shader_bitmaps(map, shader) {
            Ok(bitmaps) => bitmaps.into_iter().find(|&b| map.tag(b).ok().and_then(|t| t.name.clone()).is_some_and(|n| is_base_map_name(&n))),
            Err(e) => {
                let name = tag_name(map, shader, "shader");
                self.problem(format!("{name}: {e}"));
                None
            }
        };
        let t = base.and_then(|b| self.bitmap(map, files, b)).unwrap_or(WHITE);
        if t != WHITE {
            self.stats.base_maps += 1;
        }
        self.shaders.insert(shader, t);
        t
    }

    /// The texture of a lightmap page, decoded once: a P8 page through its
    /// palette, a colour page as it is. [`UNLIT`] for no page, or one that
    /// does not decode.
    fn page(&mut self, files: &mut assets::ResourceFiles, lighting: Option<&mut Lighting>, key: Option<(usize, Option<u8>)>) -> u32 {
        let (Some(l), Some(key)) = (lighting, key) else {
            return UNLIT;
        };
        if let Some(&t) = l.pages.get(&key) {
            return t;
        }
        let (page, palette) = key;
        let made = (|| -> Result<Texture, String> {
            use tags::PixelFormat as F;
            let image = l.images.get(page).ok_or("no such lightmap page")?;
            let palette = match (image.format, palette) {
                (F::P8, Some(p)) => Some(l.group.palettes.get(usize::from(p)).ok_or("no such lightmap palette")?),
                (F::Rgb565 | F::Argb8888 | F::Xrgb8888, None) => None,
                (f, p) => return Err(format!("a {f:?} lightmap page with palette {p:?}")),
            };
            let decoded = assets::decode_image(image, files).map_err(|e| e.to_string())?;
            let t = Texture::from_levels(decoded.levels, MAX_TEXTURE).ok_or("no 2D level to draw")?;
            Ok(match palette {
                Some(p) => t.through_palette(p),
                None => t,
            })
        })();
        let t = match made {
            Ok(texture) => {
                self.stats.lightmap_pages += 1;
                self.texture(texture)
            }
            Err(e) => {
                self.problem(format!("lightmap page {page}: {e}"));
                UNLIT
            }
        };
        l.pages.insert(key, t);
        t
    }

    /// Adds a section's drawn parts, placed. `lightmap_uvs` overrides the
    /// section's own (an instance's run of its bucket). False when its
    /// vertices do not decode.
    fn section(
        &mut self,
        s: &Section,
        place: &Placement,
        lightmap_uvs: Option<&[[f32; 2]]>,
        page: u32,
        materials: &[u32],
    ) -> bool {
        let Ok(v) = s.vertices(None) else {
            return false;
        };
        let n = s.vertex_count();
        if v.positions.len() != n {
            return false;
        }
        let luv = lightmap_uvs.unwrap_or(v.lightmap_texcoords.as_slice());
        let page = if luv.len() == n { page } else { UNLIT };
        let first = self.vertices.len() as u32;
        for i in 0..n {
            let position = place.point(v.positions[i]);
            for k in 0..3 {
                self.min[k] = self.min[k].min(position[k]);
                self.max[k] = self.max[k].max(position[k]);
            }
            self.vertices.push(Vertex {
                position,
                uv: v.texcoords.get(i).copied().unwrap_or_default(),
                lightmap_uv: if page == UNLIT { [0.0; 2] } else { luv[i] },
            });
        }
        for p in s.parts.iter().filter(|p| p.is_drawn()) {
            let base = materials.get(usize::from(p.material)).copied().unwrap_or(WHITE);
            let run = self.triangles.entry((p.kind == PART_TRANSPARENT, base, page)).or_default();
            for t in s.part_triangles(p) {
                if t.iter().all(|&i| usize::from(i) < n) {
                    run.extend(t.map(|i| first + u32::from(i)));
                    self.stats.triangles += 1;
                }
            }
        }
        self.stats.sections += 1;
        true
    }

    fn bsp<R: Read + Seek>(&mut self, map: &mut Map<R>, files: &mut assets::ResourceFiles, bsp: TagId, lightmap: Option<TagId>) {
        let name = tag_name(map, bsp, "BSP");
        let structure = match StructureRender::read(map, bsp) {
            Ok(s) => s,
            Err(e) => return self.problem(format!("{name}: {e}")),
        };
        self.stats.bsps += 1;
        let shaders = bsp_shaders(map, bsp).unwrap_or_else(|e| {
            self.problem(format!("{name}'s materials: {e}"));
            Vec::new()
        });
        let materials: Vec<u32> = shaders.into_iter().map(|s| self.base_map(map, files, s)).collect();
        let mut lighting = self.lighting(map, &name, structure.checksum, lightmap);
        let counts = Some(structure.material_count as usize);
        for (ci, c) in structure.clusters.iter().enumerate() {
            let key = lighting.as_ref().and_then(|l| page_key(l.group.cluster_render_info.get(ci)));
            let page = self.page(files, lighting.as_mut(), key);
            match c.geometry.load(&mut Raw(files), counts) {
                Ok(Some(s)) => {
                    if !self.section(&s, &Placement::IDENTITY, None, page, &materials) {
                        self.stats.failed_sections += 1;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    self.stats.failed_sections += 1;
                    if self.stats.failed_sections == 1 {
                        self.problem(format!("{name} cluster {ci}: {e}"));
                    }
                }
            }
        }
        let definitions: Vec<Option<Section>> = structure
            .instance_definitions
            .iter()
            .map(|d| d.geometry.load(&mut Raw(files), counts).ok().flatten())
            .collect();
        // An instance's lightmap coordinates are its own run of a bucket of
        // the lightmap group (`native-render/src/load.rs`, `bucket_streams`
        // and `instance_run`).
        let buckets: Vec<Vec<[f32; 2]>> = lighting.as_ref().map_or_else(Vec::new, |l| {
            l.group
                .buckets
                .iter()
                .map(|b| match b.is_patched() {
                    true => load_bucket(b, &mut Raw(files))
                        .ok()
                        .flatten()
                        .and_then(|s| s.vertices(None).ok())
                        .map(|v| v.lightmap_texcoords)
                        .unwrap_or_default(),
                    false => Vec::new(),
                })
                .collect()
        });
        for (ii, inst) in structure.instances.iter().enumerate() {
            let Some(Some(def)) = usize::try_from(inst.definition).ok().and_then(|d| definitions.get(d)) else {
                continue;
            };
            let n = def.vertex_count();
            let own = lighting.as_ref().and_then(|l| {
                let r = l.group.instance_bucket_refs.get(ii)?;
                let first = usize::from((*r.section_offsets.first()?)?);
                buckets.get(usize::from(r.bucket))?.get(first..first.checked_add(n)?).filter(|s| !s.is_empty())
            });
            let key = match own {
                Some(_) => lighting.as_ref().and_then(|l| page_key(l.group.instance_render_info.get(ii))),
                None => None,
            };
            let page = self.page(files, lighting.as_mut(), key);
            let place = Placement { basis: inst.basis, position: inst.position };
            if self.section(def, &place, own, page, &materials) {
                self.stats.instances += 1;
            } else {
                self.stats.failed_sections += 1;
            }
        }
    }

    /// The BSP's lightmap group and its bitmap's images, when the group
    /// matches the BSP's checksum (as `native-render/src/load.rs`'s
    /// `load_world` takes it).
    fn lighting<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        name: &str,
        checksum: u32,
        lightmap: Option<TagId>,
    ) -> Option<Lighting> {
        let group = match tags::structure::Lightmap::read(map, lightmap?) {
            Ok(l) => l.groups.into_iter().next().filter(|g| g.structure_checksum == checksum)?,
            Err(e) => {
                self.problem(format!("{name}'s lightmap: {e}"));
                return None;
            }
        };
        let bitmap = group.bitmap?;
        let images = match tags::DecodedTag::read(map, bitmap).map(|t| t.data) {
            Ok(tags::TagData::Bitmap(b)) => b.images,
            Ok(_) => {
                self.problem(format!("{name}'s lightmap pages: not a bitmap"));
                return None;
            }
            Err(e) => {
                self.problem(format!("{name}'s lightmap pages: {e}"));
                return None;
            }
        };
        Some(Lighting { group, images, pages: HashMap::new() })
    }

    fn finish(self, scenario: String) -> Scene {
        let mut indices = Vec::new();
        let mut draws = Vec::new();
        // The key sorts opaque (false) before transparent.
        for ((transparent, base_map, lightmap), run) in self.triangles {
            if run.is_empty() {
                continue;
            }
            draws.push(Draw { first: indices.len() as u32, count: run.len() as u32, base_map, lightmap, transparent });
            indices.extend(run);
        }
        let bounds = match self.vertices.is_empty() {
            true => ([0.0; 3], [0.0; 3]),
            false => (self.min, self.max),
        };
        let stats = Stats { scenario, vertices: self.vertices.len(), draws: draws.len(), ..self.stats };
        Scene { vertices: self.vertices, indices, draws, textures: self.textures, bounds, stats }
    }
}

/// Loads every structure BSP of the scenario of `sources.map`. Fails when
/// the map does not open, names no BSP, or leaves nothing to draw; any
/// other failure is a counted problem and the load carries on.
pub fn load<R: Read + Seek + Clone + Send + 'static>(sources: Sources<R>) -> Result<Scene, String> {
    let Sources { map: part, shared, single_player_shared } = sources;
    let mut map = Map::from_region(part.reader.clone(), part.base, part.length).map_err(|e| format!("{} did not open: {e}", part.name))?;
    let mut files = assets::ResourceFiles::new();
    // The map is its own `Local` file; the main menu is also `MainMenu`
    // (as `h2_web::boot` sets them).
    for s in [ResourceFile::Local, ResourceFile::MainMenu] {
        files.set_reader(s, part.reader.clone(), part.base, part.length);
    }
    for (s, p) in [(ResourceFile::Shared, shared), (ResourceFile::SinglePlayerShared, single_player_shared)] {
        if let Some(p) = p {
            files.set_reader(s, p.reader, p.base, p.length);
        }
    }
    let scenario = map.scenario().and_then(|t| t.name.clone()).unwrap_or_default();
    let bsps = scenario_bsps(&mut map)?;
    if bsps.is_empty() {
        return Err(format!("{scenario}: the scenario has no structure BSP"));
    }
    let mut b = Builder::new();
    for (bsp, lightmap) in bsps {
        b.bsp(&mut map, &mut files, bsp, lightmap);
    }
    let scene = b.finish(scenario);
    if scene.indices.is_empty() {
        let why = scene.stats.problems.first().cloned().unwrap_or_else(|| "no section decoded".into());
        return Err(format!("{}: nothing to draw ({why})", scene.stats.scenario));
    }
    Ok(scene)
}

#[cfg(test)]
pub(crate) mod tests;
