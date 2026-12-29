//! The Pixels bench's 3D preview (docs/apps/studio/pixels.md, "On an
//! object"): the bitmap being painted, wrapped on an object of the shown
//! map that draws it, or on a sphere, a cube or a plane: the plane when
//! nothing draws it, or what does cannot be drawn.
//! The Preview pane and `bitmap.preview` share the state here
//! ([`BitmapPreview`]), so what one picks the other draws.
//!
//! - **Users.** A bitmap reaches an object through tag references:
//!   bitmap, then the `shad` tags that name it as a parameter
//!   (`native_render::load::shader_bitmaps`), then the render models
//!   (`mode`) with a material of one of those shaders
//!   (`tags::model::material_shaders`), then the objects whose model
//!   draws one of those render models. [`users_of`] walks that chain over
//!   a [`Graph`]; [`App::bitmap_users`] reads the graph from the shown map
//!   once per map and bitmap. Each object is one user; a render model no
//!   object draws (a first-person model) is a user of its own. Objects in
//!   the open scenario's palettes come first, so the default is one the
//!   level can show; the window remembers the pick per bitmap
//!   ([`BitmapPreview::pick`]). After them come the level's own surfaces
//!   that wear it: each material of a BSP that names it is a user, and is
//!   drawn as the faces that have it, without what is round them.
//! - **Drawing.** The picture is drawn on the CPU ([`render`]) so it draws
//!   on any machine and in tests. A face whose material names the bitmap
//!   samples what the document shows (alpha ignored: in Halo 2 a
//!   bitmap's alpha is often a mask, not cut-out); every other face keeps
//!   its own decoded base map, or grey. Faces are lit from the eye, as
//!   the Model tab's Shaded view is. The picture is drawn again when a
//!   pixel, the subject, the orbit or the size changes, so a stroke shows
//!   on the object as it is painted.
//! - **Shapes.** A sphere (one wrap of the bitmap round its middle), a
//!   cube (the whole bitmap on each face) and a plane (the bitmap twice each
//!   way, so how it repeats shows):
//!   [`shape_mesh`].
//! - **Mode.** [`Mode::Mapping`] is the drawing above. [`Mode::Shaded`]
//!   ([`shading`]) puts the draft in the slot it fills (base, detail or
//!   bump, [`Role`], read from the bitmap's usage and name), lit by a key
//!   light. Neither is the game's material program.
//! - **As in the game.** The open level's objects are drawn by the game's
//!   own renderer, with the paint on them ([`game`]).
//! - **Which user.** An explicit pick, else the object, render model or
//!   shader the bitmap was opened from (the frame chain's links before it,
//!   [`choose`]), else the window's last pick for the bitmap, else the
//!   first user.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use bitmap_edit::unwrap::{self, Look};
use bitmap_edit::{Canvas as Flat, LayerId};
use map::{FourCC, TagId};
use native_render::gpu::Image;
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview::{self, Piece};
use scenario_edit::native_view::surface::{self, Surface};
use serde_json::{Value, json};
use tags::object::Context;

use super::App;
use super::anim::GraphKey;
use super::art_reads::Got;
use super::map_pack::Picture;
use super::model_view::{self, Orbit, raster::Canvas};
use super::object_picture::Stood;
use super::shader_users::comes;
use super::tag_browse::AnyMap;
use crate::app::in_hands::seen::{self, Bases, Way};

mod bands;
mod both;
mod far;
#[cfg(feature = "native")]
mod game;
#[cfg(not(feature = "native"))]
#[path = "bitmap_preview/game_off.rs"]
mod game;
mod maker;
mod shading;
mod shared;
mod skin;
mod upscale;
mod ways;
mod worn_by;
pub(crate) use bands::{CM, Striped};
pub(crate) use both::is_across;
pub(crate) use far::FarPaint;
pub use shading::{Mode, NormalAxes, Role, role_json, role_of};
#[cfg(test)]
pub(crate) use skin::tests::wear_halves;
pub(crate) use skin::{Marked, Met, Skin};
pub(crate) use ways::{NONE, Sight, Ways, looks};

/// The picture's background (sRGB 0..1): the Model tab's.
pub const BACKGROUND: [f64; 3] = model_view::BACKGROUND;

/// What the bitmap is drawn on when nothing uses it, or by choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Sphere,
    Cube,
    Plane,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Sphere, Shape::Cube, Shape::Plane];

    pub fn id(self) -> &'static str {
        match self {
            Shape::Sphere => "sphere",
            Shape::Cube => "cube",
            Shape::Plane => "plane",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Shape::Sphere => "Sphere",
            Shape::Cube => "Cube",
            Shape::Plane => "Plane",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// What the picture shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    Shape(Shape),
    /// A user by its key (`group:path`, [`User::key`]).
    User(String),
}

impl Subject {
    pub fn json(&self) -> Value {
        match self {
            Subject::Shape(s) => json!({"kind": "shape", "shape": s.id()}),
            Subject::User(k) => json!({"kind": "user", "tag": k}),
        }
    }
}

/// One object, render model or surface of the level that draws the bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// The object, or the render model when no object draws it, or the BSP
    /// a surface is in.
    pub tag: TagId,
    pub group: FourCC,
    pub name: String,
    /// The render model (or the BSP) drawn, and its path.
    pub mode: TagId,
    pub model: String,
    /// The materials of that whose shader names the bitmap.
    pub materials: Vec<u16>,
    /// Those materials' shaders, by name.
    pub shaders: Vec<String>,
    /// The object is in a palette of the open scenario.
    pub in_scenario: bool,
    /// The weapon that has this render model in its holder's hands.
    pub weapon: Option<TagId>,
    /// A surface of the level: which of its BSPs it is in.
    pub surface: Option<usize>,
}

impl User {
    /// `group:path`, as Studio names a tag; a surface has its shader's path
    /// after that, behind a `#`.
    pub fn key(&self) -> String {
        let tag = format!("{}:{}", tags::defs::fourcc_text(self.group), self.name);
        match (self.surface, self.shaders.first()) {
            (Some(_), Some(shader)) => format!("{tag}#{shader}"),
            _ => tag,
        }
    }

    /// What a read of it for one bitmap goes by: another bitmap is on other
    /// materials of it.
    fn worn_key(&self) -> String {
        format!("{} {:?}", self.key(), self.materials)
    }

    /// The last part of the path: what a tile shows. A surface is called by
    /// its shader.
    pub fn label(&self) -> &str {
        let of = match self.surface {
            Some(_) => self.shaders.first().unwrap_or(&self.name),
            None => &self.name,
        };
        of.rsplit('\\').next().unwrap_or(of)
    }

    pub fn json(&self) -> Value {
        json!({
            "tag": self.key(),
            "group": tags::defs::fourcc_text(self.group),
            "name": self.label(),
            "model": self.model,
            "materials": self.materials,
            "shaders": self.shaders,
            "surface": self.surface.is_some(),
        })
    }
}

/// Those of `users` that are a thing of their own. What a weapon has in its
/// holder's hands is seen with that weapon, so beside it that is left out.
pub(crate) fn things(users: &[User]) -> Vec<&User> {
    let there = |weapon: TagId| users.iter().any(|u| u.tag == weapon);
    let each = users.iter();
    each.filter(|u| !u.weapon.is_some_and(there)).collect()
}

/// The one of [`things`] that `subject` is, or is a part of.
pub(crate) fn thing_of<'a>(users: &'a [User], subject: &Subject) -> Option<&'a User> {
    let Subject::User(key) = subject else {
        return None;
    };
    let on = users.iter().find(|u| u.key() == *key)?;
    let whole = |weapon: TagId| users.iter().find(|u| u.tag == weapon);
    Some(on.weapon.and_then(whole).unwrap_or(on))
}

/// The reference chain of one map, as far as the preview needs it.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    /// Each tag's group and path.
    pub names: HashMap<TagId, (FourCC, String)>,
    /// Shader to the bitmaps it names.
    pub shaders: Vec<(TagId, Vec<TagId>)>,
    /// Render model to its materials' shaders (index = material).
    pub modes: Vec<(TagId, Vec<TagId>)>,
    /// Object to the render model its model draws.
    pub objects: Vec<(TagId, TagId)>,
    /// Render model in a holder's hands to its weapon.
    pub hands: Vec<(TagId, TagId)>,
    /// The objects the open scenario's palettes name.
    pub in_scenario: HashSet<TagId>,
    /// The scenario's BSPs to their materials' shaders, both in order.
    pub levels: Vec<(TagId, Vec<TagId>)>,
}

