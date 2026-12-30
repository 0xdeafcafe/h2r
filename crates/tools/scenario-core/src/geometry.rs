//! What the viewport draws and how the mouse maps into the world: the
//! structure BSP as triangles, a marker per placement, the camera, picking
//! and plane dragging. All coordinates are game units with z up.
//!
//! The BSP walk is the same as `cli::live_geometry::bsp_triangles` (clusters
//! as stored, instanced geometry placed); it is repeated here in a few lines
//! rather than pulling the CLI's dependencies into the editor.
use hostfs::PathExt;
use crate::layout::{BlockKind, Role};
use crate::save::MapSource;
use crate::scenario::{Scenario, Value};
use level_geo::WideSection;
use level_geo::store::StructureSections;
use map::{Map, RawPointer, ResourceFile, TagId};
use std::borrow::Cow;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::LazyLock;
use tags::geometry::{RawSource, TagView};
use tags::structure::streams::{BucketStreams, bucket_slice, bucket_streams, instance_run};
use tags::structure::{Lightmap, LightmapGroup, LightmapRenderInfo, StructureRender};

mod gameplay;
mod occluders;
pub use gameplay::{Gameplay, flag_type_name};
pub use occluders::Occluders;

pub type Vec3 = [f32; 3];
pub type Mat4 = [[f32; 4]; 4];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn normalize(a: Vec3) -> Vec3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { scale(a, 1.0 / l) } else { a }
}

/// One BSP triangle with a face normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub n: Vec3,
}

/// Axis-aligned bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}
impl Bounds {
    pub const EMPTY: Self = Self {
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };
    pub fn add(&mut self, p: Vec3) {
        for (k, v) in p.into_iter().enumerate() {
            self.min[k] = self.min[k].min(v);
            self.max[k] = self.max[k].max(v);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }
    pub fn contains(&self, point: Vec3) -> bool {
        (0..3).all(|axis| (self.min[axis]..=self.max[axis]).contains(&point[axis]))
    }
    pub fn center(&self) -> Vec3 {
        scale(add(self.min, self.max), 0.5)
    }
    pub fn radius(&self) -> f32 {
        dot(sub(self.max, self.min), sub(self.max, self.min)).sqrt() * 0.5
    }
}

/// Reads raw section data from the map itself and its shared caches.
pub struct RawFiles<R> {
    files: Vec<(ResourceFile, Map<R>)>,
}
impl RawFiles<crate::save::MapReader> {
    /// The map of `source` and the shared caches it reads.
    pub fn open(source: &MapSource) -> crate::Result<Self> {
        let mut files = vec![(ResourceFile::Local, source.open()?)];
        for (file, shared) in shared_sources(source) {
            if let Ok(map) = shared.open() {
                files.push((file, map));
            }
        }
        Ok(Self::new(files))
    }
}

impl<R: Read + Seek> RawFiles<R> {
    pub fn new(files: Vec<(ResourceFile, Map<R>)>) -> Self {
        Self { files }
    }
}
impl<R: Read + Seek> RawSource for RawFiles<R> {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let (_, map) = self
            .files
            .iter_mut()
            .find(|(f, _)| *f == p.file)
            .ok_or(tags::Error::MissingResource(p.file))?;
        Ok(map.read_file_range(p.offset.into(), size.into())?)
    }
}

/// Open the shared caches a map reads: from `source.shared` when it names
/// one (a Map Pack map's are the Halo 2 disc's), else siblings in the same
/// directory for a file, or other maps on the same disc for a disc map.
/// Missing ones are skipped; sections that need them then fail to load and
/// are counted.
pub fn shared_sources(source: &MapSource) -> Vec<(ResourceFile, MapSource)> {
    if let Some(shared) = &source.shared {
        return shared_in(shared, shared.fs_is_dir());
    }
    if let Some(fs) = source.files() {
        let dir = source.path.parent().unwrap_or(Path::new(""));
        return SHARED_CACHES
            .iter()
            .filter_map(|(f, n)| {
                let p = dir.join(format!("{n}.map"));
                fs.stat(&p).is_ok_and(|s| !s.dir).then(|| (*f, MapSource::on(fs.clone(), p)))
            })
            .collect();
    }
    match source.region {
        Some(_) => shared_in(&source.path, false),
        None => shared_in(source.path.parent().unwrap_or(Path::new("")), true),
    }
}

/// The shared caches and their file names, without `.map`.
pub const SHARED_CACHES: [(ResourceFile, &str); 3] = [
    (ResourceFile::MainMenu, "mainmenu"),
    (ResourceFile::Shared, "shared"),
    (ResourceFile::SinglePlayerShared, "single_player_shared"),
];

/// The shared caches in `place`: a directory of `.map` files when `dir`,
/// else a disc image's `/maps/`.
fn shared_in(place: &Path, dir: bool) -> Vec<(ResourceFile, MapSource)> {
    if dir {
        return SHARED_CACHES
            .iter()
            .filter_map(|(f, n)| {
                let p = place.join(format!("{n}.map"));
                p.fs_is_file().then(|| (*f, MapSource::file(p)))
            })
            .collect();
    }
    let maps = MapSource::disc_maps(place).unwrap_or_default();
    SHARED_CACHES
        .iter()
        .filter_map(|(f, n)| {
            let (_, s) = maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(n))?;
            Some((*f, s.clone()))
        })
        .collect()
}

/// The scenario's structure BSP tags (`scnr+0x210`, stride 0x44, tag ID at
/// `+0x14`; docs/live/live-server/art/live-art.md).
pub fn scenario_bsps<R: Read + Seek>(map: &mut Map<R>) -> crate::Result<Vec<TagId>> {
    let scenario = map
        .scenario()
        .ok_or(crate::Error::Invalid("no scenario"))?
        .clone();
    let location = scenario
        .location
        .ok_or(crate::Error::Invalid("no scenario payload"))?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(tags::structure::scenario_bsp_ids(&view)?)
}

/// One drawn part of a BSP section, placed in the world: its own copy of
/// the vertices it uses and its triangles over them.
#[derive(Clone, Debug)]
pub struct WorldPart {
    /// The part's shader (`sbsp +0xa4` material, shader at `+0xc`), or null.
    pub shader: TagId,
    /// Part kind 4, transparent in the tool's part-type names (glass, water,
    /// Ascension's cloud deck). Not drawn opaque, framed or picked.
    pub transparent: bool,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
    /// The lightmap page and each vertex's coordinates in it (stream type
    /// `1f`), when the part has both.
    pub lightmap: Option<LightmapRef>,
    pub lightmap_uvs: Vec<[f32; 2]>,
}

impl Default for WorldPart {
    fn default() -> Self {
        Self {
            shader: TagId::NULL,
            transparent: false,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            tris: Vec::new(),
            lightmap: None,
            lightmap_uvs: Vec::new(),
        }
    }
}

/// Part kind of transparent geometry. Only "0 and 5 are not drawn" is
/// engine-backed (docs/formats/tags/structure-bsp.md); 4 is the tool's
/// "transparent", and on the disc only transparent-template shaders use it.
pub const PART_TRANSPARENT: u16 = 4;

/// The scenario's (structure BSP, lightmap) pairs: BSP ID at `+0x14`,
/// lightmap ID at `+0x1c` of each `scnr+0x210` element.
pub fn scenario_bsp_lightmaps<R: Read + Seek>(
    map: &mut Map<R>,
) -> crate::Result<Vec<(TagId, Option<TagId>)>> {
    let scenario = map
        .scenario()
        .ok_or(crate::Error::Invalid("no scenario"))?
        .clone();
    let location = scenario
        .location
        .ok_or(crate::Error::Invalid("no scenario payload"))?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0x218)?, 0x210, 0x44)?
        .into_iter()
        .map(|b| {
            let word = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let lightmap = word(0x1c);
            (
                TagId(word(0x14)),
                (lightmap != u32::MAX).then_some(TagId(lightmap)),
            )
        })
        .collect())
}

/// A lightmap's pages: its bitmap (one image per page, P8 or 32-bit colour)
/// and the palettes the P8 pages' indices go through (`ltmp` group, docs/formats/tags/structure-bsp.md).
#[derive(Clone, Debug)]
pub struct LightmapPages {
    pub bitmap: TagId,
    /// 256 `A8R8G8B8` entries each.
    pub palettes: Vec<[u32; 256]>,
}

impl LightmapPages {
    /// The palette `of` goes through: `Some(None)` for a colour page, `None`
    /// for one this lightmap has not.
    pub fn palette(&self, of: LightmapRef) -> Option<Option<&[u32; 256]>> {
        match of.palette {
            Some(n) => self.palettes.get(usize::from(n)).map(Some),
            None => Some(None),
        }
    }
}

