//! A scene to a structure (docs/apps/studio/structure-import.md, "The
//! build"): render faces, materials and collision, in the game's axes and
//! units.
//!
//! The build is deterministic: the same scene and options give the same
//! structure and report. Triangles are read in file order. A triangle that
//! is drawn joins a neighbour of its mesh and material into one four-corner
//! face when the two make one flat convex quad; collision is the colliding
//! triangles, joined and compiled by `collision-build`.
//!
//! A scene with a collision mesh (named `collision`, any case, Blender's
//! `.NNN` suffix allowed) gives the level's collision from that mesh: its
//! faces are never drawn and collide as their names say, and a drawn face
//! of any other mesh does not collide. Faces that are not drawn (`@`, `*`,
//! `+sky`, `+seamsealer`) still collide wherever they are.
//!
//! `+portal` faces cut the level into rooms (clusters): they are compiled
//! into the collision as splitters (`collision_build::build_zoned`), each
//! face goes to its room, cut where it crosses a portal. A level too big
//! for one room is cut by planes the build adds (`zone`). A scene whose
//! drawn meshes are named `cluster_<n>` (an exported level) has those
//! rooms instead, each face whole in its mesh's room (`named_zone`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use collision_build::from_render::{FromRender, from_render};
use collision_build::{Idle, Polygon, Zoned};
use content_kit::stage::brushed::{self, Brushed, Lighting, Material, MaterialProps, ZonePortal as RoomPortal, Zones};
use content_kit::stage::mesh::{Face, Mesh, Surface};
use content_kit::stage::texture::Image;
use content_kit::stage::timing::{self, Timing};
use tags::collision::Child;
use tags::repo::TagKey;

use crate::names::{self, Name, Special};
use crate::scene::{self, Scene, Up};
use crate::{Error, Result, picture};

use apart::{Apart, Solids};

/// The report's version.
pub const VERSION: u32 = 1;

/// Metres in a world unit.
pub(crate) const METRES_PER_UNIT: f32 = 3.048;
/// Triangles of less area than this, after scaling, are dropped.
const MIN_AREA: f32 = 1e-8;
/// Texture tile, in world units, for coordinates the file does not give.
const TILE: f32 = 2.56;
/// Most corners, and most indices, of the faces of one cluster.
const ROOM_CAP: usize = 65_535;
/// Most clusters of a structure (the stage's bound).
const MAX_ROOMS: usize = 512;
/// Rounds of automatic portals before a level too big for its rooms is
/// refused.
const AUTO_ROUNDS: usize = 6;
/// The share of a cap an automatic room is cut to.
const AUTO_FILL: f64 = 0.6;
/// A face stays whole in its largest cluster when what lies elsewhere is
/// under this share of its area and under `STRAY_AREA` square world units.
const STRAY: f64 = 0.02;
const STRAY_AREA: f64 = 0.02;
/// A cluster is a pocket when over this share of the one-sided surface
/// area its leaves see is seen from behind (`Zoned::behind`).
const POCKET: f64 = 0.25;
/// Steps off a face along its normal, in world units, tried for its
/// cluster when the face lies in no open leaf.
const NUDGE: [f32; 3] = [0.01, 0.05, 0.2];
/// Most corners of a portal polygon.
const PORTAL_CORNERS: usize = 64;
/// Portal flags (`sbsp` portal `+0x18`, `h1_convert::clusters::Portal`).
/// `&`:
const PORTAL_AMPERSAND: u32 = 0x1;
/// Closed to a camera behind the plane:
const PORTAL_CLOSED_BEHIND: u32 = 0x2;
/// `~`:
const PORTAL_TILDE: u32 = 0x8;
/// Closed to a camera in front of the plane:
const PORTAL_CLOSED_FRONT: u32 = 0x10;
/// `}`:
const PORTAL_BRACE: u32 = 0x20;
/// How far a corner may lie off the other triangle's plane, and the angle
/// between two normals, for two triangles to join.
const PLANAR: f32 = 1e-4;
const JOIN_COS: f32 = 0.999_961_9;
/// How far a portal triangle's corner may lie off the seed triangle's
/// plane and still be of its polygon (world units). A level's own portal
/// has corners up to about 0.01 off one plane; the compile triangulates
/// what is not planar within its own tolerance under the one input.
const PORTAL_PLANAR: f32 = 0.01;

/// What the build is told besides the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// World units to the file's: replaces the scene's own metres.
    pub scale: Option<f32>,
    /// Replaces the scene's up axis.
    pub up: Option<Up>,
    /// Largest side of a picture; larger ones are shrunk.
    pub max_picture: u32,
    /// Every placed object has collision of its own, also where the
    /// structure's could hold it. Off, only those it has no room for do:
    /// computer players do not walk on one that stands apart.
    pub objects_apart: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scale: None,
            up: None,
            max_picture: 1024,
            objects_apart: false,
        }
    }
}

/// The structure and what the build did.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub brushed: Brushed,
    pub report: Report,
}

/// One material of the scene, as the build took it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct MaterialRow {
    /// The name in the file.
    pub name: String,
    /// The name's base ([`names::Name::base`]).
    pub base: String,
    /// `shader`, `picture`, `dev` or `special`.
    pub kind: String,
    /// The base shader's path, for a `shader`.
    pub shader: Option<String>,
    /// The picture's size, for a `picture`.
    pub picture: Option<[u32; 2]>,
    /// Scene triangles of this material.
    pub triangles: usize,
}

/// What the build did, as the user reads it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Report {
    pub version: u32,
    pub meshes: usize,
    pub triangles: usize,
    /// Triangles dropped for having no area.
    pub degenerate: usize,
    /// Faces drawn, two-sided copies included.
    pub faces: usize,
    /// Pairs of triangles joined into one face.
    pub joined: usize,
    pub drawn_triangles: usize,
    pub drawn_vertices: usize,
    pub collision_polygons: usize,
    pub collision_surfaces: usize,
    /// Colliding polygons cut apart where they overlapped others on one
    /// plane.
    pub overlaps_cut: usize,
    /// Colliding polygons wholly under others on one plane, left out of
    /// collision.
    pub overlaps_covered: usize,
    /// Placed objects whose collision is their own, not in `collision_surfaces`.
    pub placed_objects: usize,
    /// The collision BSPs they have: one that has too many faces for one is in
    /// several.
    pub placed_parts: usize,
    /// The faces of those together, and the most any one has.
    pub placed_surfaces: usize,
    pub placed_largest: usize,
    /// Collision polygons that can be climbed (`^`).
    pub climbable: usize,
    /// Collision polygons that are not drawn (`@` and `*`).
    pub invisible: usize,
    /// World units to the file's.
    pub scale: f32,
    /// The up axis the file was read with: `y` or `z`.
    pub up: String,
    /// In world units: x min, x max, y min, y max, z min, z max.
    pub bounds: [f32; 6],
    pub materials: Vec<MaterialRow>,
    /// Triangles left out, by the reason.
    pub dropped: BTreeMap<String, usize>,
    /// Clusters (rooms) written.
    pub clusters: usize,
    /// Portals written.
    pub portals: usize,
    /// Input portal polygons, from `+portal` faces.
    pub portal_faces: usize,
    /// Input portal polygons that join no two rooms.
    pub idle_portals: usize,
    /// Why each idle portal joins nothing, in portal order.
    pub idle_leaks: Vec<IdleNote>,
    /// Portal planes the build added to cut rooms under the caps.
    pub auto_portals: usize,
    /// Faces cut where they cross from one room to another.
    pub faces_cut: usize,
    /// Faces in no open leaf, given the cluster beside them.
    pub faces_unplaced: usize,
    /// Clusters with a drawn face, sealed pockets with no portal, joined
    /// to the nearest room.
    pub clusters_folded: usize,
    /// Clusters of open space seen mostly from behind, inside solids:
    /// placed faces take them as solid and they become no room.
    pub pockets: usize,
    /// Rooms joined to their lightest neighbour to fit the 512 rooms a
    /// structure holds.
    pub rooms_joined: usize,
    /// Rooms taken from the names of drawn meshes named `cluster_<n>`:
    /// when any is so named, its faces are in that room and the collision
    /// leaves follow them; 0 when the rooms come from the portals alone.
    pub rooms_named: usize,
    /// With rooms by name: faces of other meshes given the room of the
    /// collision leaf beside their middle.
    pub faces_by_leaf: usize,
    /// With rooms by name: faces of other meshes in no open leaf, given
    /// the room of the nearest named face (also in `faces_unplaced`).
    pub faces_by_nearest: usize,
    /// With rooms by name: collision leaves with no named face in them,
    /// given a room through open space from a leaf with one.
    pub leaves_spread: usize,
    /// With rooms by name: collision leaves open space joins to no leaf
    /// with a room, given the room of the nearest named face.
    pub leaves_nearest: usize,
    /// Meshes named `collision`: when there are any, the collision comes
    /// from them and drawn faces do not collide.
    pub collision_meshes: usize,
    pub notes: Vec<String>,
    pub problems: Vec<String>,
    /// Wall time by stage: `gather`, `faces`, `placed` (the collision of placed
    /// objects, when there are any), `collision` (the collider's
    /// set-up), `compile` (every collision compile, `count` of them), `place`
    /// (faces into rooms, summed over the rounds; 0 for a level of one room)
    /// and `finish`.
    pub timings: Vec<Timing>,
}

/// Why an input portal joins no two rooms (`collision_build::Zoned::idle_why`),
/// in the file's units and axes.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct IdleNote {
    /// The portal's index among the `+portal` polygons.
    pub portal: usize,
    /// It lies in solid: no part of it is between two open leaves and
    /// wide enough to count.
    pub solid: bool,
    /// Open links on the fewest-links route from one side of it to the
    /// other (0 when `solid`).
    pub links: usize,
    /// The least area over perimeter of a link on the route, about half
    /// the narrowest gap's width (0 when `solid`).
    pub narrowest: f32,
    /// The middle of that link; the portal's centroid when `solid`.
    pub at: [f32; 3],
    /// The same measure on the widest way round: with gaps up to this
    /// left out the portal joins two rooms (0 when `solid`).
    pub widest: f32,
    /// The middle of the link of that width; the portal's centroid when
    /// `solid`.
    pub widest_at: [f32; 3],
}

/// The file's axes and units to the game's.
pub(crate) struct Space {
    y_up: bool,
    scale: f32,
}

impl Space {
    pub(crate) fn new(scene: &Scene, opts: &Options) -> Result<Self> {
        let scale = opts
            .scale
            .unwrap_or_else(|| scene.metres.unwrap_or(1.0) / METRES_PER_UNIT);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(Error::Build(format!("the scale {scale} is not a finite positive number")));
        }
        let y_up = opts.up.unwrap_or(scene.up) == Up::Y;
        Ok(Self { y_up, scale })
    }

    /// World units to the file's.
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// A direction in the game's axes.
    pub(crate) fn turn(&self, v: [f32; 3]) -> [f32; 3] {
        if self.y_up { [v[0], -v[2], v[1]] } else { v }
    }

    pub(crate) fn point(&self, p: [f32; 3]) -> [f32; 3] {
        self.turn(p).map(|c| c * self.scale)
    }

    /// A point in the game's axes and units back in the file's.
    pub(crate) fn back(&self, p: [f32; 3]) -> [f32; 3] {
        self.turn_back(p.map(|c| c / self.scale))
    }

    /// A direction in the game's axes back in the file's.
    pub(crate) fn turn_back(&self, v: [f32; 3]) -> [f32; 3] {
        if self.y_up { [v[0], v[2], -v[1]] } else { v }
    }
}

// Small vector maths.

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 0.0 { v.map(|c| c / l) } else { v }
}

/// The unit normal of the fan of `p`: a triangle's, or a flat polygon's.
fn fan_normal(p: &[[f32; 3]]) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for k in 1..p.len().saturating_sub(1) {
        let c = cross(sub(p[k], p[0]), sub(p[k + 1], p[0]));
        sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
    }
    unit(sum)
}

/// A triangle's area.
fn area(p: &[[f32; 3]; 3]) -> f32 {
    let c = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    0.5 * dot(c, c).sqrt()
}

/// The coordinates of a point on a face of normal `n`, projected along its
/// strongest axis (the rule of the block-out build).
fn texture_coordinates(p: [f32; 3], n: [f32; 3]) -> [f32; 2] {
    let a = n.map(f32::abs);
    if a[2] >= a[0] && a[2] >= a[1] {
        [p[0] / TILE, -p[1] / TILE]
    } else if a[0] >= a[1] {
        [p[1] / TILE, -p[2] / TILE]
    } else {
        [p[0] / TILE, -p[2] / TILE]
    }
}

// Materials.

/// What a scene material turns into.
enum Class {
    /// Not a surface of the structure's own: a special, or hidden by a
    /// symbol.
    Special,
    Shader(TagKey),
    Picture(brushed::Picture),
    Dev,
}

/// A scene material, read.
struct Resolved {
    name: Name,
    class: Class,
    two_sided: bool,
    /// The surface flags its collision has: two-sided, invisible,
    /// climbable ([`tags::collision::Surface::flags`]).
    flags: u8,
    no_shadow: bool,
}

/// The pictures made so far, so equal ones share and names stay unique.
#[derive(Default)]
struct Pictures {
    made: Vec<(String, brushed::Picture)>,
}

impl Pictures {
    fn make(&mut self, base: &str, p: &scene::Picture, m: &scene::Material, max: u32) -> brushed::Picture {
        let fitted = picture::fit(p, max);
        let image = Image {
            width: fitted.width,
            height: fitted.height,
            pixels: tint(&fitted.rgba, m.colour),
        };
        let stem = stem(base);
        let is_it = |q: &brushed::Picture| q.image == image && q.cut_out == m.cut_out;
        if let Some((_, q)) = self.made.iter().find(|(s, q)| *s == stem && is_it(q)) {
            return q.clone();
        }
        let name = self.unique(&stem);
        let made = brushed::Picture { name, image, cut_out: m.cut_out };
        self.made.push((stem, made.clone()));
        made
    }

    fn unique(&self, stem: &str) -> String {
        let mut k = 1;
        loop {
            let name = if k == 1 { stem.to_string() } else { format!("{stem}_{k}") };
            if !self.made.iter().any(|(_, q)| q.name == name) {
                return name;
            }
            k += 1;
        }
    }
}

