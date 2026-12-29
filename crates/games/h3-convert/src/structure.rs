//! A Halo 3 structure BSP as a Halo 2 `sbsp` and `ltmp` for the store
//! (docs/games/h3/geometry.md).
//!
//! The level's drawn geometry is the lighting tag's (`sLdT`
//! `lightmap_bsp_s`, whose meshes carry the lightmap texture coordinates);
//! the structure BSP's own render geometry resource is an empty slot on
//! the disc. Its meshes are the clusters' (one each, `world` vertices) and
//! the instanced geometry definitions' (`rigid`, compressed).
//!
//! | Halo 3 | Halo 2 |
//! |---|---|
//! | cluster `c`'s mesh | cluster `c`'s section |
//! | each instance's mesh, moved by its placement | each triangle baked into the section of every cluster its samples lie in, by point location in the structure collision BSP, a triangle across a portal into each, one located nowhere into the cluster most of its instance took ([`instance_clusters`]) |
//! | a cluster past one section (65,535 vertices or indices) | the level written wide: each cluster one section in a `wgeo` tag, the `sbsp` keeping part tables ([`Converted::overflow`], [`wide`]) |
//! | the structure collision BSP | `sbsp+0x14`; the level MOPP code (`+0x1e0`) is built from it and the collidable placements ([`Converted::level_mopp`]), not copied |
//! | instanced geometry definitions' collision BSPs | definitions (`+0x138`, `0xc8` each, the BSP at `+0x70`, its BSP physics slot at `+0xb0`, no render geometry) and placements (`+0x140`, `0x58`); each cluster's instance MOPP (`+0xa8`) over the collidable placements whose spheres reach its box |
//! | `materials` (render methods) | materials: a render method a native family draws is a stored Halo 3 shader (`rmsh`), one slot per chart its parts use ([`crate::shader::chart_key`]); any other is a reference to `<prefix><render method path>` (`shad`), Halo 2's placeholder; a material naming no render method is the placeholder `<prefix>shaders\invalid` |
//! | `collision_materials` | collision materials, the same references; the global material is the Halo 2 index of the Halo 3 material's namesake ([`crate::materials`]) |
//! | lightmap texture coordinates | stream `0x1f` of every section; no lightmap pages (the `ltmp` has every cluster unlit): a native material's slot names its parts' bundle page, or the bundle's stream atlas for an instance lit per vertex, whose vertices' coordinates name their atlas texels instead ([`crate::shader::Chart`], [`level_packs::lightmap_bundle::atlas_coordinates`]) |
//! | `cluster_portals`, each cluster's `portals` | portals (`+0x5c`) and cluster portal lists (`+0x8c`) ([`crate::visibility`]) |
//!
//! The writer is Halo 1's ([`h1_convert::structure::Structure`]); a tag's
//! store key is `<prefix><path>`. The bridge is told the game
//! ([`h1_store::key::Game::Halo3`]), so the `halo3\` keys (the pair's own and
//! the material keys) are references to tags of the store, not Halo 2
//! templates.

pub mod floors;
pub mod instance_clusters;
pub mod wide;
pub mod zone;

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use h1_convert::clusters::Visibility;
use h1_convert::structure::{
    self as h1s, COLLISION_MATERIAL, PART_KIND, PART_KIND_DECAL, PART_KIND_TRANSPARENT, Section,
    Sound, Structure, Templates,
};
use h1_store::key::Game;
use h1_store::{Built, Refs};
use h3_map::resource::{MapSet, ResourceData, Zone};
use h3_map::tag::Struct;
use h3_map::{FourCc, TagId as H3Id};
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::geometry::{self, Compression, MeshDef};
use crate::acoustics::Acoustics;
use crate::{Error, Result, collision, invalid};

/// The Halo 2 group of every material reference written.
pub const SHADER: FourCC = FourCC(*b"shad");
pub use h1_convert::instances::{
    CLUSTER_INSTANCE_MOPP, DEFINITION, DEFINITION_COLLISION, DEFINITION_PHYSICS, PLACEMENT,
};
/// Halo 3 instanced geometry definition size in the structure resource.
pub const H3_DEFINITION: u32 = 0xb8;
/// Halo 3 placement flag bit 3: the placement collides.
pub const COLLIDABLE: u16 = 0x8;

/// Where a converted mesh came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Halo 3 cluster `n`'s mesh.
    Cluster(usize),
    /// Halo 3 placement `n`'s definition's mesh, moved to the placement.
    Instance(usize),
}

/// One source mesh as converted, or for an instance whose triangles lie
/// in several clusters, its part in one of them
/// ([`instance_clusters::split`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// Where it came from.
    pub source: Source,
    /// The Halo 2 cluster it was packed with.
    pub cluster: u16,
    /// Vertices the piece has.
    pub vertices: usize,
    /// Triangles the piece has.
    pub triangles: usize,
    /// The Halo 3 lightmap texture its lightmap coordinates address (the
    /// lighting tag's cluster or instance `lightprobe_texture_array_index`),
    /// for the lighting slice; `None` when it has none.
    pub lightmap_texture: Option<i16>,
}

/// A render material: the reference written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Material {
    /// `<prefix><render method path>`, group [`SHADER`], for a placeholder;
    /// for a material a native family draws, the stored Halo 3 shader's
    /// key with its chart ([`crate::shader::chart_key`]).
    pub key: TagKey,
    /// The Halo 3 render method's group (`rmsh`, `rmtr`, `rmd `, `rmhg`).
    pub group: FourCc,
    /// The Halo 2 part kind its parts are drawn with.
    pub part_kind: u16,
    /// The render method's path.
    pub path: String,
    /// The native family that draws it, or why it is the placeholder.
    pub native: std::result::Result<h3_tags::shader::Family, String>,
    /// The chart its parts' lighting is read from (a native material has
    /// one slot per chart its parts use).
    pub chart: crate::shader::Chart,
}

/// A collision material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollisionMaterial {
    /// The render method's placeholder key; `None` for no render method,
    /// and for the material added for surfaces with none (-1).
    pub key: Option<TagKey>,
    /// Halo 3's global material index (kept for the sandbox slice).
    pub global_material: i16,
    /// Halo 3's global material name, from the render method (empty: none);
    /// [`crate::materials`] maps it to the Halo 2 index [`Converted::to_store`]
    /// writes.
    pub global_name: String,
}

/// What the conversion could not carry across, counted: each is a named
/// loss, not a silent one (docs/games/h3/geometry.md, "Losses").
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Losses {
    /// Surface flag bits of the structure collision BSP.
    pub structure: collision::Dropped,
    /// Surface flag bits of the instanced geometry definitions' BSPs.
    pub definitions: collision::Dropped,
}

/// An instanced geometry definition: its collision and where it sits.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    /// Halo 3's checksum.
    pub checksum: u32,
    /// Bounding sphere centre, definition space.
    pub centre: [f32; 3],
    /// Bounding sphere radius.
    pub radius: f32,
    /// Its collision BSP, Halo 2 layout, definition space.
    pub collision: Bsp,
    /// Its render mesh (index into the lighting tag's meshes).
    pub mesh: i16,
    /// Its compression bounds (index into `compression_info`).
    pub compression: i16,
}

/// A placement of a definition: Halo 3's first `0x34` bytes are Halo 2's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Uniform scale.
    pub scale: f32,
    /// Forward, left, up rows.
    pub basis: [[f32; 3]; 3],
    /// Translation.
    pub position: [f32; 3],
    /// Definition index.
    pub definition: i16,
    /// Halo 3's flags.
    pub flags: u16,
    /// World bounding sphere centre and radius.
    pub sphere: ([f32; 3], f32),
    /// Index into the lighting tag's `per_instance_lightmap_texcoords`, -1 none.
    pub lightmap_texcoords: i16,
}