/// The users of `bitmap` in `graph`, objects first (as [`comes`] has them,
/// then those of the open level before the rest, then those in the picture's
/// own folder, each by path), then the
/// render models no object draws, then the level's surfaces, one for each
/// shader in a BSP.
pub fn users_of(bitmap: TagId, graph: &Graph) -> Vec<User> {
    let shaders: HashSet<TagId> = graph
        .shaders
        .iter()
        .filter(|(_, b)| b.contains(&bitmap))
        .map(|(s, _)| *s)
        .collect();
    let name = |id: TagId| graph.names.get(&id).cloned();
    let mut modes: HashMap<TagId, (Vec<u16>, BTreeSet<String>)> = HashMap::new();
    for (mode, materials) in &graph.modes {
        for (i, s) in materials.iter().enumerate() {
            if shaders.contains(s) {
                let e = modes.entry(*mode).or_default();
                e.0.push(i as u16);
                e.1.insert(name(*s).map_or_else(|| format!("{:#010x}", s.0), |(_, n)| n));
            }
        }
    }
    let row = |tag: TagId, mode: TagId| -> Option<User> {
        let (group, path) = name(tag)?;
        let (materials, shaders) = modes.get(&mode)?;
        Some(User {
            tag,
            group,
            name: path,
            mode,
            model: name(mode).map_or_else(|| format!("{:#010x}", mode.0), |(_, n)| n),
            materials: materials.clone(),
            shaders: shaders.iter().cloned().collect(),
            in_scenario: graph.in_scenario.contains(&tag),
            weapon: None,
            surface: None,
        })
    };
    let hands = |mode: TagId| graph.hands.iter().find(|(m, _)| *m == mode);
    let mut objects: Vec<User> = graph
        .objects
        .iter()
        .filter_map(|&(o, m)| row(o, m))
        .collect();
    // The object the picture was made for is in the picture's own folder.
    let made = name(bitmap).map(|(_, path)| path).unwrap_or_default();
    let shared = |user: &User| made.split('\\').zip(user.name.split('\\')).take_while(|(a, b)| a == b).count();
    objects.sort_by(|a, b| {
        comes(a.group)
            .cmp(&comes(b.group))
            .then_with(|| b.in_scenario.cmp(&a.in_scenario))
            .then_with(|| shared(b).cmp(&shared(a)))
            .then_with(|| a.name.cmp(&b.name))
            .then(a.group.0.cmp(&b.group.0))
    });
    let drawn: HashSet<TagId> = objects.iter().map(|u| u.mode).collect();
    let mut alone: Vec<User> = modes
        .keys()
        .filter(|m| !drawn.contains(m))
        .filter_map(|&m| {
            let weapon = hands(m).map(|(_, weapon)| *weapon);
            Some(User {
                weapon,
                ..row(m, m)?
            })
        })
        .collect();
    alone.sort_by(|a, b| a.name.cmp(&b.name));
    objects.extend(alone);
    for (n, (bsp, materials)) in graph.levels.iter().enumerate() {
        let mut found: Vec<User> = Vec::new();
        for (i, shader) in materials
            .iter()
            .enumerate()
            .filter(|(_, s)| shaders.contains(s))
        {
            let shader = name(*shader).map_or_else(|| format!("{:#010x}", shader.0), |(_, n)| n);
            if let Some(same) = found.iter_mut().find(|u| u.shaders[0] == shader) {
                same.materials.push(i as u16);
                continue;
            }
            let path = name(*bsp).map_or_else(|| format!("{:#010x}", bsp.0), |(_, n)| n);
            found.push(User {
                tag: *bsp,
                group: FourCC(*b"sbsp"),
                name: path.clone(),
                mode: *bsp,
                model: path,
                materials: vec![i as u16],
                shaders: vec![shader],
                in_scenario: true,
                weapon: None,
                surface: Some(n),
            });
        }
        found.sort_by(|a, b| a.shaders.cmp(&b.shaders));
        objects.extend(found);
    }
    objects
}

/// A mesh to draw: positions, UVs, normals (empty, or one per position:
/// Shaded falls back to face normals) and triangles, each with its
/// material (`None`: a shape's face, the bitmap's).
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
    pub triangles: Vec<([u32; 3], Option<u16>)>,
    /// The materials that are seen through, as a windscreen's is.
    clear: Vec<u16>,
    /// The box of what is looked at, when more is there: whoever holds it.
    front: Option<([f32; 3], [f32; 3])>,
}

impl Mesh {
    fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.front.is_some() {
            return self.front;
        }
        let mut it = self.positions.iter();
        let first = *it.next()?;
        Some(it.fold((first, first), |(lo, hi), p| {
            (
                std::array::from_fn(|k| lo[k].min(p[k])),
                std::array::from_fn(|k| hi[k].max(p[k])),
            )
        }))
    }

    /// The materials whose faces a picture of it leaves out, as nothing here
    /// draws what is seen through: a windscreen would be a solid sheet. They
    /// are drawn when the bitmap is on nothing else, or nothing else is there.
    pub(super) fn left_out(&self, painted: &[u16]) -> &[u16] {
        let clear = |m: &u16| self.clear.contains(m);
        let alone = !painted.is_empty() && painted.iter().all(clear);
        let bare = || self.triangles.iter().all(|(_, m)| m.as_ref().is_some_and(clear));
        if self.clear.is_empty() || alone || bare() { &[] } else { &self.clear }
    }

    fn quad(&mut self, corners: [[f32; 3]; 4], uvs: [[f32; 2]; 4]) {
        let at = self.positions.len() as u32;
        let n = geometry::normalize(geometry::cross(
            geometry::sub(corners[1], corners[0]),
            geometry::sub(corners[2], corners[0]),
        ));
        self.positions.extend(corners);
        self.uvs.extend(uvs);
        self.normals.extend([n; 4]);
        self.triangles.push(([at, at + 1, at + 2], None));
        self.triangles.push(([at, at + 2, at + 3], None));
    }
}

/// The mesh of a shape, one unit across, centred on the origin, +z up.
pub fn shape_mesh(shape: Shape) -> Mesh {
    let mut m = Mesh::default();
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    match shape {
        Shape::Plane => m.quad(
            [
                [-0.5, -0.5, 0.0],
                [0.5, -0.5, 0.0],
                [0.5, 0.5, 0.0],
                [-0.5, 0.5, 0.0],
            ],
            uv.map(|at| at.map(|v: f32| v * 2.0)),
        ),
        Shape::Cube => {
            let h = 0.5;
            // Each face's corners counter-clockwise seen from outside,
            // starting bottom left.
            let faces: [[[f32; 3]; 4]; 6] = [
                [[h, -h, -h], [h, h, -h], [h, h, h], [h, -h, h]],
                [[-h, h, -h], [-h, -h, -h], [-h, -h, h], [-h, h, h]],
                [[h, h, -h], [-h, h, -h], [-h, h, h], [h, h, h]],
                [[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]],
                [[-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]],
                [[-h, h, -h], [h, h, -h], [h, -h, -h], [-h, -h, -h]],
            ];
            for f in faces {
                m.quad(f, uv);
            }
        }
        Shape::Sphere => {
            const ACROSS: u32 = 32;
            const DOWN: u32 = 16;
            for j in 0..=DOWN {
                let v = j as f32 / DOWN as f32;
                let theta = v * std::f32::consts::PI;
                for i in 0..=ACROSS {
                    let u = i as f32 / ACROSS as f32;
                    let phi = u * std::f32::consts::TAU;
                    let r = 0.5 * theta.sin();
                    let p = [r * phi.cos(), r * phi.sin(), 0.5 * theta.cos()];
                    m.positions.push(p);
                    m.normals.push(geometry::normalize(p));
                    m.uvs.push([u, v]);
                }
            }
            let row = ACROSS + 1;
            for j in 0..DOWN {
                for i in 0..ACROSS {
                    let a = j * row + i;
                    let (b, c, d) = (a + 1, a + row + 1, a + row);
                    m.triangles.push(([a, d, c], None));
                    m.triangles.push(([a, c, b], None));
                }
            }
        }
    }
    m
}

