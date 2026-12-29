//! **Build it here** (docs/apps/studio/design/model.md, "States"): a thing's
//! first model put together of pieces. A piece is a part of one of the
//! game's own models, with its pictures ([`App::pieces_of`]), or an outline
//! drawn on the ground and pulled up ([`Drawn`]). Each has a place, a turn
//! and a size.
//!
//! Nothing of the thing changes meanwhile. [`App::build_model`] makes one
//! file of the pieces and takes that as **Bring in a model** takes one
//! (`app::mesh_model`), so it is one undo step, each piece is a part, and
//! the package keeps the file. With a piece from the disc in it the file has
//! the disc's mark (`app::disc_mark`).
use std::collections::HashMap;
use std::sync::Arc;

use ::structure_import::model::{self as file, Take};
use ::structure_import::{Material, Mesh, Scene, Triangle, Up, glb};
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::triangulate;
use map::TagId;
use scenario_edit::geometry::Camera;
use tags::model::RenderModelGeometry;

use super::App;
#[cfg(feature = "native")]
use super::extract::model::pieces;
use super::mesh_model::Reading;
use super::model_view::raster::Canvas;
use super::model_view::{BACKGROUND, Orbit, Preset, project};
use crate::ui::kit::tokens::NO_MATERIAL as PLAIN;

/// The most corners an outline has.
const CORNERS: usize = 64;
/// What is looked at before there is a piece, in world units.
const ROOM: (Vec3, Vec3) = ([-0.5, -0.5, 0.0], [0.5, 0.5, 0.5]);
/// What a size may be, and how tall something drawn is.
pub(crate) const SIZES: [f32; 2] = [0.01, 100.0];
pub(crate) const TALL: [f32; 2] = [0.001, 100.0];

/// An outline on the ground, pulled up.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    /// Its corners in order, either way round.
    pub round: Vec<[f32; 2]>,
    pub tall: f32,
}

/// Which side of the line from `a` to `b` point `c` is on: over nought at
/// its left.
fn side(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let parts = |p: f32, q: f32| (p > 0.0 && q < 0.0) || (p < 0.0 && q > 0.0);
    parts(side(a, b, c), side(a, b, d)) && parts(side(c, d, a), side(c, d, b))
}

/// Twice the area in `round`, under nought for one that goes clockwise.
fn area(round: &[[f32; 2]]) -> f32 {
    let next = round.iter().cycle().skip(1);
    round.iter().zip(next).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
}

/// Why `round` is no outline.
pub(crate) fn outline_refusal(round: &[[f32; 2]]) -> Option<&'static str> {
    let n = round.len();
    if n < 3 {
        return Some("An outline has at least three corners");
    }
    if n > CORNERS {
        return Some("An outline has at most 64 corners");
    }
    if round.iter().flatten().any(|c| !c.is_finite()) {
        return Some("A corner of the outline is not a place");
    }
    for i in 0..n {
        for j in i + 2..n {
            // The last side ends where the first starts.
            if (i, j) != (0, n - 1) && cross(round[i], round[(i + 1) % n], round[j], round[(j + 1) % n]) {
                return Some("The outline crosses itself");
            }
        }
    }
    (area(round).abs() < 1e-6).then_some("The outline has nothing in it")
}