impl Definition {
    /// The definition with its collision and sphere scaled by `s` about
    /// the origin: Halo 2's Havok instance transform has no scale, so a
    /// scaled placement points at a scaled copy with scale 1.
    pub fn scaled(&self, s: f32) -> Definition {
        let mut d = self.clone();
        d.centre = d.centre.map(|v| v * s);
        d.radius *= s;
        for v in &mut d.collision.vertices {
            v.point = v.point.map(|x| x * s);
        }
        // A plane's normal is unchanged; its distance scales.
        for p in &mut d.collision.planes {
            p.0[3] *= s;
        }
        // A 2D node's line `a*x + b*y - d` is in the surface plane's
        // projection; its distance scales likewise.
        for n in &mut d.collision.nodes_2d {
            n.plane[2] *= s;
        }
        d
    }
}

impl Placement {
    /// `p` (definition space) in the world:
    /// `position + scale * (x forward + y left + z up)`.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.basis;
        std::array::from_fn(|a| {
            self.position[a] + self.scale * (p[0] * f[a] + p[1] * l[a] + p[2] * u[a])
        })
    }

    /// A direction turned by the basis and renormalised.
    pub fn direction(&self, v: [f32; 3]) -> [f32; 3] {
        let [f, l, u] = self.basis;
        normalise(std::array::from_fn(|a| {
            v[0] * f[a] + v[1] * l[a] + v[2] * u[a]
        }))
    }

    /// A world point in definition space (the basis is orthonormal).
    pub fn inverse(&self, p: [f32; 3]) -> [f32; 3] {
        let d: [f32; 3] = std::array::from_fn(|a| (p[a] - self.position[a]) / self.scale);
        self.basis.map(|r| r[0] * d[0] + r[1] * d[1] + r[2] * d[2])
    }

    /// Whether Halo 3 marks it collidable.
    pub fn collidable(&self) -> bool {
        self.flags & COLLIDABLE != 0
    }
}

/// Whether a Halo 3 cluster box (`bounds_x`, `bounds_y`, `bounds_z`, as
/// `[x min, x max, y min, y max, z min, z max]`) bounds any space: every
/// value finite and short of `f32::MAX`, and no axis inverted. Riverworld
/// holds clusters whose maxima are `f32::MAX` (docs/games/h3/geometry.md,
/// "World bounds").
pub fn bounded_box(b: &[f32; 6]) -> bool {
    b.iter().all(|v| v.is_finite() && v.abs() < f32::MAX) && (0..3).all(|a| b[2 * a] <= b[2 * a + 1])
}

/// The level's world bounds (`sbsp+0x34`, and `+0x1ec` for Havok's
/// broadphase): the box of `points` (collision and render vertices) grown
/// by each Halo 3 cluster box that [`bounded_box`] keeps. A cluster box
/// that bounds nothing is left out; a result that is not a finite box is
/// an error, never written.
pub fn world_bounds(points: impl Iterator<Item = [f32; 3]>, cluster_boxes: &[[f32; 6]]) -> Result<[f32; 6]> {
    let mut bounds = h1s::bounds(points);
    for b in cluster_boxes.iter().filter(|b| bounded_box(b)) {
        for a in 0..3 {
            bounds[2 * a] = bounds[2 * a].min(b[2 * a]);
            bounds[2 * a + 1] = bounds[2 * a + 1].max(b[2 * a + 1]);
        }
    }
    if !bounded_box(&bounds) {
        return Err(invalid(format!("world bounds {bounds:?} are not a finite box")));
    }
    Ok(bounds)
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 { v.map(|c| c / len) } else { v }
}

/// Source totals: what the Halo 3 BSP draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Vertices over every cluster mesh and every placement's mesh.
    pub vertices: usize,
    /// Triangles over the same.
    pub triangles: usize,
}

/// The `sbsp` and `ltmp` as the writer left them ([`Converted::written`]).
pub struct Written {
    /// The tag set the pair was written into (its raw resources).
    pub set: TagSet,
    /// The `sbsp`'s datum in the set.
    pub sbsp: TagId,
    /// The `ltmp`'s datum.
    pub ltmp: TagId,
    /// The material references.
    pub refs: Refs,
    /// The `sbsp` root, with its instance blocks.
    pub root: Block,
    /// The `ltmp` payload.
    pub light: Block,
    /// The `wgeo` tag's datum, on a wide level ([`Converted::overflow`]).
    pub wgeo: Option<TagId>,
}

/// A converted structure BSP.
#[derive(Debug, Clone)]
pub struct Converted {
    /// The `sbsp` key.
    pub sbsp: TagKey,
    /// The `ltmp` key.
    pub ltmp: TagKey,
    /// Per source mesh, what became of it.
    pub pieces: Vec<Piece>,
    /// Render sections, one per cluster: each cluster's first.
    pub sections: Vec<Section>,
    /// Each cluster's sections past its first, with the cluster, in pack
    /// order: a cluster whose triangles pass one retail section (65,535
    /// vertices or indices). With any, the level is written wide: each
    /// cluster draws as one section of a `wgeo` tag ([`Self::to_store`],
    /// [`wide`]); with none, the level stays in retail form.
    pub overflow: Vec<(u16, Section)>,
    /// Halo 3's cluster count, the sections'.
    pub source_clusters: usize,
    /// The scenario structure slot the level's `wgeo` tag names
    /// (`wgeo::Root::structure`): the BSP's index for a structure
    /// converted alone ([`convert`]); the importer sets a composed zone
    /// slot's.
    pub structure_slot: u32,
    /// Each collision leaf's cluster.
    pub leaf_clusters: Vec<u16>,
    /// The structure collision BSP.
    pub collision: Bsp,
    /// Instanced geometry definitions.
    pub definitions: Vec<Definition>,
    /// Placements.
    pub placements: Vec<Placement>,
    /// Per Halo 2 cluster, the placements its instance MOPP keys.
    pub cluster_placements: Vec<Vec<u16>>,
    /// Render materials.
    pub materials: Vec<Material>,
    /// Collision materials.
    pub collision_materials: Vec<CollisionMaterial>,
    /// World bounds, `[x min, x max, y min, y max, z min, z max]`.
    pub bounds: [f32; 6],
    /// Structure checksum (the lighting tag's copy of the BSP's).
    pub checksum: u32,
    /// What the source draws.
    pub source: Counts,
    /// Whether the triangles were turned to Halo 2's winding.
    pub flipped: bool,
    /// What the collision could not carry.
    pub losses: Losses,
    /// Each stream the render meshes name that the conversion does not
    /// carry (PRT: [`geometry::Mesh::left_out`]), with the pieces
    /// (cluster meshes and placements) whose mesh names it: named losses.
    pub left_out: BTreeMap<String, usize>,
    /// Definitions added as scaled copies for the collidable placements
    /// whose scale is not 1 ([`Definition::scaled`]).
    pub scaled_definitions: usize,
    /// The instances' triangles over clusters: instances split over
    /// several, triangles written to more than one (and the extra copies,
    /// drawn beyond [`Self::source`]'s triangles), and
    /// triangles that fell back ([`instance_clusters`]).
    pub instance_clusters: instance_clusters::Report,
    /// Halo 3's portals and cluster portal lists
    /// ([`crate::visibility::build`]).
    pub visibility: Visibility,
    /// Halo 3 portals turned to wind counter-clockwise seen from their
    /// plane's front.
    pub rewound_portals: usize,
    /// The ambient sound: the background sound and sound environment
    /// palettes and each Halo 2 cluster's entries ([`crate::acoustics`]).
    pub acoustics: Acoustics,
    /// The scenario's decals on this BSP: placed, triangles, losses
    /// ([`crate::decals`]).
    pub decals: crate::decals::Report,
    /// The plants on this BSP: those of the decorator cache, how many are
    /// among the sections' triangles, losses ([`crate::plants::field`]).
    pub plants: crate::plants::field::Report,
    /// The cluster meshes' water parts, out of the sections: the water
    /// pack's surfaces ([`crate::water::split`]).
    pub water: Vec<crate::water::WaterSurface>,
    /// Whether the level's content authors Halo 2 fog: every cluster then
    /// names atmosphere element [`ATMOSPHERE_ELEMENT`], else none (`0xff`)
    /// and the level draws under Halo 3's own atmosphere
    /// (docs/games/h3/scenario.md, "Fog and the structure"). [`convert`]
    /// sets it; the import clears it for a level without `[fog]`.
    pub fogged: bool,
    /// Each cluster's camera atmosphere slot ([`crate::atmosphere::cluster_slot`]);
    /// empty when the level's camera selection is one setting
    /// ([`Self::camera_slots`] 0).
    pub cluster_slots: Vec<u8>,
    /// How many settings the level's camera selection chooses between
    /// ([`crate::atmosphere::camera_table`]) when the palettes name more
    /// than one, else 0. On a level without authored fog every cluster
    /// then names its slot ([`Self::cluster_atmospheres`]) and the scenario
    /// carries one marked element per slot ([`crate::scenario`]).
    pub camera_slots: usize,
    /// Why part of the camera table is not read, when it is not.
    pub camera_lost: Option<String>,
    /// Authored navigation in the active campaign zone's index space.
    pub pathfinding: Option<tags::pathfinding::PathfindingData>,
}