/// A piece's rest-pose triangles as a mesh: its opaque draws, then its
/// transparent ones.
pub fn piece_mesh(piece: &Piece) -> Mesh {
    let model = &piece.model.model;
    let mut m = Mesh {
        positions: model.vertices.iter().map(|v| v.position).collect(),
        uvs: model.vertices.iter().map(|v| v.uv).collect(),
        normals: model.vertices.iter().map(|v| v.normal).collect(),
        ..Mesh::default()
    };
    let solid = |material| model.draws.iter().any(|d| d.material == material);
    m.clear = model.transparents.iter().map(|d| d.material).filter(|m| !solid(*m)).collect();
    m.clear.sort_unstable();
    m.clear.dedup();
    for d in model.draws.iter().chain(&model.transparents) {
        let first = d.first_index as usize;
        let Some(range) = model.indices.get(first..first + d.index_count as usize) else {
            continue;
        };
        for t in range.chunks_exact(3) {
            m.triangles.push(([t[0], t[1], t[2]], Some(d.material)));
        }
    }
    m
}

/// A surface's triangles as a mesh.
fn surface_mesh(s: Surface) -> Mesh {
    Mesh {
        positions: s.positions,
        uvs: s.uvs,
        normals: s.normals,
        triangles: s.triangles.into_iter().map(|(t, m)| (t, Some(m))).collect(),
        ..Mesh::default()
    }
}

/// What wears the picture, read to be drawn: its faces, and the pictures its
/// other materials have.
pub struct Worn {
    pub mesh: Mesh,
    /// The original piece's exposure meter, independent of proposed finishes.
    base_value: Option<f32>,
    /// The materials that show the picture.
    painted: Vec<u16>,
    others: HashMap<u16, Image>,
    /// Where those are from.
    bases: Bases,
    /// The bone that moves each of the mesh's places the most, and what the
    /// model calls each bone. A surface of the level has none.
    bones: Vec<u8>,
    names: Vec<Option<String>>,
    /// The same as the game's renderer has it stand. Nothing for what that
    /// does not draw this way: a surface of the level, a copy from far away.
    stood: Vec<Stood>,
}

impl Worn {
    fn of_piece(piece: &Piece, painted: Vec<u16>, bases: Bases) -> Self {
        let model = &piece.model;
        let others = model
            .base_materials()
            .filter_map(|m| Some((m, model.base_map(m)?.clone())));
        let most = |v: &native_render::model::ModelVertex| {
            let k = (0..4).fold(0, |b, k| if v.weights[k] > v.weights[b] { k } else { b });
            v.nodes[k]
        };
        Self {
            mesh: piece_mesh(piece),
            base_value: piece.base_value(),
            painted,
            others: others.collect(),
            bases,
            bones: model.model.vertices.iter().map(most).collect(),
            names: piece.node_names.clone(),
            stood: vec![Stood::of(piece)],
        }
    }

    /// The pictures of its other materials, those in `over` as they are
    /// painted.
    fn others<'a>(
        &'a self,
        over: &'a HashMap<(TagId, usize), Arc<Picture>>,
    ) -> HashMap<u16, Texels<'a>> {
        let each = self.others.iter().map(|(m, i)| {
            let texels = Texels {
                width: i.width,
                height: i.height,
                rgba: &i.rgba,
            };
            (*m, texels)
        });
        let mut all: HashMap<u16, Texels<'_>> = each.collect();
        for (m, picture, image) in &self.bases {
            if let Some(p) = over.get(&(*picture, *image)) {
                let texels = Texels {
                    width: p.width,
                    height: p.height,
                    rgba: &p.rgba,
                };
                all.insert(*m, texels);
            }
        }
        all
    }
}

/// An RGBA picture to sample.
#[derive(Clone, Copy)]
pub struct Texels<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

impl Texels<'_> {
    /// The texel at `uv`, nearest, wrapping (the game's default address
    /// mode); alpha left out.
    pub fn sample(&self, uv: [f32; 2]) -> [u8; 3] {
        let (w, h) = (self.width.max(1), self.height.max(1));
        let wrap = |t: f32, n: u32| -> u32 {
            let f = t - t.floor();
            ((f * n as f32) as u32).min(n - 1)
        };
        let (x, y) = (wrap(uv[0], w), wrap(uv[1], h));
        let i = (y as usize * w as usize + x as usize) * 4;
        match self.rgba.get(i..i + 3) {
            Some(c) => [c[0], c[1], c[2]],
            None => [255, 0, 255],
        }
    }
}

/// What [`render`] drew.
pub struct Drawn {
    pub canvas: Canvas,
    pub triangles: usize,
    /// Triangles that show the bitmap.
    pub painted: usize,
}

/// `mesh` drawn from `orbit` into a picture of `size`: a face of a
/// material in `painted` (or a shape's face) samples `bitmap`; another
/// samples its material's picture in `others`, else grey.
pub fn render(
    mesh: &Mesh,
    painted: &[u16],
    bitmap: Texels<'_>,
    others: &HashMap<u16, Texels<'_>>,
    orbit: &Orbit,
    size: [u32; 2],
) -> Drawn {
    let camera = mesh.bounds().map(|b| orbit.camera(b, size));
    render_in(mesh, painted, bitmap, others, None, camera, size)
}

/// [`render`] through `camera` (none sees nothing), each triangle in its
/// colour of `tints` when there are any.
fn render_in(
    mesh: &Mesh,
    painted: &[u16],
    bitmap: Texels<'_>,
    others: &HashMap<u16, Texels<'_>>,
    tints: Option<&[[u8; 3]]>,
    camera: Option<Camera>,
    size: [u32; 2],
) -> Drawn {
    let mut canvas = Canvas::new(size, BACKGROUND);
    let Some(camera) = camera else {
        return Drawn {
            canvas,
            triangles: 0,
            painted: 0,
        };
    };
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let screen: Vec<Option<[f32; 3]>> = mesh
        .positions
        .iter()
        .map(|&p| model_view::project(&camera, aspect, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]))
        .collect();
    let forward = camera.forward();
    let (mut triangles, mut shown) = (0, 0);
    // Every face has its place in the wrap, a windscreen's too.
    let left_out: &[u16] = if tints.is_some() { &[] } else { mesh.left_out(painted) };
    for (n, &(t, material)) in mesh.triangles.iter().enumerate() {
        if material.is_some_and(|m| left_out.contains(&m)) {
            continue;
        }
        let tint = tints.and_then(|t| t.get(n)).copied();
        let [a, b, c] = t.map(|i| i as usize);
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) =
            (screen.get(a), screen.get(b), screen.get(c))
        else {
            continue;
        };
        let (Some(&ua), Some(&ub), Some(&uc)) = (mesh.uvs.get(a), mesh.uvs.get(b), mesh.uvs.get(c))
        else {
            continue;
        };
        triangles += 1;
        let p = &mesh.positions;
        let n = geometry::normalize(geometry::cross(
            geometry::sub(p[b], p[a]),
            geometry::sub(p[c], p[a]),
        ));
        let light = 0.35 + 0.65 * geometry::dot(n, forward).abs().min(1.0);
        let light = if light.is_finite() { light } else { 0.35 };
        let ours = material.is_none_or(|m| painted.contains(&m));
        let source = if ours {
            Some(bitmap)
        } else {
            material.and_then(|m| others.get(&m).copied())
        };
        if ours {
            shown += 1;
        }
        let lit = |c: [u8; 3]| c.map(|v| (f32::from(v) * light).round().clamp(0.0, 255.0) as u8);
        match source.filter(|_| tint.is_none()) {
            Some(tex) => canvas.triangle_with([*pa, *pb, *pc], |wt| {
                let uv = [
                    wt[0] * ua[0] + wt[1] * ub[0] + wt[2] * uc[0],
                    wt[0] * ua[1] + wt[1] * ub[1] + wt[2] * uc[1],
                ];
                lit(tex.sample(uv))
            }),
            None => canvas.triangle([*pa, *pb, *pc], lit(tint.unwrap_or([150, 150, 150]))),
        }
    }
    Drawn {
        canvas,
        triangles,
        painted: shown,
    }
}