/// Which lightmap page lights a part: an index into the list of
/// [`LightmapPages`] [`world_parts_lit`] returns, the image index in its
/// bitmap and the palette index (the cluster's or instance's render info).
/// A colour page has no palette (index -1): the levels made in Studio and the
/// converted Halo 1 levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LightmapRef {
    pub pages: usize,
    pub page: u16,
    pub palette: Option<u8>,
}

impl LightmapRef {
    fn of(pages: Option<usize>, info: Option<&LightmapRenderInfo>) -> Option<Self> {
        let info = info?;
        Some(Self {
            pages: pages?,
            page: u16::try_from(info.bitmap_index).ok()?,
            palette: match info.palette_index {
                -1 => None,
                n => Some(u8::try_from(n).ok()?),
            },
        })
    }
}

/// Every drawn part of the scenario's BSPs (clusters and placed instanced
/// geometry), and how many sections failed.
pub fn world_parts<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
) -> crate::Result<(Vec<WorldPart>, usize)> {
    let w = world_parts_lit(map, raw)?;
    Ok((w.parts, w.failed))
}

/// How one of the scenario's BSPs is lit, as the viewport reports it
/// (`view.stats`, docs/apps/studio/agent-api/agent-api.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BspLighting {
    /// By its lightmap group's pages.
    Lightmapped,
    /// The scenario names no lightmap for it.
    NoLightmap,
    /// The lightmap's first group has no bitmap: the BSP was never lit
    /// (mainmenu's one group is empty, checksum 0). The game then draws
    /// the shaders' implementation for a BSP without a lightmap group
    /// (`native_render::look::UNLIT_BSP_IMPLEMENTATION`).
    EmptyGroup,
    /// The first group lights another BSP: its checksum is not this BSP's.
    ChecksumMismatch { group: u32, bsp: u32 },
    /// The lightmap tag does not decode.
    Unreadable(String),
    /// The BSP itself did not read (its parts are not drawn).
    BspUnreadable,
}

impl BspLighting {
    /// A short name for the API and the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Lightmapped => "lightmapped",
            Self::NoLightmap => "no lightmap",
            Self::EmptyGroup => "empty lightmap group",
            Self::ChecksumMismatch { .. } => "lightmap of another BSP",
            Self::Unreadable(_) => "lightmap does not decode",
            Self::BspUnreadable => "BSP does not read",
        }
    }
}

/// One BSP of the scenario and how it is lit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BspLit {
    pub bsp: TagId,
    pub lighting: BspLighting,
}

/// The scenario's BSPs as the viewport draws them ([`world_parts_lit`]).
#[derive(Clone, Debug, Default)]
pub struct LitWorld {
    /// Largest room count of any one structure, for the editor's Limits.
    pub max_clusters: Option<usize>,
    pub parts: Vec<WorldPart>,
    /// The lightmap groups the parts' [`LightmapRef::pages`] index.
    pub lightmaps: Vec<LightmapPages>,
    /// Sections that did not load.
    pub failed: usize,
    /// Each scenario BSP in order, with how it is lit.
    pub bsps: Vec<BspLit>,
    /// Each BSP that read, in order, with the run of [`Self::parts`] it
    /// drew (`geometry.survey` sums one BSP's surfaces).
    pub bsp_parts: Vec<(TagId, std::ops::Range<usize>)>,
}

/// The lightmap group that lights a BSP whose checksum is `checksum`, as
/// the engine and the native renderer pick it
/// (`native_render::load::load_world`): the lightmap's **first** group,
/// when it carries the BSP's checksum and a bitmap. A later group with the
/// same checksum does not change what the record builder selects.
pub fn select_group(
    lightmap: Option<Result<Lightmap, String>>,
    checksum: u32,
) -> (Option<LightmapGroup>, BspLighting) {
    let lightmap = match lightmap {
        None => return (None, BspLighting::NoLightmap),
        Some(Err(e)) => return (None, BspLighting::Unreadable(e)),
        Some(Ok(l)) => l,
    };
    let Some(group) = lightmap.groups.into_iter().next() else {
        return (None, BspLighting::EmptyGroup);
    };
    if group.bitmap.is_none() {
        return (None, BspLighting::EmptyGroup);
    }
    if group.structure_checksum != checksum {
        return (
            None,
            BspLighting::ChecksumMismatch {
                group: group.structure_checksum,
                bsp: checksum,
            },
        );
    }
    (Some(group), BspLighting::Lightmapped)
}

/// [`world_parts`] with each part's lightmap page, the lightmaps' pages
/// and how each BSP is lit. A lightmap that does not decode leaves its
/// parts unlit. Placed instanced geometry takes its own lightmap
/// coordinates from the group's buckets, as the structure draw binds them
/// (`tags::structure::streams`);
/// the definition's, which every placement shares, only when it has none.
pub fn world_parts_lit<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
) -> crate::Result<LitWorld> {
    read_parts(map, raw, None, None)
}

/// As [`world_parts_lit`], of the BSP whose checksum is `checksum` alone.
pub fn world_parts_of<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    checksum: u32,
) -> crate::Result<LitWorld> {
    read_parts(map, raw, None, Some(checksum))
}

/// As world_parts_lit, keeping the small point-location tables from the
/// same structure reads for the opening camera.
pub fn world_parts_for_open<R: Read + Seek>(
    map: &mut Map<R>, raw: &mut dyn RawSource,
) -> crate::Result<(LitWorld, Vec<tags::collision::StructureLeaves>)> {
    let mut leaves = Vec::new();
    let lit = read_parts(map, raw, Some(&mut leaves), None)?;
    Ok((lit, leaves))
}

fn read_parts<R: Read + Seek>(
    map: &mut Map<R>, raw: &mut dyn RawSource,
    mut leaves: Option<&mut Vec<tags::collision::StructureLeaves>>,
    only: Option<u32>,
) -> crate::Result<LitWorld> {
    let mut out = LitWorld::default();
    for (id, lightmap) in scenario_bsp_lightmaps(map)? {
        if let Some(checksum) = only
            && StructureRender::read_checksum(map, id).ok() != Some(checksum)
        {
            continue;
        }
        let shaders = read_shaders(map, id, leaves.as_deref_mut()).unwrap_or_default();
        // A wide twin keeps the sections in the structure's `wgeo` tag
        // (docs/engine/wide-geometry.md, "What the guest keeps").
        let read = StructureRender::read(map, id).ok().and_then(|bsp| {
            let sections = StructureSections::read(map, raw, id).ok()?;
            Some((bsp, sections))
        });
        let (bsp, sections) = match read {
            Some(read) => read,
            None => {
                out.failed += 1;
                out.bsps.push(BspLit {
                    bsp: id,
                    lighting: BspLighting::BspUnreadable,
                });
                continue;
            }
        };
        out.max_clusters = Some(out.max_clusters.unwrap_or(0).max(bsp.clusters.len()));
        let (lit, lighting) = Lit::read(map, raw, lightmap, bsp.checksum, out.lightmaps.len());
        out.bsps.push(BspLit { bsp: id, lighting });
        out.lightmaps.extend(lit.pages());
        let first = out.parts.len();
        out.failed += bsp_parts(&bsp, &sections, &shaders, &lit, raw, &mut out.parts);
        out.bsp_parts.push((id, first..out.parts.len()));
    }
    Ok(out)
}

/// A BSP's lightmap selections: which page lights each cluster and
/// placement, and where on it.
pub struct Lit {
    pages: Option<usize>,
    group: Option<LightmapGroup>,
    buckets: Vec<BucketStreams>,
}

impl Lit {
    /// How `lightmap` lights the BSP whose checksum is `checksum`. `pages`
    /// is what its [`LightmapRef::pages`] will be.
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        raw: &mut dyn RawSource,
        lightmap: Option<TagId>,
        checksum: u32,
        pages: usize,
    ) -> (Lit, BspLighting) {
        let read = lightmap.map(|l| Lightmap::read(map, l).map_err(|e| e.to_string()));
        let (group, lighting) = select_group(read, checksum);
        let buckets = group
            .as_ref()
            .map(|g| bucket_streams(g, raw))
            .unwrap_or_default();
        let pages = group.is_some().then_some(pages);
        let lit = Lit {
            pages,
            group,
            buckets,
        };
        (lit, lighting)
    }
    /// The pages it is lit by; none for a BSP that is not lit.
    pub fn pages(&self) -> Option<LightmapPages> {
        let group = self.group.as_ref()?;
        Some(LightmapPages {
            bitmap: group.bitmap.unwrap_or(TagId::NULL),
            palettes: group.palettes.clone(),
        })
    }
    pub fn cluster(&self, index: usize) -> Option<LightmapRef> {
        LightmapRef::of(self.pages, self.group.as_ref()?.cluster_render_info.get(index))
    }
    pub fn instance(&self, index: usize) -> Option<LightmapRef> {
        LightmapRef::of(self.pages, self.group.as_ref()?.instance_render_info.get(index))
    }
    /// Instance `index`'s own lightmap coordinates for a definition of
    /// `vertices` vertices, from its bucket run.
    pub fn instance_uvs(&self, index: usize, vertices: usize) -> Option<&[[f32; 2]]> {
        let (bucket, first) = instance_run(self.group.as_ref()?, &self.buckets, index)?;
        bucket_slice(&bucket.lightmap_uvs, first, vertices)
    }
}

