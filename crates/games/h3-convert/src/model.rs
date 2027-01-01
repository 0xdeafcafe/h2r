//! A Halo 3 render model (`mode`) as a Halo 2 `mode` (docs/games/h3/objects.md,
//! "Render models").
//!
//! [`read`] decodes the model's nodes, regions, markers, materials and
//! meshes (the `render_geometry` resource at `mode +0xe0`, or matching
//! buffer bytes from the disc index for a vacant slot). [`to_halo1`] lays them out as the Halo 1 model the Halo 2
//! writer takes ([`h1_assets::models::mode::convert_model`], the writer the
//! Halo 1 import uses), and [`convert`] writes the tag:
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | node: name, parent, first child, next sibling, default translation and rotation, distance from parent | node, the inverse of its model-space pose computed afresh |
//! | region permutation: `mesh_index`, `mesh_count` meshes | one section (all six detail levels); a permutation past one section's 65,535 vertices or indices continues in extra regions `<region>_<permutation>_<k>` |
//! | mesh part: material, triangles (list or strip, decoded by [`crate::geometry`]) | a part of the section with its own vertices, every vertex bound to the mesh's rigid node, or a skinned vertex to its up to four nodes and weights ([`to_halo1_skinned`]) |
//! | marker group and markers | marker group and markers |
//! | material: `render_method` | material: `Ref(<prefix><render method path>@none.rmsh)`, the stored Halo 3 shader, where a native family draws the method (`crate::shader::family_of`); else `Ref(<prefix><render method path>.shad)`, the placeholder |
//!
//! Triangles are put in Halo 2's winding as the structure's are: counter-
//! clockwise about their first vertex's normal, decided once for the whole
//! model by majority ([`wind`]). A model whose meshes name more than one
//! compression record per mesh, a part naming a material the model lacks
//! (a part of material -1 draws nothing and is left out),
//! and a skinned vertex naming a node the model lacks are errors. Actor attachments
//! become a model variant region. Other instance placements and each
//! mesh's PRT stream (checked by
//! [`geometry::decode_mesh`], not carried) are named losses; a mesh's
//! vertex colour is carried as its sections' colour stream
//! ([`stream_colour`]; docs/games/h3/objects.md, "Render models").

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_assets::models::h1 as h1m;
use h1_assets::models::mode::{ExtraInfluences, ModelOptions, VertexColour, convert_model_coloured};
use h3_map::resource::MapSet;
use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId as H3Id};
use map::build::{Block, FixupKind};
use map::{FourCC, TagId};
use tags::defs::{self, Defs, Val};
use tags::repo::TagKey;

use crate::geometry::{self, Compression, MeshDef};
use crate::structure::{NO_RENDER_METHOD, SHADER, block, floats, int, key, resource_of};
use crate::{Error, Result, invalid};

/// `mode` vertex type: rigid (one node per mesh).
pub const VERTEX_RIGID: i64 = 1;
/// `mode` vertex type: world (uncompressed, no node).
pub const VERTEX_WORLD: i64 = 0;
/// `mode` vertex type: skinned (up to four nodes per vertex,
/// [`geometry::DECL_SKINNED`]).
pub const VERTEX_SKINNED: i64 = 2;

/// Most vertices and most indices one Halo 2 section holds (`u16`).
pub const SECTION_LIMIT: usize = 0xffff;
/// Most bones one section's vertices may follow: the matrices a draw has
/// room for (`scene_extract`'s `MAX_PALETTE`). A section past it is not
/// drawn, and a Halo 3 face alone has more.
pub const SECTION_BONES: usize = 40;
/// Between a region's name and a number: the region that holds what did not
/// fit that region's first section, with the same permutations.
const CONTINUES: char = '~';

/// The region `name` continues, or `name`.
pub fn continued(name: &str) -> &str {
    name.split_once(CONTINUES).map_or(name, |(region, _)| region)
}

/// A node of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub parent: i16,
    pub first_child: i16,
    pub next_sibling: i16,
    pub translation: [f32; 3],
    /// `i, j, k, w`.
    pub rotation: [f32; 4],
    pub distance_from_parent: f32,
}

/// A permutation: the meshes it draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Permutation {
    pub name: String,
    /// First mesh, -1 none.
    pub mesh: i16,
    /// Meshes from `mesh` on.
    pub count: i16,
}