impl Drawn {
    /// Its faces: the top, the foot and a side to each line, each flat.
    fn mesh(&self, name: &str) -> Result<Mesh, String> {
        if let Some(why) = outline_refusal(&self.round) {
            return Err(why.into());
        }
        if !(self.tall.is_finite() && self.tall > 0.0) {
            return Err("How tall it is has to be over nought".into());
        }
        let mut round = self.round.clone();
        if area(&round) < 0.0 {
            round.reverse();
        }
        let mut mesh = Mesh { name: name.to_owned(), object: None, positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
        let mut face = |corners: &[Vec3], normal: Vec3, triangles: &[[usize; 3]]| {
            let base = mesh.positions.len() as u32;
            mesh.positions.extend_from_slice(corners);
            mesh.normals.extend(corners.iter().map(|_| normal));
            mesh.triangles.extend(triangles.iter().map(|t| Triangle { vertices: t.map(|i| base + i as u32), material: Some(0) }));
        };
        let at = |p: [f32; 2], z: f32| [p[0], p[1], z];
        let top: Vec<Vec3> = round.iter().map(|p| at(*p, self.tall)).collect();
        let cut = triangulate(&top);
        face(&top, [0.0, 0.0, 1.0], &cut);
        let foot: Vec<Vec3> = round.iter().map(|p| at(*p, 0.0)).collect();
        let under: Vec<[usize; 3]> = cut.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        face(&foot, [0.0, 0.0, -1.0], &under);
        for (i, a) in round.iter().enumerate() {
            let b = round[(i + 1) % round.len()];
            let out = math::normalize([b[1] - a[1], a[0] - b[0], 0.0]);
            face(&[at(*a, 0.0), at(b, 0.0), at(b, self.tall), at(*a, self.tall)], out, &[[0, 1, 2], [0, 2, 3]]);
        }
        Ok(mesh)
    }
}

/// One piece, and where it is.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub name: String,
    mesh: Arc<Mesh>,
    materials: Arc<Vec<Material>>,
    /// Its shape is the disc's.
    of_the_disc: bool,
    /// What it was drawn as; none for a part of a model.
    pub drawn: Option<Drawn>,
    /// How far it is from where it was, in world units.
    pub at: Vec3,
    /// Turned about its own middle, in degrees, the way a clock does not go.
    pub turn: f32,
    /// Times as big, from its own foot.
    pub size: f32,
}

fn bounds_of(points: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    points.fold(None, |b, p| {
        let (lo, hi) = b.unwrap_or((p, p));
        Some(([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i]))))
    })
}

impl Piece {
    pub(crate) fn triangles(&self) -> usize {
        self.mesh.triangles.len()
    }

    /// Its mesh where it is.
    fn placed(&self) -> Mesh {
        let (lo, hi) = bounds_of(self.mesh.positions.iter().copied()).unwrap_or_default();
        let foot = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, lo[2]];
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let turned = |v: Vec3| [v[0] * cos - v[1] * sin, v[0] * sin + v[1] * cos, v[2]];
        let mut mesh = (*self.mesh).clone();
        mesh.name.clone_from(&self.name);
        for p in &mut mesh.positions {
            *p = math::add(math::add(turned(math::scale(math::sub(*p, foot), self.size)), foot), self.at);
        }
        for n in &mut mesh.normals {
            *n = turned(*n);
        }
        mesh
    }
}

/// What the pieces are drawn with, beside their own pictures.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inks {
    /// The lines of the ground. None: the grid is put behind it afterwards
    /// (`pose_backdrop_gpu::over_canvas`).
    pub ground: Option<[f32; 4]>,
    /// Washed over the piece that is picked.
    pub picked: [f32; 4],
}

/// How much of a model that is seen through is still there.
const SEEN_THROUGH: f32 = 0.55;

/// How the asset stage shows its model over the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "native"), allow(dead_code, reason = "the page has no asset stage"))]
pub(crate) enum Surface {
    #[default]
    Opaque,
    Triangles,
    SeeThrough,
}

