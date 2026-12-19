//! The static world from a map: one BSP's clusters and placed instanced
//! geometry ([`tags::structure::StructureRender`]), each with its
//! lightmap page from the paired lightmap group, and the BSP's material
//! shaders. Read from the user's own map at run time; nothing is copied.

use std::io::{Read, Seek};

use map::{Map, RawPointer, TagId};
use tags::geometry::{RawSource, Section, TagView, VertexKind};
use tags::structure::streams::{baked_colors, stream_lighting_vectors};
use level_geo::{GeoCaps, GeoLimits, LevelGeo, WideSection, wgeo};
pub use tags::structure::streams::{
    BucketStreams, bucket_slice, bucket_streams, instance_run, lighting_vectors, program_lighting_vector,
};
use tags::structure::{Lightmap, LightmapRenderInfo, StructureRender};

use crate::gpu::Image;
use crate::world::{self, LightmapKey, Owner, PartInput, Placement, SectionInput, World, WorldBuilder};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Part kind of transparent geometry (drawn by the transparents, not the
/// lightmap layer; docs/formats/tags/structure-bsp.md).
pub const PART_TRANSPARENT: u16 = 4;

/// One BSP's world, ready to upload.
pub struct LoadedWorld {
    pub bsp: TagId,
    pub checksum: u32,
    pub world: World,
    /// Shader tag per BSP material (`sbsp+0xa4`, stride `0x20`, shader at
    /// `+0xc`).
    pub shaders: Vec<TagId>,
    /// The lightmap group's bitmap and palettes, when the BSP is lit.
    pub lightmap_bitmap: Option<TagId>,
    /// Placement lighting mode at +0x56. With a matching lightmap group,
    /// the BSP record builder selects implementation 1 for a nonzero mode.
    pub per_vertex_placements: Vec<bool>,
    /// A damaged lightmap tag makes the lighting selector unknown.
    /// Geometry remains available to other passes.
    pub lightmap_error: Option<String>,
    pub palettes: Vec<[u32; 256]>,
    /// Sections that did not decode (left to the D3D path).
    pub failed_sections: u32,
    /// Each cluster's atmosphere element (`+0x6f`, `0xff` for none): which
    /// scenario atmosphere element the cluster takes its fog from
    /// (`h1_assets::sky::atmosphere`).
    pub cluster_atmospheres: Vec<u8>,
}

/// The scenario's (BSP, lightmap) pairs: `scnr+0x210`, stride `0x44`, BSP
/// at `+0x14`, lightmap at `+0x1c`.
pub fn scenario_bsps<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<(TagId, Option<TagId>)>, Error> {
    let scenario = map.scenario().ok_or("no scenario")?.clone();
    let location = scenario.location.ok_or("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0x218)?, 0x210, 0x44)?
        .into_iter()
        .map(|b| {
            let word = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let lightmap = word(0x1c);
            (TagId(word(0x14)), (lightmap != u32::MAX).then_some(TagId(lightmap)))
        })
        .collect())
}

/// The scenario's atmosphere block (`scnr +0x340`, `0xf4` bytes an
/// element; `h1_assets::sky::atmosphere`): its element count, the clusters'
/// per-cluster fog. A Halo 3 level's import writes one element when the
/// level's content authors Halo 2 fog and none otherwise
/// (`h3_render::world::LevelFog::of_scenario`).
pub fn scenario_atmospheres<R: Read + Seek>(map: &mut Map<R>) -> Result<u32, Error> {
    let scenario = map.scenario().ok_or("no scenario")?.clone();
    let location = scenario.location.ok_or("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    let root = view.at(0, SCENARIO_ATMOSPHERE + 4)?;
    Ok(atmosphere_count(root))
}

/// `scnr +0x340`: the atmosphere block's count.
const SCENARIO_ATMOSPHERE: usize = 0x340;
/// The atmosphere block's element size and the fade distance's offset in
/// one (`h1_assets::sky::atmosphere::LEN`, `layout::FADE_DISTANCE`).
const ATMOSPHERE_ELEMENT: usize = 0xf4;
const ATMOSPHERE_FADE: usize = 0x10;
/// A structure cluster's atmosphere element index.
const CLUSTER_ATMOSPHERE: usize = 0x6f;

/// The fade distance of each element of the scenario's atmosphere block,
/// in order. An import of a Halo 3 level marks the elements that stand for
/// camera atmosphere slots, not for fog, by it
/// (`h3_tags::shader::CAMERA_ELEMENT_FADE`).
pub fn scenario_atmosphere_fades<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<f32>, Error> {
    let scenario = map.scenario().ok_or("no scenario")?.clone();
    let location = scenario.location.ok_or("scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id)?;
    let view = TagView::new(&bytes, location.address);
    let root = view.at(0, SCENARIO_ATMOSPHERE + 8)?;
    Ok(view
        .block(root, SCENARIO_ATMOSPHERE, ATMOSPHERE_ELEMENT)?
        .into_iter()
        .map(|e| f32::from_le_bytes([e[ATMOSPHERE_FADE], e[ATMOSPHERE_FADE + 1], e[ATMOSPHERE_FADE + 2], e[ATMOSPHERE_FADE + 3]]))
        .collect())
}

/// The atmosphere block's count in a scenario root's bytes.
fn atmosphere_count(root: &[u8]) -> u32 {
    let at = SCENARIO_ATMOSPHERE;
    u32::from_le_bytes([root[at], root[at + 1], root[at + 2], root[at + 3]])
}

/// What a BSP's first water definition draws with (`+0x214` the count,
/// `+0x218` the elements; the definition's `+4` the shader, as the water
/// end `0x0003c3ff` reads it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OceanShader {
    /// No water definition: the water end's gate `0x0003c3c0` returns.
    NoWater,
    /// A definition whose shader is -1: the body skips the draw
    /// (`0x0003c42c`) and stamps nothing.
    NoShader,
    Shader(TagId),
}

impl OceanShader {
    /// Whether the BSP has a water definition (`render.stats`' found
    /// `oceans`).
    pub fn found(self) -> bool {
        self != Self::NoWater
    }
}

/// The shader of the BSP's first water definition ([`OceanShader`]).
pub fn ocean_shader<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<OceanShader, Error> {
    let location = map.tag(bsp)?.location.ok_or("BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp)?;
    let view = TagView::new(&bytes, location.address);
    ocean_shader_of(&view)
}

fn ocean_shader_of(view: &TagView<'_>) -> Result<OceanShader, Error> {
    let pair = view.at(0x214, 8)?;
    let word = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    // `0x0003c3c0`'s `jle`: a count at or below 0 is no water.
    if word(pair, 0) as i32 <= 0 {
        return Ok(OceanShader::NoWater);
    }
    let first = view.range(word(pair, 4), 8)?;
    let shader = word(first, 4);
    Ok(if shader == u32::MAX { OceanShader::NoShader } else { OceanShader::Shader(TagId(shader)) })
}

/// The ocean's geometry: the first water definition's section, read from
/// the map's raw block. Retail draws it at `0x0003c598`,
/// `0x0001c8a0(8, [geometry + 0x24], [geometry + 0x20])` (`0x003fafa0`, a
/// quad list of `[geometry + 0x20]` indices), over the stream
/// `[geometry + 0x3c]` (`0x0001cda0`), where geometry is
/// `[definition + 0xc]`. The section only exists in guest memory once
/// `0x0012de70(definition + 0x10, 3)` has loaded the block and its fixup
/// `0x00223c70` has filled the definition's section block `+8`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OceanGeometry {
    /// The stream's type in the format table `0x0043f408` (descriptor
    /// byte 0) and its bytes per vertex (byte 1).
    pub kind: u8,
    pub stride: u8,
    /// The stream's bytes from its first vertex.
    pub vertices: Vec<u8>,
    /// The index block as quads, corners in the block's order.
    pub quads: Vec<[u16; 4]>,
}

/// The definition's geometry block info (`+0x10`, the block
/// `0x0012de70` loads) and the section struct's fields the draw reads.
const OCEAN_BLOCK_INFO: usize = 0x10;
const OCEAN_SECTION_INDICES: u16 = 0x20;
const OCEAN_SECTION_STREAMS: u16 = 0x38;
const OCEAN_DESCRIPTOR: usize = 0x20;

/// The ocean geometry of the BSP `bsp`, `None` for a BSP with no water.
pub fn ocean_geometry<R: Read + Seek>(map: &mut Map<R>, bsp: TagId, raw: &mut dyn RawSource) -> Result<Option<OceanGeometry>, Error> {
    let location = map.tag(bsp)?.location.ok_or("BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp)?;
    ocean_geometry_of(&TagView::new(&bytes, location.address), raw)
}

fn ocean_geometry_of(view: &TagView<'_>, raw: &mut dyn RawSource) -> Result<Option<OceanGeometry>, Error> {
    use tags::geometry::{GeometryBlockInfo, ResourceKind, load_block};
    let word = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let pair = view.at(0x214, 8)?;
    if word(pair, 0) == 0 {
        return Ok(None);
    }
    let definition = view.range(word(pair, 4), (OCEAN_BLOCK_INFO + GeometryBlockInfo::SIZE) as u64)?;
    let info = GeometryBlockInfo::decode(view, definition, OCEAN_BLOCK_INFO)?;
    let block = load_block(&info, raw)?.ok_or("the water definition has no geometry block")?;
    let section = block.section();
    if section.len() < usize::from(OCEAN_SECTION_STREAMS) + 8 {
        return Err("the water section is too short for its index and stream blocks".into());
    }
    // The index block: `[geometry + 0x20]` indices, four a quad.
    let count = word(section, usize::from(OCEAN_SECTION_INDICES)) as usize;
    if count == 0 || count % 4 != 0 {
        return Err(format!("the water section has {count} indices, not whole quads").into());
    }
    let indices = block.resource_by_key(ResourceKind::Block, OCEAN_SECTION_INDICES, 0).ok_or("the water section's indices have no resource")?;
    if indices.len() != 2 * count {
        return Err("the water section's index block is not u16 indices".into());
    }
    let quads: Vec<[u16; 4]> = indices
        .chunks_exact(8)
        .map(|q| [0, 2, 4, 6].map(|o| u16::from_le_bytes([q[o], q[o + 1]])))
        .collect();
    // The first stream descriptor (`[geometry + 0x3c]`, 0x20 bytes) and
    // its vertex data: the fixup (`0x00223d01..0x00223d30`) makes the
    // buffer's data the resource less `+4`, and the stream starts `+8`
    // into it.
    let descriptors = block.resource_by_key(ResourceKind::Block, OCEAN_SECTION_STREAMS, 0).ok_or("the water section has no stream descriptors")?;
    let descriptor = descriptors.get(..OCEAN_DESCRIPTOR).ok_or("the water section has no stream descriptors")?;
    let (kind, stride) = (descriptor[0], descriptor[1]);
    let data = block.resource_by_key(ResourceKind::VertexBuffer, OCEAN_SECTION_STREAMS, 0).ok_or("the water stream has no vertex data")?;
    let start = word(descriptor, 8).checked_sub(word(descriptor, 4)).ok_or("the water stream starts before its buffer")? as usize;
    let vertices = data.get(start..).ok_or("the water stream starts past its data")?;
    let needed = quads.iter().flatten().max().map_or(0, |&i| usize::from(i) + 1) * usize::from(stride);
    if stride == 0 || vertices.len() < needed {
        return Err("the water quads name vertices past their stream".into());
    }
    Ok(Some(OceanGeometry { kind, stride, vertices: vertices.to_vec(), quads }))
}

/// Per BSP material, its shader.
pub fn bsp_shaders<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Vec<TagId>, Error> {
    let tag = map.tag(bsp)?.clone();
    let location = tag.location.ok_or("BSP has no payload")?;
    let bytes = map.read_tag_bytes(bsp)?;
    let view = TagView::new(&bytes, location.address);
    Ok(view
        .block(view.at(0, 0xac)?, 0xa4, 0x20)?
        .into_iter()
        .map(|e| TagId(u32::from_le_bytes([e[0xc], e[0xd], e[0xe], e[0xf]])))
        .collect())
}

/// What [`section_input`] reads of a section, so a retail section is read
/// in place and not widened (`WideSection::from_retail` copies every
/// stream) on the load path, and a wide one reads the same way
/// (docs/engine/wide-geometry.md, "One store, two sources").
trait SectionSource {
    fn vertex_count(&self) -> usize;
    /// Streams in descriptor order: kind, type id, stride and bytes.
    fn streams(&self) -> impl DoubleEndedIterator<Item = (VertexKind, u8, u8, &[u8])>;
    fn vertices(&self) -> Option<tags::geometry::Vertices>;
    /// Every part in order, a part not drawn as no triangles; `None` when
    /// a part's range is past the indices.
    fn parts(&self) -> Option<Vec<PartInput>>;
}

/// A part of `kind` as builder input: a part not drawn has no triangles
/// and becomes no draw.
fn part_input(kind: u16, material: u16, drawn: bool, triangles: impl FnOnce() -> Option<Vec<[u32; 3]>>) -> Option<PartInput> {
    Some(match drawn {
        true => PartInput { material, transparent: kind == PART_TRANSPARENT, triangles: triangles()? },
        false => PartInput { material, transparent: false, triangles: Vec::new() },
    })
}

impl SectionSource for Section {
    fn vertex_count(&self) -> usize {
        Section::vertex_count(self)
    }
    fn streams(&self) -> impl DoubleEndedIterator<Item = (VertexKind, u8, u8, &[u8])> {
        self.vertex_buffers.iter().map(|vb| (vb.kind, vb.type_id, vb.stride, self.data(vb)))
    }
    fn vertices(&self) -> Option<tags::geometry::Vertices> {
        Section::vertices(self, None).ok()
    }
    fn parts(&self) -> Option<Vec<PartInput>> {
        self.parts
            .iter()
            .map(|p| part_input(p.kind, p.material, p.is_drawn(), || {
                Some(self.part_triangles(p).into_iter().map(|t| t.map(u32::from)).collect())
            }))
            .collect()
    }
}

impl SectionSource for WideSection {
    fn vertex_count(&self) -> usize {
        self.vertex_count as usize
    }
    fn streams(&self) -> impl DoubleEndedIterator<Item = (VertexKind, u8, u8, &[u8])> {
        self.streams.iter().map(|s| (s.kind, s.type_id, s.stride, &s.data[..]))
    }
    fn vertices(&self) -> Option<tags::geometry::Vertices> {
        WideSection::vertices(self, None).ok()
    }
    fn parts(&self) -> Option<Vec<PartInput>> {
        self.parts
            .iter()
            .map(|p| part_input(p.kind, p.material, p.is_drawn(), || self.part_triangles(p)))
            .collect()
    }
}

/// A decoded section as builder input; `None` when its vertices do not
/// decode.
pub fn section_input(s: &Section) -> Option<SectionInput> {
    input_of(s)
}

/// A widened section (`level_geo::WideSection`, its counts and indices
/// past `u16`) as builder input, read as [`section_input`] reads a retail
/// one; `None` when its vertices do not decode or a part's range is past
/// its indices.
pub fn section_input_wide(s: &WideSection) -> Option<SectionInput> {
    input_of(s)
}

fn input_of(s: &impl SectionSource) -> Option<SectionInput> {
    let tangent_frame = VertexKind::TangentFrame;
    if let Some((.., stride, _)) = s.streams().find(|&(kind, ..)| kind == tangent_frame)
        && tangent_frame.expected_stride().is_some_and(|expected| stride < expected)
    {
        return None;
    }
    let v = s.vertices()?;
    if v.positions.len() != s.vertex_count() {
        return None;
    }
    Some(SectionInput {
        // Every part, in the section's order, so a part's position is its
        // index (what a transparent entry names).
        parts: s.parts()?,
        source: None,
        positions: v.positions,
        uvs: v.texcoords,
        lightmap_uvs: v.lightmap_texcoords,
        normals: v.normals,
        binormals: v.binormals,
        tangents: v.tangents,
        lighting: s.streams().find_map(|(_, kind, stride, data)| stream_lighting_vectors(kind, stride, data)).unwrap_or_default(),
        bucket_colors: false,
        baked_colors: s.streams().rev().find_map(|(_, kind, stride, data)|
            baked_colors(kind, stride, data)).unwrap_or_default(),
    })
}

fn map_section(s: &Section, section: u32) -> Option<SectionInput> {
    let mut input = section_input(s)?;
    input.source = Some(world::light_parts::SourceSection::from_section(section, s));
    Some(input)
}

/// [`map_section`] for a section of a `wgeo` render block.
fn map_wide_section(s: &WideSection, section: u32) -> Option<SectionInput> {
    let mut input = section_input_wide(s)?;
    input.source = Some(world::light_parts::SourceSection::from_wide(section, s));
    Some(input)
}

/// A wide section with no vertices and no parts: an owner with no
/// geometry, as a retail one whose geometry block is none.
fn is_empty_wide(s: &WideSection) -> bool {
    s.vertex_count == 0 && s.parts.is_empty()
}

/// Where `owner`'s section is in a `wgeo` render block: the structure's
/// clusters in index order, then its instanced definitions in index order
/// (docs/engine/wide-geometry.md, "The `wgeo` tag").
fn wide_index(clusters: usize, owner: SectionOwner) -> usize {
    match owner {
        SectionOwner::Cluster(i) => i as usize,
        SectionOwner::InstanceDefinition(i) => clusters + i as usize,
    }
}

/// Whether `geo` is the render of a structure of `clusters` clusters and
/// `definitions` instanced definitions: one section each, every section
/// within the tag's limits. `what` names the map and the structure.
fn check_wide(geo: &LevelGeo, clusters: usize, definitions: usize, what: &dyn std::fmt::Display) -> Result<(), Error> {
    let want = clusters + definitions;
    if geo.sections.len() != want {
        return Err(format!(
            "{what}: the wgeo render block holds {} sections, the structure has {want} ({clusters} clusters, {definitions} instanced definitions)",
            geo.sections.len()
        )
        .into());
    }
    geo.fits().map_err(|n| format!("{what}: a wgeo section is past the tag's limits ({n})"))?;
    Ok(())
}

/// A structure's clusters' inputs, its instanced definitions' inputs, and
/// the count of sections that did not build.
type StructureInputs = (Vec<Option<SectionInput>>, Vec<Option<SectionInput>>, u32);

/// A structure's sections as builder input, each `None` when the owner
/// has no geometry or its section does not build. From `wide` when the map
/// has a `wgeo` render block for the structure ([`check_wide`] first),
/// else from each owner's own geometry block (`retail`), which the wide
/// path never reads.
fn structure_inputs<E>(
    clusters: usize,
    definitions: usize,
    wide: Option<&LevelGeo>,
    what: &dyn std::fmt::Display,
    mut retail: impl FnMut(SectionOwner) -> Result<Option<Section>, E>,
) -> Result<StructureInputs, Error> {
    if let Some(geo) = wide {
        check_wide(geo, clusters, definitions, what)?;
    }
    let mut failed = 0u32;
    let mut one = |owner: SectionOwner, index: u32| {
        let input = match wide {
            Some(geo) => {
                let s = &geo.sections[wide_index(clusters, owner)];
                if is_empty_wide(s) {
                    return None;
                }
                map_wide_section(s, index)
            }
            None => match retail(owner) {
                Ok(Some(s)) => map_section(&s, index),
                Ok(None) => return None,
                Err(_) => None,
            },
        };
        if input.is_none() {
            failed += 1;
        }
        input
    };
    let cluster_inputs: Vec<_> = (0..clusters as u32).map(|i| one(SectionOwner::Cluster(i), i)).collect();
    let definition_inputs: Vec<_> =
        (0..definitions as u32).map(|i| one(SectionOwner::InstanceDefinition(i), i)).collect();
    Ok((cluster_inputs, definition_inputs, failed))
}

/// Largest `wgeo` collision block read, checked before reading.
const MAX_COLLISION_BLOCK: u32 = 1 << 30;

/// The root of `wgeo` tag `id`.
fn wgeo_root<R: Read + Seek>(map: &mut Map<R>, id: TagId) -> Result<wgeo::Root, Error> {
    let tag = map.tag(id)?.clone();
    let location = tag.location.ok_or("the tag has no payload")?;
    let bytes = map.read_tag_bytes(id)?;
    let view = TagView::new(&bytes, location.address);
    Ok(wgeo::Root::decode(view.at(0, wgeo::SIZE)?)?)
}

/// The admitted root of the map's `wgeo` tag for BSP `bsp`, and the name
/// its errors carry: `None` when no tag names `bsp`'s scenario structure
/// slot. A tag this build cannot read all of ([`GeoCaps::BUILT`],
/// "Admission"), or two tags for one slot, is an error naming the map.
fn wide_root<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Option<(wgeo::Root, String)>, Error> {
    let ids: Vec<TagId> = map.tags().iter().filter(|t| t.group.0 == wgeo::GROUP).map(|t| t.id).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let name = map.header().name.clone();
    let slot = scenario_bsps(map)?
        .iter()
        .position(|&(id, _)| id == bsp)
        .ok_or_else(|| format!("map {name}: BSP {:#010x} is not a scenario structure", bsp.0))?;
    let mut found = None;
    for id in ids {
        let root = wgeo_root(map, id).map_err(|e| format!("map {name}: wgeo tag {:#010x}: {e}", id.0))?;
        if usize::try_from(root.structure).ok() != Some(slot) {
            continue;
        }
        if found.is_some() {
            return Err(format!("map {name}: two wgeo tags name structure {slot}").into());
        }
        found = Some(root);
    }
    let Some(root) = found else { return Ok(None) };
    let what = format!("map {name}: the wgeo tag of structure {slot}");
    root.admit(&GeoCaps::BUILT).map_err(|e| format!("{what} is refused ({e})"))?;
    Ok(Some((root, what)))
}

/// The wide geometry of BSP `bsp` (docs/engine/wide-geometry.md, "The
/// `wgeo` tag"), for [`load_world`] and [`load_sections`]: the map's
/// `wgeo` tag whose root names `bsp`'s scenario structure slot, its render
/// block decoded under the tag's limits (`level_geo::store::structure_geo`).
/// `None` when no tag names the slot or the tag places no render block:
/// the structure's sections are the `sbsp`'s own. A tag that places a
/// block this build has no reader for (`level_geo::GeoCaps::BUILT`, "Admission"),
/// two tags for one slot, a root or block that does not read, a section
/// whose part count the `sbsp`'s guest part table disagrees with, or a
/// section of more than 256 parts ("What the guest keeps") is a load error
/// naming the map, the structure and the section.
pub fn wide_geometry<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    bsp: TagId,
) -> Result<Option<LevelGeo>, Error> {
    level_geo::store::structure_geo(map, raw, bsp)
}

/// A structure's `wgeo` collision block, undecoded, the limits it is
/// decoded under (`sim_collision_bridge::wide_install`), and its path refs
/// block's refs and its lit block, decoded, when the tag places them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideCollision {
    pub limits: GeoLimits,
    pub block: Vec<u8>,
    /// Each structure surface's pathfinding ref (`level_geo::paths`); none
    /// when the tag places no path refs block.
    pub path_refs: Option<Vec<u32>>,
    /// Each collision BSP's leaf runs of lightmap triangles
    /// (`level_geo::lit`); none when the tag places no lit block.
    pub lit: Option<level_geo::lit::Lit>,
}

/// The collision block of BSP `bsp`'s `wgeo` tag (docs/engine/wide-geometry.md,
/// "Loading and naming"), with its path refs and lit blocks, read under the
/// same admission as [`wide_geometry`]: `None` when no tag names the slot or
/// the tag places no collision block. A path refs or lit block with no
/// collision block, or one that does not read, is an error naming the map
/// and the structure.
pub fn wide_collision<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    bsp: TagId,
) -> Result<Option<WideCollision>, Error> {
    let Some((root, what)) = wide_root(map, bsp)? else { return Ok(None) };
    if root.collision == wgeo::RawRef::NONE {
        if root.path_refs != wgeo::RawRef::NONE {
            return Err(format!("{what}: a path refs block with no collision block").into());
        }
        if root.lit != wgeo::RawRef::NONE {
            return Err(format!("{what}: a lit block with no collision block").into());
        }
        return Ok(None);
    }
    if root.collision.size > MAX_COLLISION_BLOCK {
        return Err(format!("{what}: the collision block's {} bytes exceed the read budget", root.collision.size).into());
    }
    let pointer =
        RawPointer::decode(root.collision.offset).ok_or_else(|| format!("{what}: the collision block has no pointer"))?;
    let block = raw
        .read_raw(pointer, root.collision.size)
        .map_err(|e| format!("{what}: the collision block does not read ({e})"))?;
    let path_refs = match root.path_refs {
        r if r == wgeo::RawRef::NONE => None,
        r => {
            // One `u32` a surface past the count: under the surface limit.
            let budget = 4 + 4 * u64::from(root.limits.surfaces);
            if u64::from(r.size) > budget {
                return Err(format!("{what}: the path refs block's {} bytes exceed the surface limit's {budget}", r.size).into());
            }
            let pointer =
                RawPointer::decode(r.offset).ok_or_else(|| format!("{what}: the path refs block has no pointer"))?;
            let bytes = raw
                .read_raw(pointer, r.size)
                .map_err(|e| format!("{what}: the path refs block does not read ({e})"))?;
            Some(level_geo::paths::decode(&bytes, &root.limits).map_err(|e| format!("{what}: {e}"))?)
        }
    };
    let lit = match root.lit {
        r if r == wgeo::RawRef::NONE => None,
        r => {
            if r.size > MAX_COLLISION_BLOCK {
                return Err(format!("{what}: the lit block's {} bytes exceed the read budget", r.size).into());
            }
            let pointer = RawPointer::decode(r.offset).ok_or_else(|| format!("{what}: the lit block has no pointer"))?;
            let bytes = raw
                .read_raw(pointer, r.size)
                .map_err(|e| format!("{what}: the lit block does not read ({e})"))?;
            Some(level_geo::lit::decode(&bytes, &root.limits).map_err(|e| format!("{what}: {e}"))?)
        }
    };
    Ok(Some(WideCollision { limits: root.limits, block, path_refs, lit }))
}