/// A region and its permutations.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    pub permutations: Vec<Permutation>,
}

/// One marker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    pub region: i8,
    pub permutation: i8,
    pub node: i8,
    /// Marker scale before composing a static sky attachment (zero means unit).
    pub scale: f32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

/// A marker group.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerGroup {
    pub name: String,
    pub markers: Vec<Marker>,
}

/// A material: its shader key (a stored Halo 3 shader's, group `rmsh`, for
/// a render method a native family draws; else the placeholder's, group
/// `shad`) and the render method's group.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub key: TagKey,
    pub group: FourCc,
}

/// A mesh decoded, with the node its vertices follow.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelMesh {
    pub mesh: geometry::Mesh,
    /// The rigid node (a world mesh's is 0, a skinned mesh's -1: each
    /// vertex names its own).
    pub node: i16,
}

/// What [`read`] takes of a Halo 3 render model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderModel {
    /// The tag's path.
    pub path: String,
    pub nodes: Vec<Node>,
    pub regions: Vec<Region>,
    pub markers: Vec<MarkerGroup>,
    pub materials: Vec<Material>,
    pub meshes: Vec<ModelMesh>,
    /// What the conversion leaves out, each named.
    pub losses: Vec<String>,
}

fn sid<R: Read + Seek>(m: &H3Map<R>, s: &Struct, name: &str) -> Result<String> {
    let id = int(s, name)? as u32;
    if id == 0 {
        return Ok(String::new());
    }
    m.string_id(id)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("{} {name}: string id {id:#x} not in the map's table", s.def.name)))
}

pub(crate) mod instances;
mod sky_attachment;
pub(crate) use sky_attachment::attach_sky_child;

/// The material of an element that names no render method: the placeholder a
/// structure's takes, so the rest of the model still draws.
fn unnamed_material(prefix: &str) -> Material {
    Material { key: key(prefix, SHADER, NO_RENDER_METHOD), group: FourCc(u32::from_be_bytes(*b"rmsh")) }
}

/// Why a model has no geometry to read: its page is stripped here and no map
/// of the disc holds it.
pub(crate) const BLANK: &str = "no exact disc index match";

fn indexed_buffers(
    path: &str,
    index: usize,
    rows: &[(String, h3_map::resource::ResourceData)],
    local: Option<&h3_map::resource::ResourceData>,
    losses: &mut Vec<String>,
) -> Result<geometry::Buffers> {
    let Some((first, rest)) = rows.split_first() else {
        return Err(invalid(format!("{path}: empty render geometry resource {index}, {BLANK}")));
    };
    let agrees = |data: &h3_map::resource::ResourceData| {
        data.root == first.1.root && data.definition == first.1.definition && data.fixups == first.1.fixups
    };
    if local.is_some_and(|r| !agrees(r)) {
        return Err(invalid(format!("{path}: geometry resource {index} definition disagrees with {}", first.0)));
    }
    let hash = |(origin, data): &(String, h3_map::resource::ResourceData)| {
        geometry::buffer_hash(data).map_err(|e| invalid(format!("{path}: {origin}: {e}")))
    };
    let digest = hash(first)?;
    for other in rest {
        if !agrees(&other.1) || hash(other)? != digest {
            return Err(invalid(format!(
                "{path}: ambiguous geometry for empty resource {index}: {} and {} disagree",
                first.0, other.0
            )));
        }
    }
    // Decode one copy only after all matching sources agree.
    let buffers = geometry::read_buffers(&first.1)?;
    let sources = rows.iter().map(|(origin, _)| origin.as_str()).collect::<Vec<_>>().join(", ");
    losses.push(format!("empty render geometry resource {index}: exact disc buffers from {sources} (SHA-256 {digest})"));
    Ok(buffers)
}