fn bytes(ink: [f32; 4]) -> [u8; 4] {
    ink.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The pieces a model is put together of.
#[derive(Clone, Debug)]
pub(crate) struct Body {
    /// It shows in place of the ways to start one.
    pub open: bool,
    pieces: Vec<Piece>,
    picked: Option<usize>,
    /// The corners put down so far, while an outline is drawn.
    pub drawing: Option<Vec<[f32; 2]>>,
    pub orbit: Orbit,
    /// What the picture is framed on. It stays while a piece is moved.
    frame: (Vec3, Vec3),
    /// One material for all that is drawn, so it is one in the model too.
    plain: Arc<Vec<Material>>,
    /// Goes up with every change to what shows.
    rev: u64,
}

impl Default for Body {
    fn default() -> Self {
        let plain = Material { name: "drawn".into(), colour: PLAIN, picture: None, two_sided: false, cut_out: false };
        Self { open: true, pieces: Vec::new(), picked: None, drawing: None, orbit: Preset::ThreeQuarter.into(), frame: ROOM, plain: Arc::new(vec![plain]), rev: 0 }
    }
}

impl Body {
    /// A piece to each part of `scene`, where it is.
    #[cfg(feature = "native")]
    pub(crate) fn of_scene(scene: &Scene, of_the_disc: bool) -> Self {
        let materials = Arc::new(scene.materials.clone());
        let piece = |m: &Mesh| Piece { name: m.name.clone(), mesh: Arc::new(m.clone()), materials: materials.clone(), of_the_disc, drawn: None, at: [0.0; 3], turn: 0.0, size: 1.0 };
        let mut body = Self { pieces: scene.meshes.iter().map(piece).collect(), ..Self::default() };
        body.fit();
        body
    }

    /// Every piece in `materials`, which are as many as it was read with.
    pub(crate) fn wear(&mut self, materials: Vec<Material>) {
        let materials = Arc::new(materials);
        self.pieces.iter_mut().for_each(|piece| piece.materials = materials.clone());
        self.rev += 1;
    }

    pub(crate) fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub(crate) fn picked(&self) -> Option<usize> {
        self.picked.filter(|n| *n < self.pieces.len())
    }

    pub(crate) fn rev(&self) -> u64 {
        self.rev
    }

    pub(crate) fn frame(&self) -> (Vec3, Vec3) {
        self.frame
    }

    pub(crate) fn pick(&mut self, piece: Option<usize>) {
        if self.picked != piece {
            self.picked = piece;
            self.rev += 1;
        }
    }

    /// Changes piece `n`.
    pub(crate) fn change(&mut self, n: usize, f: impl FnOnce(&mut Piece)) {
        if let Some(piece) = self.pieces.get_mut(n) {
            f(piece);
            piece.size = piece.size.clamp(SIZES[0], SIZES[1]);
            self.rev += 1;
        }
    }

    /// Looks at all of it.
    pub(crate) fn fit(&mut self) {
        self.frame = self.bounds().unwrap_or(ROOM);
        self.orbit.go_to(None);
        self.rev += 1;
    }

    fn put(&mut self, piece: Piece) {
        self.pieces.push(piece);
        self.picked = Some(self.pieces.len() - 1);
        self.fit();
    }

    /// Adds part `part` of `from`, or all of its parts as one piece, where
    /// it is in its model. It is picked.
    pub(crate) fn add(&mut self, from: &Pieces, part: Option<usize>) {
        let (name, mesh) = match part.and_then(|n| from.parts.meshes.get(n)) {
            Some(mesh) => (format!("{} {}", from.name, mesh.name), mesh.clone()),
            None => (from.name.clone(), Arc::new(joined(&from.parts.meshes))),
        };
        self.put(Piece { name, mesh, materials: from.parts.materials.clone(), of_the_disc: from.of_the_disc, drawn: None, at: [0.0; 3], turn: 0.0, size: 1.0 });
    }

    /// Pieces to start from: a box, one unit across, on the ground.
    pub(crate) fn boxed() -> Self {
        let mut body = Self::default();
        body.add_box();
        body
    }

    /// Adds a box one unit across, in the middle. It is picked.
    pub(crate) fn add_box(&mut self) {
        let round = vec![[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
        let n = self.pieces.iter().filter(|p| p.name.starts_with("box ")).count() + 1;
        self.put_drawn(format!("box {n}"), Drawn { round, tall: 1.0 }).expect("a square is an outline");
    }

    /// Adds an outline pulled up. It is picked.
    pub(crate) fn draw_piece(&mut self, drawn: Drawn) -> Result<(), String> {
        let n = self.pieces.iter().filter(|p| p.name.starts_with("drawn ")).count() + 1;
        self.put_drawn(format!("drawn {n}"), drawn)
    }

    fn put_drawn(&mut self, name: String, drawn: Drawn) -> Result<(), String> {
        let mesh = Arc::new(drawn.mesh(&name)?);
        self.put(Piece { name, mesh, materials: self.plain.clone(), of_the_disc: false, drawn: Some(drawn), at: [0.0; 3], turn: 0.0, size: 1.0 });
        Ok(())
    }

    /// Something drawn is `tall`.
    pub(crate) fn pull(&mut self, n: usize, tall: f32) {
        self.change(n, |piece| {
            let Some(drawn) = &piece.drawn else { return };
            let drawn = Drawn { tall: tall.clamp(TALL[0], TALL[1]), ..drawn.clone() };
            if let Ok(mesh) = drawn.mesh(&piece.name) {
                (piece.mesh, piece.drawn) = (Arc::new(mesh), Some(drawn));
            }
        });
    }

    /// Another like piece `n`, beside it. It is picked.
    pub(crate) fn again(&mut self, n: usize) {
        let Some(mut piece) = self.pieces.get(n).cloned() else { return };
        let (lo, hi) = bounds_of(piece.placed().positions.into_iter()).unwrap_or(ROOM);
        piece.at[1] += hi[1] - lo[1];
        self.put(piece);
    }

    pub(crate) fn remove(&mut self, n: usize) {
        if n < self.pieces.len() {
            self.pieces.remove(n);
            self.picked = None;
            self.rev += 1;
        }
    }

    /// Whether any of it is the disc's.
    pub(crate) fn of_the_disc(&self) -> bool {
        self.pieces.iter().any(|p| p.of_the_disc)
    }

    /// The box round all of it.
    pub(crate) fn bounds(&self) -> Option<(Vec3, Vec3)> {
        bounds_of(self.pieces.iter().flat_map(|p| p.placed().positions))
    }

    /// The side of a square of the ground, 1, 2 or 5 of its size: about ten
    /// of them are as wide as what is looked at.
    pub(crate) fn square(&self) -> f32 {
        let (lo, hi) = self.frame;
        let side = (hi[0] - lo[0]).max(hi[1] - lo[1]).max((hi[2] - lo[2]) * 0.5).max(0.01) / 10.0;
        let size = 10f32.powf(side.log10().floor());
        let first = side / size;
        size * if first < 1.5 { 1.0 } else if first < 3.5 { 2.0 } else if first < 7.5 { 5.0 } else { 10.0 }
    }

    /// `p` at the nearest place an outline's corner goes: half a square.
    pub(crate) fn snapped(&self, p: [f32; 2]) -> [f32; 2] {
        let step = self.square() * 0.5;
        p.map(|c| (c / step).round() * step)
    }

    /// The pieces as one file's scene, in world units with Z up. Two pieces
    /// of one model have its materials once.
    pub(crate) fn scene(&self) -> Scene {
        let mut scene = Scene { up: Up::Z, metres: Some(file::metres(1.0)), materials: Vec::new(), meshes: Vec::new(), notes: Vec::new() };
        let mut taken: Vec<(*const Vec<Material>, u32, u32)> = Vec::new();
        for piece in &self.pieces {
            let from = Arc::as_ptr(&piece.materials);
            let mut mesh = piece.placed();
            for t in &mut mesh.triangles {
                let Some(m) = t.material else { continue };
                let there = taken.iter().find(|(p, n, _)| *p == from && *n == m).map(|(_, _, to)| *to);
                t.material = there.or_else(|| {
                    scene.materials.push(piece.materials.get(m as usize)?.clone());
                    let to = scene.materials.len() as u32 - 1;
                    taken.push((from, m, to));
                    Some(to)
                });
            }
            scene.meshes.push(mesh);
        }
        scene
    }

    /// The pieces, each in its own pictures and lit from the eye, on the
    /// squares of the ground.
    pub(crate) fn picture(&self, camera: &Camera, size: [u32; 2], inks: Inks) -> Canvas {
        self.picture_as(camera, size, inks, Surface::Opaque)
    }

    pub(crate) fn picture_as(&self, camera: &Camera, size: [u32; 2], inks: Inks, surface: Surface) -> Canvas {
        let mut canvas = Canvas::new(size, BACKGROUND);
        let (w, h) = (canvas.width as f32, canvas.height as f32);
        let on = |p: Vec3| project(camera, w / h, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]);
        let (square, half) = (self.square(), 10i32);
        let mid = [0, 1].map(|i| ((self.frame.0[i] + self.frame.1[i]) * 0.5 / square).round());
        let ground = bytes(inks.ground.unwrap_or_default());
        for i in inks.ground.iter().flat_map(|_| -half..=half) {
            let (i, far) = (i as f32, half as f32);
            let ends = [[[i, -far], [i, far]], [[-far, i], [far, i]]];
            for line in ends {
                let [a, b] = line.map(|p| on([(mid[0] + p[0]) * square, (mid[1] + p[1]) * square, 0.0]));
                if let (Some(a), Some(b)) = (a, b) {
                    canvas.line([a[0], a[1]], [b[0], b[1]], ground);
                }
            }
        }
        let background = (surface == Surface::SeeThrough && inks.ground.is_some()).then(|| canvas.rgba.clone());
        let edges = (surface == Surface::Triangles).then(|| bytes(crate::ui::kit::tokens::MESH_EDGE));
        let forward = camera.forward();
        for (n, piece) in self.pieces.iter().enumerate() {
            let mesh = piece.placed();
            let wash = (self.picked == Some(n)).then_some(inks.picked);
            let screen: Vec<Option<Vec3>> = mesh.positions.iter().map(|p| on(*p)).collect();
            for t in &mesh.triangles {
                let v = t.vertices.map(|v| v as usize);
                let (Some(a), Some(b), Some(c)) = (screen[v[0]], screen[v[1]], screen[v[2]]) else { continue };
                let p = v.map(|v| mesh.positions[v]);
                let across = math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0]));
                let light = 0.35 + 0.65 * math::dot(math::normalize(across), forward).abs().min(1.0);
                let light = if light.is_finite() { light } else { 0.35 };
                let material = (surface != Surface::Triangles).then(|| t.material.and_then(|m| piece.materials.get(m as usize))).flatten();
                let colour = material.map_or(PLAIN, |m| m.colour);
                let picture = material.and_then(|m| m.picture.as_ref()).filter(|_| mesh.uvs.len() == mesh.positions.len());
                canvas.triangle_preview([a, b, c], camera.ortho.is_none(), edges, |share| {
                    let mut rgb = [0, 1, 2].map(|k| colour[k]);
                    if let Some(pic) = picture {
                        let at = [0, 1].map(|k| (0..3).map(|i| mesh.uvs[v[i]][k] * share[i]).sum::<f32>());
                        let texel = |c: f32, side: u32| ((c.rem_euclid(1.0) * side as f32) as usize).min(side as usize - 1);
                        let from = (texel(at[1], pic.height) * pic.width as usize + texel(at[0], pic.width)) * 4;
                        rgb = [0, 1, 2].map(|k| rgb[k] * f32::from(pic.rgba[from + k]) / 255.0);
                    }
                    [0, 1, 2].map(|k| {
                        let lit = rgb[k] * light;
                        let c = wash.map_or(lit, |ink| lit + (ink[k] - lit) * ink[3]);
                        (c.clamp(0.0, 1.0) * 255.0).round() as u8
                    })
                });
            }
        }
        if let Some(background) = background {
            canvas.reveal_background(&background, SEEN_THROUGH);
        } else if surface == Surface::SeeThrough {
            canvas.fade(SEEN_THROUGH);
        }
        canvas
    }

    /// The piece at `uv` of the picture, the nearest, and where that is.
    pub(crate) fn at(&self, camera: &Camera, aspect: f32, uv: [f32; 2]) -> Option<(usize, Vec3)> {
        let ray = camera.ray(uv[0], uv[1], aspect);
        let mut near: Option<(f32, usize)> = None;
        for (n, piece) in self.pieces.iter().enumerate() {
            let mesh = piece.placed();
            for t in &mesh.triangles {
                let p = t.vertices.map(|v| mesh.positions[v as usize]);
                if let Some(d) = met(ray.origin, ray.dir, p)
                    && near.is_none_or(|(least, _)| d < least)
                {
                    near = Some((d, n));
                }
            }
        }
        near.map(|(d, n)| (n, math::add(ray.origin, math::scale(ray.dir, d))))
    }
}