pub(crate) fn int(s: &Struct, name: &str) -> Result<i64> {
    s.int(name)
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

pub(crate) fn block<'a>(s: &'a Struct, name: &str) -> Result<&'a [Struct]> {
    s.block(name)
        .ok_or_else(|| invalid(format!("{} has no block {name}", s.def.name)))
}

pub(crate) fn floats<const N: usize>(s: &Struct, name: &str) -> Result<[f32; N]> {
    s.floats(name)
        .and_then(|f| f.try_into().ok())
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// The resource the datum `field` of `owner` names, checked to be owned by it.
pub(crate) fn resource_of(zone: &Zone, owner: H3Id, datum: u32, what: &str) -> Result<usize> {
    let index = (datum & 0xffff) as usize;
    let e = zone.resources.get(index).ok_or_else(|| {
        invalid(format!(
            "{what}: resource {index} past the zone's {}",
            zone.resources.len()
        ))
    })?;
    if e.is_empty() || e.parent != owner {
        return Err(invalid(format!(
            "{what}: resource {index} is not {owner:?}'s"
        )));
    }
    Ok(index)
}

/// Counts each stream a structure mesh names that the conversion leaves
/// out ([`geometry::Mesh::left_out`], and a vertex colour: the structure's
/// sections have no colour stream) into [`Converted::left_out`].
fn structure_streams(m: &geometry::Mesh, left_out: &mut BTreeMap<String, usize>) {
    for w in &m.left_out {
        *left_out.entry(w.clone()).or_default() += 1;
    }
    if !m.colours.is_empty() {
        let w = format!(
            "per-vertex colour (declaration {}): the structure's sections have no colour stream; not carried",
            geometry::DECL_VERTEX_COLOR
        );
        *left_out.entry(w).or_default() += 1;
    }
}

/// The Halo 2 part kind of a Halo 3 render method of `group` drawn with
/// `blend`: a native material whose blend mode blends is transparent, so
/// its parts draw in the sorted transparent pass after the opaques
/// (docs/games/h3/materials.md, "Blend modes").
pub fn part_kind(group: FourCc, blend: h3_tags::shader::BlendMode) -> u16 {
    match &group.0.to_be_bytes() {
        b"rmd " => PART_KIND_DECAL,
        b"rmhg" | b"rmw " => PART_KIND_TRANSPARENT,
        _ if blend.blended() => PART_KIND_TRANSPARENT,
        _ => PART_KIND,
    }
}

/// What a structure with more breakable panes than Halo 2's mask has bits
/// loses ([`collision::Dropped::joined_panes`]).
pub const PANES_JOINED: &str = "breakable panes that break with the rest of their set (by design: Halo 2's mask holds 255 panes for a structure)";

/// The path a structure material naming no render method takes: its
/// placeholder key is `<prefix>shaders\invalid.shad`.
pub const NO_RENDER_METHOD: &str = "shaders\\invalid";

/// A store key under `prefix`, path lower case.
pub fn key(prefix: &str, group: FourCC, path: &str) -> TagKey {
    TagKey::new(group, format!("{prefix}{}", path.to_ascii_lowercase()))
}

/// The scenario atmosphere element every converted cluster names (cluster
/// `+0x6f`): the level's authored fog, the one element
/// [`crate::scenario::convert`] writes.
pub const ATMOSPHERE_ELEMENT: u8 = 0;

/// A cluster's `+0x6f` that names no atmosphere element: the cluster takes
/// its sky's fog (`h1_assets::sky::atmosphere`), which a converted Halo 3
/// sky has none of.
pub const NO_ATMOSPHERE: u8 = 0xff;

/// The names of the structure BSP tags of `set`'s scenario, in order: what
/// [`convert`] names its tags after, `bsp` indexing this list.
pub fn bsp_names<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Vec<String>> {
    let scnr_id = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = set.main.read_typed(scnr_id)?;
    let mut out = Vec::new();
    for entry in block(&scnr.root, "structure_bsps")? {
        let r = *entry
            .tag_ref("structure_bsp")
            .ok_or_else(|| invalid("no structure_bsp"))?;
        let name = set
            .main
            .tag_name(r.datum)
            .ok_or_else(|| invalid("the structure BSP has no name"))?;
        out.push(name.to_owned());
    }
    Ok(out)
}

/// The render methods structure BSP `bsp` names (`sbsp.materials`), each
/// with its tag, in material order: what [`convert`] keys its materials
/// by, read without the BSP's geometry.
pub fn render_methods<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize) -> Result<Vec<(String, h3_map::TagId)>> {
    let scnr_id = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = set.main.read_typed(scnr_id)?;
    let sbsp_ref = *block(&scnr.root, "structure_bsps")?
        .get(bsp)
        .ok_or_else(|| invalid(format!("the scenario has no structure BSP {bsp}")))?
        .tag_ref("structure_bsp")
        .ok_or_else(|| invalid("no structure_bsp"))?;
    let sbsp = set.main.read_typed(sbsp_ref.datum)?;
    let mut out = Vec::new();
    for m in block(&sbsp.root, "materials")? {
        let r = m.tag_ref("render_method").ok_or_else(|| invalid("material has no render_method"))?;
        if r.datum.is_none() {
            continue;
        }
        let name = set.main.tag_name(r.datum).ok_or_else(|| invalid(format!("tag {:?} has no name", r.datum)))?;
        out.push((name.to_owned(), r.datum));
    }
    Ok(out)
}