/// The buffers of render model `id` (`tag`, at `path`): the map's own, or the
/// same model's on another map where this one's page is stripped, which
/// `losses` then names.
pub(crate) fn buffers_of<R: Read + Seek>(
    set: &mut MapSet<R>, id: H3Id, tag: &h3_map::tag::Tag, path: &str, losses: &mut Vec<String>,
) -> Result<geometry::Buffers> {
    let zone = set.main.zone()?;
    let datum = int(&tag.root, "zone_asset_datum")? as u32;
    let index = (datum & 0xffff) as usize;
    if datum != u32::MAX && zone.resources.get(index).is_some_and(h3_map::resource::ResourceEntry::is_vacant)
        && let Some(resources) = &set.resources
    {
        // A vacant slot has no definition to corroborate a zero checksum.
        // Stripped segments below retain that independent check.
        if int(&tag.root, "import_info_checksum")? == 0 {
            return Err(invalid(format!("{path}: vacant geometry resource {index} without an import checksum")));
        }
        let rows = resources.model_geometry(path, tag)?;
        indexed_buffers(path, index, &rows, None, losses)
    } else {
        let geo = resource_of(&zone, id, datum, "render model geometry")?;
        let play = set.main.play()?;
        let data = set.read_resource(&zone, &play, geo)?;
        let entry = &zone.resources[geo];
        if entry.salt == (datum >> 16) as u16 && entry.stripped_geometry(&zone, &play)
            && let Some(resources) = &set.resources
        {
            let rows = resources.model_geometry(path, tag)?;
            indexed_buffers(path, geo, &rows, Some(&data), losses)
        } else {
            geometry::read_buffers(&data)
        }
    }
}

/// What [`read`] says of a plant's model.
pub const PLANT: &str = "a plant's model, which h3_convert::plants converts";

/// Whether a render model is a plant's: its meshes hold decorator vertices.
pub fn is_plant(mode: &h3_map::tag::Struct) -> bool {
    let meshes = mode.block("meshes").unwrap_or_default();
    !meshes.is_empty() && meshes.iter().all(|m| m.enum_name("vertex_type") == Some("decorator"))
}

/// Reads the render model `id` of `set`, its material keys under `prefix`.
pub fn read<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, prefix: &str) -> Result<RenderModel> {
    read_with_attachments(set, id, prefix, None)
}