/// Every opaque triangle of the scenario's BSPs (what the camera frames and
/// a placement drops onto), and how many sections failed. Transparent parts
/// are left out: Ascension's cloud deck is a 700-unit transparent plane
/// below the level that would otherwise hide its lower half and swamp the
/// framing.
pub fn world_triangles<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
) -> crate::Result<(Vec<Tri>, usize)> {
    let (parts, failed) = world_parts(map, raw)?;
    Ok((opaque_triangles(&parts), failed))
}

/// The opaque parts as face-normal triangles.
pub fn opaque_triangles(parts: &[WorldPart]) -> Vec<Tri> {
    let mut out = Vec::new();
    for part in parts.iter().filter(|p| !p.transparent) {
        for t in &part.tris {
            let p = t.map(|i| part.positions[i as usize]);
            let n = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            out.push(Tri { p, n });
        }
    }
    out
}

/// Per BSP material, its shader's tag ID (`sbsp +0xa4`, stride 0x20, shader
/// ID at `+0xc`; docs/formats/map/map-format.md).
pub fn bsp_shaders<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> crate::Result<Vec<TagId>> {
    read_shaders(map, bsp, None)
}

fn read_shaders<R: Read + Seek>(
    map: &mut Map<R>, bsp: TagId, leaves: Option<&mut Vec<tags::collision::StructureLeaves>>,
) -> crate::Result<Vec<TagId>> {
    let tag = map.tag(bsp)?.clone();
    let location = tag
        .location
        .ok_or(crate::Error::Invalid("BSP has no payload"))?;
    let bytes = map.read_tag_bytes(bsp)?;
    if let Some(trees) = leaves
        && let Ok(tree) = tags::collision::StructureLeaves::read(&bytes, location.address)
        && tree.has_clusters()
    {
        trees.push(tree);
    }
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0xac)?, 0xa4, 0x20)?
        .into_iter()
        .map(|e| TagId(u32::from_le_bytes([e[0xc], e[0xd], e[0xe], e[0xf]])))
        .collect())
}

/// A section's drawn parts, placed by `place` (points) and `turn`
/// (normals). `None` when its vertices do not decode.
pub fn section_parts(
    s: &WideSection,
    shaders: &[TagId],
    lightmap: Option<LightmapRef>,
    own_uvs: Option<&[[f32; 2]]>,
    place: &dyn Fn(Vec3) -> Vec3,
    turn: &dyn Fn(Vec3) -> Vec3,
) -> Option<Vec<WorldPart>> {
    let v = s.vertices(None).ok()?;
    if v.positions.len() != s.vertex_count as usize {
        return None;
    }
    // A placement's own coordinates (its bucket run), else the section's.
    let lightmap_uvs: &[[f32; 2]] = own_uvs
        .filter(|u| u.len() == v.positions.len())
        .unwrap_or(v.lightmap_texcoords.as_slice());
    let lightmap = lightmap.filter(|_| lightmap_uvs.len() == v.positions.len());
    Some(
        s.parts
            .iter()
            .filter(|p| p.is_drawn())
            .map(|part| {
                let mut out = WorldPart {
                    shader: shaders
                        .get(usize::from(part.material))
                        .copied()
                        .unwrap_or(TagId::NULL),
                    transparent: part.kind == PART_TRANSPARENT,
                    lightmap,
                    ..WorldPart::default()
                };
                let mut remap = std::collections::HashMap::new();
                for t in s.part_triangles(part).unwrap_or_default() {
                    if t.iter().any(|&i| i as usize >= v.positions.len())
                        || t[0] == t[1]
                        || t[1] == t[2]
                        || t[0] == t[2]
                    {
                        continue;
                    }
                    let tri = t.map(|i| {
                        *remap.entry(i).or_insert_with(|| {
                            let i = i as usize;
                            out.positions.push(place(v.positions[i]));
                            out.normals
                                .push(v.normals.get(i).map_or([0.0; 3], |&n| normalize(turn(n))));
                            out.uvs
                                .push(v.texcoords.get(i).copied().unwrap_or([0.0; 2]));
                            if lightmap.is_some() {
                                out.lightmap_uvs.push(lightmap_uvs[i]);
                            }
                            (out.positions.len() - 1) as u32
                        })
                    });
                    out.tris.push(tri);
                }
                if v.normals.is_empty() {
                    out.normals = vertex_normals(&out.positions, &out.tris);
                }
                out
            })
            .filter(|p| !p.tris.is_empty())
            .collect(),
    )
}

/// Smooth normals from the faces around each vertex.
pub fn vertex_normals(positions: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut n = vec![[0.0; 3]; positions.len()];
    for t in tris {
        let p = t.map(|i| positions[i as usize]);
        let f = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        for &i in t {
            n[i as usize] = add(n[i as usize], f);
        }
    }
    n.into_iter().map(normalize).collect()
}

fn bsp_parts(
    bsp: &StructureRender,
    sections: &StructureSections,
    shaders: &[TagId],
    lit: &Lit,
    raw: &mut dyn RawSource,
    out: &mut Vec<WorldPart>,
) -> usize {
    let materials = Some(bsp.material_count as usize);
    let mut failed = 0;
    let mut push = |s: &WideSection,
                    lm: Option<LightmapRef>,
                    own: Option<&[[f32; 2]]>,
                    place: &dyn Fn(Vec3) -> Vec3,
                    turn: &dyn Fn(Vec3) -> Vec3| {
        section_parts(s, shaders, lm, own, place, turn)
            .map(|p| out.extend(p))
            .is_none()
    };
    for (ci, c) in bsp.clusters.iter().enumerate() {
        let lm = lit.cluster(ci);
        match sections.wide_cluster(ci, &c.geometry, raw, materials) {
            Ok(Some(s)) => failed += usize::from(push(&s, lm, None, &|p| p, &|n| n)),
            Ok(None) => {}
            Err(_) => failed += 1,
        }
    }
    let defs: Vec<Option<Cow<WideSection>>> = bsp
        .instance_definitions
        .iter()
        .enumerate()
        .map(|(di, d)| {
            sections.wide_definition(di, &d.geometry, raw, materials).unwrap_or_else(|_| {
                failed += 1;
                None
            })
        })
        .collect();
    for (ii, inst) in bsp.instances.iter().enumerate() {
        let lm = lit.instance(ii);
        let Some(Some(s)) = usize::try_from(inst.definition)
            .ok()
            .and_then(|i| defs.get(i))
        else {
            continue;
        };
        if !inst.is_rigid() || inst.scale <= 0.0 {
            failed += 1;
            continue;
        }
        let own = lit.instance_uvs(ii, s.vertex_count as usize);
        failed += usize::from(push(s, lm, own, &|p| inst.transform(p), &|n| inst.rotate(n)));
    }
    failed
}

/// Rotation from yaw, pitch, roll (radians): `Rz(yaw) · Ry(−pitch) · Rx(roll)`
/// as docs/live/live-server/art/live-art.md established for placements. Columns are the forward,
/// left and up axes.
pub fn rotation(ypr: Vec3) -> [Vec3; 3] {
    let (sy, cy) = ypr[0].sin_cos();
    let (sp, cp) = ypr[1].sin_cos();
    let (sr, cr) = ypr[2].sin_cos();
    let forward = [cy * cp, sy * cp, sp];
    let left = {
        let y = [0.0, cr, sr]; // Rx(r)·ŷ
        let y = [y[0] * cp - y[2] * sp, y[1], y[0] * sp + y[2] * cp]; // Ry(−p)
        [y[0] * cy - y[1] * sy, y[0] * sy + y[1] * cy, y[2]] // Rz(y)
    };
    let up = cross(forward, left);
    [forward, left, up]
}