/// The subject for `users`, and why when it was not picked by hand: the
/// pick `chosen` while it is still a user (or a shape); else the first
/// user that `from` (tags as `group:path`, nearest first: what the bitmap
/// was opened from) names as the object, its render model or one of its
/// shaders; else the window's `remembered` pick for the bitmap; else the
/// first user; else the plane.
pub fn choose(
    chosen: Option<&Subject>,
    from: &[String],
    remembered: Option<&Subject>,
    users: &[User],
) -> (Subject, Option<String>) {
    let stands = |s: &Subject| match s {
        Subject::Shape(_) => true,
        Subject::User(k) => users.iter().any(|u| u.key() == *k),
    };
    if let Some(s) = chosen.filter(|s| stands(s)) {
        return (s.clone(), None);
    }
    for key in from {
        let (group, path) = key.split_once(':').unwrap_or(("", key.as_str()));
        let hit = users
            .iter()
            .find(|u| u.key() == *key)
            .or_else(|| match group {
                "mode" | "sbsp" => users.iter().find(|u| u.model == path),
                "shad" => users.iter().find(|u| u.shaders.iter().any(|s| s == path)),
                _ => None,
            });
        if let Some(u) = hit {
            return (Subject::User(u.key()), Some(format!("opened from {key}")));
        }
    }
    if let Some(s) = remembered.filter(|s| stands(s)) {
        return (s.clone(), Some("the last pick for this bitmap".to_owned()));
    }
    match users.first() {
        Some(u) => (
            Subject::User(u.key()),
            Some(
                (if u.in_scenario {
                    "the first user in this scenario"
                } else {
                    "the first user in the map"
                })
                .to_owned(),
            ),
        ),
        None => (
            Subject::Shape(Shape::Plane),
            Some("nothing in the map draws it".to_owned()),
        ),
    }
}

/// Who draws a bitmap, and its usage (`bitm +0x4`).
pub(super) type Users = (Vec<User>, Option<u16>);

/// The preview's state and caches (`App::bitmap_preview`).
#[derive(Default)]
pub struct BitmapPreview {
    /// What was picked by hand this visit; `None` lets [`choose`] decide.
    pub chosen: Option<Subject>,
    pub orbit: Orbit,
    pub mode: Mode,
    /// Bumps are shown on two balls, one for each way they are kept
    /// ([`App::bitmap_both_ways`]).
    pub both: bool,
    ways_kept: both::Kept,
    comparison: upscale::Comparison,
    /// Picture AI draws its draft without changing the open bitmap or its camera.
    maker: maker::Kept,
    /// What the bitmap was opened from, as `group:path` nearest first, set
    /// by `bitmap.preview {from}`; `None` reads the frame chain.
    pub from: Option<Vec<String>>,
    /// The window's last pick for the open bitmap ([`Self::recall`]).
    remembered: Option<Subject>,
    /// The bitmap that came in the place of another on what wears both: how
    /// that is looked at stays.
    stays: Option<String>,
    /// The window's last pick per bitmap (`bitm:<path>`).
    picks: HashMap<String, Subject>,
    /// The users of a bitmap in a map, read once.
    users: Option<((GraphKey, String), Result<Vec<User>, String>)>,
    /// The bitmap's usage (`bitm +0x4`) in a map, read once.
    usage: Option<((GraphKey, String), Option<u16>)>,
    /// The user last read, by its map and key.
    worn: Option<((GraphKey, String), Result<Arc<Worn>, String>)>,
    /// How the object that is picked is seen, when that is not as it stands
    /// by itself ([`App::bitmap_see`]).
    way: Option<Way>,
    /// Who holds it, once someone said.
    player: Option<usize>,
    ways: ways::Kept,
    /// All that wears it, small.
    worn_by: worn_by::Kept,
    /// What the document shows, and its pixels in one piece, with how often
    /// they changed.
    flat: Option<(Flat, Vec<u8>)>,
    changes: u64,
    /// What wears it, laid on a picture of its size.
    skin: Option<((GraphKey, String, [u32; 2]), Got<Arc<Skin>>)>,
    /// Squares as large as the picture.
    checker: Option<(Option<u32>, Arc<Picture>)>,
    /// Other pictures of what wears it that are painted too, as they are now.
    over: Vec<(Painted, Arc<Picture>)>,
    /// What was put on the pictures things have from far away.
    far: Vec<far::Over>,
    /// The last pictures and what each was drawn from: the pane's, and the
    /// large one that is painted on.
    shown: Vec<(Stamp, Arc<Shown>)>,
}

/// A picture of the open map that is painted and not saved: which one, and
/// its bitmap's place in the Textures tool and count of changes.
type Painted = ((TagId, usize), (u64, u64));

/// What a picture was drawn from.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    map: GraphKey,
    tag: String,
    subject: Subject,
    seen: Option<(Way, Option<usize>)>,
    mode: Mode,
    look: Look,
    changes: u64,
    others: Vec<Painted>,
    orbit: [u32; 3],
    on: Option<([f32; 3], [f32; 3])>,
    size: [u32; 2],
}

impl BitmapPreview {
    /// Show `subject` on bitmap `tag`, and again the next time it opens.
    pub fn pick(&mut self, tag: &str, subject: Subject) {
        self.both = false;
        self.orbit.on = None;
        self.way = None;
        self.picks.insert(tag.to_owned(), subject.clone());
        self.chosen = Some(subject);
    }

    /// Show `subject`, without keeping it for the next time; none lets
    /// [`choose`] say.
    pub fn on(&mut self, subject: Option<Subject>) {
        self.orbit.on = None;
        self.way = None;
        self.chosen = subject;
    }

    /// Bitmap `tag` comes in the place of the one in front, on `subject`,
    /// which wears both and is looked at as it was.
    pub(crate) fn stay(&mut self, tag: &str, subject: Subject) {
        self.stays = Some(tag.to_owned());
        self.chosen = Some(subject);
    }

    /// A bitmap `tag` opens: nothing picked yet this visit, what the
    /// window last picked for it remembered, the API's `from` dropped. One
    /// that came in another's place is as that was.
    pub fn recall(&mut self, tag: &str) {
        if self.stays.as_deref() == Some(tag) {
            return;
        }
        self.stays = None;
        self.orbit.on = None;
        self.way = None;
        self.chosen = None;
        self.from = None;
        self.remembered = self.picks.get(tag).cloned();
    }

    /// The way its object is seen and who holds it there, when that is not as
    /// it stands by itself.
    fn seen_as(&self) -> Option<(Way, Option<usize>)> {
        self.way.map(|way| (way, self.player))
    }

    /// `now` is what the document shows: its pixels that changed are taken
    /// over.
    fn follow(&mut self, now: &Flat) {
        let size = (now.width(), now.height());
        match &mut self.flat {
            Some((seen, rgba)) if (seen.width(), seen.height()) == size => {
                let r = now.changed_rect(seen);
                if r.is_empty() {
                    return;
                }
                let (r, part) = now.read_rect(r);
                let (wide, row) = (size.0 as usize * 4, r.w as usize * 4);
                for (y, line) in part.chunks_exact(row.max(1)).enumerate() {
                    let at = (r.y as usize + y) * wide + r.x as usize * 4;
                    rgba[at..at + row].copy_from_slice(line);
                }
                *seen = now.clone();
            }
            _ => self.flat = Some((now.clone(), now.to_rgba())),
        }
        self.changes += 1;
    }

    /// Squares as large as the picture of `size` ([`Look::Checker`]).
    pub(crate) fn checker(&mut self, [width, height]: [u32; 2]) -> Arc<Picture> {
        self.checker_each([width, height], None)
    }

    pub(crate) fn checker_each(&mut self, [width, height]: [u32; 2], each: Option<u32>) -> Arc<Picture> {
        match &self.checker {
            Some((cell, p)) if *cell == each && [p.width, p.height] == [width, height] => p.clone(),
            _ => {
                let rgba = match each {
                    Some(side) => unwrap::checker_each(width, height, side),
                    None => unwrap::checker(width, height),
                };
                let made = Arc::new(Picture {
                    width,
                    height,
                    rgba,
                });
                self.checker.insert((each, made)).1.clone()
            }
        }
    }
}

/// One drawn picture, with what the API answers of it.
pub struct Shown {
    pub picture: Arc<Picture>,
    pub subject: Subject,
    /// Why this subject, when not picked by hand ([`choose`]).
    pub why: Option<String>,
    pub mode: Mode,
    /// The slot the bitmap fills, and its usage when read.
    pub role: Role,
    pub usage: Option<u16>,
    pub triangles: usize,
    pub painted: usize,
    /// Pixels the subject covers.
    pub covered: usize,
    /// Why the subject is not the one asked for, or what is missing.
    pub notes: Vec<String>,
}