pub(crate) fn read_with_attachments<R: Read + Seek>(
    set: &mut MapSet<R>, id: H3Id, prefix: &str, actor: Option<H3Id>,
) -> Result<RenderModel> {
    let path = set
        .main
        .tag_name(id)
        .ok_or_else(|| invalid("the render model has no name"))?
        .to_owned();
    let tag = set.main.read_typed(id)?;
    if is_plant(&tag.root) {
        return Err(Error::Unsupported(format!("{path}: {PLANT}")));
    }
    let r = &tag.root;
    let m = &set.main;
    let mut out = RenderModel { path: path.clone(), ..RenderModel::default() };
    for n in block(r, "nodes")? {
        out.nodes.push(Node {
            name: sid(m, n, "name")?,
            parent: int(n, "parent_node_index")? as i16,
            first_child: int(n, "first_child_node_index")? as i16,
            next_sibling: int(n, "next_sibling_node_index")? as i16,
            translation: floats(n, "default_translation")?,
            rotation: floats(n, "default_rotation")?,
            distance_from_parent: n.float("distance_from_parent").unwrap_or(0.0),
        });
    }
    for g in block(r, "regions")? {
        let mut perms = Vec::new();
        for p in block(g, "permutations")? {
            perms.push(Permutation {
                name: sid(m, p, "name")?,
                mesh: int(p, "mesh_index")? as i16,
                count: int(p, "mesh_count")? as i16,
            });
        }
        out.regions.push(Region { name: sid(m, g, "name")?, permutations: perms });
    }
    for g in block(r, "marker_groups")? {
        let mut markers = Vec::new();
        for k in block(g, "markers")? {
            markers.push(Marker {
                region: int(k, "region_index")? as i8,
                permutation: int(k, "permutation_index")? as i8,
                node: int(k, "node_index")? as i8,
                scale: k.float("scale").ok_or_else(|| invalid("marker has no scale"))?,
                translation: floats(k, "translation")?,
                rotation: floats(k, "rotation")?,
            });
        }
        out.markers.push(MarkerGroup { name: sid(m, g, "name")?, markers });
    }
    let mut native = Vec::new();
    for mat in block(r, "materials")? {
        let rm = mat
            .tag_ref("render_method")
            .ok_or_else(|| invalid("a model material has no render_method"))?;
        if rm.datum.is_none() {
            out.materials.push(unnamed_material(prefix));
            native.push(None);
            continue;
        }
        let name = m
            .tag_name(rm.datum)
            .ok_or_else(|| invalid("a render method has no name"))?;
        out.materials.push(Material {
            key: key(prefix, FourCC(*b"shad"), name),
            group: m.tag_group(rm.datum)?,
        });
        native.push(Some(rm.datum));
    }
    // A material a native family draws names its stored Halo 3 shader
    // (`h3_tags::shader`) at its chart-less key; an object's parts are lit
    // by the object's light probe, never a page (docs/games/h3/materials.md,
    // "Object materials").
    // Any other is the placeholder, named with the pick that refuses it.
    for (mat, rm) in out.materials.iter_mut().zip(native) {
        let Some(rm) = rm else {
            out.losses.push("a material names no render method: drawn as the placeholder".into());
            continue;
        };
        let name = mat.key.path.strip_prefix(prefix).unwrap_or(&mat.key.path).to_owned();
        match crate::shader::family_of(&mut set.main, rm) {
            Ok(_) => mat.key = crate::shader::chart_key(prefix, &name, crate::shader::Chart::None),
            Err(why) => out.losses.push(format!(
                "material {name}: no native family ({why}): drawn as the placeholder{}",
                crate::shader::refusal_note(&why)
            )),
        }
    }
    let instances = block(r, "instance_placements")?.len();
    let attachment_plan = if instances > 0 {
        actor.map(|hlmt| instances::Plan::read(&set.main.read_typed(hlmt)?.root)).transpose()?
    } else {
        None
    };
    if instances > 0 && attachment_plan.is_none() {
        out.losses.push(format!(
            "{instances} instanced mesh placement(s) (instance_placements): not drawn"
        ));
    }

    let node_maps = block(r, "per_mesh_node_map")?
        .iter()
        .map(|m| block(m, "node_map")?.iter().map(|n| int(n, "node_index").map(|n| n as u8)).collect())
        .collect::<Result<Vec<Vec<u8>>>>()?;
    let defs: Vec<MeshDef> = block(r, "meshes")?
        .iter()
        .map(MeshDef::from_tag)
        .collect::<Result<_>>()?;
    if defs.is_empty() {
        return Ok(out);
    }
    let compression: Vec<Compression> = block(r, "compression_info")?
        .iter()
        .map(Compression::from_tag)
        .collect::<Result<_>>()?;
    if compression.len() != 1 && compression.len() != defs.len() {
        return Err(Error::Unsupported(format!(
            "{path}: {} compression records for {} meshes",
            compression.len(),
            defs.len()
        )));
    }
    let buffers = buffers_of(set, id, &tag, &path, &mut out.losses)?;
    for (i, (s, d)) in block(r, "meshes")?.iter().zip(&defs).enumerate() {
        let ty = int(s, "vertex_type")?;
        if ty != VERTEX_RIGID && ty != VERTEX_WORLD && ty != VERTEX_SKINNED {
            return Err(Error::Unsupported(format!(
                "{path}: mesh {i} has vertex type {ty} ({}); only rigid, skinned and world meshes are read",
                s.enum_name("vertex_type").unwrap_or("?")
            )));
        }
        let k = if compression.len() == 1 { &compression[0] } else { &compression[i] };
        let mut mesh = geometry::decode_mesh(&buffers, d, Some(k), None)?;
        if let Some(map) = node_maps.get(i).filter(|m| !m.is_empty()) {
            name_nodes(&mut mesh, map).map_err(|e| invalid(format!("{path}: mesh {i}: {e}")))?;
        }
        for l in std::mem::take(&mut mesh.left_out) {
            let l = format!("mesh {i}: {l}");
            if !out.losses.contains(&l) {
                out.losses.push(l);
            }
        }
        let skinned = mesh.vertices.iter().filter(|v| v.skin.is_some()).count();
        if (ty == VERTEX_SKINNED) != (skinned == mesh.vertices.len()) || (ty != VERTEX_SKINNED && skinned > 0) {
            return Err(invalid(format!(
                "{path}: mesh {i} of vertex type {ty} has {skinned} skinned vertices of {}",
                mesh.vertices.len()
            )));
        }
        let nodes = out.nodes.len();
        if let Some(n) = mesh
            .vertices
            .iter()
            .filter_map(|v| v.skin)
            .flat_map(|k| k.nodes.into_iter().zip(k.weights))
            .find(|&(n, w)| w > 0.0 && usize::from(n) >= nodes)
        {
            return Err(invalid(format!("{path}: mesh {i} skins to node {} of {nodes}", n.0)));
        }
        let node = match ty {
            VERTEX_RIGID => int(s, "rigid_node_index")?.max(0) as i16,
            VERTEX_SKINNED => -1,
            _ => 0,
        };
        out.meshes.push(ModelMesh { mesh, node });
    }
    if let Some(plan) = attachment_plan {
        instances::append(&mut out, r, &defs, &buffers, &plan)?;
    }
    Ok(out)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Puts every mesh's triangles in Halo 2's winding, counter-clockwise about
/// their first vertex's normal, by majority over the whole model, as the
/// structure does (`h1_convert::structure::fix_winding`). Returns whether it
/// turned them.
pub fn wind(meshes: &mut [ModelMesh]) -> bool {
    let (mut agree, mut disagree) = (0usize, 0usize);
    for m in meshes.iter() {
        let v = &m.mesh.vertices;
        for t in m.mesh.parts.iter().flat_map(|p| &p.triangles) {
            let [a, b, c] = t.map(|i| v[i as usize].position);
            let d = dot(cross(sub(b, a), sub(c, a)), v[t[0] as usize].normal);
            if d > 0.0 {
                agree += 1;
            } else if d < 0.0 {
                disagree += 1;
            }
        }
    }
    let flip = disagree > agree;
    if flip {
        for m in meshes.iter_mut() {
            for t in m.mesh.parts.iter_mut().flat_map(|p| &mut p.triangles) {
                t.swap(1, 2);
            }
        }
    }
    flip
}

/// Indices a part of `n` triangles takes in a section: three each as a
/// list; as a Halo 2 strip, the Halo 1 strip ([`h1m::triangles_strip`]:
/// three each and a three-index join) behind one repeat of its first index
/// ([`h1m::h2_strip`]).
fn part_indices(n: usize, strips: bool) -> usize {
    match (n, strips) {
        (0, _) => 0,
        (n, false) => 3 * n,
        (n, true) => 6 * n - 2,
    }
}

/// One Halo 1 part in the making: its material, vertices and triangles.
struct Building {
    material: i16,
    node: i16,
    map: std::collections::HashMap<u32, u16>,
    vertices: Vec<h1m::Vertex>,
    /// Each vertex's third and fourth influences.
    extra: Vec<ExtraInfluences>,
    /// Each vertex's colour, when its mesh has them.
    colours: Vec<VertexColour>,
    triangles: Vec<[u16; 3]>,
}

impl Building {
    fn new(material: i16, node: i16) -> Self {
        Self {
            material,
            node,
            map: Default::default(),
            vertices: Vec::new(),
            extra: Vec::new(),
            colours: Vec::new(),
            triangles: Vec::new(),
        }
    }

    /// The part, its vertices' third and fourth influences (empty when no
    /// vertex has one) and their colours (empty when its mesh has none).
    fn finish(self) -> Option<Finished> {
        if self.triangles.is_empty() {
            return None;
        }
        // A skinned part's centroid follows its first vertex's main node.
        let node = if self.node >= 0 { self.node } else { self.vertices[0].nodes[0] };
        let extra = if self.extra.iter().any(|x| x[0].1 > 0.0) { self.extra } else { Vec::new() };
        let n = self.vertices.len().max(1) as f32;
        let mut centroid = [0.0f32; 3];
        for v in &self.vertices {
            for a in 0..3 {
                centroid[a] += v.position[a] / n;
            }
        }
        Some((
            h1m::Part {
                flags: 0,
                shader: self.material,
                centroid_nodes: [node, -1],
                centroid_weights: [1.0, 0.0],
                centroid,
                vertices: self.vertices,
                strip: h1m::triangles_strip(&self.triangles),
            },
            extra,
            self.colours,
        ))
    }
}

/// A Halo 3 vertex as the Halo 1 writer's: a rigid one on `node`, a
/// skinned one on its first two nodes, its third and fourth in the second
/// value.
fn h1_vertex(v: &geometry::Vertex, node: i16) -> (h1m::Vertex, ExtraInfluences) {
    let (nodes, weights, extra) = match v.skin {
        Some(s) => {
            let n = |k: usize| if s.weights[k] > 0.0 { i16::from(s.nodes[k]) } else { -1 };
            ([n(0), n(1)], [s.weights[0], s.weights[1]], [(n(2), s.weights[2]), (n(3), s.weights[3])])
        }
        None => ([node, -1], [1.0, 0.0], [(-1, 0.0); 2]),
    };
    (
        h1m::Vertex {
            position: v.position,
            normal: v.normal,
            binormal: v.binormal,
            tangent: v.tangent,
            texcoord: v.texcoord,
            nodes,
            weights,
        },
        extra,
    )
}

/// A finished part, its vertices' extra influences and colours.
type Finished = (h1m::Part, Vec<ExtraInfluences>, Vec<VertexColour>);

/// One section's parts, their vertices' extra influences and colours.
type Section = (Vec<h1m::Part>, Vec<Vec<ExtraInfluences>>, Vec<Vec<VertexColour>>);

/// A vertex colour in `[0, 1]` as the section's colour stream holds it
/// (`h1_assets::models::mode::VB_COLOUR`): blue, green, red bytes, alpha
/// 255. A part whose mesh has no colours writes its vertices alpha 0.
pub fn stream_colour(c: [f32; 3]) -> VertexColour {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [b(c[2]), b(c[1]), b(c[0]), 255]
}

/// A mesh part's material index for none: the part is not drawn.
const NO_MATERIAL: i16 = -1;

/// `triangles` and the bones each follows, those that share bones together:
/// sets of at most [`SECTION_BONES`], so few sections are cut from them.
fn by_bones<'a>(m: &ModelMesh, triangles: &'a [[u32; 3]]) -> Vec<(&'a [u32; 3], BTreeSet<i16>)> {
    type Set<'a> = (BTreeSet<i16>, Vec<(&'a [u32; 3], BTreeSet<i16>)>);
    let mut sets: Vec<Set<'a>> = Vec::new();
    for t in triangles {
        let follows: BTreeSet<i16> = t
            .iter()
            .flat_map(|&i| {
                let (v, extra) = h1_vertex(&m.mesh.vertices[i as usize], m.node);
                v.nodes.into_iter().chain(extra.map(|(n, _)| n))
            })
            .filter(|&n| n >= 0)
            .collect();
        let into = sets.iter().position(|(have, _)| have.union(&follows).count() <= SECTION_BONES);
        let into = into.unwrap_or_else(|| {
            sets.push(Default::default());
            sets.len() - 1
        });
        sets[into].0.extend(&follows);
        sets[into].1.push((t, follows));
    }
    sets.into_iter().flat_map(|(_, triangles)| triangles).collect()
}