/// One placement to draw and pick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub block: BlockKind,
    pub index: usize,
    pub position: Vec3,
    /// Forward, left, up.
    pub axes: [Vec3; 3],
    /// Uniform scale (the block's scale field; 1 when it has none or 0).
    pub scale: f32,
    /// The object it places (palette entry or item reference), if any. A
    /// light and a decal place a tag that is no object.
    pub object: Option<TagId>,
}

/// Every element with a position, in block order.
pub fn markers(scenario: &Scenario) -> Vec<Marker> {
    let mut out = Vec::new();
    for b in &scenario.blocks {
        let Some(pos) = b.def.role(Role::Position) else {
            continue;
        };
        let rot = b.def.role(Role::Rotation);
        let facing = b.def.role(Role::Facing);
        for index in 0..b.len() {
            let get = |name| scenario.get(b.def.kind, index, name).ok();
            let Some(Value::Vec3(position)) = get(pos.name) else {
                continue;
            };
            if !position.iter().all(|x| x.is_finite()) {
                continue;
            }
            let ypr = match (rot, facing) {
                (Some(r), _) => get(r.name).and_then(Value::as_vec3).unwrap_or([0.0; 3]),
                (None, Some(f)) => [get(f.name).and_then(Value::as_f32).unwrap_or(0.0), 0.0, 0.0],
                _ => [0.0; 3],
            };
            let ypr = if ypr.iter().all(|x| x.is_finite()) {
                ypr
            } else {
                [0.0; 3]
            };
            let scale = b
                .def
                .role(Role::Scale)
                .and_then(|f| get(f.name))
                .and_then(Value::as_f32)
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            out.push(Marker {
                block: b.def.kind,
                index,
                position,
                axes: rotation(ypr),
                scale,
                object: scenario
                    .object_tag(b.def.kind, index)
                    .filter(|_| b.def.palette.is_none() || b.def.object_type.is_some())
                    .map(|r| r.id)
                    .filter(|id| *id != TagId::NULL),
            });
        }
    }
    out
}

/// Marker colour per block (linear RGB).
pub fn block_color(kind: BlockKind) -> Vec3 {
    use BlockKind::*;
    match kind {
        Scenery => [0.55, 0.55, 0.45],
        Vehicles => [0.2, 0.5, 1.0],
        Equipment => [0.2, 0.9, 0.9],
        Weapons => [1.0, 0.6, 0.1],
        Machines => [0.6, 0.4, 0.9],
        SoundScenery => [0.9, 0.9, 0.2],
        Crates => [0.6, 0.35, 0.2],
        StartingLocations => [0.2, 1.0, 0.3],
        NetgameFlags => [1.0, 0.2, 0.6],
        NetgameEquipment => [1.0, 0.25, 0.2],
        StartingEquipment => [0.7, 0.7, 0.7],
        DeviceGroups | Controls => [0.6, 0.4, 0.9],
        LightFixtures => [0.9, 0.9, 0.2],
        Decals => [0.55, 0.55, 0.45],
        Creatures => [0.45, 0.8, 0.4],
    }
}

/// Marker radius in world units (a standing player is under one unit tall).
pub const MARKER_RADIUS: f32 = 0.25;

/// Beyond this distance from the eye, glyphs grow with distance so they
/// keep their size on screen (about 2.5 % of the view's height for a
/// spawn point at 60° field of view): readable when the whole map is
/// framed.
pub const GLYPH_NATIVE_DISTANCE: f32 = 40.0;

/// How much a glyph at `center` is enlarged when seen from `eye`.
pub fn glyph_scale(eye: Vec3, center: Vec3) -> f32 {
    let d = sub(center, eye);
    (dot(d, d).sqrt() / GLYPH_NATIVE_DISTANCE).max(1.0)
}

/// The glyph a placement without a model gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// A diamond stretched along the facing.
    Diamond,
    /// A standing pawn with an arrow at its feet (player spawns).
    Spawn,
    /// A pole with a pennant (netgame flags).
    Flag,
}

pub fn glyph_of(kind: BlockKind) -> Glyph {
    match kind {
        BlockKind::StartingLocations => Glyph::Spawn,
        BlockKind::NetgameFlags => Glyph::Flag,
        _ => Glyph::Diamond,
    }
}

const SPAWN_LIFT: f32 = 0.6;
const FLAG_LIFT: f32 = 0.8;

/// Where a glyph is picked: a sphere's centre offset up from the
/// placement, and its radius, at native size.
pub fn glyph_bounds(glyph: Glyph) -> (f32, f32) {
    static SPAWN: LazyLock<f32> =
        LazyLock::new(|| styled_glyph_radius(BlockKind::StartingLocations, SPAWN_LIFT));
    static FLAG: LazyLock<f32> =
        LazyLock::new(|| styled_glyph_radius(BlockKind::NetgameFlags, FLAG_LIFT));
    match glyph {
        Glyph::Diamond => (0.0, MARKER_RADIUS * 1.5),
        Glyph::Spawn => (SPAWN_LIFT, *SPAWN),
        Glyph::Flag => (FLAG_LIFT, *FLAG),
    }
}

