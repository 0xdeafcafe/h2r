//! One structure BSP of a Halo 2 map read into a scene
//! (docs/apps/studio/structure-import.md, "Export").
//!
//! The scene is in the game's space as it is: Z up, with a world unit of
//! 3.048 metres, which [`crate::glb::write`] turns and scales. Each cluster
//! section is a mesh named `cluster_<i>` and each placed instance a mesh
//! named `instance_<i>`, holding its drawn parts' vertices end to end.
//! Each distinct shader is one material, named by the shader's tag path
//! and pictured by its base map: the first of its bitmaps whose name
//! reads as a diffuse map. Transparent parts are kept. A shader without a
//! decodable base map has no picture and adds a note.
//!
//! The collision is the mesh [`COLLISION_MESH`]: each collision surface's
//! ring, the structure's own and every rigid placed instance's moved into
//! the world, as a fan wound as the surface faces, its material named by
//! the surface's collision material and flags ([`collision_name`]). The
//! portals are the mesh [`PORTAL_MESH`]: each portal's polygon as a fan,
//! named `+portal` with its flags ([`portal_name`]). The build reads both back (`crate::build`).

use std::collections::HashMap;
use std::io::{Read, Seek};

use assets::ResourceFiles;
use level_geo::store::StructureSections;
use map::{Map, TagId};
use scenario_edit::collision_view::{CollisionSurface, instance_surfaces, structure_collision, surfaces_of};
use scenario_edit::geometry::{WorldPart, bsp_shaders, scenario_bsps, section_parts};
use scenario_edit::scene::{BitmapRole, bitmap_role, decode_bitmap, shader_bitmaps};
use tags::geometry::{RawSource, TagView};
use tags::structure::StructureRender;

use crate::scene::{Material, Mesh, Picture, Scene, Triangle, Up};
use crate::{Error, Result};

/// Metres to a world unit.
const METRES_PER_UNIT: f32 = 3.048;

/// The name of the mesh that holds a level's collision.
pub const COLLISION_MESH: &str = "collision";
/// The name of the mesh that holds a level's portals.
pub const PORTAL_MESH: &str = "portals";

/// `sbsp +0x0c`: the collision material block, `0x14` bytes a row, the
/// shader's tag ID at `+0x10`.
const COLLISION_MATERIALS: usize = 0x0c;
const COLLISION_MATERIAL_SIZE: usize = 0x14;
const COLLISION_MATERIAL_SHADER: usize = 0x10;
/// `sbsp +0x5c`: the portal block, `0x24` bytes a portal: its collision
/// plane at `+0x04`, flags at `+0x18`, its polygon at `+0x1c` (12 bytes a
/// corner) (`scene_extract::visibility::graph::layout`,
/// `h1_convert::clusters::Portal`).
const PORTALS: usize = 0x5c;
const PORTAL_SIZE: usize = 0x24;
const PORTAL_PLANE: usize = 0x04;
const PORTAL_FLAGS: usize = 0x18;
const PORTAL_VERTICES: usize = 0x1c;

/// Collision surface flags (`tags::collision::Surface::flags`).
const SURFACE_TWO_SIDED: u8 = 0x01;
const SURFACE_INVISIBLE: u8 = 0x02;
const SURFACE_CLIMBABLE: u8 = 0x04;
const SURFACE_BREAKABLE: u8 = 0x08;
const SURFACE_CONVEYOR: u8 = 0x20;
/// A collision surface with no material: a seam sealer.
const NO_MATERIAL: u16 = 0xffff;

/// Portal flags (`h1_convert::clusters::Portal::flags`).
const PORTAL_AMPERSAND: u32 = 0x1;
const PORTAL_CLOSED_BEHIND: u32 = 0x2;
const PORTAL_DOOR: u32 = 0x4;
const PORTAL_TILDE: u32 = 0x8;
const PORTAL_CLOSED_FRONT: u32 = 0x10;
const PORTAL_BRACE: u32 = 0x20;

/// What an export carries besides the drawn meshes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    /// The structure's collision, as [`COLLISION_MESH`].
    pub collision: bool,
    /// The structure's portals, as [`PORTAL_MESH`].
    pub portals: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            collision: true,
            portals: true,
        }
    }
}