/// Puts the model's nodes in place of a mesh's own numbers for them: a mesh
/// of a model with many bones counts only those it follows, by `map`.
fn name_nodes(mesh: &mut geometry::Mesh, map: &[u8]) -> Result<()> {
    for skin in mesh.vertices.iter_mut().filter_map(|v| v.skin.as_mut()) {
        for (node, weight) in skin.nodes.iter_mut().zip(skin.weights) {
            if weight > 0.0 {
                let of = map.get(usize::from(*node));
                *node = *of.ok_or_else(|| invalid(format!("node {node} of a map of {}", map.len())))?;
            }
        }
    }
    Ok(())
}

/// The sections of the meshes `meshes`: each a list of Halo 1 parts, one
/// per mesh part, split where a section would pass [`SECTION_LIMIT`]
/// vertices or indices, or [`SECTION_BONES`].
fn sections(meshes: &[&ModelMesh], strips: bool) -> Vec<Section> {
    let mut out = Vec::new();
    let mut parts: Section = Default::default();
    let push = |parts: &mut Section, b: Option<Finished>| {
        if let Some((p, x, c)) = b {
            parts.0.push(p);
            parts.1.push(x);
            parts.2.push(c);
        }
    };
    let (mut verts, mut indices) = (0usize, 0usize);
    let mut bones = BTreeSet::new();
    for m in meshes {
        // A part with no material (-1) draws nothing in Halo 3: an
        // invisible blocker's mesh. It has no Halo 2 part either.
        for p in m.mesh.parts.iter().filter(|p| p.material != NO_MATERIAL) {
            let mut b = Building::new(p.material, m.node);
            for (t, follows) in by_bones(m, &p.triangles) {
                let new = t.iter().filter(|i| !b.map.contains_key(i)).count();
                let n = b.triangles.len();
                let cost = part_indices(n + 1, strips) - part_indices(n, strips);
                let over = bones.union(&follows).count() > SECTION_BONES;
                if over || verts + new > SECTION_LIMIT || indices + cost > SECTION_LIMIT {
                    let (material, node) = (b.material, b.node);
                    push(&mut parts, std::mem::replace(&mut b, Building::new(material, node)).finish());
                    out.push(std::mem::take(&mut parts));
                    verts = 0;
                    indices = 0;
                    bones.clear();
                }
                bones.extend(follows);
                let local = t.map(|i| {
                    *b.map.entry(i).or_insert_with(|| {
                        let (v, x) = h1_vertex(&m.mesh.vertices[i as usize], m.node);
                        b.vertices.push(v);
                        b.extra.push(x);
                        if let Some(&c) = m.mesh.colours.get(i as usize) {
                            b.colours.push(stream_colour(c));
                        }
                        verts += 1;
                        (b.vertices.len() - 1) as u16
                    })
                });
                let n = b.triangles.len();
                indices += part_indices(n + 1, strips) - part_indices(n, strips);
                b.triangles.push(local);
            }
            push(&mut parts, b.finish());
        }
    }
    if !parts.0.is_empty() || out.is_empty() {
        out.push(parts);
    }
    out
}