fn styled_glyph_radius(block: BlockKind, lift: f32) -> f32 {
    // Spawn and flag placements only rotate in yaw, so the radius is
    // invariant around the vertical axis. Include every authored flag shape.
    let marker = Marker {
        block,
        index: 0,
        position: [0.0; 3],
        axes: rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    let radius_squared = |pennant| {
        glyph_triangles(&marker, pennant)
            .into_iter()
            .flatten()
            .map(|p| {
                let delta = sub(p, [0.0, 0.0, lift]);
                dot(delta, delta)
            })
            .fold(0.0, f32::max)
    };
    let default = radius_squared(DEFAULT_PENNANT);
    let farthest = if block == BlockKind::NetgameFlags {
        FLAG_PENNANTS
            .iter()
            .map(|entry| radius_squared(entry.1))
            .fold(default, f32::max)
    } else {
        default
    };
    // Leave room for rounding when the ray passes exactly through a tip.
    farthest.sqrt() * 1.001
}

type Pennant = &'static [[f32; 2]];
// The free edge in the forward/up plane, from bottom to top.
const FLAG_PENNANTS: &[(std::ops::RangeInclusive<i64>, Pennant)] = &[
    (0..=0, &[[0.75, 1.05], [0.75, 1.60]]),
    (1..=1, &[[0.75, 1.05], [0.42, 1.32], [0.75, 1.60]]),
    (2..=2, &[[0.48, 1.05], [0.75, 1.32], [0.48, 1.60]]),
    (
        3..=3,
        &[[0.75, 1.05], [0.75, 1.39], [0.48, 1.39], [0.48, 1.60]],
    ),
    (
        4..=4,
        &[[0.45, 1.02], [0.72, 1.16], [0.72, 1.49], [0.45, 1.63]],
    ),
    (7..=7, &[[0.75, 1.05]]), // Lower point for a teleporter entrance.
    (8..=8, &[[0.75, 1.60]]), // Upper point for a teleporter exit.
    (10..=10, &[[0.60, 1.00], [0.75, 1.60]]),
    (11..=18, &[[0.75, 1.05], [0.40, 1.65]]),
];
const DEFAULT_PENNANT: Pennant = &[[0.75, 1.32]];

/// A marker's triangles at native size, by its block's [`Glyph`].
pub fn marker_triangles(m: &Marker) -> Vec<[Vec3; 3]> {
    marker_triangles_styled(m, None)
}

/// The authored flag type chooses its pennant silhouette. Other placements
/// keep their ordinary glyph.
pub fn marker_triangles_styled(m: &Marker, flag_type: Option<i64>) -> Vec<[Vec3; 3]> {
    let pennant = flag_type
        .and_then(|kind| {
            FLAG_PENNANTS
                .iter()
                .find_map(|(kinds, edge)| kinds.contains(&kind).then_some(*edge))
        })
        .unwrap_or(DEFAULT_PENNANT);
    glyph_triangles(m, pennant)
}

fn glyph_triangles(m: &Marker, pennant: Pennant) -> Vec<[Vec3; 3]> {
    let [f, l, u] = m.axes;
    let at = |base: Vec3, v: Vec3, s: f32| add(base, scale(v, s));
    let mut out = Vec::new();
    // A double pyramid: tip and back along `axis` from `c`, a ring of four
    // around it across `a` and `b`.
    let mut bipyramid = |c: Vec3, axis: Vec3, ahead: f32, behind: f32, a: Vec3, b: Vec3, r: f32| {
        let tip = at(c, axis, ahead);
        let back = at(c, axis, -behind);
        let ring = [at(c, a, r), at(c, b, r), at(c, a, -r), at(c, b, -r)];
        for i in 0..4 {
            let p = ring[i];
            let q = ring[(i + 1) % 4];
            out.push([tip, q, p]);
            out.push([back, p, q]);
        }
    };
    match glyph_of(m.block) {
        Glyph::Diamond => {
            let r = MARKER_RADIUS;
            bipyramid(m.position, f, 2.0 * r, r, l, u, r);
        }
        Glyph::Spawn => {
            // Body: a tall bipyramid, feet on the placement.
            let up = [0.0, 0.0, 1.0];
            let c = at(m.position, up, SPAWN_LIFT);
            bipyramid(c, up, 0.6, 0.6, f, l, 0.28);
            // An arrow along the facing at the feet.
            let foot = at(m.position, up, 0.04);
            bipyramid(at(foot, f, 0.35), f, 0.6, 0.1, l, up, 0.18);
        }
        Glyph::Flag => {
            let up = [0.0, 0.0, 1.0];
            // Pole.
            let c = at(m.position, up, FLAG_LIFT);
            bipyramid(c, up, 0.85, 0.85, f, l, 0.06);
            // Pennant along the facing at the top, both faces.
            let anchor = at(m.position, up, 1.32);
            let mut previous = at(m.position, up, 1.05);
            for &[forward, height] in pennant.iter().chain(&[[0.0, 1.6]]) {
                let next = at(at(m.position, up, height), f, forward);
                out.push([anchor, previous, next]);
                out.push([anchor, next, previous]);
                previous = next;
            }
        }
    }
    out
}

/// A ray from the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}
impl Ray {
    /// Distance along the ray to a sphere, if hit.
    pub fn sphere(&self, center: Vec3, radius: f32) -> Option<f32> {
        let oc = sub(self.origin, center);
        let b = dot(oc, self.dir);
        let c = dot(oc, oc) - radius * radius;
        let disc = b * b - c;
        if disc < 0.0 {
            return None;
        }
        let t = -b - disc.sqrt();
        let t = if t >= 0.0 { t } else { -b + disc.sqrt() };
        (t >= 0.0).then_some(t)
    }
    /// Where the ray meets the plane through `point` with `normal`.
    pub fn plane(&self, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let d = dot(self.dir, normal);
        if d.abs() < 1e-6 {
            return None;
        }
        let t = dot(sub(point, self.origin), normal) / d;
        (t >= 0.0).then(|| add(self.origin, scale(self.dir, t)))
    }
    /// Möller-Trumbore distance to a triangle.
    pub fn triangle(&self, t: &[Vec3; 3]) -> Option<f32> {
        let e1 = sub(t[1], t[0]);
        let e2 = sub(t[2], t[0]);
        let p = cross(self.dir, e2);
        let det = dot(e1, p);
        if det.abs() < 1e-9 {
            return None;
        }
        let inv = 1.0 / det;
        let s = sub(self.origin, t[0]);
        let u = dot(s, p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = cross(s, e1);
        let v = dot(self.dir, q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let d = dot(e2, q) * inv;
        (d > 0.0).then_some(d)
    }
}

/// The nearest marker glyph the ray hits, with its distance along the ray.
/// Glyphs are enlarged with distance from the ray's origin as they are
/// drawn ([`glyph_scale`]). One the ray starts inside is passed over: the
/// eye stands in it, and it would take every click.
pub fn pick_glyph<'a>(
    markers: impl IntoIterator<Item = &'a Marker>,
    ray: &Ray,
) -> Option<(f32, BlockKind, usize)> {
    markers
        .into_iter()
        .filter_map(|m| {
            let (lift, r) = glyph_bounds(glyph_of(m.block));
            let s = glyph_scale(ray.origin, m.position);
            let c = add(m.position, [0.0, 0.0, lift * s]);
            let off = sub(ray.origin, c);
            if dot(off, off) < (r * s) * (r * s) {
                return None;
            }
            ray.sphere(c, r * s).map(|t| (t, m))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(t, m)| (t, m.block, m.index))
}

/// The nearest marker the ray hits.
pub fn pick(markers: &[Marker], ray: &Ray) -> Option<(BlockKind, usize)> {
    pick_glyph(markers, ray).map(|(_, b, i)| (b, i))
}

/// The nearest BSP surface the ray hits, for dropping a placement.
pub fn surface(tris: &[Tri], ray: &Ray) -> Option<Vec3> {
    tris.iter()
        .filter_map(|t| ray.triangle(&t.p))
        .min_by(f32::total_cmp)
        .map(|t| add(ray.origin, scale(ray.dir, t)))
}

/// How far off a surface a point may be and still lie on it.
pub const ON_SURFACE: f32 = 0.05;

/// The way the surface `at` lies on faces: towards `eye`, where the one who
/// points at it looks from. Up where there is none.
pub fn facing(tris: &[Tri], at: Vec3, eye: Option<Vec3>) -> Vec3 {
    let off = |t: &Tri| {
        let n = normalize(t.n);
        let ray = Ray { origin: add(at, scale(n, 2.0 * ON_SURFACE)), dir: scale(n, -1.0) };
        let off = (ray.triangle(&t.p)? - 2.0 * ON_SURFACE).abs();
        (off <= ON_SURFACE).then_some((off, n))
    };
    let nearest = tris.iter().filter_map(off).min_by(|a, b| a.0.total_cmp(&b.0));
    let normal = nearest.map_or([0.0, 0.0, 1.0], |(_, n)| n);
    let away = eye.is_some_and(|eye| dot(sub(eye, at), normal) < 0.0);
    if away { scale(normal, -1.0) } else { normal }
}

/// The nearest BSP surface the ray hits and the way it faces (toward the
/// ray's origin).
pub fn surface_with_normal(tris: &[Tri], ray: &Ray) -> Option<(Vec3, Vec3)> {
    let (t, tri) = tris
        .iter()
        .filter_map(|tri| ray.triangle(&tri.p).map(|t| (t, tri)))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let n = normalize(tri.n);
    let n = if dot(n, ray.dir) > 0.0 { scale(n, -1.0) } else { n };
    Some((add(ray.origin, scale(ray.dir, t)), n))
}

/// A surface whose normal leans less than this (as the up component) is
/// not a floor: tilting to its normal leaves an entry upright.
pub const MIN_FLOOR_UP: f32 = 0.05;

/// The pitch and roll (radians) that turn an entry facing `yaw` so its
/// up is `normal`; `None` for a wall or ceiling, which leave it upright.
pub fn tilt_to_normal(yaw: f32, normal: Vec3) -> Option<[f32; 2]> {
    let n = normalize(normal);
    if n[2] < MIN_FLOOR_UP {
        return None;
    }
    let (sy, cy) = yaw.sin_cos();
    let along = n[0] * cy + n[1] * sy;
    let across = -n[0] * sy + n[1] * cy;
    Some([
        (-along).atan2(n[2]),
        (-across).atan2(along.hypot(n[2])),
    ])
}

/// How far frame-all stands back, in bounding radii: at 60° the bounds'
/// sphere just fills the view's height at 2; the steep pitch and the
/// level's flatness let it come closer.
pub const FRAME_DISTANCE: f32 = 1.4;

/// How far the opening view ([`Camera::frame_play`]) turns off looking
/// square along the level's shorter side: 15 degrees.
pub const PLAY_YAW_OFF: f32 = 15.0 * std::f32::consts::PI / 180.0;
/// How far the opening view looks down: 25 degrees, so the top of a 60
/// degree picture is 5 degrees above the horizon and the sky shows, as in
/// Sapien's game window.
pub const PLAY_PITCH: f32 = 25.0 * std::f32::consts::PI / 180.0;
/// The opening view's fill of the picture's half-width and half-height:
/// the side corners run half the half-width past the edges (a box's
/// corners are its emptiest part, and at 25 degrees down the box is wide
/// in the picture), the height reaches the edges.
pub const PLAY_FILL: [f32; 2] = [1.5, 1.0];
/// Pitches for the fitted opening orbits, with the steepest held for
/// when the search finds no useful view across the play space.
pub const PLAY_PITCHES: [f32; 4] = [
    PLAY_PITCH,
    PLAY_PITCH + 12.0 * std::f32::consts::PI / 180.0,
    PLAY_PITCH + 24.0 * std::f32::consts::PI / 180.0,
    PLAY_PITCH + 36.0 * std::f32::consts::PI / 180.0,
];
/// How high over a placement the opening view looks for it, in world
/// units: about a Spartan's chest.
pub const PLAY_LOOK_LIFT: f32 = 0.4;
/// The share of placements that makes a low fitted view worth keeping.
pub const PLAY_SEEN: f32 = 0.75;
/// The share of the eye-to-target line, from the eye, that must be clear
/// for the eye to stand in open air. Structure nearer the target does not
/// count: the target, the middle of the play space, may be inside it.
pub const PLAY_EYE_CLEAR: f32 = 0.6;
/// How far in front of a surface a brought-in eye stands, and how near a
/// placement a hit may be and still let it be seen, in world units.
pub const PLAY_EYE_MARGIN: f32 = 0.5;
/// How far above the play bounds the automatic opening view can stand.
pub const PLAY_EYE_HEADROOM: f32 = 10.0;

/// The sky's near plane, in its model's units ([`Camera::sky_view_proj`]).
pub const SKY_NEAR: f32 = 0.05;

/// A pose taken whole from elsewhere (a paired game's view camera): its
/// eye, basis, up and clip planes, as the game's renderer drew with them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exact {
    pub eye: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    pub near: f32,
    pub far: f32,
}

/// An orbit camera with a fly mode: it looks at `target` from `distance`
/// along yaw and pitch; flying moves the target with the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
    /// While set, the eye, view and clip planes are this pose's, roll
    /// included; whoever sets it keeps the orbit fields near it, so
    /// clearing it does not jump.
    pub exact: Option<Exact>,
    /// While set, the view is orthographic: `fov_y` and the distance no
    /// longer scale the picture, `span` does.
    pub ortho: Option<Ortho>,
}

/// An orthographic projection (`view.snapshot {projection: "ortho"}`): the
/// picture is `span` world units across and a pixel is `span / width`
/// units wide at every depth. `near` and `far` are the clip planes, in
/// world units from the eye along the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ortho {
    pub span: f32,
    pub near: f32,
    pub far: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            target: [0.0; 3],
            yaw: 0.8,
            pitch: 0.6,
            distance: 30.0,
            fov_y: 60f32.to_radians(),
            exact: None,
            ortho: None,
        }
    }
}
impl Camera {
    /// The viewport's camera exactly at `position`, looking along `orientation`
    /// (yaw, pitch, roll), with the editor's default lens.
    pub fn at(position: Vec3, orientation: Vec3) -> Option<Camera> {
        if !position.iter().chain(&orientation).all(|x| x.is_finite()) {
            return None;
        }
        let [forward, _, up] = rotation(orientation);
        let horizontal = forward[0].hypot(forward[1]);
        let mut camera = Camera {
            yaw: (-forward[1]).atan2(-forward[0]),
            pitch: (-forward[2]).atan2(horizontal).clamp(-1.5, 1.5),
            distance: 1.0,
            ..Camera::default()
        };
        camera.target = add(position, camera.forward());
        let (near, far) = camera.near_far();
        camera.exact = Some(Exact { eye: position, forward, up, near, far });
        Some(camera)
    }

