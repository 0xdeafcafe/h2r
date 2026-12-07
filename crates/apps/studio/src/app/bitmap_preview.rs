//! The Pixels bench's 3D preview (docs/apps/studio/pixels.md, "On an
//! object"): the bitmap being painted, wrapped on an object of the shown
//! map that draws it, or on a sphere, a cube or a plane when nothing does.
//! The bench's picture and `bitmap.preview` share the state here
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
//!   object draws (a first-person model) is a user of its own.
//! - **Drawing.** The picture is drawn on the CPU ([`render`]) so it draws
//!   on any machine and in tests. A face whose material names the bitmap
//!   samples the document's composite (alpha ignored: in Halo 2 a
//!   bitmap's alpha is often a mask, not cut-out); every other face keeps
//!   its own decoded base map, or grey. Faces are lit from the eye, as
//!   the Model tab's Shaded view is. The picture is drawn again when the
//!   document's revision, the subject, the orbit or the size changes, so
//!   a stroke shows on the object at once.
//! - **Shapes.** A sphere (one wrap of the bitmap round its middle), a
//!   cube (the whole bitmap on each face) and a plane (the bitmap once):
//!   [`shape_mesh`].
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use map::{FourCC, TagId};
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview::{self, Piece};
use serde_json::{Value, json};
use tags::object::Context;

use super::App;
use super::anim::GraphKey;
use super::map_pack::Picture;
use super::model_view::{self, Orbit, raster::Canvas};

/// The most users listed: a bitmap such as a shared detail map can be
/// drawn by hundreds of objects.
pub const MAX_USERS: usize = 64;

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

/// One object (or render model) that draws the bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// The object, or the render model when no object draws it.
    pub tag: TagId,
    pub group: FourCC,
    pub name: String,
    /// The render model drawn.
    pub mode: TagId,
    /// The render model's materials whose shader names the bitmap.
    pub materials: Vec<u16>,
    /// Those materials' shaders, by name.
    pub shaders: Vec<String>,
}

impl User {
    /// `group:path`, as Studio names a tag.
    pub fn key(&self) -> String {
        format!("{}:{}", tags::defs::fourcc_text(self.group), self.name)
    }

    /// The last part of the path: what a tile shows.
    pub fn label(&self) -> &str {
        self.name.rsplit('\\').next().unwrap_or(&self.name)
    }

    pub fn json(&self) -> Value {
        json!({
            "tag": self.key(),
            "group": tags::defs::fourcc_text(self.group),
            "name": self.label(),
            "materials": self.materials,
            "shaders": self.shaders,
        })
    }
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
}

/// The users of `bitmap` in `graph`, objects first (by path), then the
/// render models no object draws, at most [`MAX_USERS`].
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
            materials: materials.clone(),
            shaders: shaders.iter().cloned().collect(),
        })
    };
    let mut objects: Vec<User> = graph
        .objects
        .iter()
        .filter_map(|&(o, m)| row(o, m))
        .collect();
    objects.sort_by(|a, b| a.name.cmp(&b.name).then(a.group.0.cmp(&b.group.0)));
    let drawn: HashSet<TagId> = objects.iter().map(|u| u.mode).collect();
    let mut alone: Vec<User> = modes
        .keys()
        .filter(|m| !drawn.contains(m))
        .filter_map(|&m| row(m, m))
        .collect();
    alone.sort_by(|a, b| a.name.cmp(&b.name));
    objects.extend(alone);
    objects.truncate(MAX_USERS);
    objects
}

/// A mesh to draw: positions, UVs and triangles, each with its material
/// (`None`: a shape's face, the bitmap's).
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<([u32; 3], Option<u16>)>,
}