/// A picture name from a base name: its last path segment (an exported
/// level names a material by its shader's tag path), `a-z 0-9 _` only.
pub fn stem(base: &str) -> String {
    let leaf = base.rsplit(['\\', '/']).next().unwrap_or(base);
    let s: String = leaf
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' { c } else { '_' })
        .collect();
    if s.is_empty() { "picture".into() } else { s }
}

/// `rgba` multiplied by `colour`; unchanged when that is white.
fn tint(rgba: &[u8], colour: [f32; 4]) -> Vec<u8> {
    if colour == [1.0; 4] {
        return rgba.to_vec();
    }
    rgba.chunks_exact(4)
        .flat_map(|px| {
            (0..4).map(move |i| (f32::from(px[i]) * colour[i]).round().clamp(0.0, 255.0) as u8)
        })
        .collect()
}

/// Collision surface flag: both sides collide (`tags::collision`).
const SURFACE_TWO_SIDED: u8 = 0x01;
/// Collision surface flag: not drawn.
const SURFACE_INVISIBLE: u8 = 0x02;
/// Collision surface flag: can be climbed.
const SURFACE_CLIMBABLE: u8 = 0x04;

/// The collision surface flags of a material named `name`.
pub(crate) fn surface_flags(name: &Name, two_sided: bool) -> u8 {
    let mut flags = 0;
    if two_sided {
        flags |= SURFACE_TWO_SIDED;
    }
    if name.invisible() {
        flags |= SURFACE_INVISIBLE;
    }
    if name.climbable() {
        flags |= SURFACE_CLIMBABLE;
    }
    flags
}

fn resolve(
    m: &scene::Material,
    shader: &dyn Fn(&str) -> Option<TagKey>,
    opts: &Options,
    pictures: &mut Pictures,
) -> Resolved {
    let name = names::parse(&m.name);
    let two_sided = name.two_sided() || m.two_sided;
    let flags = surface_flags(&name, two_sided);
    let class = if name.special.is_some() || !(name.drawn() || name.collides()) {
        Class::Special
    } else if let Some(key) = shader(&name.full()).or_else(|| shader(&name.base)) {
        Class::Shader(key)
    } else if let Some(p) = &m.picture {
        Class::Picture(pictures.make(&name.full(), p, m, opts.max_picture))
    } else {
        Class::Dev
    };
    Resolved {
        no_shadow: name.no_shadow(),
        name,
        class,
        two_sided,
        flags,
    }
}

/// The scene's materials resolved, then one more for triangles that name
/// none.
fn resolve_all(
    scene: &Scene,
    shader: &dyn Fn(&str) -> Option<TagKey>,
    opts: &Options,
) -> Vec<Resolved> {
    let mut pictures = Pictures::default();
    let mut out: Vec<Resolved> = scene
        .materials
        .iter()
        .map(|m| resolve(m, shader, opts, &mut pictures))
        .collect();
    out.push(Resolved {
        name: names::parse(""),
        class: Class::Dev,
        two_sided: false,
        flags: 0,
        no_shadow: false,
    });
    out
}

/// The structure's materials in first-use order.
struct Palette {
    list: Vec<Material>,
    /// Per material of `list`, its properties.
    props: Vec<MaterialProps>,
    /// Per resolved material, its index once used.
    slots: Vec<Option<u16>>,
}

impl Palette {
    fn new(resolved: usize) -> Self {
        Self {
            list: Vec::new(),
            props: Vec::new(),
            slots: vec![None; resolved],
        }
    }

    fn slot(&mut self, resolved: &[Resolved], i: usize) -> u16 {
        if let Some(s) = self.slots[i] {
            return s;
        }
        let m = match &resolved[i].class {
            Class::Shader(k) => Material::Base(k.clone()),
            Class::Picture(p) => Material::Picture(p.clone()),
            Class::Special | Class::Dev => Material::Stage(Surface::Ruler),
        };
        let props = MaterialProps {
            no_shadow: resolved[i].no_shadow,
        };
        let s = self.intern(m, props);
        self.slots[i] = Some(s);
        s
    }

    fn intern(&mut self, m: Material, props: MaterialProps) -> u16 {
        let i = (0..self.list.len()).find(|&k| self.list[k] == m && self.props[k] == props).unwrap_or_else(|| {
            self.list.push(m);
            self.props.push(props);
            self.list.len() - 1
        });
        u16::try_from(i).unwrap_or(u16::MAX)
    }
}

// Triangles.

/// A triangle that is drawn, collides, or both.
struct Tri {
    mesh: usize,
    /// Index into the resolved materials.
    res: usize,
    /// Its palette slot; `collision_build::NO_MATERIAL` for a sky or seam
    /// sealer.
    slot: u16,
    v: [u32; 3],
    pts: [[f32; 3]; 3],
    drawn: bool,
    collides: bool,
    /// The placed object it is solid for; `None`: the structure itself.
    object: Option<u32>,
}

/// What reading the triangles counted.
#[derive(Default)]
struct Counts {
    degenerate: usize,
    dropped: BTreeMap<String, usize>,
    per_material: Vec<usize>,
}

/// The meshes' positions and normals in the game's axes.
struct World {
    positions: Vec<Vec<[f32; 3]>>,
    normals: Vec<Vec<[f32; 3]>>,
}

fn world(scene: &Scene, space: &Space) -> World {
    World {
        positions: scene
            .meshes
            .iter()
            .map(|m| m.positions.iter().map(|&p| space.point(p)).collect())
            .collect(),
        normals: scene
            .meshes
            .iter()
            .map(|m| m.normals.iter().map(|&n| space.turn(n)).collect())
            .collect(),
    }
}

/// Why a triangle of this name is left out altogether.
fn reason(name: &Name) -> String {
    match name.special {
        Some(Special::Portal) => "portal".into(),
        Some(Special::Sky(_)) => "sky".into(),
        Some(Special::SeamSealer) => "seam sealer".into(),
        Some(Special::WeatherPoly) => "weatherpoly".into(),
        Some(Special::Media) => "media".into(),
        Some(Special::Unused) => "unused".into(),
        None => match name.symbols.iter().find(|c| ['$', '.', ';'].contains(c)) {
            Some('$') => "fog plane".into(),
            Some(c) => format!("ignored surface ({c})"),
            None => "hidden".into(),
        },
    }
}

/// A triangle of a `+portal` material: its material and corners.
type PortalTri = (usize, [[f32; 3]; 3]);

/// Whether a mesh named `name` is a collision mesh: `collision`, lower
/// case, without Blender's `.NNN` suffix.
pub(crate) fn is_collision_mesh(name: &str) -> bool {
    names::strip_duplicate(name.trim().to_lowercase().as_str()) == crate::level::COLLISION_MESH
}

/// Whether a triangle is drawn and collides. With a collision mesh in the
/// scene, its faces are not drawn and a drawn face elsewhere does not
/// collide.
fn uses(name: &Name, has_collision: bool, in_collision: bool) -> (bool, bool) {
    let (drawn, collides) = (name.drawn(), name.collides());
    if !has_collision {
        (drawn, collides)
    } else if in_collision {
        (false, collides)
    } else {
        (drawn, !drawn && collides)
    }
}

/// Every triangle that is kept, with its material taken into the palette,
/// and the portal triangles apart.
fn gather(
    scene: &Scene,
    world: &World,
    resolved: &[Resolved],
    palette: &mut Palette,
) -> (Vec<Tri>, Vec<PortalTri>, Counts) {
    let has_collision = scene.meshes.iter().any(|m| is_collision_mesh(&m.name));
    let none = resolved.len() - 1;
    let mut counts = Counts {
        per_material: vec![0; resolved.len()],
        ..Counts::default()
    };
    let mut tris = Vec::new();
    let mut portals = Vec::new();
    for (mi, mesh) in scene.meshes.iter().enumerate() {
        let in_collision = has_collision && is_collision_mesh(&mesh.name);
        for t in &mesh.triangles {
            let res = t.material.map_or(none, |m| m as usize);
            counts.per_material[res] += 1;
            let pts = t.vertices.map(|v| world.positions[mi][v as usize]);
            if area(&pts) < MIN_AREA {
                counts.degenerate += 1;
                continue;
            }
            if resolved[res].name.special == Some(Special::Portal) {
                portals.push((res, pts));
                continue;
            }
            let name = &resolved[res].name;
            let (drawn, collides) = uses(name, has_collision, in_collision);
            if !drawn && !collides {
                // A plain collision face that does not collide is a `!` one.
                let why = if in_collision && name.drawn() {
                    "collision face marked `!`".into()
                } else {
                    reason(name)
                };
                *counts.dropped.entry(why).or_insert(0) += 1;
                continue;
            }
            // A sky and a seam sealer collide with no material, as retail
            // levels' do, and take no palette slot.
            let closes = matches!(resolved[res].name.special, Some(Special::Sky(_) | Special::SeamSealer));
            let slot = if closes {
                collision_build::NO_MATERIAL
            } else {
                palette.slot(resolved, res)
            };
            tris.push(Tri {
                mesh: mi,
                res,
                slot,
                v: t.vertices,
                pts,
                drawn,
                collides,
                // What closes the level is the structure's, whoever has it.
                object: mesh.object.filter(|_| collides && !closes),
            });
        }
    }
    (tris, portals, counts)
}

// Faces.

/// One corner of a triangle or face.
#[derive(Clone, Copy)]
struct Corner {
    index: u32,
    p: [f32; 3],
    uv: [f32; 2],
}

fn corners(t: &Tri, mesh: &scene::Mesh) -> [Corner; 3] {
    let n = fan_normal(&t.pts);
    std::array::from_fn(|k| {
        let index = t.v[k];
        let uv = mesh
            .uvs
            .get(index as usize)
            .copied()
            .unwrap_or_else(|| texture_coordinates(t.pts[k], n));
        Corner {
            index,
            p: t.pts[k],
            uv,
        }
    })
}

/// A directed edge of `c`'s vertices at corner `k`.
fn edge(c: &[Corner; 3], k: usize) -> (u32, u32) {
    (c[k].index, c[(k + 1) % 3].index)
}

/// The quad two triangles make, corners ordered so that a fan from the
/// first gives back `a` and `b`; `None` when they do not make a flat
/// convex quad that shares its corners.
fn quad(a: &[Corner; 3], b: &[Corner; 3]) -> Option<[Corner; 4]> {
    for k in 0..3 {
        let (u, v) = edge(a, k);
        let Some(m) = (0..3).find(|&m| edge(b, m) == (v, u)) else {
            continue;
        };
        let (cu, cv, w, x) = (a[k], a[(k + 1) % 3], a[(k + 2) % 3], b[(m + 2) % 3]);
        let same = |p: Corner, q: Corner| p.uv == q.uv;
        if a.iter().any(|c| c.index == x.index)
            || !same(cu, b[(m + 1) % 3])
            || !same(cv, b[m])
        {
            return None;
        }
        let q = [cu, x, cv, w];
        return flat_convex(a, b, &q).then_some(q);
    }
    None
}

fn flat_convex(a: &[Corner; 3], b: &[Corner; 3], q: &[Corner; 4]) -> bool {
    let (pa, pb) = (a.map(|c| c.p), b.map(|c| c.p));
    let (na, nb) = (fan_normal(&pa), fan_normal(&pb));
    if dot(na, nb) < JOIN_COS {
        return false;
    }
    let off = |n: [f32; 3], origin: [f32; 3], p: [f32; 3]| dot(n, sub(p, origin)).abs();
    let near = q.iter().all(|c| off(na, pa[0], c.p) <= PLANAR && off(nb, pb[0], c.p) <= PLANAR);
    near && (0..4).all(|k| {
        let (p, n1, n2) = (q[k].p, q[(k + 1) % 4].p, q[(k + 2) % 4].p);
        dot(cross(sub(n1, p), sub(n2, n1)), na) > 1e-12
    })
}

/// The faces of one mesh's drawn triangles, each with the triangle it
/// starts from, and how many pairs joined.
fn join(tris: &[(&Tri, [Corner; 3])]) -> (Vec<(usize, Vec<Corner>)>, usize) {
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, (_, c)) in tris.iter().enumerate() {
        for k in 0..3 {
            let (u, v) = edge(c, k);
            edges.entry((u.min(v), u.max(v))).or_default().push(i);
        }
    }
    let mut used = vec![false; tris.len()];
    let (mut out, mut joined) = (Vec::new(), 0);
    for i in 0..tris.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let found = partner(tris, &edges, &used, i);
        match found {
            Some((j, q)) => {
                used[j] = true;
                joined += 1;
                out.push((i, q.to_vec()));
            }
            None => out.push((i, tris[i].1.to_vec())),
        }
    }
    (out, joined)
}

/// The lowest-numbered free triangle that joins triangle `i`, with the quad.
fn partner(
    tris: &[(&Tri, [Corner; 3])],
    edges: &HashMap<(u32, u32), Vec<usize>>,
    used: &[bool],
    i: usize,
) -> Option<(usize, [Corner; 4])> {
    let c = &tris[i].1;
    let mut candidates = BTreeSet::new();
    for k in 0..3 {
        let (u, v) = edge(c, k);
        if let Some(list) = edges.get(&(u.min(v), u.max(v))) {
            candidates.extend(list.iter().copied().filter(|&j| j > i && !used[j]));
        }
    }
    candidates
        .into_iter()
        .filter(|&j| tris[j].0.res == tris[i].0.res)
        .find_map(|j| quad(c, &tris[j].1).map(|q| (j, q)))
}

/// The faces built so far.
#[derive(Default)]
struct Faces {
    faces: Vec<Face>,
    material: Vec<u16>,
    /// Per face, the scene mesh it comes from.
    mesh: Vec<usize>,
    normals: Vec<Vec<[f32; 3]>>,
    joined: usize,
    drawn_triangles: usize,
    corners: usize,
}