    /// Frame a bounding box, looking down at it more steeply than the
    /// default so walls in front do not hide the middle.
    pub fn frame(bounds: &Bounds) -> Self {
        let mut c = Self {
            pitch: 0.85,
            ..Self::default()
        };
        if !bounds.is_empty() {
            c.target = bounds.center();
            c.distance = (bounds.radius() * FRAME_DISTANCE).max(5.0);
        }
        c
    }
    /// [`Self::frame`], then drawn back or in until the bounds' corners
    /// reach `fill` (0..1) of the picture's half-width or half-height at
    /// `aspect`, whichever they reach first.
    pub fn frame_fill(bounds: &Bounds, aspect: f32, fill: f32) -> Self {
        let mut c = Self::frame(bounds);
        if bounds.is_empty() {
            return c;
        }
        let corners: Vec<Vec3> = (0..8)
            .map(|k| {
                std::array::from_fn(|a| if k >> a & 1 == 1 { bounds.max[a] } else { bounds.min[a] })
            })
            .collect();
        for _ in 0..8 {
            let mut extent = 0.0f32;
            for &p in &corners {
                match c.project(p, aspect) {
                    Some([u, v]) => extent = extent.max((2.0 * u - 1.0).abs()).max((2.0 * v - 1.0).abs()),
                    None => extent = extent.max(4.0),
                }
            }
            if extent <= 1e-4 {
                break;
            }
            c.distance = (c.distance * extent / fill).max(1.0);
        }
        c
    }
    /// A camera on `bounds`' centre from `yaw` and `pitch`, drawn back or
    /// in until the box's corners reach `fill[0]` of the picture's
    /// half-width or `fill[1]` of its half-height at `aspect`, whichever
    /// comes first (and no nearer than 1 unit). A fill over 1 lets the
    /// corners run past that edge.
    ///
    /// The distance is bisected: a corner's offsets across the view do not
    /// change as the camera draws back along it, only its depth, so how far
    /// the corners reach falls as the distance grows. (Scaling the distance
    /// by the reach overshoots at low pitches, where the near corners are
    /// close, and swings without settling.)
    pub fn fit_view(bounds: &Bounds, aspect: f32, yaw: f32, pitch: f32, fill: [f32; 2]) -> Self {
        let mut c = Self::frame(bounds);
        c.yaw = yaw;
        c.pitch = pitch;
        if bounds.is_empty() {
            return c;
        }
        let corners: Vec<Vec3> = (0..8)
            .map(|k| {
                std::array::from_fn(|a| if k >> a & 1 == 1 { bounds.max[a] } else { bounds.min[a] })
            })
            .collect();
        // How far the furthest corner reaches, 1 at its fill.
        let reach = move |distance: f32| {
            let at = Self { distance, ..c };
            let mut extent = 0.0f32;
            for &p in &corners {
                let Some([u, v]) = at.project(p, aspect) else {
                    return f32::INFINITY;
                };
                extent = extent
                    .max((2.0 * u - 1.0).abs() / fill[0])
                    .max((2.0 * v - 1.0).abs() / fill[1]);
            }
            extent
        };
        let (mut near, mut far) = (1.0f32, c.distance.max(2.0));
        if reach(near) <= 1.0 {
            c.distance = near;
            return c;
        }
        while reach(far) > 1.0 && far < 1e7 {
            near = far;
            far *= 2.0;
        }
        for _ in 0..40 {
            let mid = 0.5 * (near + far);
            if reach(mid) > 1.0 {
                near = mid;
            } else {
                far = mid;
            }
        }
        c.distance = far;
        c
    }
    /// The view a level opens on ([`PLAY_YAW_OFF`], [`PLAY_PITCH`],
    /// [`PLAY_FILL`]): low and three-quarter, the box's longer ground side
    /// across the picture, its height filling the picture and its side
    /// corners let run a little past the edges, so the level fills the
    /// view. Looking along the shorter side, turned [`PLAY_YAW_OFF`] off it.
    pub fn frame_play(bounds: &Bounds, aspect: f32) -> Self {
        let wide_x = bounds.is_empty() || bounds.max[0] - bounds.min[0] >= bounds.max[1] - bounds.min[1];
        // At yaw 0 the camera looks down -x and the picture's width runs
        // along y; at 90 degrees it runs along x.
        let base = if wide_x { std::f32::consts::FRAC_PI_2 } else { 0.0 };
        Self::fit_view(bounds, aspect, base + PLAY_YAW_OFF, PLAY_PITCH, PLAY_FILL)
    }
    /// Keep a low fitted view when it sees most placements. Otherwise
    /// search the air inside the play bounds for a view across the level.
    pub fn frame_play_clear(bounds: &Bounds, aspect: f32, world: &[Tri], looks: &[Vec3]) -> Self {
        let first = Self::frame_play(bounds, aspect);
        if world.is_empty() || bounds.is_empty() {
            return first;
        }
        let occluders = Occluders::new(world);
        let inside: Vec<_> = looks
            .iter()
            .copied()
            .filter(|&p| bounds.contains(p))
            .collect();
        let coverage = |camera: Self| camera.opening_coverage(&occluders, bounds, looks, aspect);
        const LOW_PITCH_COUNT: usize = 2;
        const TURNS: [f32; 4] = [0.0, 2.0, 1.0, 3.0];
        let mut orbits = Vec::new();
        let mut best = None;
        for (i, &pitch) in PLAY_PITCHES.iter().enumerate() {
            for turn in TURNS {
                let yaw = first.yaw + turn * std::f32::consts::FRAC_PI_2;
                let camera = if i == 0 && turn == 0.0 {
                    first
                } else {
                    Self::fit_view(bounds, aspect, yaw, pitch, PLAY_FILL)
                }
                .below_opening_ceiling(bounds);
                orbits.push(camera);
                // Across the play space gets a chance before a steep orbit.
                if i < LOW_PITCH_COUNT
                    && let Some(seen) = coverage(camera)
                {
                    if seen >= PLAY_SEEN {
                        return camera;
                    }
                    if best.is_none_or(|(most, _)| seen > most) {
                        best = Some((seen, camera));
                    }
                }
            }
        }

        if let Some((seen, camera)) = Self::frame_play_interior(bounds, &inside, coverage)
            && best.is_none_or(|(most, _)| seen >= most)
        {
            return camera;
        }
        if let Some((_, camera)) = best {
            return camera;
        }
        if let Some(camera) = orbits
            .iter()
            .skip(LOW_PITCH_COUNT * TURNS.len())
            .copied()
            .find(|&c| coverage(c).is_some())
        {
            return camera;
        }

        // Sparse maps can have no air samples at all. Try just past each
        // surface on the fitted orbit's centre ray before starting at a placement.
        for fit in orbits {
            let mut crossings = occluders.hits(fit.eye(), fit.target);
            crossings.sort_unstable_by(f32::total_cmp);
            for hit in crossings {
                let distance = fit.distance - hit - PLAY_EYE_MARGIN;
                let camera = Self { distance, ..fit };
                if distance >= 1.0 && coverage(camera).is_some() {
                    return camera;
                }
            }
        }

        let nearest = inside.into_iter().min_by(|&a, &b| {
            let a = sub(a, first.target);
            let b = sub(b, first.target);
            dot(a, a).total_cmp(&dot(b, b))
        });
        let eye = nearest.map_or(first.target, |p| add(p, [0.0, 0.0, PLAY_LOOK_LIFT]));
        Self {
            target: add(eye, first.forward()),
            distance: 1.0,
            ..first
        }
    }