/// Whether a render method of `group` draws as Halo 2 transparent: a
/// halogram, decal or water method; a `shader`, `terrain` or (alpha
/// tested) `foliage` draws opaque.
pub fn transparent(group: FourCc) -> bool {
    matches!(&group.0.to_be_bytes(), b"rmhg" | b"rmd " | b"rmw ")
}

/// The Halo 1 model the Halo 2 writer takes. `strips`: lay each section out
/// for the sky draw, which draws every part as a strip
/// ([`ModelOptions::strips`]). The meshes must be wound already ([`wind`]).
/// A skinned model's third and fourth influences are in
/// [`to_halo1_skinned`].
pub fn to_halo1(model: &RenderModel, strips: bool) -> Result<h1m::Model> {
    Ok(to_halo1_skinned(model, strips)?.0)
}

/// What a [`to_halo1_skinned`] model's vertices carry past the Halo 1
/// vertex, by geometry, part and vertex
/// ([`h1_assets::models::mode::convert_model_coloured`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extra {
    /// Each skinned vertex's third and fourth influences.
    pub influences: Vec<Vec<Vec<ExtraInfluences>>>,
    /// Each vertex's colour ([`stream_colour`]); a part whose mesh has no
    /// colour stream has an empty list.
    pub colours: Vec<Vec<Vec<VertexColour>>>,
}