impl Faces {
    fn push(&mut self, corners: &[Corner], normals: Vec<[f32; 3]>, slot: u16, two_sided: bool, mesh: usize) {
        let points: Vec<[f32; 3]> = corners.iter().map(|c| c.p).collect();
        let face = Face {
            normal: fan_normal(&points),
            points,
            uvs: corners.iter().map(|c| c.uv).collect(),
            surface: Surface::Ruler,
            bay: 0,
        };
        self.corners += corners.len();
        if two_sided {
            let mut back = face.clone();
            back.points.reverse();
            back.uvs.reverse();
            back.normal = back.normal.map(|c| -c);
            let back_normals: Vec<[f32; 3]> = normals.iter().rev().map(|n| n.map(|c| -c)).collect();
            self.corners += corners.len();
            self.add(face, normals, slot, mesh);
            self.add(back, back_normals, slot, mesh);
        } else {
            self.add(face, normals, slot, mesh);
        }
    }

    fn add(&mut self, face: Face, normals: Vec<[f32; 3]>, slot: u16, mesh: usize) {
        self.faces.push(face);
        self.material.push(slot);
        self.mesh.push(mesh);
        self.normals.push(normals);
    }
}

/// Every mesh's drawn triangles as faces.
fn make_faces(scene: &Scene, world: &World, tris: &[Tri], resolved: &[Resolved]) -> Faces {
    let mut out = Faces::default();
    // A mesh's triangles stand together.
    for of_mesh in tris.chunk_by(|a, b| a.mesh == b.mesh) {
        let mi = of_mesh[0].mesh;
        let mesh = &scene.meshes[mi];
        let drawn: Vec<(&Tri, [Corner; 3])> = of_mesh
            .iter()
            .filter(|t| t.drawn)
            .map(|t| (t, corners(t, mesh)))
            .collect();
        out.drawn_triangles += drawn.len();
        let (faces, joined) = join(&drawn);
        out.joined += joined;
        for (owner, face) in &faces {
            let tri = drawn[*owner].0;
            let normals = if world.normals[mi].is_empty() {
                Vec::new()
            } else {
                face.iter().map(|c| world.normals[mi][c.index as usize]).collect()
            };
            out.push(face, normals, tri.slot, resolved[tri.res].two_sided, mi);
        }
    }
    out
}


// Collision.

/// The colliding triangles as polygons, a group for each set of surface
/// flags (two-sided, invisible, climbable), in flag order; each polygon
/// carries its group's flags.
fn polygons(tris: &[&Tri], resolved: &[Resolved]) -> Vec<Polygon> {
    let groups: BTreeSet<u8> = tris
        .iter()
        .filter(|t| t.collides)
        .map(|t| resolved[t.res].flags)
        .collect();
    let mut out = Vec::new();
    for flags in groups {
        let (mut positions, mut triangles, mut materials) = (Vec::new(), Vec::new(), Vec::new());
        for t in tris.iter().filter(|t| t.collides && resolved[t.res].flags == flags) {
            let base = positions.len() as u32;
            positions.extend(t.pts);
            triangles.push([base, base + 1, base + 2]);
            materials.push(t.slot);
        }
        for mut p in from_render(&positions, &triangles, &materials, &FromRender::default()) {
            p.flags |= flags;
            out.push(p);
        }
    }
    out
}

/// Times a face the build still finds overlapping is left out and the
/// build tried again.
const OVERLAP_RETRIES: usize = 32;

/// The level's collision and what was done to make it compile.
struct Collision {
    bsp: tags::collision::Bsp,
    /// Polygons compiled.
    polygons: usize,
    /// Polygons cut apart where they overlapped others on one plane.
    cut: usize,
    /// Polygons wholly under others on one plane, left out.
    covered: usize,
    /// Polygons that can be climbed.
    climbable: usize,
    /// Polygons that are not drawn.
    invisible: usize,
    problems: Vec<String>,
}

/// A polygon's area.
fn polygon_area(p: &Polygon) -> f64 {
    if p.points.is_empty() {
        return 0.0;
    }
    let mut n = [0.0f64; 3];
    for (i, a) in p.points.iter().enumerate() {
        let b = p.points[(i + 1) % p.points.len()];
        let (a, b) = (a.map(f64::from), b.map(f64::from));
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
}

/// The colliding triangles that are no placed object's.
fn own(tris: &[Tri]) -> Vec<&Tri> {
    tris.iter().filter(|t| t.collides && t.object.is_none()).collect()
}

/// The polygons of [`own`], those that overlap on one plane cut apart. The
/// count and the build ask for the same.
fn own_apart(tris: &[Tri], resolved: &[Resolved]) -> Arc<collision_build::Disjoint> {
    static CUT: memo::Memo<Arc<collision_build::Disjoint>> = memo::Memo::new();
    CUT.get(memo::key(tris, resolved, false), || {
        Arc::new(collision_build::disjoint_welded(&polygons(&own(tris), resolved), collision_build::DEFAULT_WELD))
    })
}

/// How a structure's collision and a placed object's are built: their leaves
/// hold 23-bit first references (`Limits::STRUCTURE`), past retail's 16, and
/// their corners are welded before they are cut apart (`disjoint_welded`).
fn structure_limits() -> collision_build::Options {
    collision_build::Options {
        weld: collision_build::WELDED,
        limits: collision_build::Limits::STRUCTURE,
        ..Default::default()
    }
}

/// What `compile` makes of `polys`. A pair of polygons it still refuses for
/// overlapping loses its smaller one, with a problem that says where (`polys`
/// stand about `at`), up to [`OVERLAP_RETRIES`] times in all.
fn settle<T>(
    polys: &mut Vec<Polygon>,
    at: [f32; 3],
    retries: &mut usize,
    problems: &mut Vec<String>,
    compile: impl Fn(&[Polygon]) -> collision_build::Result<T>,
) -> collision_build::Result<T> {
    loop {
        match compile(polys) {
            Err(collision_build::Error::Overlap { a, b })
                if *retries < OVERLAP_RETRIES && a.max(b) < polys.len() =>
            {
                let drop = if polygon_area(&polys[b]) < polygon_area(&polys[a]) { b } else { a };
                let middle = centroid(&polys[drop].points);
                let [x, y, z] = std::array::from_fn(|a| middle[a] + at[a]);
                problems.push(format!(
                    "collision: a face at ({x:.2}, {y:.2}, {z:.2}) overlaps another on one plane and cannot be cut apart; left out of collision"
                ));
                polys.remove(drop);
                *retries += 1;
            }
            other => return other,
        }
    }
}

/// The structure's own colliding polygons, compiled as often as the rooms need.
struct Collider {
    polys: Vec<Polygon>,
    cut: usize,
    covered: usize,
    retries: usize,
    problems: Vec<String>,
}

impl Collider {
    /// The colliding triangles that are no placed object's as polygons, those
    /// that overlap on one plane cut apart (`collision_build::disjoint_welded`).
    fn new(tris: &[Tri], resolved: &[Resolved]) -> Result<Self> {
        if own(tris).is_empty() {
            return Err(Error::Build("no triangle collides".into()));
        }
        let apart = own_apart(tris, resolved);
        Ok(Self {
            cut: apart.cut.len(),
            covered: apart.covered.len(),
            polys: Arc::unwrap_or_clone(apart).polygons,
            retries: 0,
            problems: Vec::new(),
        })
    }

    /// The BSP with `portals` as splitters, and its clusters ([`settle`]).
    fn compile(&mut self, portals: &[Vec<[f32; 3]>]) -> Result<Zoned> {
        settle(&mut self.polys, [0.0; 3], &mut self.retries, &mut self.problems, |polys| {
            collision_build::build_zoned(polys, portals, &structure_limits())
        })
        .map_err(|e| compile_error(&e))
    }

    /// The collision of the BSP `bsp`, compiled last.
    fn finish(self, bsp: tags::collision::Bsp, materials: usize) -> Collision {
        let mut problems = self.problems;
        problems.extend(collision_build::verify::check(&bsp, materials));
        let polys = &self.polys;
        Collision {
            bsp,
            polygons: polys.len(),
            cut: self.cut,
            covered: self.covered,
            climbable: polys.iter().filter(|p| p.flags & SURFACE_CLIMBABLE != 0).count(),
            invisible: polys.iter().filter(|p| p.flags & SURFACE_INVISIBLE != 0).count(),
            problems,
        }
    }
}

/// The build error for a collision that does not compile; past a limit,
/// with what the user can do about it.
fn compile_error(e: &collision_build::Error) -> Error {
    let hint = match e {
        collision_build::Error::TooBig { .. } => {
            "; the collision of a structure holds no more: name detail materials with `!` (drawn only) and add simpler faces named with `@` (collision only)"
        }
        collision_build::Error::Deep { .. } => {
            "; break up what lies in one long run, such as hundreds of steps or slats side by side: name them with `!` (drawn only) and add a simpler face named with `@` (collision only)"
        }
        _ => "",
    };
    Error::Build(format!("collision does not compile: {e}{hint}"))
}

/// The mean of `points`.
fn centroid(points: &[[f32; 3]]) -> [f32; 3] {
    let s = points.iter().fold([0.0f32; 3], |s, p| std::array::from_fn(|k| s[k] + p[k]));
    s.map(|c| c / points.len().max(1) as f32)
}

/// The note on faces cut apart or left out for overlapping on one plane.
fn overlap_note(cut: usize, covered: usize) -> Option<String> {
    (cut + covered > 0).then(|| {
        format!(
            "{} colliding faces overlapped others on one plane: {cut} cut, {covered} under another left out of collision (mark an overlay render-only with `!`)",
            cut + covered
        )
    })
}

// Portals.

/// One input portal: its polygon and the material that names its flags.
pub(crate) struct InPortal {
    pub(crate) res: usize,
    pub(crate) points: Vec<[f32; 3]>,
}

/// A corner as a key: its bits, -0 read as 0.
fn bits(p: [f32; 3]) -> [u32; 3] {
    p.map(|c| (c + 0.0).to_bits())
}

/// An edge as a key, either way round.
fn undirected(a: [f32; 3], b: [f32; 3]) -> ([u32; 3], [u32; 3]) {
    let (a, b) = (bits(a), bits(b));
    (a.min(b), a.max(b))
}

/// Whether portal triangle `p` lies on the plane of normal `n` through
/// `origin`, within [`PORTAL_PLANAR`] and [`JOIN_COS`].
fn coplanar(n: [f32; 3], origin: [f32; 3], p: &[[f32; 3]; 3]) -> bool {
    dot(n, fan_normal(p)) >= JOIN_COS && p.iter().all(|q| dot(n, sub(*q, origin)).abs() <= PORTAL_PLANAR)
}

/// The portal triangles as polygons. Per material, edge-joined coplanar
/// triangles whose outline is one convex loop of at most
/// [`PORTAL_CORNERS`] corners are one polygon; otherwise the group is
/// split into convex pieces (see [`convex_pieces`]). In order of each
/// group's first triangle.
fn portal_polygons(tris: &[PortalTri]) -> Vec<InPortal> {
    let mut edges: HashMap<([u32; 3], [u32; 3]), Vec<usize>> = HashMap::new();
    for (i, (_, p)) in tris.iter().enumerate() {
        for k in 0..3 {
            edges.entry(undirected(p[k], p[(k + 1) % 3])).or_default().push(i);
        }
    }
    let mut done = vec![false; tris.len()];
    let mut out = Vec::new();
    for i in 0..tris.len() {
        if done[i] {
            continue;
        }
        done[i] = true;
        let (res, seed) = tris[i];
        let n = fan_normal(&seed);
        let mut group = vec![i];
        let mut k = 0;
        while k < group.len() {
            let p = tris[group[k]].1;
            k += 1;
            for e in 0..3 {
                for &j in &edges[&undirected(p[e], p[(e + 1) % 3])] {
                    if !done[j] && tris[j].0 == res && coplanar(n, seed[0], &tris[j].1) {
                        done[j] = true;
                        group.push(j);
                    }
                }
            }
        }
        group.sort_unstable();
        let pts: Vec<[[f32; 3]; 3]> = group.iter().map(|&j| tris[j].1).collect();
        match outline(&pts, n) {
            Some(points) => out.push(InPortal { res, points }),
            None => out.extend(convex_pieces(&pts, n).into_iter().map(|points| InPortal { res, points })),
        }
    }
    out
}

/// A group of edge-joined coplanar triangles as convex pieces, grown
/// greedily in the group's order: a piece starts at the first unused
/// triangle and takes the lowest unused one that shares an edge with it
/// while its outline stays one convex loop (see [`outline`]). A piece of
/// one triangle is that triangle.
fn convex_pieces(tris: &[[[f32; 3]; 3]], n: [f32; 3]) -> Vec<Vec<[f32; 3]>> {
    let edges: Vec<[([u32; 3], [u32; 3]); 3]> =
        tris.iter().map(|t| std::array::from_fn(|k| undirected(t[k], t[(k + 1) % 3]))).collect();
    let touches = |i: usize, j: usize| edges[i].iter().any(|e| edges[j].contains(e));
    let mut used = vec![false; tris.len()];
    let mut out = Vec::new();
    for first in 0..tris.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut piece = vec![first];
        let mut ring = tris[first].to_vec();
        loop {
            let grown = (0..tris.len()).find_map(|j| {
                if used[j] || !piece.iter().any(|&i| touches(i, j)) {
                    return None;
                }
                let with: Vec<[[f32; 3]; 3]> = piece.iter().copied().chain(std::iter::once(j)).map(|i| tris[i]).collect();
                outline(&with, n).map(|r| (j, r))
            });
            let Some((j, r)) = grown else { break };
            used[j] = true;
            piece.push(j);
            ring = r;
        }
        out.push(ring);
    }
    out
}