/// The page a cluster's or instance's render info names: none for page
/// `-1` (unlit), a colour page for palette `-1` (the converted Halo 1
/// pages, docs/games/h1/assets/bitmaps.md).
fn key(info: Option<&LightmapRenderInfo>) -> Option<LightmapKey> {
    let info = info?;
    Some(LightmapKey {
        page: u16::try_from(info.bitmap_index).ok()?,
        palette: u8::try_from(info.palette_index).ok(),
    })
}

/// Loads BSP `index` of the scenario. With `wide` (the structure's
/// [`wide_geometry`]), its clusters' and instanced definitions' sections
/// are the `wgeo` render block's and their `sbsp` geometry blocks are not
/// read; a block whose section count is not the structure's clusters plus
/// definitions, or a section past the tag's limits, is a load error.
pub fn load_world<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    index: usize,
    wide: Option<&LevelGeo>,
) -> Result<LoadedWorld, Error> {
    let bsps = scenario_bsps(map)?;
    let &(bsp_id, lightmap) = bsps.get(index).ok_or("no such BSP")?;
    let shaders = bsp_shaders(map, bsp_id)?;
    let bsp = StructureRender::read(map, bsp_id)?;
    // The record builder tests the first group only. A later group with
    // the same checksum cannot change the lighting implementation.
    let (group, lightmap_error) = match lightmap.map(|id| Lightmap::read(map, id)).transpose() {
        Ok(l) => (l.and_then(|l| l.groups.into_iter().next())
            .filter(|g| g.structure_checksum == bsp.checksum && g.bitmap.is_some()), None),
        Err(e) => (None, Some(e.to_string())),
    };
    let (clusters, instances) = group
        .as_ref()
        .map_or((&[][..], &[][..]), |g| (&g.cluster_render_info[..], &g.instance_render_info[..]));
    let materials = Some(bsp.material_count as usize);
    let what = format!("map {} structure {index}", map.header().name);
    let (cluster_inputs, defs, failed) =
        structure_inputs(bsp.clusters.len(), bsp.instance_definitions.len(), wide, &what, |owner| match owner {
            SectionOwner::Cluster(i) => bsp.clusters[i as usize].geometry.load(raw, materials),
            SectionOwner::InstanceDefinition(i) => bsp.instance_definitions[i as usize].geometry.load(raw, materials),
        })?;
    let mut b = WorldBuilder::new();
    for (ci, input) in cluster_inputs.iter().enumerate() {
        if let Some(input) = input {
            b.add_section(Owner::Cluster(ci as u32), input, &Placement::IDENTITY, key(clusters.get(ci)));
        }
    }
    // An instance's lightmap coordinates are its own, in a bucket of the
    // lightmap group, not the definition's (which every placement shares).
    let buckets = group.as_ref().map(|g| bucket_streams(g, raw)).unwrap_or_default();
    for (ii, inst) in bsp.instances.iter().enumerate() {
        let Some(Some(def)) = usize::try_from(inst.definition).ok().and_then(|i| defs.get(i)) else {
            continue;
        };
        let n = def.positions.len();
        let own = group.as_ref().and_then(|g| instance_run(g, &buckets, ii));
        let with_own;
        let def = match own {
            Some((b, first)) => {
                let lightmap_uvs = bucket_run(&b.lightmap_uvs, first, n);
                let lighting = bucket_run(&b.lighting, first, n);
                with_own = SectionInput {
                    bucket_colors: b.colors.is_some(),
                    baked_colors: match &b.colors {
                        Some(colors) => bucket_run(colors, first, n).unwrap_or_default(),
                        None => def.baked_colors.clone(),
                    },
                    lightmap_uvs: lightmap_uvs.unwrap_or_else(|| def.lightmap_uvs.clone()),
                    lighting: lighting.unwrap_or_else(|| def.lighting.clone()),
                    ..def.clone()
                };
                &with_own
            }
            None => def,
        };
        // Unscaled: the game draws a placement with its rows alone
        // (`0x0004d830` does not apply the scale at `+0`), so the placed
        // copy (bounds, culling, the lights and transparents) is where the
        // D3D path draws it. A placement whose basis is not orthonormal
        // (`is_rigid`) is drawn the same way: the structure draw uploads
        // its rows whatever they hold, and its copy is placed by the same
        // basis.
        let place = Placement {
            scale: 1.0,
            basis: inst.basis,
            position: inst.position,
        };
        b.add_section(Owner::Instance(ii as u32), def, &place, key(instances.get(ii)));
        // What the structure draw uploads for it, from its tag element.
        if let Some(rows) = world::model_rows(&inst.raw) {
            b.place_rows(ii as u32, rows);
        }
    }
    Ok(LoadedWorld {
        bsp: bsp_id,
        checksum: bsp.checksum,
        world: b.finish(),
        shaders,
        lightmap_bitmap: group.as_ref().and_then(|g| g.bitmap),
        lightmap_error,
        per_vertex_placements: bsp.instances.iter().map(|inst| {
            u16::from_le_bytes([inst.raw[0x56], inst.raw[0x57]]) != 0
        }).collect(),
        palettes: group.map(|g| g.palettes).unwrap_or_default(),
        failed_sections: failed,
        cluster_atmospheres: bsp.clusters.iter().map(|c| c.raw.get(CLUSTER_ATMOSPHERE).copied().unwrap_or(0xff)).collect(),
    })
}