/// Where `uv` of the picture meets the level plane `z`, in front of the eye.
pub(crate) fn on_level(camera: &Camera, aspect: f32, uv: [f32; 2], z: f32) -> Option<[f32; 2]> {
    let ray = camera.ray(uv[0], uv[1], aspect);
    let d = (z - ray.origin[2]) / ray.dir[2];
    (d.is_finite() && d > 0.0).then(|| [0, 1].map(|i| ray.origin[i] + ray.dir[i] * d))
}

/// How far along the ray it meets the triangle, from either side.
fn met(origin: Vec3, dir: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (e, f) = (math::sub(b, a), math::sub(c, a));
    let p = math::cross(dir, f);
    let det = math::dot(e, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = math::sub(origin, a);
    let u = math::dot(s, p) / det;
    let q = math::cross(s, e);
    let v = math::dot(dir, q) / det;
    let d = math::dot(f, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && d > 0.0).then_some(d)
}

fn joined(meshes: &[Arc<Mesh>]) -> Mesh {
    let mut all = Mesh { name: String::new(), object: None, positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
    for m in meshes {
        let base = all.positions.len() as u32;
        all.positions.extend_from_slice(&m.positions);
        all.normals.extend_from_slice(&m.normals);
        all.uvs.extend_from_slice(&m.uvs);
        all.triangles.extend(m.triangles.iter().map(|t| Triangle { vertices: t.vertices.map(|v| base + v), material: t.material }));
    }
    all
}

/// The parts of one model.
#[derive(Clone, Debug)]
pub(crate) struct Parts {
    /// A mesh a region that draws something, called what the region is.
    pub meshes: Vec<Arc<Mesh>>,
    /// What [`Triangle::material`] counts in.
    pub materials: Arc<Vec<Material>>,
}

impl Parts {
    /// What section `section` of `geo` draws, in the model's own place at
    /// rest, called `name`. None when it draws nothing.
    pub(crate) fn mesh(geo: &RenderModelGeometry, name: String, section: usize) -> Option<Mesh> {
        let section = geo.sections.get(section)?;
        let v = &section.vertices;
        let mut mesh = Mesh { name, object: None, positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
        for part in section.geometry.parts.iter().filter(|p| p.is_drawn()) {
            let material = Some(u32::from(part.material)).filter(|m| (*m as usize) < geo.materials.len());
            let mut put = HashMap::new();
            for t in section.geometry.part_triangles(part) {
                let flat = t[0] == t[1] || t[1] == t[2] || t[0] == t[2];
                if flat || t.iter().any(|&i| usize::from(i) >= v.positions.len()) {
                    continue;
                }
                let vertices = t.map(|i| {
                    *put.entry(i).or_insert_with(|| {
                        let i = usize::from(i);
                        mesh.positions.push(v.positions[i]);
                        mesh.normals.push(v.normals.get(i).map_or([0.0, 0.0, 1.0], |n| math::normalize(*n)));
                        mesh.uvs.push(v.texcoords.get(i).copied().unwrap_or([0.0; 2]));
                        mesh.positions.len() as u32 - 1
                    })
                });
                mesh.triangles.push(Triangle { vertices, material });
            }
        }
        (!mesh.triangles.is_empty()).then_some(mesh)
    }
}

/// A model of the game that pieces are taken from.
#[derive(Clone, Debug)]
pub(crate) struct Pieces {
    /// The end of its path, in words.
    pub name: String,
    parts: Parts,
    pub of_the_disc: bool,
}

impl Pieces {
    /// Each part that draws something, and its triangles.
    pub(crate) fn list(&self) -> impl Iterator<Item = (&str, usize)> {
        self.parts.meshes.iter().map(|m| (m.name.as_str(), m.triangles.len()))
    }
}

/// What the model is made from, as Undo and what is said of it call it.
const FROM: &str = "what you built";

impl App {
    /// The parts of the model of `from`, an object or a model. On the page the
    /// refusal is [`super::art_reads::READING`] until its bytes are there: ask
    /// again a frame later.
    pub(crate) fn pieces_of(&self, from: TagId) -> Result<Pieces, String> {
        let doc = self.shown_tags();
        let name = &doc.tag(from).ok_or("no such tag")?.name;
        let name = name.rsplit('\\').next().unwrap_or(name).replace('_', " ");
        #[cfg(feature = "native")]
        let parts = pieces::parts(self, from)?;
        #[cfg(not(feature = "native"))]
        let parts = self.parts_of(from)?;
        // One made of a file here is as its file is.
        let of_the_disc = match self.model_of(from).and_then(|h| doc.brought_as(h)) {
            Some(made) => ::content::disc_mark::holds(&made.glb),
            #[cfg(feature = "native")]
            None => self.extract_items(&[from]).0.first().is_none_or(|item| self.is_of_the_disc(item)),
            // The rest of an open level is the disc's.
            #[cfg(not(feature = "native"))]
            None => true,
        };
        Ok(Pieces { name, parts, of_the_disc })
    }

    /// The model `body` would be. An error is a body that is no file.
    pub(crate) fn built(&self, body: &Body) -> Result<Reading, String> {
        if body.pieces.is_empty() {
            return Err("There is no piece yet".into());
        }
        let said = |e: ::structure_import::Error| e.to_string();
        let mut glb = glb::write(&body.scene()).map_err(said)?;
        if body.of_the_disc() {
            glb = ::content::disc_mark::seal_glb(&glb).ok_or("the mesh can't be marked as built from your disc")?;
        }
        self.mesh_reading(FROM, file::keep_bytes(&glb, "glb", None, &Take::default()).map_err(said)?)
    }

    /// Give `tag` the model `body` is, as one undo step. The model, and each
    /// change that was made to it.
    pub(crate) fn build_model(&mut self, tag: TagId, body: &Body) -> Result<(TagId, Vec<String>), String> {
        if let Some(why) = self.mesh_refusal(tag) {
            return Err(why);
        }
        let reading = self.built(body)?;
        let model = self.bring_model(tag, &reading)?;
        Ok((model, reading.plan.map(|p| p.notes.clone()).unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(round: &[[f32; 2]]) -> Drawn {
        Drawn { round: round.to_vec(), tall: 2.0 }
    }

    const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    /// An L.
    const BENT: [[f32; 2]; 6] = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];

    /// The room a closed mesh whose faces look out has in it.
    fn volume(mesh: &Mesh) -> f32 {
        let at = |v: u32| mesh.positions[v as usize];
        mesh.triangles.iter().map(|t| math::dot(at(t.vertices[0]), math::cross(at(t.vertices[1]), at(t.vertices[2]))) / 6.0).sum()
    }

    #[test]
    fn an_outline_pulled_up_is_closed_and_looks_out_either_way_round() {
        for (round, base) in [(SQUARE.to_vec(), 4.0), (BENT.to_vec(), 3.0)] {
            let mut back = round.clone();
            back.reverse();
            for round in [round, back] {
                let mesh = drawn(&round).mesh("a").unwrap();
                assert!((volume(&mesh) - base * 2.0).abs() < 1e-3, "{}", volume(&mesh));
                for t in &mesh.triangles {
                    let p = t.vertices.map(|v| mesh.positions[v as usize]);
                    let across = math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0]));
                    assert!(math::dot(across, mesh.normals[t.vertices[0] as usize]) > 0.0);
                }
            }
        }
    }

    #[test]
    fn what_is_no_outline_says_why() {
        assert!(outline_refusal(&SQUARE[..2]).is_some());
        assert!(outline_refusal(&[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]]).unwrap().contains("crosses"));
        assert!(outline_refusal(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).unwrap().contains("nothing in it"));
        assert_eq!(outline_refusal(&BENT), None);
        assert!(Drawn { tall: 0.0, ..drawn(&SQUARE) }.mesh("a").is_err());
    }

    #[test]
    fn a_piece_turns_about_its_middle_and_grows_from_its_foot() {
        let mut body = Body::default();
        body.draw_piece(drawn(&SQUARE)).unwrap();
        assert_eq!(body.picked(), Some(0));
        body.change(0, |p| (p.turn, p.size, p.at) = (90.0, 2.0, [0.0, 0.0, 1.0]));
        let (lo, hi) = body.bounds().unwrap();
        for (is, want) in lo.into_iter().chain(hi).zip([-1.0, -1.0, 1.0, 3.0, 3.0, 5.0]) {
            assert!((is - want).abs() < 1e-4, "{lo:?} {hi:?}");
        }
        body.pull(0, 1.0);
        assert!((body.bounds().unwrap().1[2] - 3.0).abs() < 1e-4, "half as tall, twice as big, one up");
        body.again(0);
        assert_eq!((body.pieces().len(), body.picked()), (2, Some(1)));
        assert!((body.pieces()[1].at[1] - 4.0).abs() < 1e-4, "beside the first");
        body.remove(1);
        assert_eq!((body.pieces().len(), body.picked()), (1, None));
    }

    #[test]
    fn pieces_of_one_model_have_its_materials_once() {
        let mut body = Body::default();
        body.draw_piece(drawn(&SQUARE)).unwrap();
        body.draw_piece(drawn(&BENT)).unwrap();
        let mesh = Arc::new(drawn(&SQUARE).mesh("lid").unwrap());
        let material = |name: &str| Material { name: name.into(), colour: [1.0; 4], picture: None, two_sided: false, cut_out: false };
        let from = Pieces { name: "crate".into(), parts: Parts { meshes: vec![mesh], materials: Arc::new(vec![material("wood"), material("unused")]) }, of_the_disc: true };
        assert!(!body.of_the_disc());
        body.add(&from, Some(0));
        body.add(&from, None);
        let scene = body.scene();
        assert_eq!(scene.check(), Ok(()));
        assert_eq!(scene.materials.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["drawn", "wood"]);
        assert_eq!(scene.meshes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["drawn 1", "drawn 2", "crate lid", "crate"]);
        assert!(body.of_the_disc());
    }

    #[test]
    fn a_press_finds_the_nearest_piece_and_the_ground() {
        let mut body = Body::default();
        body.draw_piece(drawn(&SQUARE)).unwrap();
        body.draw_piece(drawn(&SQUARE)).unwrap();
        body.change(1, |p| p.at = [0.0, 0.0, 5.0]);
        body.fit();
        let camera = Orbit { pitch: 1.5, ..Orbit::default() }.camera(body.frame(), [100, 100]);
        let over = camera.project([1.0, 1.0, 7.0], 1.0).unwrap();
        let (n, at) = body.at(&camera, 1.0, over).unwrap();
        assert!(n == 1 && (at[2] - 7.0).abs() < 1e-2, "{n} {at:?}");
        let ground = on_level(&camera, 1.0, camera.project([3.0, -2.0, 0.0], 1.0).unwrap(), 0.0).unwrap();
        assert!((ground[0] - 3.0).abs() < 1e-2 && (ground[1] + 2.0).abs() < 1e-2, "{ground:?}");
        assert!(body.at(&camera, 1.0, [0.0, 0.0]).is_none());
        let shown = body.picture(&camera, [100, 100], Inks { ground: Some([1.0; 4]), picked: [0.0, 0.0, 1.0, 0.3] });
        assert!(shown.covered(BACKGROUND) > 500);
        // With no lines of its own, only the pieces cover the grid.
        let bare = body.picture_as(&camera, [100, 100], Inks { ground: None, picked: [0.0, 0.0, 1.0, 0.3] }, Surface::SeeThrough);
        let alphas = |a: u8| bare.cutout(BACKGROUND).chunks_exact(4).filter(|p| p[3] == a).count();
        assert_eq!(alphas(0) + alphas(140), 100 * 100);
        assert!(alphas(0) > 0 && alphas(140) > 0);
    }

    #[test]
    fn the_squares_fit_what_is_looked_at() {
        let mut body = Body::default();
        assert!((body.square() - 0.1).abs() < 1e-6);
        let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5;
        assert!(near(body.snapped([0.12, -0.08]), [0.1, -0.1]));
        body.draw_piece(Drawn { round: SQUARE.map(|p| p.map(|c| c * 10.0)).to_vec(), tall: 1.0 }).unwrap();
        assert!((body.square() - 2.0).abs() < 1e-4, "{}", body.square());
    }
}