/// The outline of `tris`, wound alike about `n`, when it is one convex
/// loop of 3 to [`PORTAL_CORNERS`] corners once straight corners are
/// taken out. It starts at the first triangle's first outline edge.
fn outline(tris: &[[[f32; 3]; 3]], n: [f32; 3]) -> Option<Vec<[f32; 3]>> {
    let mut directed = BTreeSet::new();
    for t in tris {
        for k in 0..3 {
            if !directed.insert((bits(t[k]), bits(t[(k + 1) % 3]))) {
                return None;
            }
        }
    }
    let mut next: HashMap<[u32; 3], ([u32; 3], [f32; 3])> = HashMap::new();
    let mut start = None;
    for t in tris {
        for k in 0..3 {
            let (a, b) = (bits(t[k]), bits(t[(k + 1) % 3]));
            if directed.contains(&(b, a)) {
                continue;
            }
            if next.insert(a, (b, t[k])).is_some() {
                return None;
            }
            start.get_or_insert(a);
        }
    }
    let start = start?;
    let mut ring = Vec::new();
    let mut at = start;
    loop {
        let &(to, p) = next.get(&at)?;
        ring.push(p);
        at = to;
        if at == start {
            break;
        }
        if ring.len() > next.len() {
            return None;
        }
    }
    if ring.len() != next.len() {
        return None;
    }
    let turn = |ring: &[[f32; 3]], k: usize| {
        let m = ring.len();
        let (a, b, c) = (ring[(k + m - 1) % m], ring[k], ring[(k + 1) % m]);
        (sub(b, a), sub(c, b))
    };
    while ring.len() >= 3 {
        let straight = (0..ring.len()).find(|&k| {
            let (e1, e2) = turn(ring.as_slice(), k);
            let x = cross(e1, e2);
            dot(x, x).sqrt() <= 1e-5 * (dot(e1, e1) * dot(e2, e2)).sqrt()
        });
        let Some(k) = straight else { break };
        ring.remove(k);
    }
    let convex = (0..ring.len()).all(|k| {
        let (e1, e2) = turn(ring.as_slice(), k);
        dot(cross(e1, e2), n) > 0.0
    });
    (convex && (3..=PORTAL_CORNERS).contains(&ring.len())).then_some(ring)
}

/// A written portal's flags from its material's symbols. `<` closes it to
/// a camera behind the polygon: behind the plane when the polygon's
/// winding agrees with `plane`, else in front.
pub(crate) fn portal_flags(input: &InPortal, name: &Name, plane: [f32; 4]) -> u32 {
    let has = |c: char| name.symbols.contains(&c);
    let mut flags = 0;
    if has('&') {
        flags |= PORTAL_AMPERSAND;
    }
    if has('~') {
        flags |= PORTAL_TILDE;
    }
    if has('}') {
        flags |= PORTAL_BRACE;
    }
    if has('<') {
        let agree = dot(fan_normal(&input.points), [plane[0], plane[1], plane[2]]) > 0.0;
        flags |= if agree { PORTAL_CLOSED_BEHIND } else { PORTAL_CLOSED_FRONT };
    }
    flags
}

// Rooms.

/// A face's corner: point, texture coordinates, normal if the file has
/// normals.
type Vtx = ([f32; 3], [f32; 2], Option<[f32; 3]>);

/// A face, or a piece of one, with its corner normals (empty: none).
#[derive(Clone, Default)]
struct Piece {
    points: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
}

impl Piece {
    fn corner(&self, i: usize) -> Vtx {
        (self.points[i], self.uvs[i], self.normals.get(i).copied())
    }

    fn push(&mut self, (p, uv, n): Vtx) {
        self.points.push(p);
        self.uvs.push(uv);
        self.normals.extend(n);
    }
}

/// The corner a fraction `t` of the way from `a` to `b`; the normal
/// renormalised.
fn lerp(a: Vtx, b: Vtx, t: f32) -> Vtx {
    let p = std::array::from_fn(|k| a.0[k] + (b.0[k] - a.0[k]) * t);
    let uv = std::array::from_fn(|k| a.1[k] + (b.1[k] - a.1[k]) * t);
    let n = a.2.zip(b.2).map(|(x, y)| unit(std::array::from_fn(|k| x[k] + (y[k] - x[k]) * t)));
    (p, uv, n)
}

/// A flat convex polygon's area.
fn fan_area(p: &[[f32; 3]]) -> f32 {
    let mut sum = [0.0; 3];
    for k in 1..p.len().saturating_sub(1) {
        let c = cross(sub(p[k], p[0]), sub(p[k + 1], p[0]));
        sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]];
    }
    0.5 * dot(sum, sum).sqrt()
}

/// Distance within which a corner is on a cutting plane.
const ON_PLANE: f64 = 1e-4;

/// `p` cut by the plane `n . x = d`: its front and back, or `p` alone
/// when it does not cross the plane or a side has no area.
fn cut(p: &Piece, n: [f64; 3], d: f64) -> Vec<Piece> {
    let s: Vec<f64> = p
        .points
        .iter()
        .map(|q| n[0] * f64::from(q[0]) + n[1] * f64::from(q[1]) + n[2] * f64::from(q[2]) - d)
        .collect();
    if s.iter().all(|&v| v >= -ON_PLANE) || s.iter().all(|&v| v <= ON_PLANE) {
        return vec![p.clone()];
    }
    let (mut front, mut back) = (Piece::default(), Piece::default());
    let m = p.points.len();
    for i in 0..m {
        let j = (i + 1) % m;
        if s[i] >= -ON_PLANE {
            front.push(p.corner(i));
        }
        if s[i] <= ON_PLANE {
            back.push(p.corner(i));
        }
        if (s[i] > ON_PLANE && s[j] < -ON_PLANE) || (s[i] < -ON_PLANE && s[j] > ON_PLANE) {
            let c = lerp(p.corner(i), p.corner(j), (s[i] / (s[i] - s[j])) as f32);
            front.push(c);
            back.push(c);
        }
    }
    let kept: Vec<Piece> = [front, back]
        .into_iter()
        .filter(|h| h.points.len() >= 3 && fan_area(&h.points) >= MIN_AREA)
        .collect();
    if kept.len() == 2 { kept } else { vec![p.clone()] }
}

/// The cluster of most area in `shares`, the lowest on a tie.
fn largest(shares: &[(u16, f64)]) -> Option<(u16, f64)> {
    shares.iter().copied().fold(None, |best, s| match best {
        Some(b) if b.1 >= s.1 => Some(b),
        _ => Some(s),
    })
}

/// Per cluster, whether it is a pocket: open space mostly seen from behind
/// (`behind` over [`POCKET`] of the one-sided area its leaves see), so
/// inside a solid.
fn pockets(z: &Zoned) -> Vec<bool> {
    (0..z.clusters)
        .map(|c| {
            let f = z.facing.get(c).copied().unwrap_or(0.0);
            let b = z.behind.get(c).copied().unwrap_or(0.0);
            f + b > 0.0 && b > POCKET * (f + b)
        })
        .collect()
}

/// A compile with its pockets, which placing faces takes as solid.
struct Open<'a> {
    z: &'a Zoned,
    pocket: Vec<bool>,
}

impl<'a> Open<'a> {
    fn new(z: &'a Zoned) -> Self {
        Self { z, pocket: pockets(z) }
    }

    fn is_pocket(&self, c: u16) -> bool {
        self.pocket.get(usize::from(c)).copied().unwrap_or(false)
    }

    /// [`Zoned::areas`] without the pockets' shares.
    fn areas(&self, points: &[[f32; 3]], normal: [f32; 3]) -> Vec<(u16, f64)> {
        let mut shares = self.z.areas(points, normal);
        shares.retain(|s| !self.is_pocket(s.0));
        shares
    }

    /// The cluster of BSP leaf `l`; `None` in a pocket.
    fn leaf(&self, l: usize) -> Option<u16> {
        self.z.leaf_cluster.get(l).copied().filter(|&c| !self.is_pocket(c))
    }

    /// [`Zoned::cluster_at`]; `None` in a pocket.
    fn cluster_at(&self, p: [f32; 3]) -> Option<u16> {
        self.z.cluster_at(p).filter(|&c| !self.is_pocket(c))
    }
}

/// The cluster just off `c` along `n`, at the first of [`NUDGE`] that is
/// open and no pocket.
fn nudge(o: &Open, c: [f32; 3], n: [f32; 3]) -> Option<u16> {
    NUDGE
        .iter()
        .find_map(|&d| o.cluster_at(std::array::from_fn(|a| c[a] + n[a] * d)))
}

/// Points with a value each in a uniform grid, for the exact nearest
/// point to a query: the cells in rings about the query's cell, outwards,
/// until no unseen cell can hold a nearer point. The nearest by squared
/// distance wins, the first given on a tie.
struct Near {
    lo: [f32; 3],
    cell: f32,
    dims: [i64; 3],
    /// Per cell, its first entry in `order`; then one past the last.
    start: Vec<u32>,
    /// Point indices, by cell, in input order within a cell.
    order: Vec<u32>,
    points: Vec<[f32; 3]>,
    values: Vec<u16>,
}