impl App {
    /// The users of bitmap `tag` (`bitm:<path>`) in the shown map, read
    /// once per map and bitmap. No open map is an error.
    pub fn bitmap_users(&mut self, tag: &str) -> Result<Vec<User>, String> {
        let key = (self.anim_graph_key(TagId::NULL), tag.to_owned());
        if let Some((k, users)) = &self.bitmap_preview.users
            && *k == key
        {
            return users.clone();
        }
        let read = self.bitmap_users_job(tag).and_then(|job| job());
        self.keep_bitmap_users(key, read)
    }

    fn keep_bitmap_users(
        &mut self,
        key: (GraphKey, String),
        read: Result<Users, String>,
    ) -> Result<Vec<User>, String> {
        let (users, usage) = match read {
            Ok((u, usage)) => (Ok(u), usage),
            Err(e) => (Err(e), None),
        };
        self.bitmap_preview.users = Some((key.clone(), users.clone()));
        self.bitmap_preview.usage = Some((key, usage));
        users
    }

    /// Whether [`Self::bitmap_users`] of `tag` has its answer already.
    pub(crate) fn bitmap_preview_users_known(&self, tag: &str) -> bool {
        let map = self.anim_graph_key(TagId::NULL);
        matches!(&self.bitmap_preview.users, Some(((m, t), _)) if *m == map && t == tag)
    }

    /// Whether [`Self::bitmap_users`] of `tag` is still being read, on a
    /// worker.
    pub(super) fn bitmap_users_wait(&mut self, tag: &str) -> bool {
        if !self.bitmap_preview_users_known(tag) {
            let key = (self.anim_graph_key(TagId::NULL), tag.to_owned());
            let want = tag.to_owned();
            let read = self.art_read(
                &want,
                |art| &mut art.bitmap_users,
                |app| app.bitmap_users_job(&want),
            );
            let Some(read) = read else { return true };
            // What goes wrong is said with the picture.
            let _ = self.keep_bitmap_users(key, read);
        }
        false
    }

    /// Whether what the window's preview of bitmap `tag` needs is still
    /// being read, on a worker. Asked each frame before
    /// [`Self::bitmap_preview`], which then reads nothing itself.
    pub(crate) fn bitmap_preview_waits(&mut self, tag: &str) -> bool {
        if self.bitmap_users_wait(tag) {
            return true;
        }
        let map = self.anim_graph_key(TagId::NULL);
        let users = self.bitmap_users(tag).unwrap_or_default();
        let Subject::User(name) = self.bitmap_preview_subject(&users) else {
            return false;
        };
        let Some(user) = users.into_iter().find(|u| u.key() == name) else {
            return false;
        };
        let key = (map, user.worn_key());
        if matches!(&self.bitmap_preview.worn, Some((k, _)) if *k == key) {
            return false;
        }
        if self.bitmap_preview.way.is_some() && user.surface.is_none() {
            return self.bitmap_ways().is_none();
        }
        let read = self.art_read(
            &key.1,
            |art| &mut art.worn,
            |app| app.bitmap_worn_job(&user),
        );
        let Some(read) = read else { return true };
        self.bitmap_preview.worn = Some((key, read.map(Arc::new)));
        false
    }

    /// The `image_usage` of bitmap `tag` in the shown map (`bitm +0x4`),
    /// read with its users; `None` with no map or no such bitmap.
    pub fn bitmap_usage(&mut self, tag: &str) -> Option<u16> {
        let key = (self.anim_graph_key(TagId::NULL), tag.to_owned());
        if !matches!(&self.bitmap_preview.usage, Some((k, _)) if *k == key) {
            let _ = self.bitmap_users(tag);
        }
        match &self.bitmap_preview.usage {
            Some((k, u)) if *k == key => *u,
            _ => None,
        }
    }

    /// The slot bitmap `tag` fills ([`role_of`]): its usage in the shown
    /// map, else its name.
    pub fn bitmap_role(&mut self, tag: &str) -> (Role, Option<u16>) {
        let usage = self.bitmap_usage(tag);
        let path = tag.split_once(':').map_or(tag, |(_, p)| p);
        (role_of(usage, path), usage)
    }

    /// What the open bitmap was opened from: the API's `from`, else the
    /// tags of the frame chain's links before the bitmap's, nearest
    /// first, as `group:path`. Empty when the link in front is not the
    /// bitmap (it was opened by the API alone).
    pub fn bitmap_preview_from(&self) -> Vec<String> {
        if let Some(from) = &self.bitmap_preview.from {
            return from.clone();
        }
        let Some(tag) = self.pixels.tag.as_deref() else {
            return Vec::new();
        };
        let path = tag.split_once(':').map_or(tag, |(_, p)| p);
        let chain = &self.frame.chain;
        let Some(at) = chain.cursor else {
            return Vec::new();
        };
        let text = |l: &super::frame::Link| match &l.address {
            super::graph::Address::Tag { key, .. } => {
                Some((tags::defs::fourcc_text(key.group), key.path.clone()))
            }
            _ => None,
        };
        match chain.links.get(at).and_then(text) {
            Some((g, p)) if g == "bitm" && p.eq_ignore_ascii_case(path) => {}
            _ => return Vec::new(),
        }
        chain.links[..at]
            .iter()
            .rev()
            .filter_map(text)
            .map(|(g, p)| format!("{g}:{p}"))
            .collect()
    }