/// Converts structure BSP `bsp` of `set`'s scenario, naming its tags under
/// `prefix` (`halo3\`).
pub fn convert<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, prefix: &str) -> Result<Converted> {
    let scnr_id = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = set.main.read_typed(scnr_id)?;
    let entry = block(&scnr.root, "structure_bsps")?
        .get(bsp)
        .ok_or_else(|| invalid(format!("the scenario has no structure BSP {bsp}")))?;
    let sbsp_ref = *entry
        .tag_ref("structure_bsp")
        .ok_or_else(|| invalid("no structure_bsp"))?;
    // The BSP entry's `structure_lighting` is a `stli` reference (null on
    // multiplayer maps); the lighting tag is the scenario's `lightmaps`.
    let light_ref = *scnr
        .root
        .tag_ref("lightmaps")
        .ok_or_else(|| invalid("the scenario has no lightmaps"))?;
    let sbsp_name = set
        .main
        .tag_name(sbsp_ref.datum)
        .ok_or_else(|| invalid("the structure BSP has no name"))?
        .to_owned();
    let sbsp = set.main.read_typed(sbsp_ref.datum)?;
    // The camera's atmosphere setting follows its cluster's palette entry
    // (docs/games/h3/objects.md, "The sky's atmosphere"): the table is the
    // map's, the slots this BSP's clusters'.
    let (camera_table, camera_lost) = crate::atmosphere::camera_table(&crate::atmosphere::palettes(&mut set.main)?);
    let own_palette = crate::atmosphere::palette_of(&mut set.main, sbsp_ref.datum)?;
    let source_slots: Vec<u8> = block(&sbsp.root, "clusters")?
        .iter()
        .map(|c| crate::atmosphere::cluster_slot(&camera_table, &own_palette, c.int("atmosphere_index").unwrap_or(-1)))
        .collect();
    let light = set.main.read_typed(light_ref.datum)?;
    let lit = block(&light.root, "lightmap_bsp_s")?
        .iter()
        .find(|l| l.int("bsp_reference_index") == Some(bsp as i64))
        .ok_or_else(|| invalid(format!("the lighting tag has no data for BSP {bsp}")))?;
    let zone = set.main.zone()?;
    let play = set.main.play()?;

    // Render geometry: the lighting tag's.
    let geo_index = resource_of(
        &zone,
        light_ref.datum,
        int(lit, "zone_asset_datum")? as u32,
        "lighting geometry",
    )?;
    let geo = set.read_resource(&zone, &play, geo_index)?;
    let buffers = geometry::read_buffers(&geo)?;
    drop(geo);
    let meshes: Vec<MeshDef> = block(lit, "meshes")?
        .iter()
        .map(MeshDef::from_tag)
        .collect::<Result<_>>()?;
    let compression: Vec<Compression> = block(lit, "compression_info")?
        .iter()
        .map(Compression::from_tag)
        .collect::<Result<_>>()?;
    let instance_uvs: Vec<i16> = block(lit, "per_instance_lightmap_texcoords")?
        .iter()
        .map(|e| int(e, "vertex_buffer_index").map(|v| v as i16))
        .collect::<Result<_>>()?;
    let lit_clusters: Vec<i16> = block(lit, "clusters")?
        .iter()
        .map(|e| int(e, "lightprobe_texture_array_index").map(|v| v as i16))
        .collect::<Result<_>>()?;
    let lit_instances: Vec<i16> = block(lit, "instances")?
        .iter()
        .map(|e| int(e, "lightprobe_texture_array_index").map(|v| v as i16))
        .collect::<Result<_>>()?;
    let checksum = int(lit, "checksum_from_structure_bsp")? as u32;
    // Instances lit per vertex: their first texel of the bundle's stream
    // atlas and their vertex count, streams in the order
    // `lighting::convert` writes them.
    let (lit_per_vertex, _) = crate::lighting::instances(lit)?;
    let shapes = lit_per_vertex
        .iter()
        .enumerate()
        .map(|(k, p)| {
            Ok(level_packs::lightmap_bundle::StreamShape {
                index: k as u32,
                vertices: crate::lighting::per_vertex_buffer(&buffers, p)?.count,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let (_, _, firsts) = level_packs::lightmap_bundle::stream_atlas(&shapes);
    let vertex_lit: BTreeMap<usize, (u32, u32)> = lit_per_vertex
        .iter()
        .zip(firsts.iter().zip(&shapes))
        .map(|(p, (&first, s))| (p.index as usize, (first, s.vertices)))
        .collect();

    // Collision and instance definitions: the structure BSP's resource.
    let res_index = resource_of(
        &zone,
        sbsp_ref.datum,
        int(&sbsp.root, "zone_tag_resources_asset_datum")? as u32,
        "structure resource",
    )?;
    let res = set.read_resource(&zone, &play, res_index)?;

    let names = |set: &MapSet<R>, r: &h3_map::tag::TagRef| -> Result<Option<(String, FourCc)>> {
        if r.datum.is_none() {
            return Ok(None);
        }
        let name = set
            .main
            .tag_name(r.datum)
            .ok_or_else(|| invalid(format!("tag {:?} has no name", r.datum)))?;
        Ok(Some((name.to_owned(), r.group)))
    };
    let mut materials = Vec::new();
    for m in block(&sbsp.root, "materials")? {
        let r = m
            .tag_ref("render_method")
            .ok_or_else(|| invalid("material has no render_method"))?;
        // A material naming no render method (Construct has one) is the
        // placeholder, under the path of Halo 2's own placeholder shader.
        let Some((name, group)) = names(set, r)? else {
            materials.push(Material {
                key: key(prefix, SHADER, NO_RENDER_METHOD),
                group: FourCc(u32::from_be_bytes(*b"rmsh")),
                part_kind: PART_KIND,
                path: NO_RENDER_METHOD.to_owned(),
                native: Err("the material names no render method".to_owned()),
                chart: crate::shader::Chart::None,
            });
            continue;
        };
        let read = crate::shader::native_of(&mut set.main, r.datum);
        let blend = read.as_ref().map_or(h3_tags::shader::BlendMode::OPAQUE, |&(_, b)| b);
        let native = read.map(|(f, _)| f);
        let chart = crate::shader::Chart::None;
        materials.push(Material {
            key: match native {
                Ok(_) => crate::shader::chart_key(prefix, &name, chart),
                Err(_) => key(prefix, SHADER, &name),
            },
            group,
            part_kind: part_kind(group, blend),
            path: name,
            native,
            chart,
        });
    }
    let mut collision_materials = Vec::new();
    for m in block(&sbsp.root, "collision_materials")? {
        let r = m
            .tag_ref("render_method")
            .ok_or_else(|| invalid("collision material has no render_method"))?;
        let global_material = int(m, "global_material_index")? as i16;
        let global_name = if r.datum.is_none() {
            String::new()
        } else {
            render_method_material(set, r, global_material)?
        };
        // A native material's collision reference names its chart-less
        // key, which the render materials list too.
        let native = !r.datum.is_none() && crate::shader::family_of(&mut set.main, r.datum).is_ok();
        collision_materials.push(CollisionMaterial {
            key: names(set, r)?.map(|(n, _)| match native {
                true => crate::shader::chart_key(prefix, &n, crate::shader::Chart::None),
                false => key(prefix, SHADER, &n),
            }),
            global_material,
            global_name,
        });
    }
    let n_coll = collision_materials.len();
    let mut none_used = false;
    let mut map_material = |m: i16| -> Result<u16> {
        if m < 0 {
            none_used = true;
            return Ok(n_coll as u16);
        }
        if m as usize >= n_coll {
            return Err(invalid(format!(
                "collision surface material {m} of {n_coll}"
            )));
        }
        Ok(m as u16)
    };

    let (n_bsps, bsps_at) = res.block(res.root)?;
    if n_bsps != 1 {
        return Err(Error::Unsupported(format!(
            "{n_bsps} structure collision BSPs"
        )));
    }
    let bsps_at = ResourceData::definition_offset(bsps_at.expect("non-empty"))?;
    let mut losses = Losses::default();
    let collision = collision::decode_structure(
        &collision::read_blocks(&res, bsps_at)?,
        &mut map_material,
        &mut losses.structure,
    )?;
    let mut definitions = Vec::new();
    let (n_defs, defs_at) = res.block(res.root + 12)?;
    if let Some(t) = defs_at {
        let base = ResourceData::definition_offset(t)?;
        for i in 0..n_defs {
            let at = base + i * H3_DEFINITION;
            let f = |o: u32| -> Result<f32> { Ok(f32::from_bits(res.word(at + o)?)) };
            let blocks = collision::read_blocks(&res, at + 0x14)?;
            definitions.push(Definition {
                checksum: res.word(at)?,
                centre: [f(4)?, f(8)?, f(0xc)?],
                radius: f(0x10)?,
                collision: collision::decode_counted(
                    &blocks,
                    &mut map_material,
                    &mut losses.definitions,
                )?,
                mesh: res.half(at + 0xb0)? as i16,
                compression: res.half(at + 0xb2)? as i16,
            });
        }
    }
    drop(res);
    if none_used {
        collision_materials.push(CollisionMaterial {
            key: None,
            global_material: -1,
            global_name: String::new(),
        });
    }

    let mut placements = Vec::new();
    for p in block(&sbsp.root, "instanced_geometry_instances")? {
        let c = floats::<3>(p, "world_bounding_sphere_center")?;
        placements.push(Placement {
            scale: p
                .float("scale")
                .ok_or_else(|| invalid("placement has no scale"))?,
            basis: [floats(p, "forward")?, floats(p, "left")?, floats(p, "up")?],
            position: floats(p, "position")?,
            definition: int(p, "instance_definition_index")? as i16,
            flags: int(p, "flags")? as u16,
            sphere: (
                c,
                p.float("world_bounding_sphere_radius")
                    .ok_or_else(|| invalid("no sphere radius"))?,
            ),
            lightmap_texcoords: int(p, "lightmap_texcoord_block_index")? as i16,
        });
    }
    let cluster_boxes: Vec<[f32; 6]> = block(&sbsp.root, "clusters")?
        .iter()
        .map(|c| {
            let [x, y, z] = [
                floats::<2>(c, "bounds_x")?,
                floats::<2>(c, "bounds_y")?,
                floats::<2>(c, "bounds_z")?,
            ];
            Ok([x[0], x[1], y[0], y[1], z[0], z[1]])
        })
        .collect::<Result<_>>()?;
    let cluster_meshes: Vec<i16> = block(&sbsp.root, "clusters")?
        .iter()
        .map(|c| int(c, "mesh_index").map(|v| v as i16))
        .collect::<Result<_>>()?;
    let leaf_clusters: Vec<u16> = block(&sbsp.root, "leaves")?
        .iter()
        .map(|l| {
            let c = int(l, "cluster")?;
            usize::try_from(c)
                .ok()
                .filter(|&c| c < cluster_boxes.len())
                .map(|c| c as u16)
                .ok_or_else(|| invalid(format!("a collision leaf names cluster {c}")))
        })
        .collect::<Result<_>>()?;
    if leaf_clusters.len() != collision.leaves.len() {
        return Err(invalid(format!(
            "{} leaf clusters for {} collision leaves",
            leaf_clusters.len(),
            collision.leaves.len()
        )));
    }

    let mesh = |i: i16| -> Result<&MeshDef> {
        meshes
            .get(i as usize)
            .ok_or_else(|| invalid(format!("mesh {i} of {}", meshes.len())))
    };
    let mut pieces = Vec::new();
    let mut h1_meshes = Vec::new();
    // Per converted mesh, whether it is an instance's (the decals' flags
    // keep some off the structure or the instances).
    let mut instance_meshes = Vec::new();
    let mut source = Counts::default();
    // Each render method's path, for a water surface's look.
    let method_paths: Vec<String> = materials.iter().map(|m| m.path.clone()).collect();
    let render_method_path = |k: i16| usize::try_from(k).ok().and_then(|k| method_paths.get(k).cloned()).unwrap_or_default();
    // A source mesh's piece (an instance split over clusters is one piece
    // a cluster), drawn through `chart` ([`chart_of`], read off the whole
    // source mesh).
    let mut add = |src: Source,
                   cluster: u16,
                   m: geometry::Mesh,
                   place: Option<&Placement>,
                   lightmap_texture: Option<i16>,
                   chart: crate::shader::Chart,
                   pieces: &mut Vec<Piece>|
     -> Result<()> {
        pieces.push(Piece {
            source: src,
            cluster,
            vertices: m.vertices.len(),
            triangles: m.triangle_count(),
            lightmap_texture,
        });
        let vertices: Vec<h1s::Vertex> = m.vertices.iter().map(|v| to_h1(v, place)).collect();
        let mut by: BTreeMap<i16, Vec<[u32; 3]>> = BTreeMap::new();
        for p in &m.parts {
            if p.material < 0 || p.material as usize >= materials.len() {
                return Err(invalid(format!(
                    "{src:?}: part material {} of {}",
                    p.material,
                    materials.len()
                )));
            }
            by.entry(p.material).or_default().extend(&p.triangles);
        }
        for (mat, triangles) in by {
            let mat = chart_slot(&mut materials, mat as usize, chart, prefix);
            instance_meshes.push(matches!(src, Source::Instance(_)));
            h1_meshes.push((
                mat,
                h1s::Mesh {
                    shader: materials[usize::from(mat)].key.path.clone(),
                    page: None,
                    cluster,
                    vertices: vertices.clone(),
                    triangles,
                },
            ));
        }
        Ok(())
    };
    let mut left_out = BTreeMap::new();
    if losses.structure.joined_panes > 0 {
        left_out.insert(PANES_JOINED.to_owned(), losses.structure.joined_panes);
    }
    let mut water = Vec::new();
    for (c, &mi) in cluster_meshes.iter().enumerate() {
        if mi < 0 {
            continue;
        }
        let mut m = geometry::decode_mesh(&buffers, mesh(mi)?, None, None)?;
        structure_streams(&m, &mut left_out);
        let tex = lit_clusters.get(c).copied().filter(|&t| t >= 0);
        let method = |k: i16| render_method_path(k);
        water.extend(crate::water::split(&mut m, mesh(mi)?, c as u32, tex.map(|t| t as u32), &method)?);
        source.vertices += m.vertices.len();
        source.triangles += m.triangle_count();
        let chart = chart_of(tex, false, &m);
        add(Source::Cluster(c), c as u16, m, None, tex, chart, &mut pieces)?;
    }
    let mut instance_report = instance_clusters::Report::default();
    for (i, p) in placements.iter().enumerate() {
        let d = definitions
            .get(p.definition as usize)
            .ok_or_else(|| invalid(format!("placement {i} names definition {}", p.definition)))?;
        if d.mesh < 0 {
            continue;
        }
        let k = compression.get(d.compression as usize).ok_or_else(|| {
            invalid(format!(
                "definition {} names compression {}",
                p.definition, d.compression
            ))
        })?;
        let uv = if p.lightmap_texcoords >= 0 {
            let b = *instance_uvs
                .get(p.lightmap_texcoords as usize)
                .ok_or_else(|| {
                    invalid(format!(
                        "placement {i} names lightmap coordinates {}",
                        p.lightmap_texcoords
                    ))
                })?;
            (b >= 0).then_some(b as usize)
        } else {
            None
        };
        let mut m = geometry::decode_mesh(&buffers, mesh(d.mesh)?, Some(k), uv)?;
        structure_streams(&m, &mut left_out);
        let near = cluster_of(&cluster_boxes, p.sphere.0);
        let tex = lit_instances.get(i).copied().filter(|&t| t >= 0);
        // The instance's water parts join the water pack, moved by the
        // placement, like a cluster's (docs/games/h3/geometry.md,
        // "Instanced geometry").
        let method = |k: i16| render_method_path(k);
        let mut placed = crate::water::split(&mut m, mesh(d.mesh)?, u32::from(near), tex.map(|t| t as u32), &method)?;
        crate::water::place(&mut placed, p);
        let per_vertex = if tex.is_none() { vertex_lit.get(&i).copied() } else { None };
        atlas_lit(Source::Instance(i), &mut m, per_vertex)?;
        source.vertices += m.vertices.len();
        source.triangles += m.triangle_count();
        let chart = chart_of(tex, per_vertex.is_some(), &m);
        // Each triangle goes to the clusters it lies in, so the instance
        // draws from whichever of them the portal flood reaches; its water
        // takes the cluster most of its triangles took.
        let split = instance_clusters::split(m, |q| p.point(q), &collision, &leaf_clusters, near);
        for w in &mut placed {
            w.surface.cluster = u32::from(split.home);
        }
        water.extend(placed);
        instance_report.add(split.report);
        for (cluster, m) in split.pieces {
            add(Source::Instance(i), cluster, m, Some(p), tex, chart, &mut pieces)?;
        }
    }

    // The scenario's decals: projected onto the meshes, appended as meshes
    // of their own materials, after every other (docs/games/h3/decals.md).
    let instances_from = instance_meshes.iter().position(|&i| i).unwrap_or(instance_meshes.len());
    let decals = crate::decals::place(&mut set.main, &scnr.root, &sbsp.root, prefix, &mut materials, &mut h1_meshes, instances_from)?;

    let (mut material_of, mut meshes_out): (Vec<u16>, Vec<h1s::Mesh>) = h1_meshes.into_iter().unzip();
    let flipped = h1s::fix_winding(&mut meshes_out);
    // The plants seen from afar or on walls, after the winding is settled:
    // a plant's normals say nothing of it (docs/games/h3/plants.md).
    let plants = match crate::plants::field::read(set, sbsp_ref.datum, &sbsp.root) {
        Err(why) => crate::plants::field::Report::lost(&why),
        Ok(field) => {
            let page = crate::plants::field::pages(set, lit)?;
            for (material, mesh) in field.meshes(page, prefix, flipped, &mut materials)? {
                material_of.push(material);
                meshes_out.push(mesh);
            }
            let (sun, exposure) = crate::plants::field::light(set, &scnr.root, bsp)?;
            field.report(exposure, sun.as_ref())
        }
    };
    let n_clusters = cluster_boxes.len();
    // Each cluster's triangles in retail sections: the first is its
    // section; more than one makes the level wide ([`Converted::overflow`]).
    let mut sections = Vec::with_capacity(n_clusters);
    let mut overflow = Vec::new();
    for c in 0..n_clusters {
        let mine: Vec<usize> = (0..meshes_out.len())
            .filter(|&i| usize::from(meshes_out[i].cluster) == c)
            .collect();
        let mut packed = h1s::pack_order(&meshes_out, &material_of, mine).into_iter();
        sections.push(packed.next().unwrap_or_default());
        overflow.extend(packed.map(|s| (c as u16, s)));
    }

    // A collidable placement with a scale other than 1 takes a copy of its
    // definition scaled to match, one per distinct (definition, scale),
    // and scale 1: the Havok instance transform has no scale. The render
    // geometry is already baked at the placement's scale.
    let mut copies: BTreeMap<(i16, u32), i16> = BTreeMap::new();
    for p in placements.iter_mut() {
        let Some(d) = definitions.get(p.definition as usize) else {
            continue;
        };
        if !p.collidable() || d.collision.surfaces.is_empty() || (p.scale - 1.0).abs() <= 1e-4 {
            continue;
        }
        let at = match copies.get(&(p.definition, p.scale.to_bits())) {
            Some(&at) => at,
            None => {
                let at = i16::try_from(definitions.len())
                    .map_err(|_| invalid("over 32767 instanced geometry definitions"))?;
                let copy = d.scaled(p.scale);
                definitions.push(copy);
                copies.insert((p.definition, p.scale.to_bits()), at);
                at
            }
        };
        p.definition = at;
        p.scale = 1.0;
    }
    let scaled_definitions = copies.len();

    // Each cluster's instance MOPP keys the collidable placements whose
    // sphere box reaches its box.
    let mut cluster_placements = vec![Vec::new(); sections.len()];
    for (i, p) in placements.iter().enumerate() {
        let collides = p.collidable()
            && definitions
                .get(p.definition as usize)
                .is_some_and(|d| !d.collision.surfaces.is_empty());
        if !collides {
            continue;
        }
        let (c, r) = p.sphere;
        for (k, b) in cluster_boxes.iter().enumerate() {
            if (0..3).all(|a| c[a] + r >= b[2 * a] && c[a] - r <= b[2 * a + 1]) {
                cluster_placements[k]
                    .push(u16::try_from(i).map_err(|_| invalid("over 65535 placements"))?);
            }
        }
    }

    let bounds = world_bounds(
        collision.vertices.iter().map(|v| v.point).chain(
            sections
                .iter()
                .chain(overflow.iter().map(|(_, s)| s))
                .flat_map(|s| s.vertices.iter().map(|v| v.position)),
        ),
        &cluster_boxes,
    )?;
    let (portals, lists) = crate::visibility::read(&sbsp.root, n_clusters, collision.planes.len())?;
    let vis = crate::visibility::build(portals, lists, &collision)?;
    let (entries, cluster_acoustics) = crate::acoustics::read(&set.main, &sbsp.root)?;
    let acoustics = crate::acoustics::convert(&entries, &cluster_acoustics, prefix)?;
    let cluster_slots: Vec<u8> = if camera_table.len() > 1 {
        source_slots
    } else {
        Vec::new()
    };
    Ok(Converted {
        sbsp: key(prefix, FourCC(*b"sbsp"), &sbsp_name),
        ltmp: key(prefix, FourCC(*b"ltmp"), &sbsp_name),
        pieces,
        sections,
        overflow,
        source_clusters: n_clusters,
        structure_slot: bsp as u32,
        leaf_clusters,
        collision,
        definitions,
        placements,
        cluster_placements,
        materials,
        collision_materials,
        bounds,
        checksum,
        source,
        flipped,
        losses,
        left_out,
        scaled_definitions,
        instance_clusters: instance_report,
        visibility: vis.visibility,
        rewound_portals: vis.rewound,
        acoustics,
        decals,
        plants,
        water,
        fogged: true,
        cluster_slots,
        camera_slots: if camera_table.len() > 1 { camera_table.len() } else { 0 },
        camera_lost,
        pathfinding: None,
    })
}

/// Lit per vertex (`per_vertex` is the first element and count): each
/// vertex's lightmap coordinates address its texel of the bundle's stream
/// atlas, the stream holding one texel a mesh vertex in order
/// (docs/games/h3/lighting.md, "Per-vertex SH"). Set on the whole source
/// mesh, before it is split over clusters.
fn atlas_lit(src: Source, m: &mut geometry::Mesh, per_vertex: Option<(u32, u32)>) -> Result<()> {
    let Some((first, count)) = per_vertex else {
        return Ok(());
    };
    if m.vertices.len() != count as usize {
        return Err(invalid(format!(
            "{src:?}: {} vertices lit by {count} per-vertex elements",
            m.vertices.len()
        )));
    }
    for (j, v) in m.vertices.iter_mut().enumerate() {
        v.lightmap = Some(level_packs::lightmap_bundle::atlas_coordinates(first + j as u32));
    }
    Ok(())
}

/// A source mesh's chart: the stream atlas when lit per vertex, else the
/// page its lightmap coordinates address whole, when it has a page and
/// every vertex has coordinates (docs/games/h3/lighting.md, "Draw to
/// chart"). Read off the whole mesh, so every piece of a split instance
/// draws through the same chart.
fn chart_of(lightmap_texture: Option<i16>, vertex_lit: bool, m: &geometry::Mesh) -> crate::shader::Chart {
    match lightmap_texture {
        _ if vertex_lit => crate::shader::Chart::Vertex,
        Some(t) if m.vertices.iter().all(|v| v.lightmap.is_some()) => crate::shader::Chart::Page(t as u32),
        _ => crate::shader::Chart::None,
    }
}

/// The material slot of `materials[mat]` drawn through `chart`: the
/// material itself for a placeholder; for a native material, the slot of
/// that render method with that chart, made on first use (the first chart
/// a material's parts use takes its own slot only when that is its chart,
/// so the chart-less key the collision materials name stays listed).
pub(crate) fn chart_slot(materials: &mut Vec<Material>, mat: usize, chart: crate::shader::Chart, prefix: &str) -> u16 {
    let m = &materials[mat];
    if m.native.is_err() || m.chart == chart {
        return mat as u16;
    }
    if let Some(i) = materials.iter().position(|o| o.path == m.path && o.native.is_ok() && o.chart == chart) {
        return i as u16;
    }
    let slot = Material {
        key: crate::shader::chart_key(prefix, &m.path, chart),
        chart,
        ..m.clone()
    };
    materials.push(slot);
    (materials.len() - 1) as u16
}

/// The global material name of the render method `r`, for the collision
/// material whose own global material index is `index`: the method's
/// `global_material_name`, or for a terrain (four names) the one whose
/// `global_material_index_<k>` is `index`.
pub(crate) fn render_method_material<R: Read + Seek>(
    set: &mut MapSet<R>,
    r: &h3_map::tag::TagRef,
    index: i16,
) -> Result<String> {
    let tag = set.main.read_typed(r.datum)?;
    let root = &tag.root;
    let id = if root.get("global_material_name").is_some() {
        int(root, "global_material_name")?
    } else if root.get("global_material_name_0").is_some() {
        let k = (0..4)
            .find(|k| root.int(&format!("global_material_index_{k}")) == Some(i64::from(index)))
            .ok_or_else(|| {
                invalid(format!(
                    "terrain render method {:?}: no global material has index {index}",
                    r.datum
                ))
            })?;
        int(root, &format!("global_material_name_{k}"))?
    } else {
        return Err(invalid(format!(
            "render method {:?} ({}) has no global material name",
            r.datum,
            tag.root.def.name
        )));
    };
    if id as u32 == 0 || id as u32 == u32::MAX {
        return Ok(String::new());
    }
    set.main
        .string_id(id as u32)
        .map(str::to_owned)
        .ok_or_else(|| invalid(format!("global material string {id:#x} does not resolve")))
}

/// The cluster whose box holds `p`, else the one whose box is nearest.
pub fn cluster_of(boxes: &[[f32; 6]], p: [f32; 3]) -> u16 {
    let gap = |b: &[f32; 6]| -> f32 {
        (0..3)
            .map(|a| (b[2 * a] - p[a]).max(p[a] - b[2 * a + 1]).max(0.0).powi(2))
            .sum()
    };
    boxes
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| gap(a).total_cmp(&gap(b)))
        .map_or(0, |(i, _)| i as u16)
}

/// Packs a unit vector as Halo 2's 11:11:10 (x in the low bits).
pub fn pack_normal(v: [f32; 3]) -> u32 {
    let q =
        |x: f32, scale: f32, mask: u32| ((x.clamp(-1.0, 1.0) * scale).round() as i32 as u32) & mask;
    q(v[0], 1023.0, 0x7ff) | q(v[1], 1023.0, 0x7ff) << 11 | q(v[2], 511.0, 0x3ff) << 22
}

/// A decoded vertex as the Halo 1 writer's, moved by `place`.
pub fn to_h1(v: &geometry::Vertex, place: Option<&Placement>) -> h1s::Vertex {
    let (p, n, b, t) = match place {
        Some(pl) => (
            pl.point(v.position),
            pl.direction(v.normal),
            pl.direction(v.binormal),
            pl.direction(v.tangent),
        ),
        None => (v.position, v.normal, v.binormal, v.tangent),
    };
    let normal = pack_normal(n);
    h1s::Vertex {
        position: p,
        frame: [normal, pack_normal(b), pack_normal(t)],
        texcoord: v.texcoord,
        lightmap: v.lightmap.unwrap_or([0.0; 2]),
        incident: normal,
    }
}

impl Converted {
    /// Triangles over every section, the overflow's included.
    pub fn triangles(&self) -> usize {
        self.all_sections().map(|(_, s)| s.indices.len() / 3).sum()
    }

    /// The atmosphere element every cluster names (`+0x6f`): the authored
    /// fog's, or none ([`Self::fogged`]).
    pub fn cluster_atmosphere(&self) -> u8 {
        if self.fogged { ATMOSPHERE_ELEMENT } else { NO_ATMOSPHERE }
    }

    /// Each section's `+0x6f`: the authored fog's element on a fogged
    /// level; else its camera atmosphere slot when the level's camera
    /// selection has more than one setting (the scenario's marked element
    /// of that slot, which draws no Halo 2 fog), else none.
    pub fn cluster_atmospheres(&self) -> Vec<u8> {
        if !self.fogged && self.camera_slots > 1 && self.cluster_slots.len() == self.sections.len() {
            return self.cluster_slots.clone();
        }
        vec![self.cluster_atmosphere(); self.sections.len()]
    }

    /// The `sbsp` and `ltmp` as store tags. Every material reference is a
    /// `Ref` to its placeholder key. `halo2_globals` are the names of Halo
    /// 2's global materials in order
    /// ([`h1_convert::materials::global_materials`]): each collision
    /// material's Halo 3 global material becomes the index of its Halo 2
    /// namesake ([`crate::materials`]). On a wide level the `wgeo` tag
    /// follows, keyed `<sbsp path>.wgeo`, out of the BSP region.
    pub fn to_store(&self, halo2_globals: &[String]) -> Result<Vec<Built>> {
        let Written { set, sbsp, ltmp, refs, root, light, wgeo } = self.written(halo2_globals)?;
        let raws: Vec<(Vec<u8>, u32)> =
            set.raw.iter().map(|b| (b.bytes.clone(), b.align)).collect();
        let sbsp_tag =
            Built::new_in(Game::Halo3, self.sbsp.clone(), &root, &raws, Some(sbsp), &refs, None)?
                .in_bsp_region();
        let ltmp_tag =
            Built::new_in(Game::Halo3, self.ltmp.clone(), &light, &[], Some(ltmp), &refs, None)?
                .in_bsp_region();
        let mut out = vec![sbsp_tag, ltmp_tag];
        if let Some(id) = wgeo {
            let block = match set.tag(id).map(|t| &t.payload) {
                Some(TagPayload::Built(b)) => b,
                _ => return Err(invalid("the wide writer left no wgeo")),
            };
            let key = TagKey::new(FourCC(level_geo::wgeo::GROUP), self.sbsp.path.clone());
            out.push(Built::new_in(Game::Halo3, key, block, &raws, Some(id), &refs, None)?);
        }
        Ok(out)
    }

    /// Whether the level is written wide: a cluster past one retail
    /// section ([`Self::overflow`]).
    pub fn is_wide(&self) -> bool {
        !self.overflow.is_empty()
    }

    /// Each cluster's sections: its first, then its overflow
    /// ([`wide::pieces`]).
    pub fn cluster_sections(&self, c: usize) -> Vec<&Section> {
        match self.sections.get(c) {
            Some(first) => wide::pieces(first, &self.overflow, c),
            None => Vec::new(),
        }
    }

    /// Every section with its cluster: the first of each, then the
    /// overflow.
    pub fn all_sections(&self) -> impl Iterator<Item = (usize, &Section)> {
        self.sections
            .iter()
            .enumerate()
            .chain(self.overflow.iter().map(|(c, s)| (usize::from(*c), s)))
    }

    /// Section `i` of [`Self::all_sections`]'s order.
    pub fn section_mut(&mut self, i: usize) -> Option<&mut Section> {
        let n = self.sections.len();
        match i.checked_sub(n) {
            None => self.sections.get_mut(i),
            Some(k) => self.overflow.get_mut(k).map(|(_, s)| s),
        }
    }

    /// Cluster `c`'s render bounds over all its sections, `[x min, x max,
    /// y min, y max, z min, z max]`; zero for none.
    pub fn cluster_bounds(&self, c: usize) -> [f32; 6] {
        h1s::bounds(
            self.cluster_sections(c)
                .into_iter()
                .flat_map(|s| s.vertices.iter().map(|v| v.position)),
        )
    }

    /// Each cluster as written wide ([`wide::cluster`]); refused naming the
    /// cluster.
    fn wide_clusters(&self) -> Result<Vec<wide::Cluster>> {
        if let Some((c, _)) = self.overflow.iter().find(|(c, _)| usize::from(*c) >= self.sections.len()) {
            return Err(invalid(format!(
                "{}: a section names cluster {c} of {}",
                self.sbsp.path,
                self.sections.len()
            )));
        }
        (0..self.sections.len())
            .map(|c| {
                wide::cluster(&self.cluster_sections(c), |m| self.part_kind(m))
                    .map_err(|e| invalid(format!("{}: cluster {c}: {e}", self.sbsp.path)))
            })
            .collect()
    }

    /// Material `m`'s part kind (opaque when there is none).
    fn part_kind(&self, m: u16) -> u16 {
        self.materials.get(usize::from(m)).map_or(PART_KIND, |m| m.part_kind)
    }

    /// The `sbsp` root and `ltmp` payload as written, before they are laid
    /// out as store tags.
    pub fn written(&self, halo2_globals: &[String]) -> Result<Written> {
        let mut refs = Refs::new();
        let mut set = TagSet::new(CacheType::Multiplayer, "halo3", &self.sbsp.path);
        for g in [b"sbsp", b"ltmp"] {
            set.add_group(FourCC(*g), None, None);
        }
        let sbsp = set
            .add_tag(FourCC(*b"sbsp"), &self.sbsp.path, TagPayload::Empty)
            .map_err(|e| invalid(e.to_string()))?;
        let ltmp = set
            .add_tag(FourCC(*b"ltmp"), &self.ltmp.path, TagPayload::Empty)
            .map_err(|e| invalid(e.to_string()))?;

        let mut t = Templates::default();
        for m in &self.materials {
            let id = refs.id(&m.key);
            let mut head = [0u8; 16];
            head[8..12].copy_from_slice(&m.key.group.as_u32().to_le_bytes());
            head[12..16].copy_from_slice(&id.0.to_le_bytes());
            t.material_heads.push(head);
            t.part_kinds.push(m.part_kind);
        }
        let names: Vec<&str> = self
            .collision_materials
            .iter()
            .map(|m| m.global_name.as_str())
            .collect();
        let globals = crate::materials::indices(&names, halo2_globals)?;
        for (m, global) in self.collision_materials.iter().zip(globals) {
            let mut row = [0u8; COLLISION_MATERIAL];
            row[8..10].copy_from_slice(&global.to_le_bytes());
            row[10..12].copy_from_slice(&(-1i16).to_le_bytes());
            let id = m.key.as_ref().map_or(TagId::NULL, |k| refs.id(k));
            let group = m.key.as_ref().map_or(SHADER, |k| k.group);
            row[12..16].copy_from_slice(&group.as_u32().to_le_bytes());
            row[16..20].copy_from_slice(&id.0.to_le_bytes());
            t.collision_materials.push(row);
        }
        let materials: Vec<usize> = (0..self.materials.len()).collect();
        // Each cluster's background sound and sound environment; the
        // palettes are put in place of the writer's below.
        let sound = Sound {
            clusters: self.acoustics.clusters.clone(),
            leaves: self.leaf_clusters.clone(),
            ..Sound::default()
        };
        let visibility = self.visibility.clone();
        // Every cluster takes its fog from the scenario's atmosphere element
        // 0, the level's authored fog (`crate::scenario`, cluster +0x6f);
        // with none authored, from no element (its sky's, which has none).
        let atmosphere = self.cluster_atmospheres();
        let mopp = self.level_mopp()?;
        // A wide level gives the writer each cluster's proxy, whose block
        // is cut to the part table below ([`wide`]).
        let wide = if self.is_wide() { Some(self.wide_clusters()?) } else { None };
        let proxies: Option<Vec<Section>> =
            wide.as_ref().map(|w| w.iter().map(|c| c.proxy.clone()).collect());
        let s = Structure {
            collision: &self.collision,
            collision_materials: self.collision_materials.len(),
            sections: proxies.as_deref().unwrap_or(&self.sections),
            materials: &materials,
            bounds: self.bounds,
            // Halo 3's structure keeps no vehicle floor or ceiling.
            vehicle_limits: (0.0, 0.0),
            mopp: &mopp,
            checksum: self.checksum,
            templates: &t,
            lightmap_bitmap: TagId::NULL,
            sound: &sound,
            visibility: &visibility,
            atmosphere: &atmosphere,
        };
        s.write(&mut set, sbsp, ltmp)?;
        let mut root = match set
            .tag_mut(sbsp)
            .map(|t| std::mem::replace(&mut t.payload, TagPayload::Empty))
        {
            Some(TagPayload::Built(b)) => b,
            _ => return Err(invalid("the structure writer left no sbsp")),
        };
        crate::acoustics::put_structure_palettes(&mut root, self.acoustics.palettes(|k| refs.id(k)));
        self.write_instances(&mut root)?;
        if let Some(pf) = &self.pathfinding {
            if pf.checksum != self.checksum || pf.instance_refs.len() != self.placements.len() {
                return Err(invalid("navigation checksum or placement count does not match BSP"));
            }
            if let Some(error) = pf.validate(Some(self.collision.surfaces.len())).first() {
                return Err(invalid(format!("navigation: {error}")));
            }
            let element = pathfind::build::element(pf).map_err(invalid)?;
            root.block(tags::pathfinding::SBSP_PATHFINDING_FIELD as u32, 1, element);
        }
        let light = match set.tag(ltmp).map(|t| &t.payload) {
            Some(TagPayload::Built(b)) => b.clone(),
            _ => return Err(invalid("the structure writer left no ltmp")),
        };
        let wgeo = match &wide {
            None => None,
            Some(w) => Some(self.write_wide(&mut set, &mut root, w)?),
        };
        // The writer leaves a zeroed element for a level with no plants.
        if let Some(cache) = self.plants.block(sbsp, &mut set)? {
            let at = tags::decorators::CACHE_BLOCK as u32;
            root.fixups.retain(|f| f.offset != at);
            root.block(at, 1, cache);
        }
        Ok(Written { set, sbsp, ltmp, refs, root, light, wgeo })
    }

    /// The wide half of [`Self::written`]: each cluster's proxy block cut
    /// to its part table, the leaf runs emptied ([`wide::apply`]), and the
    /// `wgeo` tag added, named as the `sbsp`: every cluster's section, then
    /// a none per instanced definition (they have no render geometry).
    fn write_wide(&self, set: &mut TagSet, root: &mut Block, clusters: &[wide::Cluster]) -> Result<TagId> {
        let what = &self.sbsp.path;
        let cuts = clusters
            .iter()
            .enumerate()
            .map(|(c, w)| {
                wide::cut(&w.proxy, &w.wide, |m| self.part_kind(m))
                    .map_err(|e| invalid(format!("{what}: cluster {c}: {e}")))
            })
            .collect::<Result<Vec<_>>>()?;
        wide::apply(set, root, &cuts).map_err(|e| invalid(format!("{what}: {e}")))?;
        let sections: Vec<level_geo::WideSection> = clusters
            .iter()
            .map(|c| c.wide.clone())
            .chain(std::iter::repeat_n(level_geo::WideSection::none(), self.definitions.len()))
            .collect();
        wide::add_tag(set, what, self.structure_slot, &sections).map_err(|e| invalid(format!("{what}: {e}")))
    }

    fn physics_instances(&self) -> h1_convert::instances::Instances<&Bsp> {
        use h1_convert::instances as physics;
        physics::Instances {
            definitions: self.definitions.iter().map(|d| physics::Definition {
                checksum: d.checksum,
                centre: d.centre,
                radius: d.radius,
                collision: &d.collision,
            }).collect(),
            placements: self.placements.iter().map(|p| physics::Placement {
                scale: p.scale,
                basis: p.basis,
                position: p.position,
                definition: p.definition,
                collidable: p.collidable(),
                sphere: p.sphere,
            }).collect(),
        }
    }

    /// The level MOPP keys both terrain surfaces and collidable instances.
    pub fn level_mopp(&self) -> Result<Vec<u8>> {
        Ok(self.physics_instances().level_mopp(&self.collision).map_err(h1_convert::Error::from)?)
    }

    /// Instanced collision, BSP physics slots and per-cluster MOPPs.
    pub fn write_instances(&self, root: &mut Block) -> Result<()> {
        Ok(self
            .physics_instances()
            .write_instances(root, TagId::NULL, &self.cluster_placements)
            .map_err(h1_convert::Error::from)?)
    }
}