/// What a live edit names in BSP `bsp`: a cluster, or an instanced
/// definition, whose every placement takes its section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionOwner {
    Cluster(u32),
    InstanceDefinition(u32),
}

/// The sections `wanted` of BSP tag `bsp`, decoded again from the map as
/// [`load_world`] decodes them, each with the owner its draws carry: a
/// definition once per placement of it (the placement's own
/// lightmap coordinates are the world's to keep,
/// `World::replace_section`). For a live edit's native refresh
/// (docs/apps/studio/realtime-edits.md, "The native refresh"). An owner that
/// does not exist or does not decode is an error: the host reloads the
/// world. With `wide`, the sections are the `wgeo` render block's, as
/// [`load_world`] takes them.
pub fn load_sections<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    bsp: TagId,
    wanted: &[SectionOwner],
    wide: Option<&LevelGeo>,
) -> Result<Vec<(Owner, SectionInput)>, Error> {
    let structure = StructureRender::read(map, bsp)?;
    let materials = Some(structure.material_count as usize);
    let clusters = structure.clusters.len();
    if let Some(geo) = wide {
        let what = format!("map {} BSP {:#010x}", map.header().name, bsp.0);
        check_wide(geo, clusters, structure.instance_definitions.len(), &what)?;
    }
    let mut out = Vec::new();
    for &owner in wanted {
        let (geometry, owners) = match owner {
            SectionOwner::Cluster(i) => {
                let c = structure.clusters.get(i as usize).ok_or("no such cluster")?;
                (&c.geometry, vec![Owner::Cluster(i)])
            }
            SectionOwner::InstanceDefinition(i) => {
                let d = structure.instance_definitions.get(i as usize).ok_or("no such instanced definition")?;
                let placed = structure
                    .instances
                    .iter()
                    .enumerate()
                    .filter(|(_, inst)| usize::try_from(inst.definition).ok() == Some(i as usize))
                    .map(|(ii, _)| Owner::Instance(ii as u32))
                    .collect();
                (&d.geometry, placed)
            }
        };
        let index = match owner { SectionOwner::Cluster(i) | SectionOwner::InstanceDefinition(i) => i };
        let input = match wide {
            Some(geo) => {
                let section = &geo.sections[wide_index(clusters, owner)];
                if is_empty_wide(section) {
                    return Err("the section has no geometry".into());
                }
                map_wide_section(section, index)
            }
            None => {
                let section = geometry.load(raw, materials)?.ok_or("the section has no geometry")?;
                map_section(&section, index)
            }
        };
        let input = input.ok_or("the section's vertices do not decode")?;
        out.extend(owners.into_iter().map(|o| (o, input.clone())));
    }
    Ok(out)
}