impl Mesh {
    fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.positions.iter();
        let first = *it.next()?;
        Some(it.fold((first, first), |(lo, hi), p| {
            (
                std::array::from_fn(|k| lo[k].min(p[k])),
                std::array::from_fn(|k| hi[k].max(p[k])),
            )
        }))
    }

    fn quad(&mut self, corners: [[f32; 3]; 4], uvs: [[f32; 2]; 4]) {
        let at = self.positions.len() as u32;
        self.positions.extend(corners);
        self.uvs.extend(uvs);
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
            uv,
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
                    m.positions
                        .push([r * phi.cos(), r * phi.sin(), 0.5 * theta.cos()]);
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
        triangles: Vec::new(),
    };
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
    let mut canvas = Canvas::new(size, BACKGROUND);
    let Some(bounds) = mesh.bounds() else {
        return Drawn {
            canvas,
            triangles: 0,
            painted: 0,
        };
    };
    let camera: Camera = orbit.camera(bounds, size);
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let screen: Vec<Option<[f32; 3]>> = mesh
        .positions
        .iter()
        .map(|&p| model_view::project(&camera, aspect, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]))
        .collect();
    let forward = camera.forward();
    let (mut triangles, mut shown) = (0, 0);
    for &(t, material) in &mesh.triangles {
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
        match source {
            Some(tex) => canvas.triangle_with([*pa, *pb, *pc], |wt| {
                let uv = [
                    wt[0] * ua[0] + wt[1] * ub[0] + wt[2] * uc[0],
                    wt[0] * ua[1] + wt[1] * ub[1] + wt[2] * uc[1],
                ];
                lit(tex.sample(uv))
            }),
            None => canvas.triangle([*pa, *pb, *pc], lit([150, 150, 150])),
        }
    }
    Drawn {
        canvas,
        triangles,
        painted: shown,
    }
}

/// The preview's state and caches (`App::bitmap_preview`).
#[derive(Default)]
pub struct BitmapPreview {
    /// What the picture shows; `None` is the first user, else the sphere.
    pub chosen: Option<Subject>,
    pub orbit: Orbit,
    /// The users of a bitmap in a map, read once.
    users: Option<((GraphKey, String), Result<Vec<User>, String>)>,
    /// The piece last read, by user key.
    piece: Option<(String, Result<Arc<Piece>, String>)>,
    /// The last picture and what it was drawn from.
    shown: Option<(Stamp, Arc<Shown>)>,
}

/// What a picture was drawn from.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    map: GraphKey,
    tag: String,
    subject: Subject,
    rev: u64,
    orbit: [u32; 3],
    size: [u32; 2],
}