impl Near {
    fn new(items: impl IntoIterator<Item = ([f32; 3], u16)>) -> Self {
        let (points, values): (Vec<[f32; 3]>, Vec<u16>) = items.into_iter().unzip();
        let b = bounds_of(points.iter().copied());
        let lo = [b[0], b[2], b[4]];
        let span: [f32; 3] = std::array::from_fn(|a| (b[a * 2 + 1] - b[a * 2]).max(0.0));
        let widest = span.iter().copied().fold(0.0f32, f32::max);
        // About one point per cell; a flat level's thin axis counts as a
        // 64th of the widest, so its cells stay few.
        let cell = if points.is_empty() || widest <= 0.0 {
            1.0
        } else {
            let s = span.map(|x| x.max(widest / 64.0));
            ((s[0] * s[1] * s[2]) / points.len() as f32).cbrt().max(widest / 4096.0)
        };
        let dims: [i64; 3] = std::array::from_fn(|a| if points.is_empty() { 1 } else { (span[a] / cell) as i64 + 1 });
        let mut near = Self {
            lo,
            cell,
            dims,
            start: Vec::new(),
            order: Vec::new(),
            points,
            values,
        };
        let cells = (dims[0] * dims[1] * dims[2]) as usize;
        let slot: Vec<usize> = near.points.iter().map(|&p| near.index(near.clamped(p))).collect();
        let mut start = vec![0u32; cells + 1];
        for &s in &slot {
            start[s + 1] += 1;
        }
        for i in 0..cells {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut order = vec![0u32; slot.len()];
        for (i, &s) in slot.iter().enumerate() {
            order[fill[s] as usize] = i as u32;
            fill[s] += 1;
        }
        near.start = start;
        near.order = order;
        near
    }

    /// The cell of `p`, unclamped.
    fn cell_of(&self, p: [f32; 3]) -> [i64; 3] {
        std::array::from_fn(|a| ((p[a] - self.lo[a]) / self.cell).floor() as i64)
    }

    fn clamped(&self, p: [f32; 3]) -> [i64; 3] {
        let c = self.cell_of(p);
        std::array::from_fn(|a| c[a].clamp(0, self.dims[a] - 1))
    }

    fn index(&self, c: [i64; 3]) -> usize {
        ((c[2] * self.dims[1] + c[1]) * self.dims[0] + c[0]) as usize
    }

    /// The value of the point nearest `p`; `None` with no points.
    fn nearest(&self, p: [f32; 3]) -> Option<u16> {
        if self.points.is_empty() {
            return None;
        }
        let q = self.cell_of(p);
        let last = (0..3)
            .map(|a| q[a].abs().max((q[a] - (self.dims[a] - 1)).abs()))
            .max()
            .unwrap_or(0);
        let mut best: Option<(f32, u32)> = None;
        for r in 0..=last {
            let range = |a: usize| (q[a] - r).max(0)..=(q[a] + r).min(self.dims[a] - 1);
            for z in range(2) {
                let zs = (z - q[2]).abs() == r;
                for y in range(1) {
                    let ys = zs || (y - q[1]).abs() == r;
                    for x in range(0) {
                        // Only the ring: cells at distance `r` on some axis.
                        if !ys && (x - q[0]).abs() != r {
                            continue;
                        }
                        let k = self.index([x, y, z]);
                        for &i in &self.order[self.start[k] as usize..self.start[k + 1] as usize] {
                            let d = sub(self.points[i as usize], p);
                            let d = dot(d, d);
                            if best.is_none_or(|b| d < b.0 || (d == b.0 && i < b.1)) {
                                best = Some((d, i));
                            }
                        }
                    }
                }
            }
            // Every point outside the rings so far is at least `r` cells
            // away on some axis.
            let reach = r as f32 * self.cell * 0.999;
            if best.is_some_and(|b| b.0 < reach * reach) {
                break;
            }
        }
        best.map(|b| self.values[b.1 as usize])
    }
}

/// The faces of one compile, each in a cluster as compiled.
struct Placed {
    faces: Faces,
    cluster: Vec<u16>,
    cut: usize,
    unplaced: usize,
}

impl Faces {
    fn add_piece(&mut self, normal: [f32; 3], p: Piece, slot: u16, mesh: usize) {
        self.corners += p.points.len();
        let face = Face {
            normal,
            points: p.points,
            uvs: p.uvs,
            surface: Surface::Ruler,
            bay: 0,
        };
        self.add(face, p.normals, slot, mesh);
    }
}

/// The cluster a piece with `shares` stays whole in: its largest, when
/// what lies elsewhere is under [`STRAY`] of its area and under
/// [`STRAY_AREA`]. `None` when it is spread, or lies in no open leaf.
fn whole_in(shares: &[(u16, f64)]) -> Option<u16> {
    let best = largest(shares)?;
    let total: f64 = shares.iter().map(|s| s.1).sum();
    let rest = total - best.1;
    (shares.len() == 1 || (rest < STRAY * total && rest < STRAY_AREA)).then_some(best.0)
}

/// `p`, spread over clusters, cut down the BSP of `z`: a piece goes to the
/// child it lies wholly on, to the side `normal` points to when it lies on
/// the node's plane, or is cut there; each half stays whole when
/// [`whole_in`] says so, else walks on. A piece in solid or a pocket, or
/// with no open area, takes `fallback`.
fn tree_cut(o: &Open, p: Piece, normal: [f32; 3], fallback: u16) -> Vec<(Piece, u16)> {
    let bsp = &o.z.compiled.bsp;
    let root = if bsp.nodes.is_empty() { Child::Leaf(0) } else { Child::Node(0) };
    let mut out = Vec::new();
    let mut stack = vec![(root, p)];
    while let Some((c, p)) = stack.pop() {
        let node = match c {
            Child::None => {
                out.push((p, fallback));
                continue;
            }
            Child::Leaf(l) => {
                let c = o.leaf(l as usize).unwrap_or(fallback);
                out.push((p, c));
                continue;
            }
            Child::Node(k) => bsp.nodes[k as usize],
        };
        let [x, y, w, d] = bsp.planes[usize::from(node.plane)].0;
        let (n, d) = ([x, y, w].map(f64::from), f64::from(d));
        let s: Vec<f64> = p
            .points
            .iter()
            .map(|q| n[0] * f64::from(q[0]) + n[1] * f64::from(q[1]) + n[2] * f64::from(q[2]) - d)
            .collect();
        let lo = s.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = s.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if lo >= -ON_PLANE && hi <= ON_PLANE {
            let front = dot(normal, [x, y, w]) >= 0.0;
            stack.push((if front { node.front } else { node.back }, p));
            continue;
        }
        let halves = cut(&p, n, d);
        if halves.len() == 1 {
            // A side with no area: the piece is on the other one.
            stack.push((if hi > -lo { node.front } else { node.back }, p));
            continue;
        }
        // `cut` gives the front, then the back; the front is walked first.
        for (half, child) in halves.into_iter().zip([node.front, node.back]).rev() {
            let shares = o.areas(&half.points, normal);
            match (largest(&shares), whole_in(&shares)) {
                (None, _) => out.push((half, fallback)),
                (_, Some(c)) => out.push((half, c)),
                _ => stack.push((child, half)),
            }
        }
    }
    out
}

/// Each face in its cluster. A face spread over clusters ([`whole_in`]) is
/// cut by the plane of each portal joining two of them; a piece still
/// spread is cut down the BSP ([`tree_cut`]); each piece goes to its
/// cluster of most area. A face in no open leaf takes the cluster just
/// off it ([`nudge`]), else the nearest placed face's. Area in a pocket
/// counts as solid, so no face is cut to split off a piece in one.
fn place(faces: &Faces, o: &Open) -> Placed {
    let z = o.z;
    let mut out = Faces {
        joined: faces.joined,
        drawn_triangles: faces.drawn_triangles,
        ..Faces::default()
    };
    let mut cluster: Vec<Option<u16>> = Vec::new();
    let mut cuts = 0;
    for (i, f) in faces.faces.iter().enumerate() {
        let whole = Piece {
            points: f.points.clone(),
            uvs: f.uvs.clone(),
            normals: faces.normals[i].clone(),
        };
        let slot = faces.material[i];
        let mesh = faces.mesh[i];
        let shares = o.areas(&f.points, f.normal);
        let Some(best) = largest(&shares) else {
            out.add_piece(f.normal, whole, slot, mesh);
            cluster.push(None);
            continue;
        };
        if let Some(c) = whole_in(&shares) {
            out.add_piece(f.normal, whole, slot, mesh);
            cluster.push(Some(c));
            continue;
        }
        let named = |c: u16| shares.iter().any(|s| s.0 == c);
        let mut planes: Vec<([f64; 3], f64)> = Vec::new();
        for p in z.portals.iter().filter(|p| named(p.clusters[0]) && named(p.clusters[1])) {
            let [x, y, w, d] = z.compiled.bsp.planes[p.plane as usize].0;
            let plane = ([x, y, w].map(f64::from), f64::from(d));
            if !planes.contains(&plane) {
                planes.push(plane);
            }
        }
        let mut pieces = vec![whole];
        for (n, d) in planes {
            pieces = pieces.iter().flat_map(|p| cut(p, n, d)).collect();
        }
        let mut done: Vec<(Piece, u16)> = Vec::new();
        for p in pieces {
            let shares = o.areas(&p.points, f.normal);
            match (largest(&shares), whole_in(&shares)) {
                (None, _) => done.push((p, best.0)),
                (_, Some(c)) => done.push((p, c)),
                _ => done.extend(tree_cut(o, p, f.normal, best.0)),
            }
        }
        if done.len() > 1 {
            cuts += 1;
        }
        for (p, c) in done {
            out.add_piece(f.normal, p, slot, mesh);
            cluster.push(Some(c));
        }
    }
    let near = Near::new(
        out.faces
            .iter()
            .zip(&cluster)
            .filter_map(|(f, c)| (*c).map(|c| (centroid(&f.points), c))),
    );
    let mut unplaced = 0;
    for k in 0..cluster.len() {
        if cluster[k].is_some() {
            continue;
        }
        unplaced += 1;
        let f = &out.faces[k];
        let c = centroid(&f.points);
        cluster[k] = Some(nudge(o, c, f.normal).unwrap_or_else(|| near.nearest(c).unwrap_or(0)));
    }
    Placed {
        faces: out,
        cluster: cluster.into_iter().map(|c| c.unwrap_or(0)).collect(),
        cut: cuts,
        unplaced,
    }
}

/// Each sky triangle's cluster as compiled, placed as a whole face is.
fn place_sky(sky: &[[[f32; 3]; 3]], o: &Open, placed: &Placed) -> Vec<u16> {
    let near = Near::new(
        placed
            .faces
            .faces
            .iter()
            .zip(&placed.cluster)
            .map(|(f, &c)| (centroid(&f.points), c)),
    );
    sky.iter()
        .map(|t| {
            let n = fan_normal(t);
            let c = centroid(t);
            largest(&o.areas(t, n))
                .map(|s| s.0)
                .or_else(|| nudge(o, c, n))
                .unwrap_or_else(|| near.nearest(c).unwrap_or(0))
        })
        .collect()
}

/// One compile's rooms: the clusters a portal names that are not pockets,
/// and the cluster of largest drawn load, numbered densely in cluster
/// order. Every other cluster, pockets included, folds into one of them
/// ([`fold`]). A portal with an end in a pocket is dropped.
struct Rooms {
    count: usize,
    face: Vec<u16>,
    leaves: Vec<u16>,
    /// The portals left: those joining two rooms, once per (rooms, input).
    portals: Vec<collision_build::ZonePortal>,
    /// Per cluster as compiled, its room.
    map: Vec<u16>,
    /// Clusters with a drawn face folded into another room.
    folded: usize,
}

/// Per cluster as compiled, the kept cluster it is drawn with: itself when
/// `kept`; else the kept cluster of the face nearest (by centroid) its
/// first drawn face; else, with no drawn face, the first kept cluster.
/// Returns that and how many clusters with a drawn face were folded.
fn fold(kept: &[bool], faces: &[Face], face_cluster: &[u16]) -> (Vec<usize>, usize) {
    let first_kept = kept.iter().position(|k| *k).unwrap_or(0);
    let mut first_face: Vec<Option<usize>> = vec![None; kept.len()];
    for (i, &c) in face_cluster.iter().enumerate() {
        if let Some(f) = first_face.get_mut(usize::from(c))
            && f.is_none()
        {
            *f = Some(i);
        }
    }
    let centres: Vec<[f32; 3]> = faces.iter().map(|f| centroid(&f.points)).collect();
    let near = Near::new(
        centres
            .iter()
            .zip(face_cluster)
            .filter(|(_, c)| kept.get(usize::from(**c)).copied().unwrap_or(false))
            .map(|(&p, &c)| (p, c)),
    );
    let mut folded = 0;
    let host = (0..kept.len())
        .map(|c| {
            if kept[c] {
                return c;
            }
            let Some(f) = first_face[c] else { return first_kept };
            folded += 1;
            near.nearest(centres[f]).map_or(first_kept, usize::from)
        })
        .collect();
    (host, folded)
}

fn rooms(o: &Open, faces: &[Face], face_cluster: &[u16]) -> Rooms {
    let z = o.z;
    let mut kept = vec![false; z.clusters];
    // Only a portal that is written names a room: one with an end in a
    // pocket is dropped below, and a room no portal reaches is drawn
    // from inside it alone.
    let written = z.portals.iter().filter(|p| !p.clusters.iter().any(|&c| o.is_pocket(c)));
    for c in written.flat_map(|p| p.clusters) {
        if let Some(k) = kept.get_mut(usize::from(c)) {
            *k = true;
        }
    }
    // The cluster of largest drawn load, the lowest on a tie, so a level
    // with no working portal is still one room.
    let load = loads(faces, face_cluster, z.clusters);
    if let Some(big) = (0..z.clusters).fold(None, |b: Option<usize>, c| match b {
        Some(b) if load[b] >= load[c] => Some(b),
        _ => Some(c),
    }) {
        kept[big] = true;
    }
    let (host, folded) = fold(&kept, faces, face_cluster);
    let mut room = vec![0u16; z.clusters];
    let mut count = 0usize;
    for (c, k) in kept.iter().enumerate() {
        if *k {
            room[c] = count as u16;
            count += 1;
        }
    }
    let map: Vec<u16> = host.iter().map(|&h| room[h]).collect();
    let to = |c: u16| map.get(usize::from(c)).copied().unwrap_or(0);
    let mut portals: Vec<collision_build::ZonePortal> = Vec::new();
    for p in &z.portals {
        // A pocket is solid to the rooms: a portal into one joins none.
        if p.clusters.iter().any(|&c| o.is_pocket(c)) {
            continue;
        }
        let clusters = p.clusters.map(to);
        if clusters[0] == clusters[1] || portals.iter().any(|q| q.source == p.source && q.clusters == clusters) {
            continue;
        }
        portals.push(collision_build::ZonePortal { clusters, ..p.clone() });
    }
    let face = face_cluster.iter().map(|&c| to(c)).collect();
    let leaves = z.leaf_cluster.iter().map(|&c| to(c)).collect();
    Rooms {
        count: count.max(1),
        face,
        leaves,
        portals,
        map,
        folded,
    }
}

/// The corners and indices of `faces`.
fn load_of<'a>(faces: impl IntoIterator<Item = &'a Face>) -> (usize, usize) {
    faces.into_iter().fold((0, 0), |(c, i), f| {
        let n = f.points.len();
        (c + n, i + 3 * n.saturating_sub(2))
    })
}

/// Per room, its faces' corners and indices.
fn room_loads(faces: &[Face], face: &[u16], rooms: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 0); rooms];
    for (f, &r) in faces.iter().zip(face) {
        if let Some(l) = out.get_mut(usize::from(r)) {
            let (c, i) = load_of([f]);
            *l = (l.0 + c, l.1 + i);
        }
    }
    out
}

/// Per room, the larger of its faces' corners and indices.
fn loads(faces: &[Face], face: &[u16], rooms: usize) -> Vec<usize> {
    room_loads(faces, face, rooms).into_iter().map(|(c, i)| c.max(i)).collect()
}

/// What [`join_rooms`] joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Joins {
    /// Rooms joined across an automatic plane that parted no room past
    /// [`AUTO_FILL`] of the cap.
    auto: usize,
    /// Rooms joined to keep the level within [`MAX_ROOMS`].
    over: usize,
}

/// Joins rooms across portals, the loads (corners, indices) kept per set:
///
/// 1. Each portal of an automatic plane (`source >= inputs`), least joint
///    load first: its rooms join when their joint load is at most
///    [`AUTO_FILL`] of [`ROOM_CAP`], so a plane parts only what needed
///    parting.
/// 2. While there are more than [`MAX_ROOMS`]: the room of least load
///    joins its portal neighbour of least load whose joint load is at most
///    [`ROOM_CAP`]; a room with none is passed over.
/// 3. When none has such a neighbour, the room of least load joins one
///    apart from it that fits, of least load, those a room away first; one
///    with nothing drawn joins its neighbour of least load, however heavy.
///    The joined room has the portals of both, so nothing seen from either
///    goes missing. It stops when no two fit.
///
/// Rooms are then numbered densely in order, and `face`, `leaves` and
/// `map` follow; a portal whose ends are now one room goes, and so does a
/// second of one (source, rooms). Ties go to the lower index.
fn join_rooms(found: &mut Rooms, load: &[(usize, usize)], inputs: usize) -> Joins {
    let n = found.count;
    let mut parent: Vec<usize> = (0..n).collect();
    let mut set: Vec<(usize, usize)> = (0..n).map(|r| load.get(r).copied().unwrap_or((0, 0))).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let weight = |l: (usize, usize)| l.0.max(l.1);
    let both = |a: (usize, usize), b: (usize, usize)| (a.0 + b.0, a.1 + b.1);
    // Joins the sets of `a` and `b` (roots); the lower root stays.
    let union = |parent: &mut [usize], set: &mut [(usize, usize)], a: usize, b: usize| {
        let (lo, hi) = (a.min(b), a.max(b));
        parent[hi] = lo;
        set[lo] = both(set[lo], set[hi]);
    };
    let ends = |p: &collision_build::ZonePortal| p.clusters.map(usize::from);
    let mut joins = Joins::default();

    let mut autos: Vec<(usize, usize)> = found
        .portals
        .iter()
        .enumerate()
        .filter(|(_, p)| p.source >= inputs && ends(p).iter().all(|&r| r < n))
        .map(|(i, p)| {
            let [a, b] = ends(p);
            (weight(both(set[a], set[b])), i)
        })
        .collect();
    autos.sort_unstable();
    for (_, i) in autos {
        let [a, b] = ends(&found.portals[i]);
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        if a != b && weight(both(set[a], set[b])) as f64 <= AUTO_FILL * ROOM_CAP as f64 {
            union(&mut parent[..], &mut set[..], a, b);
            joins.auto += 1;
        }
    }

    let mut count = (0..n).filter(|&r| find(&mut parent, r) == r).count();
    while count > MAX_ROOMS {
        let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for p in &found.portals {
            let [a, b] = ends(p);
            if a >= n || b >= n {
                continue;
            }
            let (a, b) = (find(&mut parent, a), find(&mut parent, b));
            if a != b {
                next.entry(a).or_default().push(b);
                next.entry(b).or_default().push(a);
            }
        }
        let mut roots: Vec<usize> = (0..n).filter(|&r| find(&mut parent, r) == r).collect();
        roots.sort_by_key(|&r| (weight(set[r]), r));
        let pick = roots.iter().find_map(|&r| {
            next.get(&r)?
                .iter()
                .copied()
                .filter(|&b| weight(both(set[r], set[b])) <= ROOM_CAP)
                .min_by_key(|&b| (weight(set[b]), b))
                .map(|b| (r, b))
        });
        let Some((a, b)) = pick.or_else(|| {
            let &light = roots.first()?;
            let beside = next.get(&light).map_or(&[][..], Vec::as_slice);
            let least = |of: &mut dyn Iterator<Item = usize>| of.min_by_key(|&b| (weight(set[b]), b));
            if weight(set[light]) == 0
                && let Some(b) = least(&mut beside.iter().copied())
            {
                return Some((light, b));
            }
            let fits = |b: &usize| *b != light && weight(both(set[light], set[*b])) <= ROOM_CAP;
            let near = beside.iter().filter_map(|b| next.get(b)).flatten().copied();
            least(&mut near.filter(fits)).or_else(|| least(&mut roots.iter().copied().filter(fits))).map(|b| (light, b))
        }) else {
            break;
        };
        union(&mut parent[..], &mut set[..], a, b);
        joins.over += 1;
        count -= 1;
    }
    if joins.auto + joins.over == 0 {
        return joins;
    }

    let mut number = vec![u16::MAX; n];
    let mut dense = 0u16;
    let mut room = vec![0u16; n];
    for r in 0..n {
        let root = find(&mut parent, r);
        if number[root] == u16::MAX {
            number[root] = dense;
            dense += 1;
        }
        room[r] = number[root];
    }
    let to = |c: u16| room.get(usize::from(c)).copied().unwrap_or(0);
    for c in found.face.iter_mut().chain(found.leaves.iter_mut()).chain(found.map.iter_mut()) {
        *c = to(*c);
    }
    let mut portals: Vec<collision_build::ZonePortal> = Vec::new();
    for p in &found.portals {
        let clusters = p.clusters.map(to);
        if clusters[0] == clusters[1] || portals.iter().any(|q| q.source == p.source && q.clusters == clusters) {
            continue;
        }
        portals.push(collision_build::ZonePortal { clusters, ..p.clone() });
    }
    found.portals = portals;
    found.count = usize::from(dense).max(1);
    joins
}