/// The `vertices` values the structure draw reads from a bucket stream
/// for an instance whose first vertex is `offset` (`bucket_slice`), where
/// a run that ends before the definition's last vertex reads the next
/// placement's values and then, at the stream's end, nothing: the
/// definition's vertices past the run (`None` when `offset` is `0xffff`
/// or past the stream) are zero. The run holds exactly the vertices the
/// definition's parts index (waterworks instance 1: 44 per placement,
/// the definition 48 vertices, the highest index 43), so nothing drawn
/// reads the padding.
pub fn bucket_run<T: Clone + Default>(stream: &[T], offset: Option<u16>, vertices: usize) -> Option<Vec<T>> {
    let first = usize::from(offset?);
    let run = stream.get(first..)?;
    if run.is_empty() || vertices == 0 {
        return None;
    }
    let mut out = run[..run.len().min(vertices)].to_vec();
    out.resize(vertices, T::default());
    Some(out)
}

/// A P8 lightmap page's indices (one byte per texel) through a palette of
/// `A8R8G8B8` words, to RGBA8. The palette is a lookup, applied before
/// any filtering (docs/formats/tags/lighting.md).
pub fn expand_page(indices: &[u8], palette: &[u32; 256]) -> Vec<u8> {
    indices
        .iter()
        .flat_map(|&i| {
            let c = palette[usize::from(i)];
            [(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]
        })
        .collect()
}

/// The palette `key` names in a group's `palettes`: `None` for a colour
/// page, an error for an index past the block.
pub fn page_palette(palettes: &[[u32; 256]], key: LightmapKey) -> Result<Option<&[u32; 256]>, String> {
    key.palette
        .map(|n| palettes.get(usize::from(n)).ok_or_else(|| "no such lightmap palette".to_owned()))
        .transpose()
}

/// A lightmap page decoded to RGBA8, with its mip chain: a P8 page
/// expanded through `palette`, a colour page (palette `-1`, the converted
/// Halo 1 pages: `R5G6B5`, `A8R8G8B8`, `X8R8G8B8`) decoded direct.
/// `refuse_linear` refuses a linear (unswizzled) page, whose coordinates
/// the game gives in texels.
///
/// # Errors
///
/// A P8 page with no palette, and a colour page with one: the render info
/// and the bitmap disagree.
pub fn decode_lightmap(
    image: &tags::Image,
    palette: Option<&[u32; 256]>,
    files: &mut assets::ResourceFiles,
    refuse_linear: bool,
) -> Result<Image, String> {
    use tags::PixelFormat as F;
    match (image.format, palette) {
        (F::P8, Some(_)) | (F::Rgb565 | F::Argb8888 | F::Xrgb8888, None) => {}
        (F::P8, None) => return Err("lightmap: a P8 page with palette -1".into()),
        (f @ (F::Rgb565 | F::Argb8888 | F::Xrgb8888), Some(_)) => {
            return Err(format!("lightmap: a {f:?} colour page with a palette"));
        }
        (f, _) => return Err(format!("unsupported lightmap format {f:?}")),
    }
    let decoded = assets::decode_image(image, files).map_err(|e| e.to_string())?;
    if refuse_linear && decoded.desc.format.layout() == gfx::format::Layout::Linear {
        return Err("linear lightmap coordinates are in texels".into());
    }
    match palette {
        Some(palette) => expand_levels(decoded.levels, palette),
        None => colour_levels(decoded.levels),
    }
    .ok_or_else(|| "no usable lightmap mip levels".into())
}

/// A colour page's decoded levels (already RGBA8), largest first, as one
/// image with its mip chain.
pub fn colour_levels(levels: Vec<assets::Level>) -> Option<Image> {
    let mut levels: Vec<_> = levels.into_iter().filter(|l| l.face == 0 && l.depth <= 1).collect();
    levels.sort_by_key(|l| l.level);
    Image::from_levels(levels.into_iter().map(|l| (l.width, l.height, l.rgba)).collect())
}

/// A P8 page's decoded levels (the index in every channel) through
/// `palette`, largest first, as one image with its mip chain.
pub fn expand_levels(levels: Vec<assets::Level>, palette: &[u32; 256]) -> Option<Image> {
    let mut levels: Vec<_> = levels.into_iter().filter(|l| l.face == 0 && l.depth <= 1).collect();
    levels.sort_by_key(|l| l.level);
    Image::from_levels(
        levels
            .into_iter()
            .map(|l| {
                // P8 decodes as L8: the index in every channel.
                let indices: Vec<u8> = l.rgba.chunks_exact(4).map(|p| p[0]).collect();
                (l.width, l.height, expand_page(&indices, palette))
            })
            .collect(),
    )
}

/// The first image of a bitmap as RGBA, with its mip chain.
pub fn decode_first<R: Read + Seek>(map: &mut Map<R>, files: &mut assets::ResourceFiles, id: TagId) -> Option<Image> {
    decode_image(map, files, id, 0)
}

/// Image `index` of a bitmap as RGBA, with its mip chain.
pub fn decode_image<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    index: usize,
) -> Option<Image> {
    let image = tags::Image::read(map, id, index).ok()?;
    let d = assets::decode_image(&image, files).ok()?;
    let mut levels: Vec<_> = d.levels.into_iter().filter(|l| l.face == 0 && l.depth <= 1).collect();
    levels.sort_by_key(|l| l.level);
    // The whole decoded chain: the native pass samples with mipmaps, as
    // the D3D path does.
    Image::from_levels(levels.into_iter().map(|l| (l.width, l.height, l.rgba)).collect())
}