    fn frame_play_interior(
        bounds: &Bounds,
        inside: &[Vec3],
        coverage: impl Fn(Self) -> Option<f32>,
    ) -> Option<(f32, Self)> {
        if inside.is_empty() {
            return None;
        }
        let mut placements = Bounds::EMPTY;
        let mut sum = [0.0; 3];
        let mut clusters = [([0.0; 3], 0u32); 27];
        let span = sub(bounds.max, bounds.min);
        for &p in inside {
            placements.add(p);
            sum = add(sum, p);
            // Spatial bins group nearby placements on each level of the map.
            let cell: [usize; 3] = std::array::from_fn(|axis| {
                let fraction = (p[axis] - bounds.min[axis]) / span[axis].max(1e-6);
                ((fraction * 3.0) as usize).min(2)
            });
            let (total, count) = &mut clusters[cell[0] + 3 * cell[1] + 9 * cell[2]];
            *total = add(*total, p);
            *count += 1;
        }
        let target = scale(sum, 1.0 / inside.len() as f32);
        let mut best: Option<(f32, Self)> = None;
        let pitch_preference = |pitch: f32| {
            let degrees = pitch.to_degrees();
            (
                (degrees - degrees.clamp(15.0, 40.0)).abs(),
                (degrees - 25.0).abs(),
            )
        };
        let mut consider = |eye: Vec3| {
            if !bounds.contains(eye) {
                return;
            }
            // Keep perimeter samples inside after the orbit reconstructs the eye.
            let eye = std::array::from_fn(|axis| {
                let center = bounds.min[axis] + span[axis] * 0.5;
                let inner_min = (bounds.min[axis] + 0.001).min(center);
                let inner_max = (bounds.max[axis] - 0.001).max(center);
                eye[axis].clamp(inner_min, inner_max)
            });
            let offset = sub(eye, target);
            let run = offset[0].hypot(offset[1]);
            if run < PLAY_EYE_MARGIN {
                return;
            }
            let camera = Self {
                target,
                yaw: offset[1].atan2(offset[0]),
                pitch: offset[2].atan2(run),
                distance: run.hypot(offset[2]),
                fov_y: 75f32.to_radians(),
                ..Self::default()
            };
            let Some(seen) = coverage(camera) else {
                return;
            };
            if best.is_none_or(|(most, previous)| {
                seen > most
                    || (seen == most
                        && pitch_preference(camera.pitch) < pitch_preference(previous.pitch))
            }) {
                best = Some((seen, camera));
            }
        };

        // Include the padded perimeter and upper levels: lower bands can
        // sit inside the tower, and the space across it can be narrow.
        const GRID_STEPS: usize = 10;
        let step = scale(span, 1.0 / GRID_STEPS as f32);
        let base = placements.min[2];
        let rise = placements.max[2] - base;
        let mut heights = vec![
            base + rise / 3.0,
            base + rise * (2.0 / 3.0),
            placements.max[2],
            bounds.max[2],
        ];
        heights.dedup();
        for z in heights {
            for y in 0..=GRID_STEPS {
                for x in 0..=GRID_STEPS {
                    consider([
                        (bounds.min[0] + x as f32 * step[0]).min(bounds.max[0]),
                        (bounds.min[1] + y as f32 * step[1]).min(bounds.max[1]),
                        z,
                    ]);
                }
            }
        }
        for (total, count) in clusters.into_iter().filter(|&(_, count)| count > 0) {
            let center = scale(total, 1.0 / count as f32);
            let z = (center[2] + rise.mul_add(0.25, 1.0)).min(bounds.max[2]);
            for y in [-1.0, 0.0, 1.0] {
                for x in [-1.0, 0.0, 1.0] {
                    consider([center[0] + x * step[0], center[1] + y * step[1], z]);
                }
            }
        }
        best
    }

    /// The fraction of placements in the frustum with a two-sided line of
    /// sight. A candidate must share open air with an in-bounds placement:
    /// a clear segment to its lifted point crosses neither the shell nor
    /// a rock face. The centre itself may be inside the structure.
    pub fn opening_coverage(
        &self,
        occluders: &Occluders,
        bounds: &Bounds,
        looks: &[Vec3],
        aspect: f32,
    ) -> Option<f32> {
        let eye = self.eye();
        if !occluders.has_room(eye, PLAY_EYE_MARGIN) {
            return None;
        }

        let view_proj = self.view_proj(aspect);
        let side = scale(self.basis()[1], MARKER_RADIUS);
        let mut seen = 0;
        let mut reaches_play_space = false;
        let mut has_inside = false;
        for &p in looks {
            let inside = bounds.contains(p);
            has_inside |= inside;
            let center = add(p, [0.0, 0.0, PLAY_LOOK_LIFT]);
            // Test the placement's width so a partly visible marker counts.
            let mut visible = false;
            for to in [center, add(center, side), sub(center, side)] {
                let [x, y, z, w] = transform(&view_proj, [to[0], to[1], to[2], 1.0]);
                if w <= 0.0 || x.abs() > w || y.abs() > w || z < 0.0 || z > w {
                    continue;
                }

                let hit = occluders.first_hit(eye, to);
                reaches_play_space |= inside && hit.is_none();
                let delta = sub(to, eye);
                let far = dot(delta, delta).sqrt() - PLAY_EYE_MARGIN;
                visible |= hit.is_none_or(|t| t >= far);
                if visible && (reaches_play_space || !inside) {
                    break;
                }
            }
            seen += usize::from(visible);
        }
        if !has_inside {
            reaches_play_space = occluders.first_hit(eye, self.target).is_none();
        }
        reaches_play_space.then(|| {
            if looks.is_empty() {
                1.0
            } else {
                seen as f32 / looks.len() as f32
            }
        })
    }