/// The facts of one zoning round, for the report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RoundFacts {
    round: usize,
    clusters: usize,
    pockets: usize,
    /// Rooms before [`join_rooms`].
    before: usize,
    after: usize,
    auto: usize,
}

impl RoundFacts {
    fn describe(&self) -> String {
        format!(
            "round {}: {} clusters compiled, {} pockets, {} rooms before joining, {} after, {} automatic planes",
            self.round, self.clusters, self.pockets, self.before, self.after, self.auto
        )
    }
}

/// The square portal across `axis` at `at`, of half side `half`, about
/// `centre` projected onto it.
fn square(axis: usize, at: f32, centre: [f32; 3], half: f32) -> Vec<[f32; 3]> {
    rectangle(axis, at, centre.map(|c| c - half), centre.map(|c| c + half))
}

/// The rectangle across `axis` at `at` over `lo..hi` on the other two
/// axes, wound counter-clockwise about `+axis`.
fn rectangle(axis: usize, at: f32, lo: [f32; 3], hi: [f32; 3]) -> Vec<[f32; 3]> {
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    [(lo[u], lo[v]), (hi[u], lo[v]), (hi[u], hi[v]), (lo[u], hi[v])]
        .iter()
        .map(|&(a, b)| {
            let mut p = [0.0; 3];
            p[axis] = at;
            p[u] = a;
            p[v] = b;
            p
        })
        .collect()
}

/// The longest axis of bounds `b`, the lowest on a tie.
fn longest_axis(b: [f32; 6]) -> usize {
    let span = |a: usize| b[a * 2 + 1] - b[a * 2];
    (0..3).fold(0, |best, a| if span(a) > span(best) { a } else { best })
}

/// The axis the middle nine tenths of `points` lie widest along, the lowest
/// on a tie: a mast or a sea far below does not turn a flat level's planes
/// level.
fn widest_axis(points: &[[f32; 3]]) -> usize {
    let span = |a: usize| {
        let mut at: Vec<f32> = points.iter().map(|p| p[a]).collect();
        at.sort_by(f32::total_cmp);
        let end = at.len() / 20;
        at.get(at.len() - 1 - end).zip(at.get(end)).map_or(0.0, |(hi, lo)| hi - lo)
    };
    if points.is_empty() {
        return 0;
    }
    let spans: [f32; 3] = std::array::from_fn(span);
    (1..3).fold(0, |best, a| if spans[a] > spans[best] { a } else { best })
}

/// The rooms of a level built with portals.
struct Zoning {
    collision: Collision,
    faces: Faces,
    zones: Zones,
    portals: usize,
    /// Input portals that join no two rooms.
    idle: Vec<usize>,
    /// Why each of `idle` joins nothing, when the tracer says.
    why: Vec<(usize, Idle)>,
    auto: usize,
    cut: usize,
    unplaced: usize,
    /// Clusters with a drawn face folded into another room.
    folded: usize,
    /// Pocket clusters found.
    pockets: usize,
    joins: Joins,
    /// The last round's facts; `None` for rooms by name.
    facts: Option<RoundFacts>,
    /// What placing by mesh name did; zero for rooms the flood found.
    named: NamedFacts,
}

/// The level compiled with the input portals as splitters, its faces in
/// rooms. While a room passes a cap, portal planes are added and the
/// level compiled again, at most [`AUTO_ROUNDS`] times: every plane
/// across the axis the first over-full rooms' faces lie widest along
/// ([`widest_axis`]), so the rooms are slabs (the engine's portal flood
/// stops at 256 nodes, and a grid's chains multiply), each midway between two neighbouring distinct face
/// centroid coordinates from the room's quantiles. Zoning uses a square
/// larger than the level; the written portal is the plane's rectangle over
/// the level's bounds grown by 1.0.
/// Each round's rooms are joined across portals ([`join_rooms`]) before
/// the room count and caps are checked.
fn zone(
    tris: &[Tri],
    resolved: &[Resolved],
    materials: usize,
    faces: &Faces,
    inputs: &[InPortal],
    t: &mut Vec<Timing>,
) -> Result<Zoning> {
    let mut collider = timing::timed(t, "collision", || Collider::new(tris, resolved))?;
    let b = bounds_of(tris.iter().filter(|t| t.collides).flat_map(|t| t.pts));
    let centre: [f32; 3] = std::array::from_fn(|a| (b[a * 2] + b[a * 2 + 1]) / 2.0);
    let span: [f32; 3] = std::array::from_fn(|a| b[a * 2 + 1] - b[a * 2]);
    let half = 4.0 * (0.5 * dot(span, span).sqrt()) + 4.0;
    let drawn = faces.faces.iter().flat_map(|f| f.points.iter().copied());
    let mut axis = 0;
    // The bounds a written automatic portal spans: every colliding and
    // drawn point, grown by 1.0.
    let reach = bounds_of(tris.iter().filter(|t| t.collides).flat_map(|t| t.pts).chain(drawn));
    let level: [[f32; 3]; 2] = [
        std::array::from_fn(|a| reach[a * 2] - 1.0),
        std::array::from_fn(|a| reach[a * 2 + 1] + 1.0),
    ];
    let sky: Vec<[[f32; 3]; 3]> = tris
        .iter()
        .filter(|t| t.collides && matches!(resolved[t.res].name.special, Some(Special::Sky(_))))
        .map(|t| t.pts)
        .collect();
    let input: Vec<Vec<[f32; 3]>> = inputs.iter().map(|p| p.points.clone()).collect();
    let mut auto: Vec<f32> = Vec::new();
    let mut round = 0;
    // What the file's own portals did before any automatic plane, kept
    // when a plane is needed: a level whose portals leak is one big room.
    let mut first_idle: Option<String> = None;
    loop {
        let mut all = input.clone();
        all.extend(auto.iter().map(|&at| square(axis, at, centre, half)));
        let z = timing::timed(t, "compile", || collider.compile(&all))?;
        let open = Open::new(&z);
        let placed = timing::timed(t, "place", || place(faces, &open));
        let mut found = timing::timed_by(t, "place", 0, || rooms(&open, &placed.faces.faces, &placed.cluster));
        let before = found.count;
        let pairs = room_loads(&placed.faces.faces, &found.face, found.count);
        let joins = timing::timed_by(t, "place", 0, || join_rooms(&mut found, &pairs, inputs.len()));
        let facts = RoundFacts {
            round,
            clusters: z.clusters,
            pockets: open.pocket.iter().filter(|p| **p).count(),
            before,
            after: found.count,
            auto: auto.len(),
        };
        if found.count > MAX_ROOMS {
            let advice = if auto.is_empty() {
                "use fewer `+portal` faces"
            } else {
                "the automatic planes cut every room they cross; `+portal` faces that part the largest rooms take their place"
            };
            return Err(Error::Build(format!(
                "the portals cut the level into {} rooms, more than the {MAX_ROOMS} a structure holds, with no two left that fit one room ({}{}): {advice}",
                found.count,
                facts.describe(),
                first_idle.map(|f| format!("; {f}")).unwrap_or_default()
            )));
        }
        let load =loads(&placed.faces.faces, &found.face, found.count);
        let over: Vec<usize> = (0..found.count).filter(|&r| load[r] > ROOM_CAP).collect();
        if over.is_empty() {
            let skies = place_sky(&sky, &open, &placed);
            let mut sky_rooms = Vec::new();
            if !skies.is_empty() {
                sky_rooms = vec![false; found.count];
                for c in skies {
                    sky_rooms[usize::from(found.map[usize::from(c)])] = true;
                }
            }
            let planes = &z.compiled.bsp.planes;
            let portals: Vec<RoomPortal> = found
                .portals
                .iter()
                .map(|p| RoomPortal {
                    clusters: p.clusters,
                    plane: p.plane,
                    points: match p.source.checked_sub(inputs.len()) {
                        Some(a) => rectangle(axis, auto[a], level[0], level[1]),
                        None => p.points.clone(),
                    },
                    flags: inputs.get(p.source).map_or(0, |i| {
                        portal_flags(i, &resolved[i.res].name, planes[p.plane as usize].0)
                    }),
                })
                .collect();
            let idle: Vec<usize> = z.idle.iter().copied().filter(|&s| s < inputs.len()).collect();
            let why: Vec<(usize, Idle)> = z.idle_whys().into_iter().filter(|(s, _)| *s < inputs.len()).collect();
            let count = portals.len();
            return Ok(Zoning {
                collision: timing::timed(t, "finish", || collider.finish(z.compiled.bsp, materials)),
                zones: Zones {
                    clusters: found.count,
                    face: found.face,
                    leaves: found.leaves,
                    portals,
                    sky: sky_rooms,
                },
                faces: placed.faces,
                portals: count,
                idle,
                why,
                auto: auto.len(),
                cut: placed.cut,
                unplaced: placed.unplaced,
                folded: found.folded,
                pockets: facts.pockets,
                joins,
                facts: Some(facts),
                named: NamedFacts::default(),
            });
        }
        let worst = over.iter().map(|&r| load[r]).max().unwrap_or(0);
        let (rounds, cut_across) = (round, axis);
        let too_big = |auto: &[f32]| {
            Error::Build(format!(
                "one room still draws {worst} vertices or indices of at most {ROOM_CAP} after {rounds} rounds of automatic portals: add `+portal` faces to cut the level into rooms ({}; {})",
                facts.describe(),
                over_full(&open, &placed, &found, &load, cut_across, auto)
            ))
        };
        if round == AUTO_ROUNDS {
            return Err(too_big(&auto));
        }
        if round == 0 {
            first_idle = idle_facts(&z, inputs.len(), load.iter().copied().max().unwrap_or(0), load.iter().sum());
        }
        round += 1;
        let before = auto.len();
        if auto.is_empty() {
            let of_over = placed.faces.faces.iter().zip(&found.face).filter(|(_, r)| over.contains(&usize::from(**r)));
            axis = widest_axis(&of_over.map(|(f, _)| centroid(&f.points)).collect::<Vec<_>>());
        }
        for &r in &over {
            let k = (load[r] as f64 / (AUTO_FILL * ROOM_CAP as f64)).ceil() as usize;
            let mut at: Vec<f32> = placed
                .faces
                .faces
                .iter()
                .zip(&found.face)
                .filter(|(_, c)| usize::from(**c) == r)
                .map(|(f, _)| centroid(&f.points)[axis])
                .collect();
            at.sort_by(f32::total_cmp);
            // Midway between two neighbouring distinct values, so a plane
            // never lies on a face across the axis.
            for j in 1..k {
                let mut i = (j * at.len() / k).max(1);
                while i < at.len() && at[i] <= at[i - 1] {
                    i += 1;
                }
                let Some(&above) = at.get(i) else { continue };
                let v = (at[i - 1] + above) / 2.0;
                if !auto.contains(&v) {
                    auto.push(v);
                }
            }
        }
        if auto.len() == before {
            return Err(too_big(&auto));
        }
    }
}

/// What the heaviest room is made of, for a level no automatic plane parts
/// further.
fn over_full(o: &Open, placed: &Placed, found: &Rooms, load: &[usize], axis: usize, auto: &[f32]) -> String {
    let Some(room) = (0..found.count).max_by_key(|&r| (load[r], std::cmp::Reverse(r))) else { return String::new() };
    let of_room = |i: &usize| usize::from(found.face[*i]) == room;
    let mut clusters: BTreeMap<u16, usize> = BTreeMap::new();
    let (mut lo, mut hi, mut faces) = (f32::INFINITY, f32::NEG_INFINITY, 0);
    for i in (0..placed.cluster.len()).filter(of_room) {
        *clusters.entry(placed.cluster[i]).or_default() += 1;
        faces += 1;
        let at = centroid(&placed.faces.faces[i].points)[axis];
        (lo, hi) = (lo.min(at), hi.max(at));
    }
    let across = auto.iter().filter(|&&at| at > lo && at < hi).count();
    let mut most: Vec<(usize, u16)> = clusters.iter().map(|(&c, &n)| (n, c)).collect();
    most.sort_unstable_by(|a, b| b.cmp(a));
    let named: Vec<String> = (most.iter().take(4))
        .map(|&(n, c)| {
            let portals = o.z.portals.iter().filter(|p| p.clusters.contains(&c)).count();
            format!("{n} in cluster {c}{} with {portals} portals", if o.is_pocket(c) { " (a pocket)" } else { "" })
        })
        .collect();
    format!(
        "its {faces} faces lie from {lo:.1} to {hi:.1} along {}, across {across} of the planes, in {} clusters: {}; {} faces of the level lie in no open cluster",
        ["x", "y", "z"][axis],
        clusters.len(),
        named.join(", "),
        placed.unplaced
    )
}