/// A shader's template name and its bitmaps in parameter order: `shad +4`
/// the template's datum, `shad +0x20` the compiled postprocess (first
/// element, `0x7c` bytes) whose `+4` block lists the bitmap parameters
/// (`0xc` bytes, datum first; docs/formats/tags/shader-instances.md).
pub fn shader_bitmaps<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Result<(String, Vec<TagId>), Error> {
    let (template, params) = postprocess_block(map, shader, 4, 0xc)?;
    let ids = params
        .chunks_exact(0xc)
        .map(|p| TagId(u32::from_le_bytes(p[..4].try_into().unwrap())))
        .filter(|&id| id != TagId::NULL)
        .collect();
    Ok((template, ids))
}

/// A shader's vector parameters in order: the compiled postprocess's
/// `+0x14` block, four floats each. What each means is the template's:
/// `tex_bump`'s third is its detail map's scale over the base map's.
pub fn shader_vectors<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Result<Vec<[f32; 4]>, Error> {
    let (_, bytes) = postprocess_block(map, shader, 0x14, 0x10)?;
    Ok(bytes
        .chunks_exact(0x10)
        .map(|v| std::array::from_fn(|i| f32::from_le_bytes(v[i * 4..i * 4 + 4].try_into().unwrap())))
        .collect())
}

/// The template's name and the bytes of the block at `at` (elements of
/// `stride` bytes) of `shader`'s compiled postprocess, empty for none.
fn postprocess_block<R: Read + Seek>(map: &mut Map<R>, shader: TagId, at: usize, stride: u32) -> Result<(String, Vec<u8>), Error> {
    let tag = map.tag(shader)?.clone();
    if tag.group != map::FourCC(*b"shad") {
        return Err("not a shader".into());
    }
    let space = tag.location.ok_or("shader has no payload")?.space;
    let bytes = map.read_tag_bytes(shader)?;
    let word = |b: &[u8], o: usize| -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            b.get(o..o + 4).ok_or("short shader record")?.try_into()?,
        ))
    };
    let template = map
        .tag(TagId(word(&bytes, 4)?))
        .ok()
        .and_then(|t| t.name.clone())
        .unwrap_or_default();
    // Converted maps can share either block beyond the shader's own tag
    // payload. Resolve both against the map's metadata address space.
    let block = |record: &[u8], at, stride| -> Result<Option<(u64, u32)>, Error> {
        let count = word(record, at)?;
        if count == 0 {
            return Ok(None);
        }
        let address = word(record, at + 4)?;
        if !address.is_multiple_of(4) || count > tags::shader::MAX_BLOCK_ELEMENTS {
            return Err("invalid compiled shader block".into());
        }
        let size = count
            .checked_mul(stride)
            .ok_or("compiled shader block overflow")?;
        Ok(Some((space.translate(address, size)?, size)))
    };
    let (offset, _) = block(&bytes, 0x20, 0x7c)?.ok_or("no compiled postprocess")?;
    let post = map.read_file_range(offset, 0x7c)?;
    let data = match block(&post, at, stride)? {
        Some((offset, size)) => map.read_file_range(offset, u64::from(size))?,
        None => Vec::new(),
    };
    Ok((template, data))
}

/// Whether a bitmap's tag name reads as a base (diffuse) map: not a
/// default, detail, bump, reflection, change-colour, self-illumination,
/// specular or mask map. A name rule, stage 1's stand-in until each
/// template's own program draws its material (docs/engine/native-render/world/native-world.md,
/// "Match the look").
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