/// One structure BSP as a scene.
pub struct Export {
    pub scene: Scene,
    /// The structure's tag path.
    pub bsp: String,
    /// What was left out or could not be read, a line each.
    pub notes: Vec<String>,
    /// Triangles of the drawn meshes (clusters and instances).
    pub drawn_triangles: usize,
    /// Triangles of [`COLLISION_MESH`], the instances' included.
    pub collision_triangles: usize,
    /// Collision surfaces of placed instances in [`COLLISION_MESH`].
    pub instance_collision_surfaces: usize,
    /// Portals written to [`PORTAL_MESH`].
    pub portals: usize,
}

/// Reads structure BSP number `bsp` (an index into the scenario's BSPs) as
/// a scene, with its collision and portals as `opts` asks. A section that
/// does not load is a note; a BSP with no drawn geometry is an error.
pub fn export<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    files: &mut ResourceFiles,
    bsp: usize,
    opts: &ExportOptions,
) -> Result<Export> {
    let ids = scenario_bsps(map).map_err(|e| Error::Read(e.to_string()))?;
    let id = *ids.get(bsp).ok_or_else(|| {
        Error::Read(format!("structure {bsp} of the scenario's {}", ids.len()))
    })?;
    let path = tag_path(map, id);
    let shaders = bsp_shaders(map, id).map_err(|e| Error::Read(format!("{path}: {e}")))?;
    let render =
        StructureRender::read(map, id).map_err(|e| Error::Read(format!("{path}: {e}")))?;
    let mut notes = Vec::new();
    // A wide map's sections are its `wgeo` tag's (docs/engine/wide-geometry.md).
    let sections = StructureSections::read(map, raw, id).map_err(|e| Error::Read(format!("{path}: {e}")))?;
    let materials = Some(render.material_count as usize);
    let place_none = |p| p;
    let mut groups: Vec<(String, Vec<WorldPart>)> = Vec::new();

    for (i, c) in render.clusters.iter().enumerate() {
        match sections.cluster(i, &c.geometry, raw, materials) {
            Ok(Some(s)) => match section_parts(&s, &shaders, None, None, &place_none, &place_none) {
                Some(parts) => groups.push((format!("cluster_{i}"), parts)),
                None => notes.push(format!("cluster {i}: vertices do not decode")),
            },
            Ok(None) => {}
            Err(e) => notes.push(format!("cluster {i}: {e}")),
        }
    }
    let mut defs = Vec::new();
    for (i, d) in render.instance_definitions.iter().enumerate() {
        defs.push(match sections.definition(i, &d.geometry, raw, materials) {
            Ok(s) => s,
            Err(e) => {
                notes.push(format!("instance definition {i}: {e}"));
                None
            }
        });
    }
    for (i, inst) in render.instances.iter().enumerate() {
        let Some(Some(s)) = usize::try_from(inst.definition)
            .ok()
            .and_then(|d| defs.get(d))
        else {
            continue;
        };
        if !inst.is_rigid() || inst.scale <= 0.0 {
            notes.push(format!("instance {i}: placement is not rigid"));
            continue;
        }
        let parts = section_parts(
            s,
            &shaders,
            None,
            None,
            &|p| inst.transform(p),
            &|n| inst.rotate(n),
        );
        match parts {
            Some(parts) => groups.push((format!("instance_{i}"), parts)),
            None => notes.push(format!("instance {i}: vertices do not decode")),
        }
    }

    let mut pictures: HashMap<TagId, Option<Picture>> = HashMap::new();
    let mut look = |shader: TagId| -> Material {
        let name = tag_path(map, shader);
        let picture = shader_picture(map, files, shader, &name, &mut pictures, &mut notes);
        Material {
            name,
            colour: [1.0; 4],
            picture,
            two_sided: false,
        }
    };
    let (mut materials, mut meshes) = assemble(&groups, &mut look);
    if meshes.is_empty() {
        return Err(Error::Read(format!("{path}: no geometry")));
    }
    let drawn_triangles = meshes.iter().map(|m| m.triangles.len()).sum();
    // The drawn side's test for a placement it keeps.
    let rigid: Vec<bool> = render.instances.iter().map(|i| i.is_rigid() && i.scale > 0.0).collect();
    let added = if opts.collision || opts.portals {
        extras(map, id, &path, opts, &rigid, &mut materials, &mut notes)
    } else {
        Added::default()
    };
    meshes.extend(added.meshes);
    let scene = Scene {
        up: Up::Z,
        metres: Some(METRES_PER_UNIT),
        materials,
        meshes,
        notes: Vec::new(),
    };
    Ok(Export {
        scene,
        bsp: path,
        notes,
        drawn_triangles,
        collision_triangles: added.collision_triangles,
        instance_collision_surfaces: added.instance_surfaces,
        portals: added.portals,
    })
}