/// One drawn picture, with what the API answers of it.
pub struct Shown {
    pub picture: Arc<Picture>,
    pub subject: Subject,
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
        let users = self.read_bitmap_users(tag);
        self.bitmap_preview.users = Some((key, users.clone()));
        users
    }

    fn read_bitmap_users(&self, tag: &str) -> Result<Vec<User>, String> {
        let path = tag
            .split_once(':')
            .map_or(tag, |(_, p)| p)
            .replace('/', "\\");
        let mut map = self.open_shown_map()?;
        let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
        let bitmap = ctx
            .catalog
            .tags
            .values()
            .find(|t| t.group.0 == *b"bitm" && t.name.as_deref() == Some(path.as_str()))
            .map(|t| t.id)
            .ok_or_else(|| format!("{path} is not a bitmap of the shown map"))?;
        let mut graph = Graph::default();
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
                    if let Ok((_, bitmaps)) = native_render::load::shader_bitmaps(&mut map, *id)
                        && bitmaps.contains(&bitmap)
                    {
                        graph.shaders.push((*id, bitmaps));
                    }
                }
                b"mode" => {
                    if let Ok(shaders) =
                        tags::model::material_shaders(&mut map, *id, Some(&ctx.meta))
                    {
                        graph.modes.push((*id, shaders));
                    }
                }
                _ => {}
            }
        }
        if graph.shaders.is_empty() {
            return Ok(Vec::new());
        }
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
        Ok(users_of(bitmap, &graph))
    }

    /// What the picture shows for `users`: the choice when it still
    /// stands, else the first user, else the sphere.
    pub fn bitmap_preview_subject(&self, users: &[User]) -> Subject {
        match &self.bitmap_preview.chosen {
            Some(Subject::Shape(s)) => Subject::Shape(*s),
            Some(Subject::User(k)) if users.iter().any(|u| u.key() == *k) => {
                Subject::User(k.clone())
            }
            _ => users
                .first()
                .map_or(Subject::Shape(Shape::Sphere), |u| Subject::User(u.key())),
        }
    }

    /// The model of `user`, read once per user.
    fn bitmap_preview_piece(&mut self, user: &User) -> Result<Arc<Piece>, String> {
        let key = user.key();
        if let Some((k, piece)) = &self.bitmap_preview.piece
            && *k == key
        {
            return piece.clone();
        }
        let piece = (|| {
            let mut map = self.open_shown_map()?;
            let mut files = self.shown_raw_files()?;
            if user.tag == user.mode {
                preview::render_model(&mut map, &mut files, user.mode)
            } else {
                let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
                preview::object(&mut map, &ctx, &mut files, user.tag, None)
            }
        })()
        .map(Arc::new);
        self.bitmap_preview.piece = Some((key, piece.clone()));
        piece
    }

    /// The picture of the Pixels document `tag` on its subject at `size`,
    /// drawn again only when the document, the subject, the orbit or the
    /// size changed. The document must be open (`pixels_open`).
    pub fn bitmap_preview(&mut self, size: [u32; 2]) -> Result<Arc<Shown>, String> {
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
        let subject = self.bitmap_preview_subject(&users);
        if let Some(Subject::User(k)) = &self.bitmap_preview.chosen
            && subject != Subject::User(k.clone())
        {
            notes.push(format!("{k} does not draw this bitmap in the shown map"));
        }
        let o = self.bitmap_preview.orbit;
        let stamp = Stamp {
            map: self.anim_graph_key(TagId::NULL),
            tag: tag.clone(),
            subject: subject.clone(),
            rev: self.pixels.doc.as_ref().map_or(0, |d| d.rev()),
            orbit: [o.yaw.to_bits(), o.pitch.to_bits(), o.zoom.to_bits()],
            size,
        };
        if let Some((s, shown)) = &self.bitmap_preview.shown
            && *s == stamp
        {
            return Ok(shown.clone());
        }
        let d = self
            .pixels
            .doc
            .as_ref()
            .ok_or("no bitmap is open in Pixels")?;
        let (bw, bh, rev) = (d.width(), d.height(), d.rev());
        let composite = match &self.pixels.shown {
            Some((r, p)) if *r == rev => p.clone(),
            _ => {
                let p = d.composite();
                self.pixels.shown = Some((rev, p.clone()));
                p
            }
        };
        let bitmap = Texels {
            width: bw,
            height: bh,
            rgba: &composite,
        };
        let (mut subject, mut drawn) = (subject, None);
        if let Subject::User(k) = &subject {
            let user = users
                .iter()
                .find(|u| u.key() == *k)
                .cloned()
                .expect("the subject is a user");
            match self.bitmap_preview_piece(&user) {
                Ok(piece) => {
                    let others: HashMap<u16, Texels<'_>> = piece
                        .model
                        .base_materials()
                        .filter_map(|m| {
                            let i = piece.model.base_map(m)?;
                            Some((
                                m,
                                Texels {
                                    width: i.width,
                                    height: i.height,
                                    rgba: &i.rgba,
                                },
                            ))
                        })
                        .collect();
                    drawn = Some(render(
                        &piece_mesh(&piece),
                        &user.materials,
                        bitmap,
                        &others,
                        &o,
                        size,
                    ));
                }
                Err(e) => {
                    notes.push(format!("{}: {e}: drawn on the sphere", user.label()));
                    subject = Subject::Shape(Shape::Sphere);
                }
            }
        }
        let drawn = match (drawn, &subject) {
            (Some(d), _) => d,
            (None, Subject::Shape(s)) => {
                render(&shape_mesh(*s), &[], bitmap, &HashMap::new(), &o, size)
            }
            (None, Subject::User(_)) => unreachable!("a user drawn or fallen back to the sphere"),
        };
        let covered = drawn.canvas.covered(BACKGROUND);
        let shown = Arc::new(Shown {
            picture: Arc::new(Picture {
                width: drawn.canvas.width,
                height: drawn.canvas.height,
                rgba: drawn.canvas.rgba,
            }),
            subject,
            triangles: drawn.triangles,
            painted: drawn.painted,
            covered,
            notes,
        });
        self.bitmap_preview.shown = Some((stamp, shown.clone()));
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
                ([0.0, 0.0], [1.0, 1.0]),
                "{s:?} wraps the whole bitmap"
            );
            assert_eq!(Shape::parse(s.id()), Some(s));
        }
        assert_eq!(shape_mesh(Shape::Cube).triangles.len(), 12);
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
            triangles: vec![([0, 1, 2], Some(0)), ([1, 3, 4], Some(1))],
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