/// [`to_halo1`] and the influences past each vertex's first two.
pub fn to_halo1_skinned(model: &RenderModel, strips: bool) -> Result<(h1m::Model, Extra)> {
    for (i, m) in model.meshes.iter().enumerate() {
        if let Some(p) = m
            .mesh
            .parts
            .iter()
            .find(|p| p.material != NO_MATERIAL && (p.material < 0 || p.material as usize >= model.materials.len()))
        {
            return Err(invalid(format!(
                "{}: mesh {i} part material {} of {}",
                model.path,
                p.material,
                model.materials.len()
            )));
        }
    }
    let mut geometries = Vec::new();
    let mut influences = Extra::default();
    let mut regions = Vec::new();
    let mut extra = Vec::new();
    for r in &model.regions {
        let mut perms = Vec::new();
        // The region's sections past each permutation's first.
        let mut more: Vec<Vec<h1m::Permutation>> = Vec::new();
        let none = |name: &str| h1m::Permutation { name: name.to_owned(), flags: 0, lods: [-1; 5] };
        for (at, p) in r.permutations.iter().enumerate() {
            if p.mesh < 0 || p.count <= 0 {
                perms.push(none(&p.name));
                continue;
            }
            let picked = (p.mesh..p.mesh + p.count)
                .map(|i| {
                    model.meshes.get(i as usize).ok_or_else(|| {
                        invalid(format!(
                            "{}: permutation {} names mesh {i} of {}",
                            model.path,
                            p.name,
                            model.meshes.len()
                        ))
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            for (k, (parts, x, c)) in sections(&picked, strips).into_iter().enumerate() {
                let g = geometries.len() as i16;
                geometries.push(h1m::Geometry { flags: 0, parts });
                influences.influences.push(x);
                influences.colours.push(c);
                let perm = h1m::Permutation { name: p.name.clone(), flags: 0, lods: [g; 5] };
                if k == 0 {
                    perms.push(perm);
                } else {
                    if more.len() < k {
                        more.push(r.permutations.iter().map(|q| none(&q.name)).collect());
                    }
                    more[k - 1][at] = perm;
                }
            }
        }
        regions.push(h1m::Region { name: r.name.clone(), permutations: perms });
        extra.extend(more.into_iter().zip(1..).map(|(permutations, k)| h1m::Region {
            name: format!("{}{CONTINUES}{k}", r.name),
            permutations,
        }));
    }
    regions.extend(extra);
    let shader_group = |g: FourCc| {
        h1_map::Group::new(if transparent(g) { b"sotr" } else { b"soso" })
    };
    Ok((h1m::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers: model
            .markers
            .iter()
            .map(|g| h1m::Marker {
                name: g.name.clone(),
                instances: g
                    .markers
                    .iter()
                    .map(|k| h1m::MarkerInstance {
                        region: k.region,
                        permutation: k.permutation,
                        node: k.node,
                        translation: k.translation,
                        rotation: k.rotation,
                    })
                    .collect(),
            })
            .collect(),
        nodes: model
            .nodes
            .iter()
            .map(|n| h1m::Node {
                name: n.name.clone(),
                next_sibling: n.next_sibling,
                first_child: n.first_child,
                parent: n.parent,
                translation: n.translation,
                rotation: n.rotation,
                distance_from_parent: n.distance_from_parent,
            })
            .collect(),
        regions,
        geometries,
        shaders: model
            .materials
            .iter()
            .map(|m| h1m::ShaderRef { group: shader_group(m.group), tag: h1_map::TagId::NONE, permutation: 0 })
            .collect(),
    }, influences))
}

/// `mode +0x60`, the materials.
pub const MODE_MATERIALS: u32 = 0x60;

/// A Halo 2 `mode` written by the Halo 1 writer from `h1`: its tree and
/// raw resources (sections), its own datum [`h1_assets::models::SELF_ID`],
/// material `k` a reference to `shaders[k]`, written from the `mode`
/// definition (every other material field at its default).
/// A skinned model's vertices take their third and fourth influences from
/// `extra`, and a mesh's colours its section's colour stream
/// ([`to_halo1_skinned`]; empty for none).
pub fn convert(
    h1: &h1m::Model,
    extra: &Extra,
    name: &str,
    shaders: &[TagId],
    strips: bool,
) -> Result<h1_assets::models::Converted> {
    let opts = ModelOptions { shaders: shaders.to_vec(), strips };
    let mut c = convert_model_coloured(h1, name, &opts, &extra.influences, &extra.colours)
        .map_err(|e| invalid(format!("{name}: {e}")))?;
    let d = Defs::builtin().group(FourCC(*b"mode")).expect("mode is defined");
    let md = d.child("materials").expect("mode materials");
    let mut child = Block::zeroed(md.size as usize * shaders.len()).aligned(md.align.max(1));
    for (i, s) in shaders.iter().enumerate() {
        let mut e = defs::default_record(md);
        e.set("shader", Val::tag(FourCC(*b"shad"), *s))
            .map_err(|e| invalid(e.to_string()))?;
        let one = defs::to_built(md, &e, &mut |_| None).map_err(|e| invalid(e.to_string()))?;
        let at = i * md.size as usize;
        child.bytes[at..at + md.size as usize].copy_from_slice(&one.bytes);
        for mut f in one.fixups {
            f.offset += at as u32;
            child.fixups.push(f);
        }
    }
    c.root.fixups.retain(|f| f.offset != MODE_MATERIALS);
    let a = MODE_MATERIALS as usize;
    c.root.bytes[a..a + 8].fill(0);
    if !shaders.is_empty() {
        c.root.fixup(MODE_MATERIALS, FixupKind::Block { count: shaders.len() as u32, child });
    }
    Ok(c)
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