/// The scene's materials by name, so a name is one material.
struct ByName(HashMap<String, u32>);

impl ByName {
    fn new(materials: &[Material]) -> Self {
        let index = materials.iter().enumerate().map(|(i, m)| (m.name.clone(), i as u32));
        Self(index.collect())
    }

    /// The material named `name`, added without a picture when new.
    fn get(&mut self, materials: &mut Vec<Material>, name: String) -> u32 {
        *self.0.entry(name).or_insert_with_key(|name| {
            materials.push(Material {
                name: name.clone(),
                colour: [1.0; 4],
                picture: None,
                two_sided: false,
            });
            materials.len() as u32 - 1
        })
    }
}

/// What [`extras`] adds: its meshes and the counts of what they hold.
#[derive(Default)]
struct Added {
    meshes: Vec<Mesh>,
    collision_triangles: usize,
    instance_surfaces: usize,
    portals: usize,
}

/// The collision and portal meshes `opts` asks for. What does not read is a
/// note. `rigid` is per placed instance whether the drawn side keeps it.
fn extras<R: Read + Seek>(
    map: &mut Map<R>,
    id: TagId,
    path: &str,
    opts: &ExportOptions,
    rigid: &[bool],
    materials: &mut Vec<Material>,
    notes: &mut Vec<String>,
) -> Added {
    let mut added = Added::default();
    let Some(address) = map.tag(id).ok().and_then(|t| t.location.as_ref().map(|l| l.address)) else {
        notes.push(format!("{path}: no payload: no collision or portals"));
        return added;
    };
    let bytes = match map.read_tag_bytes(id) {
        Ok(b) => b,
        Err(e) => {
            notes.push(format!("{path}: does not read: {e}: no collision or portals"));
            return added;
        }
    };
    let bsp = match structure_collision(&bytes, address) {
        Ok(b) => b,
        Err(e) => {
            notes.push(format!("{path}: collision does not read: {e}"));
            None
        }
    };
    let mut names = ByName::new(materials);
    if opts.collision {
        let mut surfaces = match &bsp {
            Some(b) => surfaces_of(0, b),
            None => Vec::new(),
        };
        if surfaces.is_empty() {
            notes.push(format!("{path}: the structure has no collision of its own"));
        }
        // Each placement's collision, moved into the world. A definition's
        // collision surfaces index the structure's collision materials
        // (`sbsp +0x0c`), the same rows as the structure's own surfaces, not
        // the render materials (`sbsp +0xa4`, `StructureRender::material_count`):
        // `h3_convert::structure::zone` rebases them by the collision
        // material count when it joins structures.
        match instance_surfaces(0, &bytes, address) {
            Ok(placed) => {
                let (kept, skipped) = rigid_only(placed, rigid);
                for i in skipped {
                    let note = format!("instance {i}: placement is not rigid");
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
                surfaces.extend(kept);
            }
            Err(e) => notes.push(format!("{path}: instance collision does not read: {e}")),
        }
        let rows = match collision_rows(&bytes, address) {
            Ok(r) => r,
            Err(e) => {
                notes.push(format!("{path}: collision materials do not read: {e}"));
                Vec::new()
            }
        };
        let map: &Map<R> = map;
        let shaders: Vec<Option<String>> =
            rows.iter().map(|&s| (s != TagId::NULL).then(|| tag_path(map, s))).collect();
        let c = collision_mesh(surfaces, &shaders, &mut names, materials, notes);
        if c.triangles > 0 {
            added.meshes.push(c.mesh);
            added.collision_triangles = c.triangles;
            added.instance_surfaces = c.instance_surfaces;
        } else {
            notes.push(format!("{path}: no collision surface has a polygon: no `{COLLISION_MESH}` mesh"));
        }
    }
    if opts.portals {
        match read_portals(&bytes, address) {
            Ok(list) if list.is_empty() => {}
            Ok(list) => {
                let planes = bsp.as_ref().map_or(&[][..], |b| b.planes.as_slice());
                let (mesh, n) = portal_mesh(&list, planes, &mut names, materials, notes);
                if n > 0 {
                    added.meshes.push(mesh);
                    added.portals = n;
                }
            }
            Err(e) => notes.push(format!("{path}: portals do not read: {e}")),
        }
    }
    added
}

/// The surfaces of the structure and of placements that `rigid` keeps, and
/// the placements left out, each once, in order. A placement past `rigid`
/// is left out.
fn rigid_only(surfaces: Vec<CollisionSurface>, rigid: &[bool]) -> (Vec<CollisionSurface>, Vec<usize>) {
    let mut skipped: Vec<usize> = Vec::new();
    let kept = surfaces
        .into_iter()
        .filter(|s| match s.instance {
            None => true,
            Some(i) if rigid.get(i).copied().unwrap_or(false) => true,
            Some(i) => {
                if !skipped.contains(&i) {
                    skipped.push(i);
                }
                false
            }
        })
        .collect();
    skipped.sort_unstable();
    (kept, skipped)
}

/// Per collision material row, its shader's tag ID.
fn collision_rows(bytes: &[u8], address: u32) -> std::result::Result<Vec<TagId>, tags::Error> {
    let view = TagView::new(bytes, address);
    let rows = view.block(view.bytes(), COLLISION_MATERIALS, COLLISION_MATERIAL_SIZE)?;
    Ok(rows
        .iter()
        .map(|r| {
            let s = COLLISION_MATERIAL_SHADER;
            TagId(u32::from_le_bytes([r[s], r[s + 1], r[s + 2], r[s + 3]]))
        })
        .collect())
}

/// A portal as the structure holds it.
struct RawPortal {
    plane: u32,
    flags: u32,
    points: Vec<[f32; 3]>,
}

fn read_portals(bytes: &[u8], address: u32) -> std::result::Result<Vec<RawPortal>, tags::Error> {
    let u32_at = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let view = TagView::new(bytes, address);
    let mut out = Vec::new();
    for e in view.block(view.bytes(), PORTALS, PORTAL_SIZE)? {
        let points = view
            .block(e, PORTAL_VERTICES, 12)?
            .iter()
            .map(|v| std::array::from_fn(|k| f32::from_bits(u32_at(v, k * 4))))
            .collect();
        out.push(RawPortal {
            plane: u32_at(e, PORTAL_PLANE),
            flags: u32_at(e, PORTAL_FLAGS),
            points,
        });
    }
    Ok(out)
}

/// The collision mesh and what it holds.
struct CollisionOut {
    mesh: Mesh,
    triangles: usize,
    /// Surfaces of placed instances written.
    instance_surfaces: usize,
}

/// `surfaces` as one mesh, each ring a fan wound as its surface faces,
/// named by `shaders`, the shader path of each collision material row.
fn collision_mesh(
    surfaces: Vec<CollisionSurface>,
    shaders: &[Option<String>],
    names: &mut ByName,
    materials: &mut Vec<Material>,
    notes: &mut Vec<String>,
) -> CollisionOut {
    let mut mesh = empty_mesh(COLLISION_MESH);
    let (mut short, mut no_shader, mut placed) = (0, 0, 0);
    let mut unnamed: std::collections::BTreeMap<u8, usize> = std::collections::BTreeMap::new();
    for s in surfaces {
        if s.ring.len() < 3 {
            short += 1;
            continue;
        }
        let shader = if s.material == NO_MATERIAL {
            None
        } else {
            match shaders.get(usize::from(s.material)).cloned().flatten() {
                Some(path) => Some(path),
                None => {
                    no_shader += 1;
                    Some(format!("collision_material_{}", s.material))
                }
            }
        };
        let (name, left) = collision_name(shader.as_deref(), s.flags);
        if left != 0 {
            *unnamed.entry(left).or_default() += 1;
        }
        let material = names.get(materials, name);
        placed += usize::from(s.instance.is_some());
        let facing = s.normal();
        let mut ring = s.ring;
        if dot(fan_normal(&ring), facing) < 0.0 {
            ring.reverse();
        }
        fan(&mut mesh, &ring, material);
    }
    if short > 0 {
        notes.push(format!("{short} collision surfaces with under 3 corners left out"));
    }
    if no_shader > 0 {
        notes.push(format!(
            "{no_shader} collision surfaces name a collision material with no shader: named `collision_material_<row>`"
        ));
    }
    for (bits, n) in unnamed {
        if bits == SURFACE_BREAKABLE {
            notes.push(format!(
                "{n} collision surfaces are breakable and one-sided: not named breakable (`-` makes a face two-sided)"
            ));
        } else {
            notes.push(format!("{n} collision surfaces have flags {bits:#04x} no name symbol carries"));
        }
    }
    let triangles = mesh.triangles.len();
    CollisionOut {
        mesh,
        triangles,
        instance_surfaces: placed,
    }
}

/// The portals as one mesh, each polygon a fan wound as its one-way flag
/// needs, and the portals it holds.
fn portal_mesh(
    portals: &[RawPortal],
    planes: &[tags::collision::Plane],
    names: &mut ByName,
    materials: &mut Vec<Material>,
    notes: &mut Vec<String>,
) -> (Mesh, usize) {
    let mut mesh = empty_mesh(PORTAL_MESH);
    let mut written = 0;
    for (i, p) in portals.iter().enumerate() {
        if p.points.len() < 3 {
            notes.push(format!("portal {i}: {} corners: left out", p.points.len()));
            continue;
        }
        let named = portal_name(p.flags);
        if named.both_one_way {
            notes.push(format!("portal {i}: closed from both sides: written as `~` (blocks sight)"));
        }
        if named.unnamed != 0 {
            notes.push(format!("portal {i}: flags {:#x} no name symbol carries", named.unnamed));
        }
        let mut ring = p.points.clone();
        if let Some(agree) = named.facing {
            match planes.get(p.plane as usize) {
                Some(tags::collision::Plane([x, y, z, _])) => {
                    if (dot(fan_normal(&ring), [*x, *y, *z]) > 0.0) != agree {
                        ring.reverse();
                    }
                }
                None => notes.push(format!("portal {i}: its plane does not read: one-way side as wound")),
            }
        }
        let material = names.get(materials, named.name);
        fan(&mut mesh, &ring, material);
        written += 1;
    }
    (mesh, written)
}

fn empty_mesh(name: &str) -> Mesh {
    Mesh {
        name: name.into(),
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        triangles: Vec::new(),
    }
}

/// Adds `ring` to `mesh` as a fan from its first corner.
fn fan(mesh: &mut Mesh, ring: &[[f32; 3]], material: u32) {
    let base = mesh.positions.len() as u32;
    mesh.positions.extend_from_slice(ring);
    for k in 1..ring.len().saturating_sub(1) as u32 {
        mesh.triangles.push(Triangle {
            vertices: [base, base + k, base + k + 1],
            material: Some(material),
        });
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The (unnormalised) normal of the fan of `ring`.
fn fan_normal(ring: &[[f32; 3]]) -> [f32; 3] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let mut sum = [0.0; 3];
    for k in 1..ring.len().saturating_sub(1) {
        let (a, b) = (sub(ring[k], ring[0]), sub(ring[k + 1], ring[0]));
        let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
    }
    sum
}

/// The material name of a collision surface of flags `flags`: `shader` (a
/// shader's tag path), or `+seamsealer` for a surface with no material,
/// then a symbol for each flag the name carries (`%` two-sided, `@`
/// invisible, `^` climbable, `>` conveyor, `-` breakable when two-sided; a
/// seam sealer's only `%`). Returns the name and the flags it leaves out.
pub fn collision_name(shader: Option<&str>, flags: u8) -> (String, u8) {
    let Some(shader) = shader else {
        let two = flags & SURFACE_TWO_SIDED;
        let name = if two != 0 { "+seamsealer%" } else { "+seamsealer" };
        return (name.into(), flags & !two);
    };
    let mut name = shader.to_string();
    let mut carried = 0;
    let symbols: [(u8, char); 4] = [
        (SURFACE_TWO_SIDED, '%'),
        (SURFACE_INVISIBLE, '@'),
        (SURFACE_CLIMBABLE, '^'),
        (SURFACE_CONVEYOR, '>'),
    ];
    for (bit, c) in symbols {
        if flags & bit != 0 {
            name.push(c);
            carried |= bit;
        }
    }
    // `-` reads as two-sided as well, so only a two-sided surface takes it.
    if flags & SURFACE_BREAKABLE != 0 && flags & SURFACE_TWO_SIDED != 0 {
        name.push('-');
        carried |= SURFACE_BREAKABLE;
    }
    (name, flags & !carried)
}

/// A portal's material name, read from its flags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortalName {
    /// `+portal` and its symbols: `&` 0x1, `<` 0x2 or 0x10, `|` 0x4, `~`
    /// 0x8, `}` 0x20.
    pub name: String,
    /// For a one-way portal, whether its polygon's winding agrees with its
    /// collision plane (0x2) or opposes it (0x10).
    pub facing: Option<bool>,
    /// Both one-way bits are set: written as `~`.
    pub both_one_way: bool,
    /// Flags the name does not carry.
    pub unnamed: u32,
}

/// The material name of a portal of flags `flags`.
pub fn portal_name(flags: u32) -> PortalName {
    let behind = flags & PORTAL_CLOSED_BEHIND != 0;
    let front = flags & PORTAL_CLOSED_FRONT != 0;
    let both_one_way = behind && front;
    let mut name = String::from("+portal");
    if flags & PORTAL_AMPERSAND != 0 {
        name.push('&');
    }
    let facing = (behind != front).then_some(behind);
    if facing.is_some() {
        name.push('<');
    }
    if flags & PORTAL_DOOR != 0 {
        name.push('|');
    }
    if flags & PORTAL_TILDE != 0 || both_one_way {
        name.push('~');
    }
    if flags & PORTAL_BRACE != 0 {
        name.push('}');
    }
    let known = PORTAL_AMPERSAND
        | PORTAL_CLOSED_BEHIND
        | PORTAL_DOOR
        | PORTAL_TILDE
        | PORTAL_CLOSED_FRONT
        | PORTAL_BRACE;
    PortalName {
        name,
        facing,
        both_one_way,
        unnamed: flags & !known,
    }
}

/// A tag's path as the map names it, or its ID when it has none.
fn tag_path<R: Read + Seek>(map: &Map<R>, id: TagId) -> String {
    map.tag(id)
        .ok()
        .and_then(|t| t.name.clone())
        .unwrap_or_else(|| format!("{id}"))
}

/// A shader's base map as a picture, decoding each bitmap once. A shader
/// without one adds a note.
fn shader_picture<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    shader: TagId,
    shader_name: &str,
    cache: &mut HashMap<TagId, Option<Picture>>,
    notes: &mut Vec<String>,
) -> Option<Picture> {
    let bitmaps = match shader_bitmaps(map, shader) {
        Ok((_, b)) => b,
        Err(e) => {
            notes.push(format!("{shader_name}: no bitmaps: {e}"));
            return None;
        }
    };
    let base = bitmaps.into_iter().find(|id| {
        map.tag(*id)
            .ok()
            .and_then(|t| t.name.clone())
            .is_some_and(|n| bitmap_role(&n) == BitmapRole::Diffuse)
    });
    let Some(base) = base else {
        notes.push(format!("{shader_name}: no base map"));
        return None;
    };
    if let std::collections::hash_map::Entry::Vacant(e) = cache.entry(base) {
        let leaf = tag_path(map, base);
        let leaf = leaf.rsplit('\\').next().unwrap_or(&leaf).to_string();
        let picture = decode_bitmap(map, files, base).map(|i| Picture {
            name: leaf,
            width: i.width,
            height: i.height,
            rgba: i.rgba,
        });
        e.insert(picture);
    }
    let picture = cache[&base].clone();
    if picture.is_none() {
        notes.push(format!("{shader_name}: base map does not decode"));
    }
    picture
}

