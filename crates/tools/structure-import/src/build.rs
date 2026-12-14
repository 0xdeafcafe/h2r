//! A scene to a structure (docs/apps/studio/structure-import.md, "The
//! build"): render faces, materials and collision, in the game's axes and
//! units.
//!
//! The build is deterministic: the same scene and options give the same
//! structure and report. Triangles are read in file order. A triangle that
//! is drawn joins a neighbour of its mesh and material into one four-corner
//! face when the two make one flat convex quad; collision is the colliding
//! triangles, joined and compiled by `collision-build`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use collision_build::Polygon;
use collision_build::from_render::{FromRender, from_render};
use content_kit::stage::brushed::{self, Brushed, Material, MaterialProps};
use content_kit::stage::mesh::{Face, Mesh, Surface};
use content_kit::stage::texture::Image;
use tags::repo::TagKey;

use crate::names::{self, Name, Special};
use crate::scene::{self, Scene, Up};
use crate::{Error, Result, picture};

/// The report's version.
pub const VERSION: u32 = 1;

/// Metres in a world unit.
const METRES_PER_UNIT: f32 = 3.048;
/// Triangles of less area than this, after scaling, are dropped.
const MIN_AREA: f32 = 1e-8;
/// Texture tile, in world units, for coordinates the file does not give.
const TILE: f32 = 2.56;
/// Most corners of the faces of one cluster.
const MAX_VERTICES: usize = 65_535;
/// How far a corner may lie off the other triangle's plane, and the angle
/// between two normals, for two triangles to join.
const PLANAR: f32 = 1e-4;
const JOIN_COS: f32 = 0.999_961_9;

/// What the build is told besides the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// World units to the file's: replaces the scene's own metres.
    pub scale: Option<f32>,
    /// Replaces the scene's up axis.
    pub up: Option<Up>,
    /// Largest side of a picture; larger ones are shrunk.
    pub max_picture: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scale: None,
            up: None,
            max_picture: 1024,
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
    pub notes: Vec<String>,
    pub problems: Vec<String>,
}

/// The file's axes and units to the game's.
struct Space {
    y_up: bool,
    scale: f32,
}