// Rooms by name.

/// The start of a drawn mesh's name that says which room it is: an
/// exported level names each cluster's mesh `cluster_<i>` (`level.rs`).
const CLUSTER_MESH: &str = "cluster_";

/// The room number of a mesh named exactly `cluster_<decimal>`.
fn cluster_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix(CLUSTER_MESH)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The rooms the drawn meshes' names give.
struct Names {
    /// Per scene mesh, its room: the meshes' numbers numbered densely in
    /// ascending order. `None` for a mesh of another name or with no drawn
    /// face.
    room: Vec<Option<u16>>,
    /// Per room, the name of its first mesh.
    mesh: Vec<String>,
}

/// The rooms of the drawn meshes named `cluster_<n>`; `None` when no drawn
/// mesh is so named. More names than [`MAX_ROOMS`] is an error.
fn room_names(scene: &Scene, tris: &[Tri]) -> Result<Option<Names>> {
    let mut drawn = vec![false; scene.meshes.len()];
    for t in tris.iter().filter(|t| t.drawn) {
        drawn[t.mesh] = true;
    }
    let numbers: Vec<Option<u64>> = scene
        .meshes
        .iter()
        .zip(&drawn)
        .map(|(m, &d)| if d { cluster_number(&m.name) } else { None })
        .collect();
    let distinct: BTreeSet<u64> = numbers.iter().flatten().copied().collect();
    if distinct.is_empty() {
        return Ok(None);
    }
    if distinct.len() > MAX_ROOMS {
        return Err(Error::Build(format!(
            "{} rooms are named by `{CLUSTER_MESH}<n>` meshes, more than the {MAX_ROOMS} a structure holds: join some of the meshes, or rename them for the portals to find the rooms",
            distinct.len()
        )));
    }
    let dense: BTreeMap<u64, u16> = distinct.iter().enumerate().map(|(i, &n)| (n, i as u16)).collect();
    let room: Vec<Option<u16>> = numbers.iter().map(|n| n.map(|n| dense[&n])).collect();
    let mut mesh = vec![String::new(); distinct.len()];
    for (m, r) in scene.meshes.iter().zip(&room) {
        if let Some(r) = r
            && mesh[usize::from(*r)].is_empty()
        {
            mesh[usize::from(*r)] = m.name.clone();
        }
    }
    Ok(Some(Names { room, mesh }))
}

/// What placing by mesh name did, for the report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NamedFacts {
    /// Rooms from the names; 0 when the flood found the rooms.
    rooms: usize,
    /// Faces of other meshes given the room of the leaf beside their
    /// middle.
    faces_by_leaf: usize,
    /// Faces of other meshes in no open leaf, given the nearest named
    /// face's room.
    faces_by_nearest: usize,
    /// Leaves with no named face given a room through open space.
    leaves_spread: usize,
    /// Leaves open space joins to no leaf with a room, given the nearest
    /// named face's room.
    leaves_nearest: usize,
}

/// Each face's, leaf's and sky triangle's room by mesh name.
struct ByName {
    face: Vec<u16>,
    leaves: Vec<u16>,
    sky: Vec<u16>,
    facts: NamedFacts,
}

/// Adds `area` to room `r` in `shares`.
fn add_share(shares: &mut Vec<(u16, f64)>, r: u16, area: f64) {
    match shares.iter_mut().find(|s| s.0 == r) {
        Some(s) => s.1 += area,
        None => shares.push((r, area)),
    }
}

/// The room of the leaf just off `c` along `n`, at the first of [`NUDGE`]
/// that is open.
fn leaf_nudge(z: &Zoned, leaf_room: &[u16], c: [f32; 3], n: [f32; 3]) -> Option<u16> {
    NUDGE.iter().find_map(|&d| {
        let p = std::array::from_fn(|a| c[a] + n[a] * d);
        collision_build::query::locate(&z.compiled.bsp, p).and_then(|l| leaf_room.get(l).copied())
    })
}

/// Rooms by mesh name in the compile `z`:
///
/// 1. A face of a `cluster_<n>` mesh is in room n (`mesh_room`).
/// 2. Each leaf takes the room with the most named-face area in it
///    ([`Zoned::leaf_areas`]), the lowest on a tie.
/// 3. A leaf with none takes one breadth first over the open links from
///    the leaves that have one, each leaf's neighbours in leaf order.
/// 4. A leaf still without takes the room of the named face nearest the
///    middle of a link it has (an open link's, else a portal link's);
///    room 0 with no link.
/// 5. A face of any other mesh takes the room of the leaf just off its
///    middle ([`leaf_nudge`]), else the nearest named face's.
/// 6. A sky triangle takes the room of most of its area, else as 5.
fn by_name(z: &Zoned, faces: &Faces, mesh_room: &[Option<u16>], sky: &[[[f32; 3]; 3]]) -> ByName {
    let leaves = z.leaf_cluster.len();
    let named: Vec<Option<u16>> = faces.mesh.iter().map(|&m| mesh_room.get(m).copied().flatten()).collect();
    let mut facts = NamedFacts::default();

    let mut shares: Vec<Vec<(u16, f64)>> = vec![Vec::new(); leaves];
    for (f, r) in faces.faces.iter().zip(&named) {
        let Some(r) = *r else { continue };
        for (l, a) in z.leaf_areas(&f.points, f.normal) {
            if let Some(s) = shares.get_mut(l) {
                add_share(s, r, a);
            }
        }
    }
    let mut leaf_room: Vec<Option<u16>> = shares
        .iter()
        .map(|s| {
            s.iter()
                .copied()
                .fold(None, |best: Option<(u16, f64)>, x| match best {
                    Some(b) if b.1 > x.1 || (b.1 == x.1 && b.0 < x.0) => Some(b),
                    _ => Some(x),
                })
                .map(|b| b.0)
        })
        .collect();

    let mut next: Vec<Vec<usize>> = vec![Vec::new(); leaves];
    for l in &z.open_links {
        let [a, b] = l.leaves;
        if a != b && a < leaves && b < leaves {
            next[a].push(b);
            next[b].push(a);
        }
    }
    for n in &mut next {
        n.sort_unstable();
        n.dedup();
    }
    let mut queue: std::collections::VecDeque<usize> = (0..leaves).filter(|&l| leaf_room[l].is_some()).collect();
    while let Some(l) = queue.pop_front() {
        let r = leaf_room[l];
        for &n in &next[l] {
            if leaf_room[n].is_none() {
                leaf_room[n] = r;
                facts.leaves_spread += 1;
                queue.push_back(n);
            }
        }
    }

    let near = Near::new(
        faces
            .faces
            .iter()
            .zip(&named)
            .filter_map(|(f, r)| (*r).map(|r| (centroid(&f.points), r))),
    );
    let mut point: Vec<Option<[f32; 3]>> = vec![None; leaves];
    for l in &z.open_links {
        for &x in &l.leaves {
            if let Some(p) = point.get_mut(x) {
                p.get_or_insert(l.centre);
            }
        }
    }
    for c in &z.portal_links {
        for x in [c.front, c.back] {
            if let Some(p) = point.get_mut(x) {
                p.get_or_insert(c.centre);
            }
        }
    }
    let leaf_room: Vec<u16> = leaf_room
        .iter()
        .enumerate()
        .map(|(l, r)| {
            r.unwrap_or_else(|| {
                facts.leaves_nearest += 1;
                point[l].and_then(|p| near.nearest(p)).unwrap_or(0)
            })
        })
        .collect();

    let face: Vec<u16> = faces
        .faces
        .iter()
        .zip(&named)
        .map(|(f, r)| {
            if let Some(r) = *r {
                return r;
            }
            let c = centroid(&f.points);
            if let Some(r) = leaf_nudge(z, &leaf_room, c, f.normal) {
                facts.faces_by_leaf += 1;
                return r;
            }
            facts.faces_by_nearest += 1;
            near.nearest(c).unwrap_or(0)
        })
        .collect();

    let sky = sky
        .iter()
        .map(|t| {
            let n = fan_normal(t);
            let c = centroid(t);
            let mut sum: Vec<(u16, f64)> = Vec::new();
            for (l, a) in z.leaf_areas(t, n) {
                if let Some(&r) = leaf_room.get(l) {
                    add_share(&mut sum, r, a);
                }
            }
            sum.sort_by_key(|s| s.0);
            largest(&sum)
                .map(|s| s.0)
                .or_else(|| leaf_nudge(z, &leaf_room, c, n))
                .unwrap_or_else(|| near.nearest(c).unwrap_or(0))
        })
        .collect();

    ByName {
        face,
        leaves: leaf_room,
        sky,
        facts,
    }
}

/// The level compiled once with the input portals as splitters, its rooms
/// the drawn meshes named `cluster_<n>` ([`room_names`], [`by_name`]): no
/// automatic plane, no face cut, no pocket, no room folded or joined. A
/// portal is written once per input and pair of different rooms its
/// portal links join (the leaf behind the node's plane, then the one in
/// front); an input that joins none is idle. A room over [`ROOM_CAP`] is
/// refused, naming its mesh.
fn named_zone(
    tris: &[Tri],
    resolved: &[Resolved],
    materials: usize,
    faces: Faces,
    inputs: &[InPortal],
    names: &Names,
    t: &mut Vec<Timing>,
) -> Result<Zoning> {
    let mut collider = timing::timed(t, "collision", || Collider::new(tris, resolved))?;
    let input: Vec<Vec<[f32; 3]>> = inputs.iter().map(|p| p.points.clone()).collect();
    let z = timing::timed(t, "compile", || collider.compile(&input))?;
    let sky: Vec<[[f32; 3]; 3]> = tris
        .iter()
        .filter(|t| t.collides && matches!(resolved[t.res].name.special, Some(Special::Sky(_))))
        .map(|t| t.pts)
        .collect();
    let rooms = names.mesh.len();
    let mut found = timing::timed(t, "place", || by_name(&z, &faces, &names.room, &sky));
    found.facts.rooms = rooms;
    let load = loads(&faces.faces, &found.face, rooms);
    if let Some(r) = (0..rooms).find(|&r| load[r] > ROOM_CAP) {
        return Err(Error::Build(format!(
            "the room of mesh `{}` draws {} corners or indices, more than the {ROOM_CAP} a room holds: split the mesh into more `{CLUSTER_MESH}<n>` meshes with `+portal` faces between them",
            names.mesh[r], load[r]
        )));
    }

    let planes = &z.compiled.bsp.planes;
    let mut order: Vec<usize> = (0..z.portal_links.len()).collect();
    order.sort_by_key(|&k| z.portal_links[k].source);
    let mut joins = vec![false; inputs.len()];
    let mut seen: BTreeSet<(usize, [u16; 2])> = BTreeSet::new();
    let mut portals: Vec<RoomPortal> = Vec::new();
    for k in order {
        let link = &z.portal_links[k];
        let (Some(input), Some(plane), Some(&back), Some(&front)) = (
            inputs.get(link.source),
            planes.get(link.plane as usize),
            found.leaves.get(link.back),
            found.leaves.get(link.front),
        ) else {
            continue;
        };
        if back == front || !seen.insert((link.source, [back.min(front), back.max(front)])) {
            continue;
        }
        joins[link.source] = true;
        portals.push(RoomPortal {
            clusters: [back, front],
            plane: link.plane,
            points: z.portal_points.get(link.source).cloned().unwrap_or_else(|| input.points.clone()),
            flags: portal_flags(input, &resolved[input.res].name, plane.0),
        });
    }
    let idle: Vec<usize> = (0..inputs.len()).filter(|&s| !joins[s]).collect();
    let why: Vec<(usize, Idle)> = if idle.is_empty() {
        Vec::new()
    } else {
        z.idle_whys().into_iter().filter(|(s, _)| *s < inputs.len() && !joins[*s]).collect()
    };
    let mut sky_rooms = Vec::new();
    if !found.sky.is_empty() {
        sky_rooms = vec![false; rooms];
        for &r in &found.sky {
            if let Some(s) = sky_rooms.get_mut(usize::from(r)) {
                *s = true;
            }
        }
    }
    let count = portals.len();
    let facts = found.facts;
    Ok(Zoning {
        collision: timing::timed(t, "finish", || collider.finish(z.compiled.bsp, materials)),
        zones: Zones {
            clusters: rooms,
            face: found.face,
            leaves: found.leaves,
            portals,
            sky: sky_rooms,
        },
        faces,
        portals: count,
        idle,
        why,
        auto: 0,
        cut: 0,
        unplaced: facts.faces_by_nearest,
        folded: 0,
        pockets: 0,
        joins: Joins::default(),
        facts: None,
        named: facts,
    })
}

// The report.

/// The triangles' bounds: x min, x max, y min, y max, z min, z max.
fn bounds(tris: &[Tri]) -> [f32; 6] {
    bounds_of(tris.iter().flat_map(|t| t.pts))
}

/// The bounds of `points`: x min, x max, y min, y max, z min, z max; all
/// 0 for none.
fn bounds_of(points: impl IntoIterator<Item = [f32; 3]>) -> [f32; 6] {
    let mut b = [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY];
    for p in points {
        for a in 0..3 {
            b[a * 2] = b[a * 2].min(p[a]);
            b[a * 2 + 1] = b[a * 2 + 1].max(p[a]);
        }
    }
    if b.iter().all(|c| c.is_finite()) { b } else { [0.0; 6] }
}

fn row(name: &str, r: &Resolved, triangles: usize) -> MaterialRow {
    let (kind, shader, picture) = match &r.class {
        Class::Special => ("special", None, None),
        Class::Shader(k) => ("shader", Some(k.path.clone()), None),
        Class::Picture(p) => ("picture", None, Some([p.image.width, p.image.height])),
        Class::Dev => ("dev", None, None),
    };
    MaterialRow {
        name: name.to_string(),
        base: r.name.base.clone(),
        kind: kind.to_string(),
        shader,
        picture,
        triangles,
    }
}

/// The rows of the scene's materials, and one for triangles with none when
/// there are any.
fn rows(scene: &Scene, resolved: &[Resolved], counts: &Counts) -> Vec<MaterialRow> {
    let mut rows: Vec<MaterialRow> = scene
        .materials
        .iter()
        .enumerate()
        .map(|(i, m)| row(&m.name, &resolved[i], counts.per_material[i]))
        .collect();
    let none = resolved.len() - 1;
    if counts.per_material[none] > 0 {
        rows.push(row("(no material)", &resolved[none], counts.per_material[none]));
    }
    rows
}