/// A material's base map: the first bitmap of its shader whose name reads
/// as one ([`is_base_map_name`]).
pub fn base_map<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Option<TagId> {
    let (_, bitmaps) = shader_bitmaps(map, shader).ok()?;
    bitmaps
        .into_iter()
        .find(|&b| map.tag(b).ok().and_then(|t| t.name.clone()).is_some_and(|n| is_base_map_name(&n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The atmosphere block's count is the scenario's `+0x340` word (a
    /// game's level fog is chosen by it: `h3_render::world::LevelFog`).
    #[test]
    fn the_atmosphere_count_is_the_scenario_s_0x340_word() {
        let mut root = vec![0u8; SCENARIO_ATMOSPHERE + 4];
        assert_eq!(atmosphere_count(&root), 0);
        root[SCENARIO_ATMOSPHERE..].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(atmosphere_count(&root), 1);
    }

    #[test]
    fn the_ocean_shader_is_the_first_water_definitions() {
        const AT: u32 = 0x1000;
        let mut bytes = vec![0u8; 0x240];
        let put = |b: &mut Vec<u8>, o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        assert_eq!(ocean_shader_of(&TagView::new(&bytes, AT)).unwrap(), OceanShader::NoWater, "no definitions");
        put(&mut bytes, 0x214, u32::MAX);
        assert_eq!(ocean_shader_of(&TagView::new(&bytes, AT)).unwrap(), OceanShader::NoWater, "a negative count");
        put(&mut bytes, 0x214, 2);
        put(&mut bytes, 0x218, AT + 0x220);
        put(&mut bytes, 0x224, 0xe1a0_0042);
        put(&mut bytes, 0x22c, 0x0bad_0001);
        assert_eq!(ocean_shader_of(&TagView::new(&bytes, AT)).unwrap(), OceanShader::Shader(TagId(0xe1a0_0042)));
        put(&mut bytes, 0x224, u32::MAX);
        let none = ocean_shader_of(&TagView::new(&bytes, AT)).unwrap();
        assert_eq!(none, OceanShader::NoShader, "a null shader");
        assert!(none.found() && !OceanShader::NoWater.found(), "a definition is found whatever its shader");
        put(&mut bytes, 0x218, AT + 0x23c);
        assert!(ocean_shader_of(&TagView::new(&bytes, AT)).is_err(), "past the payload");
    }

    /// A BSP at `0x1000` whose one water definition (at `+0x240`) names a
    /// raw block of a 0x44-byte section: `indices`, one stream descriptor
    /// (type 2, stride 4, starting `start` bytes into its data) and
    /// `vertices` four-byte vertices.
    fn water_bsp(indices: &[u16], start: u32, vertices: usize) -> (Vec<u8>, Vec<u8>) {
        const AT: u32 = 0x1000;
        let put = |b: &mut [u8], o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        let mut section = vec![0u8; 0x44];
        put(&mut section, 0x20, indices.len() as u32);
        put(&mut section, 0x38, 1);
        let mut descriptor = vec![0u8; 0x20];
        (descriptor[0], descriptor[1]) = (2, 4);
        put(&mut descriptor, 8, start);
        let data: Vec<u8> = (0..start as usize + 4 * vertices).map(|i| i as u8).collect();
        let index_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let mut area = Vec::new();
        let mut table = Vec::new();
        for (kind, field, secondary, bytes) in [(0u8, 0x20u16, 2u16, &index_bytes), (0, 0x38, 0x20, &descriptor), (2, 0x38, 0, &data)] {
            area.extend(b"crsr");
            let mut entry = [0u8; 16];
            (entry[0], entry[1]) = (kind, 2);
            entry[2..4].copy_from_slice(&field.to_le_bytes());
            entry[4..6].copy_from_slice(&field.to_le_bytes());
            entry[6..8].copy_from_slice(&secondary.to_le_bytes());
            put(&mut entry, 8, bytes.len() as u32);
            put(&mut entry, 12, area.len() as u32);
            area.extend(bytes);
            table.extend(entry);
        }
        let mut block = b"hklb".to_vec();
        block.extend((area.len() as u32).to_le_bytes());
        block.extend(&section);
        block.extend(&area);
        block.extend(b"fklb");
        let mut bsp = vec![0u8; 0x280];
        put(&mut bsp, 0x214, 1);
        put(&mut bsp, 0x218, AT + 0x240);
        let info = 0x240 + 0x10;
        put(&mut bsp, info, 0x4000);
        put(&mut bsp, info + 4, block.len() as u32);
        put(&mut bsp, info + 8, 0x44);
        put(&mut bsp, info + 0xc, area.len() as u32);
        put(&mut bsp, info + 0x10, 3);
        let table_at = AT + bsp.len() as u32;
        put(&mut bsp, info + 0x14, table_at);
        put(&mut bsp, info + 0x18, 0xe100_0004);
        bsp[info + 0x1c..info + 0x1e].copy_from_slice(&(-8i16).to_le_bytes());
        bsp[info + 0x1f] = 1;
        put(&mut bsp, info + 0x20, u32::MAX);
        bsp.extend(table);
        (bsp, block)
    }

    struct Block(Vec<u8>);
    impl RawSource for Block {
        fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
            assert_eq!((pointer.offset, size as usize), (0x4000, self.0.len()));
            Ok(self.0.clone())
        }
    }

    /// The ocean draws its section's index block as quads over the first
    /// stream, from the byte its descriptor's `+8` names: what the guest's
    /// `[geometry + 0x20]`, `[geometry + 0x24]` and `[geometry + 0x3c]`
    /// hold once the block is loaded.
    #[test]
    fn the_ocean_geometry_is_its_sections_quads_and_first_stream() {
        let (bsp, block) = water_bsp(&[0, 1, 3, 2, 2, 3, 5, 4], 8, 6);
        let g = ocean_geometry_of(&TagView::new(&bsp, 0x1000), &mut Block(block)).unwrap().unwrap();
        assert_eq!(g.quads, [[0, 1, 3, 2], [2, 3, 5, 4]]);
        assert_eq!((g.kind, g.stride), (2, 4));
        assert_eq!(g.vertices, (8..32).collect::<Vec<u8>>());
    }

    #[test]
    fn ocean_geometry_that_is_not_whole_quads_or_past_its_stream_is_refused() {
        let (bsp, block) = water_bsp(&[0, 1, 2, 3, 4, 5], 0, 6);
        let e = ocean_geometry_of(&TagView::new(&bsp, 0x1000), &mut Block(block)).unwrap_err();
        assert!(e.to_string().contains("not whole quads"), "{e}");
        let (bsp, block) = water_bsp(&[0, 1, 2, 6], 0, 6);
        let e = ocean_geometry_of(&TagView::new(&bsp, 0x1000), &mut Block(block)).unwrap_err();
        assert!(e.to_string().contains("past their stream"), "{e}");
        let mut bsp = vec![0u8; 0x240];
        bsp[0x218..0x21c].copy_from_slice(&0x1100u32.to_le_bytes());
        assert_eq!(ocean_geometry_of(&TagView::new(&bsp, 0x1000), &mut Block(Vec::new())).unwrap(), None, "no water");
    }

    /// A P8 page's levels go through the palette, largest first; a
    /// cube face past the first and a level that is not half the last
    /// are left out.
    #[test]
    fn a_p8_pages_levels_expand_through_the_palette() {
        let mut palette = [0u32; 256];
        palette[1] = 0x8010_2030;
        palette[2] = 0xff40_5060;
        let level = |level: u32, size: u32, index: u8, face: u32| assets::Level {
            face,
            level,
            width: size,
            height: size,
            depth: 1,
            rgba: [index, index, index, 255].repeat((size * size) as usize),
        };
        let image = expand_levels(vec![level(1, 1, 2, 0), level(0, 2, 1, 0), level(0, 2, 2, 1)], &palette).unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.rgba, [0x10, 0x20, 0x30, 0x80].repeat(4));
        assert_eq!(image.mips, vec![vec![0x40, 0x50, 0x60, 0xff]]);
        assert!(expand_levels(vec![level(0, 2, 1, 1)], &palette).is_none(), "no first face");
    }

    #[test]
    fn baked_color_streams_preserve_channels_and_the_placement_offset() {
        let packed = baked_colors(0x2e, 4, &[1, 3, 5, 7, 19, 23, 29, 31]).unwrap();
        assert_eq!(bucket_slice(&packed, Some(1), 1), Some(&[[29, 23, 19, 31]][..]));
        let rgb = baked_colors(0x2f, 3, &[29, 23, 19]).unwrap();
        assert_eq!(rgb, [[29, 23, 19, 255]]);
        assert!(baked_colors(0x2f, 4, &[0; 4]).is_none());
        assert!(baked_colors(0x2e, 4, &[0; 3]).is_none());
    }

    #[test]
    fn an_instance_takes_its_run_of_the_bucket() {
        let uvs: Vec<[f32; 2]> = (0..6).map(|i| [i as f32, 0.0]).collect();
        assert_eq!(bucket_slice(&uvs, Some(2), 3), Some(&uvs[2..5]));
        assert_eq!(bucket_slice(&uvs, Some(4), 3), None, "past the bucket");
        assert_eq!(bucket_slice(&uvs, None, 3), None, "0xffff: no lightmap vertices");
        assert_eq!(bucket_slice::<[f32; 2]>(&[], Some(0), 0), None, "nothing to take");
    }

    /// Waterworks instance 1 (`vertex-lit`): bucket 4 holds 88 vertices,
    /// the placements start at 0 and 44, the definition has 48 vertices
    /// and its parts index at most 43: the last placement's run is short
    /// of the definition and the rest is padding.
    #[test]
    fn a_run_short_of_its_definition_is_padded_with_zeros() {
        let stream: Vec<[f32; 3]> = (0..88).map(|i| [i as f32, 0.0, 0.0]).collect();
        let first = bucket_run(&stream, Some(0), 48).unwrap();
        assert_eq!((first.len(), first[43][0], first[47][0]), (48, 43.0, 47.0), "the next placement's values follow");
        let last = bucket_run(&stream, Some(44), 48).unwrap();
        assert_eq!((last.len(), last[43][0], last[44], last[47]), (48, 87.0, [0.0; 3], [0.0; 3]));
        assert_eq!(bucket_run(&stream, Some(88), 48), None, "past the bucket");
        assert_eq!(bucket_run(&stream, None, 48), None, "0xffff: no lightmap vertices");
    }

    #[test]
    fn base_map_names() {
        assert!(is_base_map_name("scenarios\\bitmaps\\oldmombasa\\walls\\concrete_wall"));
        for other in [
            "shaders\\default_bitmaps\\bitmaps\\gray_50_percent",
            "scenarios\\bitmaps\\x\\concrete_wall_bump",
            "scenarios\\bitmaps\\x\\detail_maps\\grit",
            "scenarios\\bitmaps\\x\\light_illum",
            "scenarios\\bitmaps\\x\\metal_cc",
        ] {
            assert!(!is_base_map_name(other), "{other}");
        }
    }

    /// A 2x2 linear page of `format` at offset 0 of the shared resource
    /// file, 128 bytes (pitch 64).
    fn page_image(format: tags::PixelFormat) -> tags::Image {
        use tags::wire::{BinaryRecord, Flags16};
        let mut wire = tags::records::BitmapImage::decode(&[0u8; tags::records::BitmapImage::SIZE]).unwrap();
        wire.flags = Flags16(0x10);
        let lod = tags::ResourceRange { pointer: map::RawPointer { file: map::ResourceFile::Shared, offset: 0 }, size: 128 };
        tags::Image {
            format,
            kind: tags::TextureKind::D2,
            dimensions: [2, 2, 1],
            mip_count: 0,
            lods: [Some(lod), None, None],
            low_detail: None,
            wire,
        }
    }

    /// A converted Halo 1 page (`R5G6B5`, render info palette -1) decodes
    /// direct, its colour as the format holds it.
    #[test]
    fn a_colour_page_decodes_without_a_palette() {
        // Red, green, blue, white: 0xf800, 0x07e0, 0x001f, 0xffff.
        let row = [0x00, 0xf8, 0xe0, 0x07];
        let mut bytes = row.to_vec();
        bytes.resize(64, 0);
        bytes.extend([0x1f, 0x00, 0xff, 0xff]);
        bytes.resize(128, 0);
        let path = std::env::temp_dir().join(format!("native-render-colour-page-{}.bin", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let mut files = assets::ResourceFiles::new();
        files.set(map::ResourceFile::Shared, assets::Region { path: path.clone(), base: 0, length: 128 }).unwrap();
        let page = decode_lightmap(&page_image(tags::PixelFormat::Rgb565), None, &mut files, false);
        std::fs::remove_file(path).unwrap();
        let page = page.unwrap();
        assert_eq!((page.width, page.height), (2, 2));
        assert_eq!(page.rgba, [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]].concat());
    }

    #[test]
    fn a_p8_page_without_a_palette_is_refused() {
        let page = decode_lightmap(&page_image(tags::PixelFormat::P8), None, &mut assets::ResourceFiles::new(), false);
        assert_eq!(page.unwrap_err(), "lightmap: a P8 page with palette -1");
    }

    #[test]
    fn a_colour_page_with_a_palette_is_refused() {
        let page = decode_lightmap(&page_image(tags::PixelFormat::Rgb565), Some(&[0; 256]), &mut assets::ResourceFiles::new(), false);
        assert_eq!(page.unwrap_err(), "lightmap: a Rgb565 colour page with a palette");
    }

    #[test]
    fn a_key_finds_its_palette() {
        let palettes = [[1u32; 256], [2; 256]];
        let key = |palette| LightmapKey { page: 0, palette };
        assert_eq!(page_palette(&palettes, key(None)), Ok(None));
        assert_eq!(page_palette(&palettes, key(Some(1))), Ok(Some(&[2; 256])));
        assert!(page_palette(&palettes, key(Some(2))).is_err());
    }

    #[test]
    fn a_page_expands_through_its_palette() {
        let mut palette = [0u32; 256];
        palette[0] = 0xff10_2030;
        palette[7] = 0x80ff_0001;
        assert_eq!(expand_page(&[7, 0], &palette), vec![0xff, 0, 1, 0x80, 0x10, 0x20, 0x30, 0xff]);
    }

    #[test]
    fn render_info_without_a_page_is_unlit_and_without_a_palette_is_colour() {
        let info = |bitmap_index, palette_index| LightmapRenderInfo {
            bitmap_index,
            palette_index,
            unknown_3: 0,
        };
        assert_eq!(key(Some(&info(3, 2))), Some(LightmapKey { page: 3, palette: Some(2) }));
        assert_eq!(key(Some(&info(-1, 2))), None);
        // Palette -1 is a colour page (the converted Halo 1 pages).
        assert_eq!(key(Some(&info(3, -1))), Some(LightmapKey { page: 3, palette: None }));
        assert_eq!(key(None), None);
    }

    #[test]
    fn the_lighting_vector_is_read_as_the_vertex_program_reads_it() {
        // Zero is zero to the hardware, not the midpoint decode's half step.
        assert_eq!(program_lighting_vector(0), [0.0; 3]);
        assert_ne!(tags::lighting::unpack_lighting_vector(0), [0.0; 3]);
        // The largest fields are one; the smallest clamp to -1.
        let max = 1023 | 1023 << 11 | 511 << 22;
        let min = 1024 | 1024 << 11 | 512 << 22;
        assert_eq!(program_lighting_vector(max), [1.0; 3]);
        assert_eq!(program_lighting_vector(min), [-1.0; 3]);
        // x 10, y -3, z 100: over 1023, 1023 and 511 (NORMPACKED3).
        let w = 10 | (0x7ff - 2) << 11 | 100 << 22;
        assert_eq!(program_lighting_vector(w), [10.0 / 1023.0, -3.0 / 1023.0, 100.0 / 511.0]);
    }

    /// The world vertex's packed words (`world::pack_normpacked3`, what
    /// the material programs decode `v2..v5` from): a value decoded from a
    /// `NORMPACKED3` word packs back to it, but the smallest fields, which
    /// come back as the next ones up and decode to -1 as they do.
    #[test]
    fn a_decoded_frame_packs_back_to_its_word() {
        use crate::world::pack_normpacked3;
        use tags::geometry::unpack_normpacked3;
        for x in [-1023i32, -511, -1, 0, 1, 2, 500, 1023] {
            for z in [-511i32, -3, 0, 7, 511] {
                let word = (x as u32 & 0x7ff) | ((-x) as u32 & 0x7ff) << 11 | (z as u32 & 0x3ff) << 22;
                assert_eq!(pack_normpacked3(unpack_normpacked3(word)), word, "x {x} z {z}");
            }
        }
        let min = 0x400 | 0x400 << 11 | 0x200 << 22;
        let packed = pack_normpacked3(unpack_normpacked3(min));
        assert_eq!(packed, 0x401 | 0x401 << 11 | 0x201 << 22);
        assert_eq!(unpack_normpacked3(packed), [-1.0; 3]);
    }
}

#[cfg(test)]
mod wide_tests {
    use super::*;
    use level_geo::GeoLimits;
    use crate::world::light_parts::SourceSection;
    use level_geo::render::{WidePart, WideStream};
    use tags::geometry::{BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind, decode_section};
    use tags::geometry_write::{ResourceData, SectionData, encode_section};
    use tags::structure::STRUCTURE_SECTION;

    fn b16(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn b32(v: impl IntoIterator<Item = u32>) -> Vec<u8> {
        v.into_iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    /// A structure part element: kind 2, `flags`, material 7.
    fn part(flags: u16, first: u16, count: u16, first_subpart: u16) -> Vec<u8> {
        let mut p = vec![0u8; 0x48];
        p[0..2].copy_from_slice(&2u16.to_le_bytes());
        p[2..4].copy_from_slice(&flags.to_le_bytes());
        p[4..6].copy_from_slice(&7u16.to_le_bytes());
        p[6..8].copy_from_slice(&first.to_le_bytes());
        p[8..10].copy_from_slice(&count.to_le_bytes());
        p[0xa..0xc].copy_from_slice(&first_subpart.to_le_bytes());
        p[0xc..0xe].copy_from_slice(&1u16.to_le_bytes());
        p
    }

    fn resource(kind: ResourceKind, field: u16, secondary: u16, bytes: Vec<u8>) -> ResourceData {
        ResourceData { kind, unknown_1: 2, field, secondary, declared_size: bytes.len() as u32, bytes: Some(bytes) }
    }

    /// An invented structure section of four vertices: a list part of two
    /// triangles and a strip part, with positions, texture coordinates, a
    /// tangent frame, lighting vectors (stream `30`) and baked colours.
    fn retail_section() -> Section {
        let positions = b32([0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 2.0, 2.0, 0.0].map(f32::to_bits));
        let uvs = b32([0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0].map(f32::to_bits));
        let frame = b32((0..12).map(|i| 0x0040_0100 + i));
        let lighting = b32((0..4).map(|i| 0x1234_5678 + i));
        let colors = (0..16).map(|i| i as u8 * 9).collect();
        let mut descriptors = vec![0u8; 0xa0];
        for (slot, (type_id, stride)) in [(0x01, 12), (0x18, 8), (0x1b, 12), (0x30, 4), (0x2e, 4)].into_iter().enumerate() {
            descriptors[slot * 0x20..slot * 0x20 + 2].copy_from_slice(&[type_id, stride]);
        }
        let data = SectionData::new(
            vec![0; STRUCTURE_SECTION.section_size as usize],
            vec![
                resource(ResourceKind::Block, 0, 0x48, [part(0xb, 0, 6, 0), part(0, 6, 4, 1)].concat()),
                resource(ResourceKind::Block, 8, 8, b16(&[0, 6, 0xffff, 0, 6, 4, 0xffff, 1])),
                resource(ResourceKind::Block, 0x20, 2, b16(&[0, 1, 2, 1, 3, 2, 0, 1, 2, 3])),
                resource(ResourceKind::Block, 0x38, 0x20, descriptors),
                resource(ResourceKind::VertexBuffer, 0x38, 0, positions),
                resource(ResourceKind::VertexBuffer, 0x38, 1, uvs),
                resource(ResourceKind::VertexBuffer, 0x38, 2, frame),
                resource(ResourceKind::VertexBuffer, 0x38, 3, lighting),
                resource(ResourceKind::VertexBuffer, 0x38, 4, colors),
            ],
        );
        let e = encode_section(&STRUCTURE_SECTION, &data).unwrap();
        let table: Vec<u8> = e.resources.iter().flat_map(BlockResource::encode).collect();
        let view = TagView::new(&table, 0x1000);
        let mut record = vec![0u8; GeometryBlockInfo::SIZE];
        let mut put = |at: usize, v: u32| record[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x4000);
        put(4, e.block.len() as u32);
        put(8, e.section_size);
        put(0xc, e.resource_size);
        put(0x10, e.resources.len() as u32);
        put(0x14, 0x1000);
        put(0x18, 0xe100_0004);
        put(0x20, u32::MAX);
        let info = GeometryBlockInfo::decode(&view, &record, 0).unwrap();
        let block = LoadedBlock::parse(&info, e.block.clone()).unwrap();
        decode_section(block, &STRUCTURE_SECTION, None).unwrap()
    }

    #[test]
    fn a_retail_section_builds_the_same_input_widened() {
        let retail = retail_section();
        let wide = WideSection::from_retail(&retail);
        let (a, b) = (section_input(&retail).unwrap(), section_input_wide(&wide).unwrap());
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        // Every stream the input reads is there, so the comparison covers them.
        assert_eq!(a.positions.len(), 4);
        assert_eq!((a.uvs.len(), a.normals.len(), a.lighting.len(), a.baked_colors.len()), (4, 4, 4, 4));
        assert_eq!(a.lighting, lighting_vectors(&retail));
        assert_eq!(a.parts[0].triangles, [[0, 1, 2], [1, 3, 2]]);
        assert_eq!(a.parts[1].triangles, [[0, 1, 2], [1, 3, 2]]);
        let (a, b) = (map_section(&retail, 5).unwrap(), SourceSection::from_wide(5, &wide));
        assert_eq!(format!("{:?}", a.source.unwrap()), format!("{b:?}"));
    }

    #[test]
    fn a_section_past_16_bit_counts_builds_every_triangle() {
        const VERTICES: u32 = 70_000;
        let list: Vec<u32> = (0..23_000 * 3).collect();
        let strip = [69_996, 69_997, 69_998, 69_999];
        let wide_part = |flags: u16, first: usize, count: usize| WidePart {
            kind: 2,
            flags,
            material: 1,
            first_index: first as u32,
            index_count: count as u32,
            first_subpart: 0,
            subpart_count: 0,
            raw: Vec::new(),
        };
        let wide = WideSection {
            vertex_count: VERTICES,
            streams: vec![WideStream {
                slot: 0,
                kind: VertexKind::Position,
                type_id: 0x01,
                stride: 12,
                data: (0..VERTICES).flat_map(|i| [i as f32, (i % 2) as f32, (i % 3) as f32]).flat_map(f32::to_le_bytes).collect(),
            }],
            indices: [&list[..], &strip[..]].concat(),
            parts: vec![wide_part(0x8, 0, list.len()), wide_part(0, list.len(), strip.len())],
            subparts: Vec::new(),
            opaque_vertices: 0,
        };
        let mut input = section_input_wide(&wide).expect("a wide section builds");
        assert_eq!(input.positions.len(), VERTICES as usize);
        assert_eq!(input.parts[0].triangles.len(), 23_000);
        assert_eq!(input.parts[0].triangles.last(), Some(&[68_997, 68_998, 68_999]));
        assert_eq!(input.parts[1].triangles, [[69_996, 69_997, 69_998], [69_997, 69_999, 69_998]]);
        input.source = Some(SourceSection::from_wide(0, &wide));

        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &input, &Placement::IDENTITY, None);
        let world = b.finish();
        assert_eq!(world.stats.dropped_triangles, 0);
        let drawn: u32 = world.draws.iter().map(|d| d.index_count).sum();
        assert_eq!(drawn, 3 * 23_002, "every triangle is drawn");
        assert!(world.indices.iter().any(|&i| i > 0xffff));
        assert!(world.light_parts.contains_key(&(Owner::Cluster(0), 1)));

        // A part whose range is past the indices does not build.
        let mut short = wide.clone();
        short.parts[1].index_count = 5;
        assert!(section_input_wide(&short).is_none());
    }

    fn no_geometry() -> WideSection {
        WideSection::none()
    }

    /// A structure of two clusters, the second with no geometry, and one
    /// instanced definition: `load_world`'s section path builds from a
    /// `wgeo` render block what it builds from the `sbsp`'s blocks, and
    /// reads no `sbsp` block doing it.
    #[test]
    fn a_wgeo_structure_builds_what_its_retail_sections_build() {
        let retail = |owner: SectionOwner| -> tags::Result<Option<Section>> {
            Ok((owner != SectionOwner::Cluster(1)).then(retail_section))
        };
        let a = structure_inputs(2, 1, None, &"retail", retail).unwrap();
        let wide = WideSection::from_retail(&retail_section());
        let geo = LevelGeo { limits: GeoLimits::RETAIL, sections: vec![wide.clone(), no_geometry(), wide] };
        let unread = |_: SectionOwner| -> tags::Result<Option<Section>> { panic!("the wide path reads an sbsp geometry block") };
        let b = structure_inputs(2, 1, Some(&geo), &"wide", unread).unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        assert!(a.0[0].is_some() && a.0[1].is_none() && a.1[0].is_some());
        assert_eq!((a.2, b.2), (0, 0));
        // The definition's section is the block's third: it carries its own index.
        let source = |s: &Option<SectionInput>| format!("{:?}", s.as_ref().unwrap().source);
        assert_eq!(source(&b.1[0]), format!("{:?}", Some(SourceSection::from_wide(0, &geo.sections[2]))));
    }

    #[test]
    fn a_wgeo_block_of_another_count_or_past_its_limits_is_a_load_error() {
        let wide = WideSection::from_retail(&retail_section());
        let unread = |_: SectionOwner| -> tags::Result<Option<Section>> { Ok(None) };
        let geo = LevelGeo { limits: GeoLimits::RETAIL, sections: vec![wide.clone(), wide.clone()] };
        let e = structure_inputs(2, 1, Some(&geo), &"map test structure 0", unread).unwrap_err();
        assert_eq!(
            e.to_string(),
            "map test structure 0: the wgeo render block holds 2 sections, the structure has 3 (2 clusters, 1 instanced definitions)"
        );
        // Retail's limits, and a section of 70,000 vertices.
        let mut big = wide.clone();
        big.vertex_count = 70_000;
        let geo = LevelGeo { limits: GeoLimits::RETAIL, sections: vec![wide, big] };
        let e = structure_inputs(1, 1, Some(&geo), &"map test structure 0", unread).unwrap_err();
        assert!(e.to_string().starts_with("map test structure 0: a wgeo section is past the tag's limits ("), "{e}");
    }
}