impl Space {
    fn new(scene: &Scene, opts: &Options) -> Result<Self> {
        let scale = opts
            .scale
            .unwrap_or_else(|| scene.metres.unwrap_or(1.0) / METRES_PER_UNIT);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(Error::Build(format!("the scale {scale} is not a finite positive number")));
        }
        let y_up = opts.up.unwrap_or(scene.up) == Up::Y;
        Ok(Self { y_up, scale })
    }

    /// A direction in the game's axes.
    fn turn(&self, v: [f32; 3]) -> [f32; 3] {
        if self.y_up { [v[0], -v[2], v[1]] } else { v }
    }

    fn point(&self, p: [f32; 3]) -> [f32; 3] {
        self.turn(p).map(|c| c * self.scale)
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

impl Resolved {
    fn drawn(&self) -> bool {
        self.name.drawn()
    }

    fn collides(&self) -> bool {
        self.name.collides()
    }
}

/// The pictures made so far, so equal ones share and names stay unique.
#[derive(Default)]
struct Pictures {
    made: Vec<(String, brushed::Picture)>,
}

impl Pictures {
    fn make(&mut self, base: &str, p: &scene::Picture, colour: [f32; 4], max: u32) -> brushed::Picture {
        let fitted = picture::fit(p, max);
        let image = Image {
            width: fitted.width,
            height: fitted.height,
            pixels: tint(&fitted.rgba, colour),
        };
        let stem = stem(base);
        if let Some((_, q)) = self.made.iter().find(|(s, q)| *s == stem && q.image == image) {
            return q.clone();
        }
        let name = self.unique(&stem);
        let made = brushed::Picture { name, image };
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
fn stem(base: &str) -> String {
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
fn surface_flags(name: &Name, two_sided: bool) -> u8 {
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
        Class::Picture(pictures.make(&name.full(), p, m.colour, opts.max_picture))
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
    slot: u16,
    v: [u32; 3],
    pts: [[f32; 3]; 3],
    drawn: bool,
    collides: bool,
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

/// Every triangle that is kept, with its material taken into the palette.
fn gather(
    scene: &Scene,
    world: &World,
    resolved: &[Resolved],
    palette: &mut Palette,
) -> (Vec<Tri>, Counts) {
    let none = resolved.len() - 1;
    let mut counts = Counts {
        per_material: vec![0; resolved.len()],
        ..Counts::default()
    };
    let mut tris = Vec::new();
    for (mi, mesh) in scene.meshes.iter().enumerate() {
        for t in &mesh.triangles {
            let res = t.material.map_or(none, |m| m as usize);
            counts.per_material[res] += 1;
            let pts = t.vertices.map(|v| world.positions[mi][v as usize]);
            if area(&pts) < MIN_AREA {
                counts.degenerate += 1;
                continue;
            }
            let (drawn, collides) = (resolved[res].drawn(), resolved[res].collides());
            if !drawn && !collides {
                *counts.dropped.entry(reason(&resolved[res].name)).or_insert(0) += 1;
                continue;
            }
            let slot = palette.slot(resolved, res);
            tris.push(Tri {
                mesh: mi,
                res,
                slot,
                v: t.vertices,
                pts,
                drawn,
                collides,
            });
        }
    }
    (tris, counts)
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
    normals: Vec<Vec<[f32; 3]>>,
    joined: usize,
    drawn_triangles: usize,
    corners: usize,
}

impl Faces {
    fn push(&mut self, corners: &[Corner], normals: Vec<[f32; 3]>, slot: u16, two_sided: bool) {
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
            self.add(face, normals, slot);
            self.add(back, back_normals, slot);
        } else {
            self.add(face, normals, slot);
        }
    }

    fn add(&mut self, face: Face, normals: Vec<[f32; 3]>, slot: u16) {
        self.faces.push(face);
        self.material.push(slot);
        self.normals.push(normals);
    }
}

/// Every mesh's drawn triangles as faces.
fn make_faces(scene: &Scene, world: &World, tris: &[Tri], resolved: &[Resolved]) -> Faces {
    let mut out = Faces::default();
    for (mi, mesh) in scene.meshes.iter().enumerate() {
        let drawn: Vec<(&Tri, [Corner; 3])> = tris
            .iter()
            .filter(|t| t.mesh == mi && t.drawn)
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
            out.push(face, normals, tri.slot, resolved[tri.res].two_sided);
        }
    }
    out
}


// Collision.

/// The colliding triangles as polygons, a group for each set of surface
/// flags (two-sided, invisible, climbable), in flag order; each polygon
/// carries its group's flags.
fn polygons(tris: &[Tri], resolved: &[Resolved]) -> Vec<Polygon> {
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

/// The collision BSP of `tris`. Faces that overlap on one plane are cut
/// apart first (`collision_build::disjoint`); a pair the build still
/// refuses loses its smaller face, with a problem, up to
/// [`OVERLAP_RETRIES`] times.
fn collision(tris: &[Tri], resolved: &[Resolved], materials: usize) -> Result<Collision> {
    if !tris.iter().any(|t| t.collides) {
        return Err(Error::Build("no triangle collides".into()));
    }
    let apart = collision_build::disjoint(&polygons(tris, resolved));
    let mut polys = apart.polygons;
    let mut problems = Vec::new();
    let mut retries = 0;
    let compiled = loop {
        match collision_build::build(&polys) {
            Ok(c) => break c,
            Err(collision_build::Error::Overlap { a, b }) if retries < OVERLAP_RETRIES && a.max(b) < polys.len() => {
                let drop = if polygon_area(&polys[b]) < polygon_area(&polys[a]) { b } else { a };
                let at = polys[drop].points.iter().fold([0.0f32; 3], |s, p| std::array::from_fn(|k| s[k] + p[k]));
                let at = at.map(|c| c / polys[drop].points.len() as f32);
                problems.push(format!(
                    "collision: a face at ({:.2}, {:.2}, {:.2}) overlaps another on one plane and cannot be cut apart; left out of collision",
                    at[0], at[1], at[2]
                ));
                polys.remove(drop);
                retries += 1;
            }
            Err(e) => return Err(Error::Build(format!("collision does not compile: {e}"))),
        }
    };
    problems.extend(collision_build::verify::check(&compiled.bsp, materials));
    Ok(Collision {
        bsp: compiled.bsp,
        polygons: polys.len(),
        cut: apart.cut.len(),
        covered: apart.covered.len(),
        climbable: polys.iter().filter(|p| p.flags & SURFACE_CLIMBABLE != 0).count(),
        invisible: polys.iter().filter(|p| p.flags & SURFACE_INVISIBLE != 0).count(),
        problems,
    })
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

// The report.

/// The triangles' bounds: x min, x max, y min, y max, z min, z max.
fn bounds(tris: &[Tri]) -> [f32; 6] {
    let mut b = [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY];
    for p in tris.iter().flat_map(|t| t.pts) {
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

/// The problems of materials the build could not resolve and used.
fn material_problems(scene: &Scene, resolved: &[Resolved], palette: &Palette) -> Vec<String> {
    let mut out = Vec::new();
    for (i, m) in scene.materials.iter().enumerate() {
        if matches!(resolved[i].class, Class::Dev) && palette.slots[i].is_some() {
            out.push(format!(
                "material {}: no shader of that name in the base and no picture; drawn with the dev ruler",
                m.name
            ));
        }
    }
    let none = resolved.len() - 1;
    if palette.slots[none].is_some() {
        out.push("triangles with no material: drawn with the dev ruler".into());
    }
    out
}

/// The notes of the build, after the scene's own.
fn notes(scene: &Scene, opts: &Options, resolved: &[Resolved], counts: &Counts) -> Vec<String> {
    let mut notes = scene.notes.clone();
    if scene.metres.is_none() && opts.scale.is_none() {
        notes.push("the file has no unit: read as metres".into());
    }
    for (mi, m) in scene.meshes.iter().enumerate() {
        if m.uvs.is_empty() && !m.triangles.is_empty() {
            notes.push(format!(
                "mesh {} ({}): no texture coordinates; projected from the world",
                mi, m.name
            ));
        }
    }
    let inert: BTreeSet<char> = resolved
        .iter()
        .zip(&counts.per_material)
        .filter(|(_, n)| **n > 0)
        .flat_map(|(r, _)| r.name.inert())
        .collect();
    if !inert.is_empty() {
        let list: Vec<String> = inert
            .iter()
            .map(|c| if *c == '-' { "- (breakable: two-sided only)".to_string() } else { c.to_string() })
            .collect();
        notes.push(format!("material name symbols read and ignored: {}", list.join(" ")));
    }
    if let Some(n) = counts.dropped.get("portal") {
        notes.push(format!("{n} portal faces: clusters are not built, the level is one cluster"));
    }
    notes
}

/// Builds `scene` to a structure. `shader` names the base's shader of a
/// material's base name, if the base has one.
pub fn build(
    scene: &Scene,
    opts: &Options,
    shader: &dyn Fn(&str) -> Option<TagKey>,
) -> Result<Built> {
    let space = Space::new(scene, opts)?;
    let resolved = resolve_all(scene, shader, opts);
    let mut palette = Palette::new(resolved.len());
    let world = world(scene, &space);
    let (tris, counts) = gather(scene, &world, &resolved, &mut palette);
    let faces = make_faces(scene, &world, &tris, &resolved);
    if faces.faces.is_empty() {
        return Err(Error::Build("nothing is drawn".into()));
    }
    if faces.corners > MAX_VERTICES {
        return Err(Error::TooBig {
            what: "drawn vertices of one cluster",
            value: faces.corners,
            max: MAX_VERTICES,
        });
    }
    let mut coll = collision(&tris, &resolved, palette.list.len())?;
    let surfaces = coll.bsp.surfaces.len();
    let mut found = material_problems(scene, &resolved, &palette);
    found.append(&mut coll.problems);
    let mut notes = notes(scene, opts, &resolved, &counts);
    notes.extend(overlap_note(coll.cut, coll.covered));
    let report = Report {
        version: VERSION,
        meshes: scene.meshes.len(),
        triangles: scene.triangles(),
        degenerate: counts.degenerate,
        faces: faces.faces.len(),
        joined: faces.joined,
        drawn_triangles: faces.drawn_triangles,
        drawn_vertices: faces.corners,
        collision_polygons: coll.polygons,
        collision_surfaces: surfaces,
        overlaps_cut: coll.cut,
        overlaps_covered: coll.covered,
        climbable: coll.climbable,
        invisible: coll.invisible,
        scale: space.scale,
        up: if space.y_up { "y" } else { "z" }.into(),
        bounds: bounds(&tris),
        materials: rows(scene, &resolved, &counts),
        notes,
        dropped: counts.dropped.clone(),
        problems: found,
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
        normals: if flat { Vec::new() } else { faces.normals },
        zones: None,
    };
    brushed.check().map_err(|e| Error::Build(e.to_string()))?;
    Ok(Built { brushed, report })
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