/// The problems of materials the build could not resolve and used. A
/// material no drawn face uses only collides.
fn material_problems(scene: &Scene, resolved: &[Resolved], palette: &Palette, tris: &[Tri]) -> Vec<String> {
    let mut drawn = vec![false; resolved.len()];
    for t in tris.iter().filter(|t| t.drawn) {
        drawn[t.res] = true;
    }
    let mut out = Vec::new();
    for (i, m) in scene.materials.iter().enumerate() {
        if !matches!(resolved[i].class, Class::Dev) || palette.slots[i].is_none() {
            continue;
        }
        out.push(if drawn[i] {
            format!("material {}: no shader of that name in the base and no picture; drawn with the dev ruler", m.name)
        } else {
            format!("material {}: no shader of that name in the base; its collision is the default material", m.name)
        });
    }
    let none = resolved.len() - 1;
    if palette.slots[none].is_some() {
        out.push("triangles with no material: drawn with the dev ruler".into());
    }
    out
}

/// The notes of the build, after the scene's own.
fn notes(scene: &Scene, opts: &Options, resolved: &[Resolved], counts: &Counts, tris: &[Tri]) -> Vec<String> {
    let mut notes = scene.notes.clone();
    let mut drawn = vec![false; scene.meshes.len()];
    for t in tris.iter().filter(|t| t.drawn) {
        drawn[t.mesh] = true;
    }
    if scene.metres.is_none() && opts.scale.is_none() {
        notes.push("the file has no unit: read as metres".into());
    }
    let collision = scene.meshes.iter().filter(|m| is_collision_mesh(&m.name)).count();
    if collision > 0 {
        notes.push(format!(
            "collision comes from the `collision` mesh ({collision}): its faces are not drawn, and drawn faces of other meshes do not collide"
        ));
    }
    for (mi, m) in scene.meshes.iter().enumerate() {
        // Coordinates matter only to a mesh with a drawn face (not a
        // collision or portal mesh).
        if m.uvs.is_empty() && drawn[mi] {
            notes.push(format!(
                "mesh {} ({}): no texture coordinates; projected from the world",
                mi, m.name
            ));
        }
    }
    let used: Vec<&Resolved> = resolved
        .iter()
        .zip(&counts.per_material)
        .filter(|(_, n)| **n > 0)
        .map(|(r, _)| r)
        .collect();
    let mut inert: BTreeSet<char> = used.iter().flat_map(|r| r.name.inert()).collect();
    // A door portal (`|`) is read and changes nothing.
    if used.iter().any(|r| r.name.special == Some(Special::Portal) && r.name.door()) {
        inert.insert('|');
    }
    if !inert.is_empty() {
        let list: Vec<String> = inert
            .iter()
            .map(|c| if *c == '-' { "- (breakable: two-sided only)".to_string() } else { c.to_string() })
            .collect();
        notes.push(format!("material name symbols read and ignored: {}", list.join(" ")));
    }
    if used.iter().any(|r| matches!(r.name.special, Some(Special::Sky(Some(n))) if n >= 1)) {
        notes.push("`+sky1` and up are read as `+sky`: every sky face shows sky 0".into());
    }
    notes
}

/// How the file's `+portal` polygons fared in a compile with no automatic
/// plane, for the error of a level that then needed planes; `None` when
/// every one joins two rooms. Widths are a gap's (twice area over
/// perimeter), in world units.
fn idle_facts(z: &Zoned, inputs: usize, largest: usize, total: usize) -> Option<String> {
    let why: Vec<Idle> = z.idle_whys().into_iter().filter(|(s, _)| *s < inputs).map(|(_, w)| w).collect();
    if why.is_empty() {
        return None;
    }
    let gap = |lo: f32, hi: f32| {
        why.iter().filter(|w| matches!(w, Idle::Leak(l) if 2.0 * l.widest >= lo && 2.0 * l.widest < hi)).count()
    };
    Some(format!(
        "before any automatic plane {} of {inputs} `+portal` polygons joined no two rooms ({} in solid; the space meets round the rest by a gap under 0.05 world units wide: {}, 0.05 to 0.5: {}, wider: {}) and the largest room drew {largest} of the level's {total} corners or indices",
        why.len(),
        why.iter().filter(|w| matches!(w, Idle::Solid)).count(),
        gap(f32::NEG_INFINITY, 0.05),
        gap(0.05, 0.5),
        gap(0.5, f32::INFINITY),
    ))
}

/// The report's note and the problem's words for idle portal `portal`,
/// whose centroid is `at` in the file's units and axes.
fn idle_words(portal: usize, at: [f32; 3], why: Option<&Idle>, space: &Space) -> (Option<IdleNote>, String) {
    match why {
        Some(Idle::Solid) => (
            Some(IdleNote {
                portal,
                solid: true,
                links: 0,
                narrowest: 0.0,
                at,
                widest: 0.0,
                widest_at: at,
            }),
            "it lies in solid, or every part of it between open space is too thin to count".into(),
        ),
        Some(Idle::Leak(l)) => {
            let gap = space.back(l.widest_at);
            let narrowest = l.narrowest / space.scale;
            let widest = l.widest / space.scale;
            let note = IdleNote {
                portal,
                solid: false,
                links: l.links,
                narrowest,
                at: space.back(l.at),
                widest,
                widest_at: gap,
            };
            let words = format!(
                "the space meets round it through a gap about {:.3} wide at ({:.2}, {:.2}, {:.2}), {} open links from one side to the other",
                2.0 * widest,
                gap[0],
                gap[1],
                gap[2],
                l.links
            );
            (Some(note), words)
        }
        None => (None, "it does not close its opening, or the level is open around it".into()),
    }
}

/// What the rooms of the build came to, for the report.
#[derive(Default)]
struct RoomCounts {
    clusters: usize,
    portals: usize,
    portal_faces: usize,
    idle: usize,
    leaks: Vec<IdleNote>,
    auto: usize,
    cut: usize,
    unplaced: usize,
    folded: usize,
    pockets: usize,
    joins: Joins,
    facts: Option<RoundFacts>,
    named: NamedFacts,
}

/// Builds `scene` to a structure. `shader` names the base's shader of a
/// material's base name, if the base has one.
///
/// A level with no `+portal` face whose drawn faces fit one cluster
/// (`ROOM_CAP` corners and indices) is one cluster, with no zones.
/// Otherwise its collision is compiled with the portals as splitters and
/// its faces are put in rooms: by the names of its `cluster_<n>` meshes
/// when it has any (`named_zone`), else by the flood (`zone`).
pub fn build(
    scene: &Scene,
    opts: &Options,
    shader: &dyn Fn(&str) -> Option<TagKey>,
) -> Result<Built> {
    let mut t: Vec<Timing> = Vec::new();
    let (space, resolved, palette, world, mut tris, portal_tris, counts) = timing::timed(&mut t, "gather", || -> Result<_> {
        let space = Space::new(scene, opts)?;
        let resolved = resolve_all(scene, shader, opts);
        let mut palette = Palette::new(resolved.len());
        let world = world(scene, &space);
        let (tris, portal_tris, counts) = gather(scene, &world, &resolved, &mut palette);
        Ok((space, resolved, palette, world, tris, portal_tris, counts))
    })?;
    let faces = timing::timed(&mut t, "faces", || make_faces(scene, &world, &tris, &resolved));
    if faces.faces.is_empty() {
        return Err(Error::Build("nothing is drawn".into()));
    }
    let inputs = portal_polygons(&portal_tris);
    let (corners, indices) = load_of(&faces.faces);
    let materials = palette.list.len();
    let placed = if tris.iter().any(|t| t.object.is_some()) {
        timing::timed(&mut t, "placed", || Apart::of(&mut tris, &resolved, opts.objects_apart).build(&mut tris, materials))
    } else {
        Solids::default()
    };
    let (mut coll, faces, zones, rc) = if inputs.is_empty() && corners <= ROOM_CAP && indices <= ROOM_CAP {
        let mut collider = timing::timed(&mut t, "collision", || Collider::new(&tris, &resolved))?;
        let z = timing::timed(&mut t, "compile", || collider.compile(&[]))?;
        timing::add(&mut t, "place", 0.0, 0);
        let rc = RoomCounts {
            clusters: 1,
            ..RoomCounts::default()
        };
        (timing::timed(&mut t, "finish", || collider.finish(z.compiled.bsp, materials)), faces, None, rc)
    } else {
        let z = match room_names(scene, &tris)? {
            Some(names) => named_zone(&tris, &resolved, materials, faces, &inputs, &names, &mut t)?,
            None => zone(&tris, &resolved, materials, &faces, &inputs, &mut t)?,
        };
        let mut coll = z.collision;
        let mut leaks = Vec::new();
        for &s in &z.idle {
            let at = space.back(centroid(&inputs[s].points));
            let why = z.why.iter().find(|(w, _)| *w == s).map(|(_, w)| w);
            let (note, words) = idle_words(s, at, why, &space);
            coll.problems.push(format!(
                "portal at ({:.2}, {:.2}, {:.2}) joins no two rooms: {words}",
                at[0], at[1], at[2]
            ));
            leaks.extend(note);
        }
        let rc = RoomCounts {
            clusters: z.zones.clusters,
            portals: z.portals,
            portal_faces: inputs.len(),
            idle: z.idle.len(),
            leaks,
            auto: z.auto,
            cut: z.cut,
            unplaced: z.unplaced,
            folded: z.folded,
            pockets: z.pockets,
            joins: z.joins,
            facts: z.facts,
            named: z.named,
        };
        (coll, z.faces, Some(z.zones), rc)
    };
    let tail = timeline::host_clock::Instant::now();
    let surfaces = coll.bsp.surfaces.len();
    let mut found = material_problems(scene, &resolved, &palette, &tris);
    found.append(&mut coll.problems);
    found.extend(placed.problems);
    let mut notes = notes(scene, opts, &resolved, &counts, &tris);
    let (cut, covered) = (coll.cut + placed.cut, coll.covered + placed.covered);
    notes.extend(overlap_note(cut, covered));
    notes.extend(placed.notes);
    if rc.folded > 0 {
        notes.push(format!("{} sealed pockets with drawn faces joined the nearest room", rc.folded));
    }
    if rc.joins.auto > 0 {
        notes.push(format!(
            "{} rooms joined across automatic planes: together they fit {AUTO_FILL} of the room cap",
            rc.joins.auto
        ));
    }
    if rc.joins.over > 0 {
        found.push(format!(
            "{} rooms joined to their lightest neighbour to fit the {MAX_ROOMS} rooms a structure holds: `+portal` faces that close fewer, larger rooms avoid it",
            rc.joins.over
        ));
    }
    if let Some(f) = rc.facts {
        notes.push(format!("rooms: {}", f.describe()));
    }
    let named = rc.named;
    if named.rooms > 0 {
        notes.push(format!(
            "rooms: {} from the drawn meshes named `{CLUSTER_MESH}<n>`; faces of other meshes: {} by the leaf beside them, {} by the nearest named face; leaves with no named face: {} through open space, {} by the nearest named face",
            named.rooms, named.faces_by_leaf, named.faces_by_nearest, named.leaves_spread, named.leaves_nearest
        ));
    }
    if rc.auto > 0 {
        notes.push(format!(
            "the level passed {ROOM_CAP} drawn vertices or indices in one room: {} portal planes added, {} rooms; `+portal` faces choose the cuts",
            rc.auto, rc.clusters
        ));
    }
    let mut report = Report {
        version: VERSION,
        meshes: scene.meshes.len(),
        triangles: scene.triangles(),
        degenerate: counts.degenerate,
        faces: faces.faces.len(),
        joined: faces.joined,
        drawn_triangles: faces.drawn_triangles,
        drawn_vertices: faces.corners,
        collision_polygons: coll.polygons + placed.polygons,
        collision_surfaces: surfaces,
        overlaps_cut: cut,
        overlaps_covered: covered,
        placed_objects: placed.objects,
        placed_parts: placed.placed.len(),
        placed_surfaces: placed.surfaces,
        placed_largest: placed.largest,
        climbable: coll.climbable + placed.climbable,
        invisible: coll.invisible + placed.invisible,
        scale: space.scale,
        up: if space.y_up { "y" } else { "z" }.into(),
        bounds: bounds(&tris),
        materials: rows(scene, &resolved, &counts),
        dropped: counts.dropped.clone(),
        clusters: rc.clusters,
        portals: rc.portals,
        portal_faces: rc.portal_faces,
        idle_portals: rc.idle,
        idle_leaks: rc.leaks,
        auto_portals: rc.auto,
        faces_cut: rc.cut,
        faces_unplaced: rc.unplaced,
        clusters_folded: rc.folded,
        pockets: rc.pockets,
        rooms_joined: rc.joins.over,
        rooms_named: named.rooms,
        faces_by_leaf: named.faces_by_leaf,
        faces_by_nearest: named.faces_by_nearest,
        leaves_spread: named.leaves_spread,
        leaves_nearest: named.leaves_nearest,
        collision_meshes: scene.meshes.iter().filter(|m| is_collision_mesh(&m.name)).count(),
        notes,
        problems: found,
        timings: Vec::new(),
    };
    let flat = faces.normals.iter().all(Vec::is_empty);
    let brushed = Brushed {
        mesh: Mesh { faces: faces.faces },
        material: faces.material,
        materials: palette.list,
        props: if palette.props.iter().any(|p| *p != MaterialProps::default()) {
            palette.props
        } else {
            Vec::new()
        },
        collision: coll.bsp,
        placed: placed.placed,
        normals: if flat { Vec::new() } else { faces.normals },
        zones,
        lighting: Lighting::Flat,
        chart: None,
    };
    brushed.check().map_err(|e| Error::Build(e.to_string()))?;
    timing::add(&mut t, "finish", tail.elapsed().as_secs_f32(), 0);
    report.timings = t;
    Ok(Built { brushed, report })
}

#[path = "apart.rs"]
mod apart;
#[path = "limits.rs"]
pub mod limits;
#[path = "memo.rs"]
mod memo;

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