    /// The read of who draws bitmap `tag`, for a worker or here.
    fn bitmap_users_job(
        &self,
        tag: &str,
    ) -> Result<impl FnOnce() -> Result<Users, String> + Send + 'static + use<>, String> {
        let path = tag
            .split_once(':')
            .map_or(tag, |(_, p)| p)
            .replace('/', "\\");
        let map = self.shown_map()?;
        // A browsed map is not the scenario's: its ids do not compare.
        let placed = self
            .session
            .scenario()
            .filter(|_| self.browsing().is_none());
        let in_scenario = placed.map_or_else(HashSet::new, |s| {
            s.blocks
                .iter()
                .flat_map(|b| b.palette.iter().map(|r| r.id))
                .collect()
        });
        Ok(move || {
            let (mut map, _) = map.open()?;
            Self::read_users(&mut map, &path, in_scenario)
        })
    }

    /// The read of what `user` is drawn as, for a worker or here.
    fn bitmap_worn_job(
        &self,
        user: &User,
    ) -> Result<impl FnOnce() -> Result<Worn, String> + Send + 'static + use<>, String> {
        let (map, tag, mode) = (self.shown_map()?, user.tag, user.mode);
        let (surface, painted) = (user.surface, user.materials.clone());
        Ok(move || {
            let (mut map, mut files) = map.open()?;
            if let Some(bsp) = surface {
                let surface = surface::read(&mut map, &mut files, bsp, &painted)?;
                return Ok(Worn {
                    mesh: surface_mesh(surface),
                    base_value: None,
                    painted,
                    others: HashMap::new(),
                    bases: Vec::new(),
                    bones: Vec::new(),
                    names: Vec::new(),
                    stood: Vec::new(),
                });
            }
            let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"));
            let piece = if tag == mode {
                preview::render_model(&mut map, &mut files, mode)?
            } else {
                let ctx = ctx.as_ref().map_err(Clone::clone)?;
                preview::object(&mut map, ctx, &mut files, tag, None)?
            };
            let meta = ctx.as_ref().ok().map(|c| &c.meta);
            let bases = seen::bases(&mut map, meta, &piece);
            Ok(Worn::of_piece(&piece, painted, bases))
        })
    }

    /// The other pictures `worn` wears that are painted and not saved.
    fn painted(&self, worn: &Worn) -> Vec<Painted> {
        let textures = &self.textures;
        let each = worn
            .bases
            .iter()
            .filter(|(m, ..)| !worn.painted.contains(m));
        let each = each.filter_map(|(_, tag, image)| {
            let open = textures.open.get(tag)?;
            let layer = open.bitmap.layer(LayerId::new(*image as u32, 0, 0))?;
            let now = (textures.generation, open.bitmap.rev());
            layer.is_edited().then_some(((*tag, *image), now))
        });
        let mut all: Vec<Painted> = each.collect();
        all.sort_unstable_by_key(|((tag, image), _)| (tag.0, *image));
        all.dedup();
        all
    }

    /// The pixels of each of `all`, kept while they stay as they are.
    fn painted_over<'a>(
        &mut self,
        all: impl Iterator<Item = &'a Painted>,
    ) -> HashMap<(TagId, usize), Arc<Picture>> {
        let mut out = HashMap::new();
        for painted in all {
            let ((tag, image), _) = *painted;
            if out.contains_key(&(tag, image)) {
                continue;
            }
            let kept = &mut self.bitmap_preview.over;
            let held = kept
                .iter()
                .find(|(p, _)| p == painted)
                .map(|(_, p)| p.clone());
            let picture = held.or_else(|| {
                let open = self.textures.open.get(&tag)?;
                let canvas = &open.bitmap.layer(LayerId::new(image as u32, 0, 0))?.canvas;
                let picture = Arc::new(Picture {
                    width: canvas.width(),
                    height: canvas.height(),
                    rgba: canvas.to_rgba(),
                });
                kept.retain(|((which, _), _)| *which != (tag, image));
                kept.push((*painted, picture.clone()));
                Some(picture)
            });
            out.extend(picture.map(|p| ((tag, image), p)));
        }
        out
    }

    fn read_users(
        map: &mut AnyMap,
        path: &str,
        in_scenario: HashSet<TagId>,
    ) -> Result<Users, String> {
        let ctx = Context::read(map).map_err(|e| format!("the map's tags: {e}"))?;
        let bitmap = ctx
            .catalog
            .tags
            .values()
            .find(|t| t.group.0 == *b"bitm" && t.name.as_deref() == Some(path))
            .map(|t| t.id)
            .ok_or_else(|| format!("{path} is not a bitmap of the shown map"))?;
        let usage = map
            .read_tag_bytes(bitmap)
            .ok()
            .and_then(|b| b.get(4..6).map(|u| u16::from_le_bytes([u[0], u[1]])));
        let mut graph = Graph {
            in_scenario,
            ..Graph::default()
        };
        let all: Vec<(TagId, FourCC, Option<String>)> = ctx
            .catalog
            .tags
            .values()
            .map(|t| (t.id, t.group, t.name.clone()))
            .collect();
        for (id, group, name) in &all {
            graph.names.insert(
                *id,
                (
                    *group,
                    name.clone().unwrap_or_else(|| format!("{:#010x}", id.0)),
                ),
            );
            match &group.0 {
                b"shad" => {
                    if let Ok((_, bitmaps)) = native_render::load::shader_bitmaps(map, *id)
                        && bitmaps.contains(&bitmap)
                    {
                        graph.shaders.push((*id, bitmaps));
                    }
                }
                b"mode" => {
                    if let Ok(shaders) = tags::model::material_shaders(map, *id, Some(&ctx.meta)) {
                        graph.modes.push((*id, shaders));
                    }
                }
                _ => {}
            }
        }
        if graph.shaders.is_empty() {
            return Ok((Vec::new(), usage));
        }
        graph.levels = surface::shaders(map);
        graph.hands = seen::in_hands(&ctx);
        let obje = FourCC(*b"obje");
        for (id, group, _) in &all {
            if !ctx.catalog.is_a(*group, obje) {
                continue;
            }
            let Ok((_, Some(model))) = scenario_edit::object_collision::resolve(&ctx, *id) else {
                continue;
            };
            if let Some(mode) = model.render_model.as_ref() {
                graph.objects.push((*id, mode.id));
            }
        }
        Ok((users_of(bitmap, &graph), usage))
    }

    /// What the picture shows for `users`, and why ([`choose`]).
    pub fn bitmap_preview_choice(&self, users: &[User]) -> (Subject, Option<String>) {
        let p = &self.bitmap_preview;
        choose(
            p.chosen.as_ref(),
            &self.bitmap_preview_from(),
            p.remembered.as_ref(),
            users,
        )
    }

    /// What the picture shows for `users` ([`choose`]).
    pub fn bitmap_preview_subject(&self, users: &[User]) -> Subject {
        self.bitmap_preview_choice(users).0
    }

    /// What `user`, the subject, is drawn as, read once per user.
    fn bitmap_worn(&mut self, user: &User) -> Result<Arc<Worn>, String> {
        if let Some(way) = self.bitmap_preview.way.filter(|_| user.surface.is_none()) {
            return self.bitmap_ways_now()?.way(way).map(|s| s.worn.clone());
        }
        let key = (self.anim_graph_key(TagId::NULL), user.worn_key());
        if let Some((k, worn)) = &self.bitmap_preview.worn
            && *k == key
        {
            return worn.clone();
        }
        let worn = self
            .bitmap_worn_job(user)
            .and_then(|job| job())
            .map(Arc::new);
        self.bitmap_preview.worn = Some((key, worn.clone()));
        worn
    }

    /// The picture in front on its subject at `size`, drawn again only when
    /// a pixel of it, the subject, the orbit or the size changed. It must be
    /// open (`pixels_open`).
    pub fn bitmap_preview(&mut self, size: [u32; 2]) -> Result<Arc<Shown>, String> {
        self.bitmap_preview_as(size, Look::Own)
    }

    /// [`Self::bitmap_preview`] with `look` on its faces. All but the
    /// picture itself is drawn with the light off.
    pub fn bitmap_preview_as(&mut self, size: [u32; 2], look: Look) -> Result<Arc<Shown>, String> {
        let tag = self
            .pixels
            .tag
            .clone()
            .ok_or("no bitmap is open in Pixels")?;
        let size = [size[0].clamp(16, 2048), size[1].clamp(16, 2048)];
        let mut notes = Vec::new();
        let users = match self.bitmap_users(&tag) {
            Ok(u) => u,
            Err(e) => {
                notes.push(format!("no users read: {e}"));
                Vec::new()
            }
        };
        let (subject, why) = self.bitmap_preview_choice(&users);
        if let Some(Subject::User(k)) = &self.bitmap_preview.chosen
            && subject != Subject::User(k.clone())
        {
            notes.push(format!("{k} does not draw this bitmap in the shown map"));
        }
        let now = self.pixels.canvas().ok_or("no picture is open")?;
        self.bitmap_preview.follow(now);
        let (role, usage) = self.bitmap_role(&tag);
        let mode = match look {
            Look::Own => self.bitmap_preview.mode,
            Look::Checker | Look::Stretch => Mode::Mapping,
        };
        let o = self.bitmap_preview.orbit;
        let user = match &subject {
            Subject::User(k) => users.iter().find(|u| u.key() == *k),
            Subject::Shape(_) => None,
        };
        let worn = user.map(|user| (user, self.bitmap_worn(user)));
        let others = match &worn {
            Some((_, Ok(worn))) => self.painted(worn),
            _ => Vec::new(),
        };
        let stamp = Stamp {
            map: self.anim_graph_key(TagId::NULL),
            tag: tag.clone(),
            subject: subject.clone(),
            seen: self.bitmap_preview.seen_as(),
            mode,
            look,
            changes: self.bitmap_preview.changes,
            others: others.clone(),
            orbit: [o.yaw.to_bits(), o.pitch.to_bits(), o.zoom.to_bits()],
            on: o.on,
            size,
        };
        if let Some((_, shown)) = self.bitmap_preview.shown.iter().find(|(s, _)| *s == stamp) {
            return Ok(shown.clone());
        }
        let over = self.painted_over(others.iter());
        let (wide, high) = self
            .bitmap_preview
            .flat
            .as_ref()
            .map_or((1, 1), |(now, _)| (now.width(), now.height()));
        let squares = (look == Look::Checker).then(|| self.bitmap_preview.checker([wide, high]));
        let skin = match look {
            Look::Stretch => Some(self.bitmap_skin().ok_or("it is still being worked out")??),
            _ => None,
        };
        let tints = skin.as_ref().map(|s| s.tints.as_slice());
        let (now, rgba) = self
            .bitmap_preview
            .flat
            .as_ref()
            .ok_or("no picture is open")?;
        let bitmap = Texels {
            width: now.width(),
            height: now.height(),
            rgba: squares
                .as_ref()
                .map_or(rgba.as_slice(), |s| s.rgba.as_slice()),
        };
        let (mut subject, mut drawn) = (subject, None);
        if let Some((user, worn)) = worn {
            match worn {
                Ok(worn) => {
                    let (mesh, others) = (&worn.mesh, worn.others(&over));
                    let camera = mesh.bounds().map(|b| o.camera(b, size));
                    drawn = Some(match mode {
                        Mode::Mapping => {
                            render_in(mesh, &worn.painted, bitmap, &others, tints, camera, size)
                        }
                        Mode::Shaded => shading::render_shaded(
                            mesh,
                            &worn.painted,
                            &role,
                            bitmap,
                            &others,
                            camera,
                            size,
                        ),
                    });
                }
                Err(e) => {
                    notes.push(format!("{}: {e}: drawn on a flat sheet", user.label()));
                    subject = Subject::Shape(Shape::Plane);
                }
            }
        }
        let drawn = match (drawn, &subject) {
            (Some(d), _) => d,
            (None, Subject::Shape(s)) => {
                let (mesh, others) = (shape_mesh(*s), HashMap::new());
                let camera = mesh.bounds().map(|b| o.camera(b, size));
                match mode {
                    Mode::Mapping => render_in(&mesh, &[], bitmap, &others, tints, camera, size),
                    Mode::Shaded => {
                        shading::render_shaded(&mesh, &[], &role, bitmap, &others, camera, size)
                    }
                }
            }
            (None, Subject::User(_)) => unreachable!("a user drawn or fallen back to the plane"),
        };
        let covered = drawn.canvas.covered(BACKGROUND);
        let shown = Arc::new(Shown {
            picture: Arc::new(Picture {
                width: drawn.canvas.width,
                height: drawn.canvas.height,
                rgba: drawn.canvas.rgba,
            }),
            subject,
            why,
            mode,
            role,
            usage,
            triangles: drawn.triangles,
            painted: drawn.painted,
            covered,
            notes,
        });
        let kept = &mut self.bitmap_preview.shown;
        kept.retain(|(s, _)| s.size != stamp.size);
        kept.insert(0, (stamp, shown.clone()));
        kept.truncate(2);
        Ok(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u32) -> TagId {
        TagId(n)
    }

    /// bitmap 1; shaders 10 (names 1) and 11 (does not); render models 20
    /// (materials 11, 10), 21 (10 only, no object draws it) and 22 (11
    /// only); objects 30 and 31 draw 20, 32 draws 22.
    fn graph() -> Graph {
        let mut g = Graph::default();
        let mut name = |n: u32, group: &[u8; 4], path: &str| {
            g.names.insert(id(n), (FourCC(*group), path.to_owned()));
        };
        name(1, b"bitm", "objects\\crate\\bitmaps\\crate");
        name(10, b"shad", "objects\\crate\\shaders\\crate");
        name(11, b"shad", "objects\\crate\\shaders\\metal");
        name(20, b"mode", "objects\\crate\\crate");
        name(21, b"mode", "objects\\crate\\fp\\crate");
        name(22, b"mode", "objects\\barrel\\barrel");
        name(30, b"bloc", "objects\\crate\\crate_b");
        name(31, b"bloc", "objects\\crate\\crate_a");
        name(32, b"bloc", "objects\\barrel\\barrel");
        g.shaders = vec![(id(10), vec![id(5), id(1)]), (id(11), vec![id(6)])];
        g.modes = vec![
            (id(20), vec![id(11), id(10)]),
            (id(21), vec![id(10)]),
            (id(22), vec![id(11)]),
        ];
        g.objects = vec![(id(30), id(20)), (id(31), id(20)), (id(32), id(22))];
        g
    }

    /// Two materials of a BSP with one shader are one surface; a BSP none of
    /// whose shaders name it has none. They come after what is not level.
    #[test]
    fn a_levels_surfaces_are_users_by_their_shader() {
        let mut g = graph();
        g.names
            .insert(id(40), (FourCC(*b"sbsp"), "levels\\a\\a".to_owned()));
        g.levels = vec![
            (id(41), vec![id(11)]),
            (id(40), vec![id(10), id(11), id(10)]),
        ];
        let users = users_of(id(1), &g);
        assert_eq!(users.len(), 4);
        let floor = &users[3];
        assert_eq!(
            floor.key(),
            "sbsp:levels\\a\\a#objects\\crate\\shaders\\crate"
        );
        assert_eq!((floor.label(), floor.surface), ("crate", Some(1)));
        assert_eq!(floor.materials, [0, 2]);
        let from = ["sbsp:levels\\a\\a".to_owned()];
        assert_eq!(
            choose(None, &from, None, &users).0,
            Subject::User(floor.key())
        );
    }

    /// A picture opens on the object it was made for, not on the first by name.
    #[test]
    fn what_shares_the_pictures_folder_comes_first() {
        let mut g = graph();
        g.names.insert(id(33), (FourCC(*b"bloc"), "objects\\a_barrel\\barrel".to_owned()));
        g.objects.push((id(33), id(20)));
        let keys: Vec<String> = users_of(id(1), &g).iter().map(User::key).collect();
        assert_eq!(keys[..3], ["bloc:objects\\crate\\crate_a", "bloc:objects\\crate\\crate_b", "bloc:objects\\a_barrel\\barrel"]);
    }

    #[test]
    fn users_follow_bitmap_shader_model_object() {
        let users = users_of(id(1), &graph());
        let keys: Vec<String> = users.iter().map(User::key).collect();
        assert_eq!(
            keys,
            [
                "bloc:objects\\crate\\crate_a",
                "bloc:objects\\crate\\crate_b",
                "mode:objects\\crate\\fp\\crate"
            ]
        );
        assert_eq!(
            users[0].materials,
            [1],
            "material 1 is the shader that names the bitmap"
        );
        assert_eq!(users[0].shaders, ["objects\\crate\\shaders\\crate"]);
        assert_eq!(
            users[0].model, "objects\\crate\\crate",
            "the render model's path"
        );
        assert_eq!(
            users[2].tag, users[2].mode,
            "a model no object draws is its own user"
        );
        assert!(
            users_of(id(6), &graph())
                .iter()
                .all(|u| u.key() != "mode:objects\\crate\\fp\\crate")
        );
        assert!(
            users_of(id(99), &graph()).is_empty(),
            "a bitmap nothing names has no users"
        );
    }

    /// What a weapon has in its holder's hands is that weapon's, while the
    /// weapon wears the picture too.
    #[test]
    fn what_is_held_is_one_thing_with_its_weapon() {
        let mut g = graph();
        g.hands = vec![(id(21), id(31))];
        let users = users_of(id(1), &g);
        assert_eq!((users[2].tag, users[2].weapon), (id(21), Some(id(31))));
        let keys: Vec<TagId> = things(&users).iter().map(|u| u.tag).collect();
        assert_eq!(keys, [id(31), id(30)]);
        let on = |u: &User| thing_of(&users, &Subject::User(u.key())).map(|u| u.tag);
        assert_eq!((on(&users[1]), on(&users[2])), (Some(id(30)), Some(id(31))));
        assert_eq!(thing_of(&users, &Subject::Shape(Shape::Cube)), None);
        g.hands = vec![(id(21), id(32))];
        assert_eq!(
            things(&users_of(id(1), &g)).len(),
            3,
            "its weapon wears another picture"
        );
    }

    #[test]
    fn the_scenarios_objects_come_first_and_the_pick_is_remembered() {
        let mut g = graph();
        g.in_scenario.insert(id(30));
        let users = users_of(id(1), &g);
        assert_eq!(users[0].key(), "bloc:objects\\crate\\crate_b");
        assert!(users[0].in_scenario && !users[1].in_scenario);
        assert_eq!(users[1].key(), "bloc:objects\\crate\\crate_a");

        let mut p = BitmapPreview::default();
        p.pick("bitm:a", Subject::Shape(Shape::Cube));
        assert_eq!(p.chosen, Some(Subject::Shape(Shape::Cube)));
        p.stay("bitm:c", Subject::Shape(Shape::Cube));
        p.recall("bitm:c");
        assert_eq!(
            p.chosen,
            Some(Subject::Shape(Shape::Cube)),
            "it came in another's place"
        );
        p.recall("bitm:b");
        assert_eq!((&p.chosen, &p.remembered), (&None, &None));
        p.from = Some(vec!["mode:x".into()]);
        p.recall("bitm:a");
        assert_eq!(p.chosen, None, "a new visit has picked nothing yet");
        assert_eq!(p.from, None, "the API's from is for one visit");
        assert_eq!(p.remembered, Some(Subject::Shape(Shape::Cube)));
    }

    #[test]
    fn the_preview_starts_on_the_use_it_was_opened_from() {
        let users = users_of(id(1), &graph());
        let key = |u: &User| Subject::User(u.key());
        let (a, b, fp) = (key(&users[0]), key(&users[1]), key(&users[2]));
        // It is a thing of its own until it is known what holds it.
        assert_eq!(things(&users).len(), 3);
        // Nothing to go on: the first user.
        assert_eq!(choose(None, &[], None, &users).0, a);
        // Opened from the object itself, its render model or its shader.
        let from = |k: &str| vec![k.to_owned()];
        let (s, why) = choose(None, &from("bloc:objects\\crate\\crate_b"), None, &users);
        assert_eq!(s, b);
        assert_eq!(
            why.as_deref(),
            Some("opened from bloc:objects\\crate\\crate_b")
        );
        assert_eq!(
            choose(None, &from("mode:objects\\crate\\fp\\crate"), None, &users).0,
            fp
        );
        assert_eq!(
            choose(
                None,
                &from("shad:objects\\crate\\shaders\\crate"),
                None,
                &users
            )
            .0,
            a,
            "a shader picks the first user drawing it"
        );
        // The nearest link that names a user wins; one that names none is passed over.
        let chain = vec![
            "scnr:levels\\a".to_owned(),
            "mode:objects\\crate\\fp\\crate".to_owned(),
            "bloc:objects\\crate\\crate_b".to_owned(),
        ];
        assert_eq!(choose(None, &chain, None, &users).0, fp);
        // The context beats the window's memory; a pick by hand beats both.
        let cube = Subject::Shape(Shape::Cube);
        assert_eq!(choose(None, &chain, Some(&cube), &users).0, fp);
        assert_eq!(
            choose(None, &[], Some(&cube), &users),
            (cube.clone(), Some("the last pick for this bitmap".into()))
        );
        assert_eq!(
            choose(Some(&b), &chain, Some(&cube), &users),
            (b.clone(), None)
        );
        // A pick that no longer draws the bitmap falls through.
        let gone = Subject::User("bloc:objects\\gone".into());
        assert_eq!(choose(Some(&gone), &[], None, &users).0, a);
        assert_eq!(choose(None, &[], None, &[]).0, Subject::Shape(Shape::Plane));
    }

    #[test]
    fn shapes_carry_outward_normals_and_models_their_own() {
        for s in Shape::ALL {
            let m = shape_mesh(s);
            assert_eq!(m.normals.len(), m.positions.len(), "{s:?}");
            for (p, n) in m.positions.iter().zip(&m.normals) {
                assert!((geometry::dot(*n, *n) - 1.0).abs() < 1e-3, "{s:?}: unit");
                if s != Shape::Plane {
                    assert!(geometry::dot(*n, *p) > 0.0, "{s:?}: outward at {p:?}");
                }
            }
        }
    }

    #[test]
    fn shapes_are_closed_and_their_uvs_cover_the_bitmap() {
        for s in Shape::ALL {
            let m = shape_mesh(s);
            assert!(!m.triangles.is_empty(), "{s:?}");
            assert_eq!(m.positions.len(), m.uvs.len());
            assert!(m.triangles.iter().all(
                |(t, mat)| mat.is_none() && t.iter().all(|&i| (i as usize) < m.positions.len())
            ));
            let (lo, hi) = m.uvs.iter().fold(([1f32; 2], [0f32; 2]), |(lo, hi), uv| {
                (
                    [lo[0].min(uv[0]), lo[1].min(uv[1])],
                    [hi[0].max(uv[0]), hi[1].max(uv[1])],
                )
            });
            assert_eq!(
                (lo, hi),
                (
                    [0.0; 2],
                    if s == Shape::Plane {
                        [2.0; 2]
                    } else {
                        [1.0; 2]
                    }
                ),
                "{s:?} wraps the whole bitmap"
            );
            assert_eq!(Shape::parse(s.id()), Some(s));
        }
        assert_eq!(shape_mesh(Shape::Cube).triangles.len(), 12);
    }

    #[test]
    fn a_windscreen_is_left_out_unless_the_picture_is_on_nothing_else() {
        let face = |m| ([0, 1, 2], Some(m));
        let car = Mesh { triangles: vec![face(1), face(2)], clear: vec![2], ..Mesh::default() };
        assert_eq!(car.left_out(&[1, 2]), [2], "paint and glass wear one picture");
        assert_eq!(car.left_out(&[]), [2], "another picture is painted");
        assert!(car.left_out(&[2]).is_empty(), "a decal's own picture is seen");
        let blade = Mesh { triangles: vec![face(2)], clear: vec![2], ..Mesh::default() };
        assert!(blade.left_out(&[]).is_empty(), "all of it is seen through");
    }

    #[test]
    fn sampling_wraps_and_ignores_alpha() {
        let rgba = [255, 0, 0, 0, 0, 255, 0, 10, 0, 0, 255, 255, 9, 9, 9, 255];
        let t = Texels {
            width: 2,
            height: 2,
            rgba: &rgba,
        };
        assert_eq!(
            t.sample([0.25, 0.25]),
            [255, 0, 0],
            "alpha 0 still shows its colour"
        );
        assert_eq!(t.sample([0.75, 0.25]), [0, 255, 0]);
        assert_eq!(t.sample([1.25, 0.75]), [0, 0, 255], "u past 1 wraps");
        assert_eq!(
            t.sample([-0.25, -0.25]),
            [9, 9, 9],
            "negative wraps from the far side"
        );
    }

    #[test]
    fn the_bitmap_shows_on_its_faces_and_an_edit_changes_the_picture() {
        let red = [200u8, 10, 10, 255].repeat(4);
        let orbit = Orbit::default();
        let a = render(
            &shape_mesh(Shape::Cube),
            &[],
            Texels {
                width: 2,
                height: 2,
                rgba: &red,
            },
            &HashMap::new(),
            &orbit,
            [64, 48],
        );
        assert_eq!(a.triangles, 12);
        assert_eq!(a.painted, 12);
        assert!(
            a.canvas.covered(BACKGROUND) > 64 * 48 / 8,
            "the cube fills the picture"
        );
        // The middle pixel is a lit red.
        let mid = (24 * 64 + 32) * 4;
        let px = &a.canvas.rgba[mid..mid + 3];
        assert!(px[0] > 60 && px[1] < 20 && px[2] < 20, "{px:?}");
        let blue = [10u8, 10, 200, 255].repeat(4);
        let b = render(
            &shape_mesh(Shape::Cube),
            &[],
            Texels {
                width: 2,
                height: 2,
                rgba: &blue,
            },
            &HashMap::new(),
            &orbit,
            [64, 48],
        );
        let px = &b.canvas.rgba[mid..mid + 3];
        assert!(px[2] > 60 && px[0] < 20, "{px:?}");
    }

    #[test]
    fn only_the_materials_that_name_the_bitmap_take_it() {
        // Two triangles side by side: material 0 names the bitmap, 1 does not.
        let mesh = Mesh {
            positions: vec![
                [0.0, -1.0, -1.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, -1.0],
                [0.0, 1.0, 1.0],
            ],
            uvs: vec![[0.5, 0.5]; 5],
            normals: Vec::new(),
            triangles: vec![([0, 1, 2], Some(0)), ([1, 3, 4], Some(1))],
            ..Mesh::default()
        };
        let red = [200u8, 0, 0, 255];
        let green = [0u8, 200, 0, 255];
        let mut others = HashMap::new();
        others.insert(
            1u16,
            Texels {
                width: 1,
                height: 1,
                rgba: &green,
            },
        );
        let front = Orbit {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        };
        let d = render(
            &mesh,
            &[0],
            Texels {
                width: 1,
                height: 1,
                rgba: &red,
            },
            &others,
            &front,
            [64, 64],
        );
        assert_eq!((d.triangles, d.painted), (2, 1));
        let reds = d
            .canvas
            .rgba
            .chunks_exact(4)
            .filter(|p| p[0] > 60 && p[1] < 20)
            .count();
        let greens = d
            .canvas
            .rgba
            .chunks_exact(4)
            .filter(|p| p[1] > 60 && p[0] < 20)
            .count();
        assert!(reds > 20 && greens > 20, "reds {reds}, greens {greens}");
    }
}