    fn below_opening_ceiling(mut self, bounds: &Bounds) -> Self {
        let ceiling = bounds.max[2] + PLAY_EYE_HEADROOM;
        if self.eye()[2] > ceiling {
            let run = self.distance * self.pitch.cos();
            let rise = ceiling - self.target[2];
            self.pitch = rise.atan2(run);
            self.distance = run.hypot(rise);
        }
        self
    }
    /// Whether the eye stands in open air: nothing crosses the first
    /// [`PLAY_EYE_CLEAR`] of the line from it to the target (an eye inside
    /// a rock crosses the rock's face on the way out).
    pub fn eye_clear(&self, occluders: &Occluders) -> bool {
        occluders
            .hits(self.eye(), self.target)
            .iter()
            .all(|&t| t >= self.distance * PLAY_EYE_CLEAR)
    }
    /// This camera with its eye brought in toward the target, past each
    /// surface within the first [`PLAY_EYE_CLEAR`] of its line of sight,
    /// to [`PLAY_EYE_MARGIN`] in front of the last; no nearer than 1 unit.
    pub fn clear_eye(mut self, occluders: &Occluders) -> Self {
        for _ in 0..8 {
            let near = self.distance * PLAY_EYE_CLEAR;
            let Some(last) = occluders
                .hits(self.eye(), self.target)
                .into_iter()
                .filter(|&t| t < near)
                .max_by(f32::total_cmp)
            else {
                break;
            };
            let distance = (self.distance - last - PLAY_EYE_MARGIN).max(1.0);
            if distance >= self.distance {
                break;
            }
            self.distance = distance;
        }
        self
    }
    pub fn forward(&self) -> Vec3 {
        if let Some(exact) = &self.exact {
            return normalize(exact.forward);
        }
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        // Looking down at the target from above when pitch > 0.
        [-cy * cp, -sy * cp, -sp]
    }
    pub fn eye(&self) -> Vec3 {
        if let Some(exact) = &self.exact {
            return exact.eye;
        }
        sub(self.target, scale(self.forward(), self.distance))
    }
    /// Forward, right and up: right from forward and the world's up (z),
    /// or the exact pose's up.
    pub fn basis(&self) -> [Vec3; 3] {
        let f = self.forward();
        let up = self.exact.map_or([0.0, 0.0, 1.0], |e| e.up);
        let r = normalize(cross(f, up));
        [f, r, cross(r, f)]
    }
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw += dx;
        self.pitch = (self.pitch + dy).clamp(-1.5, 1.5);
    }
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.5, 5000.0);
    }
    /// Move the target in camera space: right, up (world z), forward.
    pub fn fly(&mut self, right: f32, up: f32, forward: f32) {
        let f = self.forward();
        let r = normalize(cross(f, [0.0, 0.0, 1.0]));
        self.target = add(
            self.target,
            add(scale(r, right), add(scale(f, forward), [0.0, 0.0, up])),
        );
    }
    /// Pan in the view plane, in pixels scaled to world units at the target.
    pub fn pan(&mut self, dx: f32, dy: f32, viewport_h: f32) {
        let units = 2.0 * self.distance * (self.fov_y * 0.5).tan() / viewport_h.max(1.0);
        let f = self.forward();
        let r = normalize(cross(f, [0.0, 0.0, 1.0]));
        let u = cross(r, f);
        self.target = add(
            self.target,
            add(scale(r, -dx * units), scale(u, dy * units)),
        );
    }
    /// The near and far clip planes: the exact pose's, or ones that
    /// scale with the orbit distance.
    pub fn near_far(&self) -> (f32, f32) {
        if let Some(exact) = &self.exact {
            return (exact.near, exact.far);
        }
        if let Some(o) = &self.ortho {
            return (o.near, o.far);
        }
        (
            (self.distance * 0.01).max(0.05),
            self.distance * 4.0 + 2000.0,
        )
    }
    /// Column-major view matrix (right-handed, looking down -z).
    pub fn view(&self) -> Mat4 {
        let eye = self.eye();
        let [f, r, u] = self.basis();
        [
            [r[0], u[0], -f[0], 0.0],
            [r[1], u[1], -f[1], 0.0],
            [r[2], u[2], -f[2], 0.0],
            [-dot(r, eye), -dot(u, eye), dot(f, eye), 1.0],
        ]
    }
    /// Column-major perspective projection for wgpu clip space (depth 0..1).
    pub fn proj(&self, aspect: f32) -> Mat4 {
        let (n, fa) = self.near_far();
        if let Some(o) = &self.ortho {
            let w = o.span.max(1e-6);
            let h = w / aspect.max(1e-3);
            return [
                [2.0 / w, 0.0, 0.0, 0.0],
                [0.0, 2.0 / h, 0.0, 0.0],
                [0.0, 0.0, 1.0 / (n - fa), 0.0],
                [0.0, 0.0, n / (n - fa), 1.0],
            ];
        }
        let t = 1.0 / (self.fov_y * 0.5).tan();
        [
            [t / aspect.max(1e-3), 0.0, 0.0, 0.0],
            [0.0, t, 0.0, 0.0],
            [0.0, 0.0, fa / (n - fa), -1.0],
            [0.0, 0.0, n * fa / (n - fa), 0.0],
        ]
    }
    /// Column-major view-projection for wgpu clip space (depth 0..1).
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        mul(&self.proj(aspect), &self.view())
    }
    /// The sky's view-projection: the view turned but not moved (the eye
    /// at the origin, so the sky turns with the camera and never comes
    /// nearer), and a projection with no far plane, so a sky model of any
    /// size is drawn whole. Depth runs from 0 at [`SKY_NEAR`] to 1 at
    /// infinity.
    pub fn sky_view_proj(&self, aspect: f32) -> Mat4 {
        let mut view = self.view();
        view[3] = [0.0, 0.0, 0.0, 1.0];
        let t = 1.0 / (self.fov_y * 0.5).tan();
        let proj = [
            [t / aspect.max(1e-3), 0.0, 0.0, 0.0],
            [0.0, t, 0.0, 0.0],
            [0.0, 0.0, -1.0, -1.0],
            [0.0, 0.0, -SKY_NEAR, 0.0],
        ];
        mul(&proj, &view)
    }
    /// The ray through a viewport point given in 0..1 (x right, y down).
    pub fn ray(&self, u: f32, v: f32, aspect: f32) -> Ray {
        let [f, r, up] = self.basis();
        if let Some(o) = &self.ortho {
            let x = (2.0 * u - 1.0) * o.span * 0.5;
            let y = (1.0 - 2.0 * v) * o.span * 0.5 / aspect.max(1e-3);
            return Ray {
                origin: add(self.eye(), add(scale(r, x), scale(up, y))),
                dir: f,
            };
        }
        let t = (self.fov_y * 0.5).tan();
        let x = (2.0 * u - 1.0) * t * aspect;
        let y = (1.0 - 2.0 * v) * t;
        Ray {
            origin: self.eye(),
            dir: normalize(add(f, add(scale(r, x), scale(up, y)))),
        }
    }
    /// Project a world point to 0..1 viewport coordinates, if in front.
    pub fn project(&self, p: Vec3, aspect: f32) -> Option<[f32; 2]> {
        let m = self.view_proj(aspect);
        let c = transform(&m, [p[0], p[1], p[2], 1.0]);
        (c[3] > 0.0).then(|| [(c[0] / c[3] + 1.0) * 0.5, (1.0 - c[1] / c[3]) * 0.5])
    }
}

/// A column-major 4x4 as the flat array ImGuizmo takes.
pub fn flat(m: &Mat4) -> [f32; 16] {
    let mut out = [0.0; 16];
    for (c, col) in m.iter().enumerate() {
        out[c * 4..c * 4 + 4].copy_from_slice(col);
    }
    out
}

/// Position and yaw/pitch/roll from a column-major model matrix whose
/// columns are the forward, left and up axes (as [`rotation`] builds them),
/// possibly scaled: the inverse of `rotation`. Pitch is clamped to ±90°.
pub fn decompose(m: &[f32; 16]) -> (Vec3, Vec3) {
    let f = normalize([m[0], m[1], m[2]]);
    let l = normalize([m[4], m[5], m[6]]);
    let position = [m[12], m[13], m[14]];
    let pitch = f[2].clamp(-1.0, 1.0).asin();
    let yaw = f[1].atan2(f[0]);
    // Undo Rz(yaw) then Ry(-pitch) on the left axis; what is left is
    // Rx(roll)·ŷ = [0, cos roll, sin roll].
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let a = l[0] * cy + l[1] * sy;
    let ly = -l[0] * sy + l[1] * cy;
    let lz = -a * sp + l[2] * cp;
    let roll = lz.atan2(ly);
    (position, [yaw, pitch, roll])
}

/// Where `p` lies on the triangle `tri`, when it is within `touch` of its
/// face: how far off it is, the corners' weights there, and the winding
/// normal. `None` beside it, and for a triangle with no area.
pub fn on_triangle(tri: &[Vec3; 3], p: Vec3, touch: f32) -> Option<(f32, [f32; 3], Vec3)> {
    let (e1, e2, d) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]), sub(p, tri[0]));
    let across = cross(e1, e2);
    let area = dot(across, across);
    if !(area > 0.0) {
        return None;
    }
    let n = scale(across, 1.0 / area.sqrt());
    let off = dot(d, n).abs();
    if !(off <= touch) {
        return None;
    }
    let (b, c) = (dot(cross(d, e2), across) / area, dot(cross(e1, d), across) / area);
    // A point on an edge belongs to both sides.
    const EDGE: f32 = -1e-3;
    let w = [1.0 - b - c, b, c];
    w.iter().all(|&w| w >= EDGE).then_some((off, w, n))
}

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (c, col) in out.iter_mut().enumerate() {
        for (r, v) in col.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}
pub fn transform(m: &Mat4, v: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for (r, o) in out.iter_mut().enumerate() {
        *o = (0..4).map(|k| m[k][r] * v[k]).sum();
    }
    out
}