/// Joins each group's parts into one mesh named for the group and lists
/// the distinct non-null shaders as materials, in first-use order, asking
/// `look` for each once. A group without triangles has no mesh. A mesh
/// keeps normals or coordinates only when every part has them.
pub fn assemble(
    groups: &[(String, Vec<WorldPart>)],
    look: &mut dyn FnMut(TagId) -> Material,
) -> (Vec<Material>, Vec<Mesh>) {
    let mut materials: Vec<Material> = Vec::new();
    let mut index: HashMap<TagId, u32> = HashMap::new();
    let mut meshes = Vec::new();
    for (name, parts) in groups {
        let mut mesh = Mesh {
            name: name.clone(),
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
        };
        let (mut normals, mut uvs) = (true, true);
        for part in parts.iter().filter(|p| !p.tris.is_empty()) {
            let n = part.positions.len();
            let base = mesh.positions.len() as u32;
            let material = (part.shader != TagId::NULL).then(|| {
                *index.entry(part.shader).or_insert_with(|| {
                    materials.push(look(part.shader));
                    materials.len() as u32 - 1
                })
            });
            normals &= part.normals.len() == n;
            uvs &= part.uvs.len() == n;
            mesh.positions.extend_from_slice(&part.positions);
            mesh.normals.extend_from_slice(&part.normals);
            mesh.uvs.extend_from_slice(&part.uvs);
            mesh.triangles.extend(part.tris.iter().map(|t| Triangle {
                vertices: t.map(|v| base + v),
                material,
            }));
        }
        if mesh.triangles.is_empty() {
            continue;
        }
        if !normals {
            mesh.normals.clear();
        }
        if !uvs {
            mesh.uvs.clear();
        }
        meshes.push(mesh);
    }
    (materials, meshes)
}

#[cfg(test)]
#[path = "level_tests.rs"]
mod tests;
