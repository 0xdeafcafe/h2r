//! The lipsync face (docs/apps/studio/rich-editors.md, "Lipsync face"): a
//! close-up of the speaking actor's head, its mouth driven by the line's
//! curve. The Lips screen and `lipsync.face` draw it.
//!
//! - **Actors.** The bipeds of the map the Tags tool shows, and its
//!   characters whose `unit` is one of them ([`App::lipsync_actors`]). The
//!   default for a sound ([`App::lipsync_actor`]) is the one chosen for it,
//!   else a biped whose dialogue (`unit.dialogue_variants`, a `udlg` whose
//!   vocalisations name the sound) says it, else the actor whose name the
//!   sound's path holds ([`speaker_from_path`]).
//! - **Pose.** [`App::face_pose_with`]: the `talk` overlay, frame zero,
//!   at the tick's byte over 255, as the game blends it (`app::anim::face`,
//!   **E**); a graph with no `talk` turns a `jaw` node (**Schematic**); with
//!   neither the face is drawn unmoved.
//! - **Model.** The render model as the variant draws it, each region at
//!   its highest detail level (`model_load::pick_sections`).
//! - **Framing.** The bounds of the vertices the head node (or a node under
//!   it) weights most, else a box about the head node, else the top of the
//!   model ([`Framing`]), seen from an orbit ([`FaceView`]).
//! - **Picture.** Studio keeps the textured model and render targets on
//!   the GPU. PNG exports read the same native lighting back at twice the
//!   requested dimensions and box filter it down. Without a GPU the CPU
//!   shades a grey surface with key, fill and rim lights.
use std::sync::Arc;
use std::collections::HashMap;

use map::TagId;
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview::{self, Matrix};
use serde_json::Value;

use super::App;
use super::anim::{AnimError, FacePose, PoseModel};

/// The picture is drawn this many times larger on each side, then
/// filtered down.
pub const SUPERSAMPLE: u32 = 2;
/// The minimum inspection resolution, also the default PNG side.
pub const PORTRAIT_PX: u32 = 1080;
/// The largest side drawn (before filtering down).
pub const MAX_DRAWN: u32 = 4096;
/// The clear, sRGB 0..1: the Model tab's.
pub const BACKGROUND: [f64; 3] = super::anim::BACKGROUND;
/// The grey the CPU picture shades.
const SURFACE: [f32; 3] = [0.80, 0.78, 0.75];

/// One actor the picker offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    /// The biped drawn.
    pub tag: TagId,
    /// Its tag path.
    pub name: String,
    /// The character tag that names it, for a character's row.
    pub character: Option<String>,
}

impl Actor {
    /// The row's label: the path's last part, a character's own.
    pub fn label(&self) -> String {
        match &self.character {
            Some(c) => format!("{} (character)", leaf(c)),
            None => leaf(&self.name).to_owned(),
        }
    }
}

/// Why an actor is the sound's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorSource {
    /// Picked in the window or by `actor` on `lipsync.*`.
    Chosen,
    /// Its dialogue's vocalisations name the sound.
    Dialogue,
    /// The sound's path holds its name.
    Path,
}

impl ActorSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Chosen => "chosen",
            Self::Dialogue => "dialogue",
            Self::Path => "path",
        }
    }
}

/// The orbit the face is seen from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceView {
    /// Radians about z; 0 looks from +x, the face's front.
    pub yaw: f32,
    pub pitch: f32,
    /// Times the distance that frames the head (1 fits it).
    pub zoom: f32,
}

impl Default for FaceView {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
        }
    }
}

/// What the camera frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Framing {
    /// The vertices this node (or one under it) weights most.
    HeadVertices(String),
    /// A box about this node: no vertex is weighted to the head.
    HeadNode(String),
    /// The top of the model: no node is named like a head.
    Top,
}

impl Framing {
    /// `head_vertices`, `head_node` or `top`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::HeadVertices(_) => "head_vertices",
            Self::HeadNode(_) => "head_node",
            Self::Top => "top",
        }
    }

    pub fn node(&self) -> Option<&str> {
        match self {
            Self::HeadVertices(n) | Self::HeadNode(n) => Some(n),
            Self::Top => None,
        }
    }
}

/// A face drawn.
pub struct FaceShot {
    /// RGBA, `width` by `height`.
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The size drawn before filtering down.
    pub drawn: [u32; 2],
    /// Drawn textured on a GPU (else shaded grey on the CPU).
    pub gpu: bool,
    pub framing: Framing,
    pub face: FacePose,
    pub notes: Vec<String>,
}

impl FaceShot {
    /// How many pixels differ from the clear.
    pub fn covered(&self) -> usize {
        preview::covered(&self.rgba, BACKGROUND)
    }
}

/// A tag path's last part.
pub fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Path words that name no one.
const GENERIC: &[&str] = &[
    "objects", "characters", "character", "sound", "sounds", "dialog", "dialogue", "combat",
    "scenarios", "solo", "multi", "mp", "cinematics", "cinematic", "scripted", "male", "female",
    "the", "and", "biped", "bipeds", "unit", "units", "ai", "test", "shared",
];

/// Other names a speaker goes by in sound paths, by a word of its biped's.
const ALIASES: &[(&str, &[&str])] = &[
    ("masterchief", &["masterchief", "chief", "mc", "spartan"]),
    ("dervish", &["dervish", "arbiter"]),
    ("elite", &["elite", "elites", "sangheili"]),
    ("grunt", &["grunt", "grunts", "unggoy"]),
    ("brute", &["brute", "brutes", "jiralhanae"]),
    ("jackal", &["jackal", "jackals", "kigyar"]),
    ("marine", &["marine", "marines"]),
    ("johnson", &["johnson", "sarge", "sergeant"]),
    ("cortana", &["cortana"]),
    ("miranda", &["miranda", "mir"]),
    ("keyes", &["keyes"]),
    ("hunter", &["hunter", "hunters", "lekgolo"]),
    ("prophet", &["prophet", "prophets", "truth", "mercy", "regret"]),
];

/// The words of a path: runs of letters, lower case.
fn words(path: &str) -> Vec<String> {
    path.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| w.len() >= 2)
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The names an actor answers to: the words of its path (and its
/// character's) that are not [`GENERIC`], and their [`ALIASES`].
fn names_of(actor: &Actor) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut put = |w: &str| {
        if !GENERIC.contains(&w) && !out.iter().any(|o| o.as_str() == w) {
            out.push(w.to_owned());
        }
    };
    let mut own = words(&actor.name);
    if let Some(c) = &actor.character {
        own.extend(words(c));
    }
    for w in &own {
        put(w.as_str());
        for &(key, also) in ALIASES {
            if w.as_str() == key || also.contains(&w.as_str()) {
                for &a in also {
                    put(a);
                }
                put(key);
            }
        }
    }
    out
}

/// The actor whose name `sound`'s path holds: the one with the longest
/// matching word, the most specific (its leaf's word) first, the first
/// listed of equals.
pub fn speaker_from_path(sound: &str, actors: &[Actor]) -> Option<usize> {
    let said = words(sound);
    let mut best: Option<(usize, usize)> = None;
    for (i, a) in actors.iter().enumerate() {
        let leaf_words = words(leaf(a.character.as_deref().unwrap_or(&a.name)));
        let score = names_of(a)
            .iter()
            .filter(|n| said.contains(n))
            .map(|n| n.len() * 2 + usize::from(leaf_words.contains(n)))
            .max();
        if let Some(s) = score
            && best.is_none_or(|(_, b)| s > b)
        {
            best = Some((i, s));
        }
    }
    best.map(|(i, _)| i)
}

/// The node a head is: one named `head` (any case), else one whose name
/// ends in `head` (`bip01 head`), else the first that holds it.
pub fn head_node(names: &[Option<String>]) -> Option<usize> {
    let lower: Vec<Option<String>> = names
        .iter()
        .map(|n| n.as_deref().map(|n| n.trim().to_ascii_lowercase()))
        .collect();
    let find = |f: &dyn Fn(&str) -> bool| lower.iter().position(|n| n.as_deref().is_some_and(f));
    find(&|n| n == "head")
        .or_else(|| find(&|n| n.ends_with("head")))
        .or_else(|| find(&|n| n.contains("head")))
}

/// Whether each node is `root` or under it, by `parents`.
pub fn subtree(parents: &[i16], root: usize) -> Vec<bool> {
    (0..parents.len())
        .map(|mut i| {
            for _ in 0..=parents.len() {
                if i == root {
                    return true;
                }
                match usize::try_from(parents[i]) {
                    Ok(p) if p < parents.len() => i = p,
                    _ => return false,
                }
            }
            false
        })
        .collect()
}

fn bounds_of(points: impl Iterator<Item = [f32; 3]>) -> Option<([f32; 3], [f32; 3])> {
    let mut b: Option<([f32; 3], [f32; 3])> = None;
    for p in points.filter(|p| p.iter().all(|c| c.is_finite())) {
        let (lo, hi) = b.get_or_insert((p, p));
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    b
}

/// `b` grown by `by` of its largest side on every side.
fn pad(b: ([f32; 3], [f32; 3]), by: f32) -> ([f32; 3], [f32; 3]) {
    let side = (0..3).map(|k| b.1[k] - b.0[k]).fold(0.0f32, f32::max);
    let d = side * by;
    (b.0.map(|c| c - d), b.1.map(|c| c + d))
}

/// The box the camera frames: the head's vertices (`dominant[v]` is the
/// node vertex `v` is weighted to most), else a box about the head node
/// of a tenth of the model's height, else the top fifth of the model.
pub fn head_frame(
    names: &[Option<String>],
    parents: &[i16],
    nodes: &[Matrix],
    world: &[[f32; 3]],
    dominant: &[Option<usize>],
) -> (([f32; 3], [f32; 3]), Framing) {
    let whole = bounds_of(world.iter().copied()).unwrap_or(([-0.5; 3], [0.5; 3]));
    let height = (whole.1[2] - whole.0[2]).max(1e-3);
    let Some(head) = head_node(names) else {
        let lo = [whole.0[0], whole.0[1], whole.1[2] - height * 0.2];
        return ((lo, whole.1), Framing::Top);
    };
    let name = names[head].clone().unwrap_or_default();
    let under = subtree(parents, head);
    let headed = world
        .iter()
        .zip(dominant)
        .filter(|(_, d)| d.is_some_and(|n| under.get(n).copied().unwrap_or(false)))
        .map(|(p, _)| *p);
    if let Some(b) = bounds_of(headed).filter(|b| (0..3).any(|k| b.1[k] - b.0[k] > 1e-4)) {
        return (pad(b, 0.08), Framing::HeadVertices(name));
    }
    let at = nodes.get(head).map_or([0.0; 3], |n| n.position);
    let r = height * 0.1;
    ((at.map(|c| c - r), at.map(|c| c + r)), Framing::HeadNode(name))
}

/// The camera that frames `bounds` from `view` for a `size` picture.
pub fn face_camera(bounds: ([f32; 3], [f32; 3]), view: &FaceView, size: [u32; 2]) -> Camera {
    let mut camera = preview::framing_fill(bounds, view.yaw, view.pitch.clamp(-1.4, 1.4), size, 0.97);
    camera.distance *= view.zoom.clamp(0.2, 8.0);
    camera
}

/// The three lights, as directions toward them, for `camera`: a key above
/// and to the left of the eye, a fill from the right, a rim from behind.
fn lights(camera: &Camera) -> [([f32; 3], f32); 3] {
    let [f, r, up] = camera.basis();
    let toward = |a: f32, b: f32, c: f32| {
        geometry::normalize(geometry::add(
            geometry::scale(f, -a),
            geometry::add(geometry::scale(r, b), geometry::scale(up, c)),
        ))
    };
    [(toward(1.0, -0.6, 0.55), 0.72), (toward(0.7, 0.8, -0.05), 0.22), (toward(-0.8, 0.2, 0.6), 0.30)]
}

/// The light at a surface of normal `n` (toward the eye): an ambient
/// floor and the three lights.
fn shade(n: [f32; 3], lights: &[([f32; 3], f32); 3]) -> f32 {
    0.30 + lights
        .iter()
        .map(|(l, s)| s * geometry::dot(n, *l).max(0.0))
        .sum::<f32>()
}

/// The light per pixel of a `size` picture of the triangles `indices`
/// over `world` (normals `normals`, zero for none: the face's own) seen
/// by `camera`; 0 where nothing is drawn, nearer triangles winning.
pub fn light_buffer(
    indices: &[u32],
    world: &[[f32; 3]],
    normals: &[[f32; 3]],
    camera: &Camera,
    size: [u32; 2],
) -> Vec<f32> {
    let (w, h) = (size[0].max(1) as usize, size[1].max(1) as usize);
    let aspect = w as f32 / h as f32;
    let mut light = vec![0.0f32; w * h];
    let mut depth = vec![f32::INFINITY; w * h];
    let screen: Vec<Option<[f32; 3]>> = world
        .iter()
        .map(|&p| {
            super::model_view::project(camera, aspect, p).map(|(uv, d)| [uv[0] * w as f32, uv[1] * h as f32, d])
        })
        .collect();
    let lit = lights(camera);
    let to_eye = camera.eye();
    for tri in indices.chunks_exact(3) {
        let v = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let (Some(Some(a)), Some(Some(b)), Some(Some(c))) = (screen.get(v[0]), screen.get(v[1]), screen.get(v[2])) else {
            continue;
        };
        let p = [*a, *b, *c];
        let face = geometry::normalize(geometry::cross(
            geometry::sub(world[v[1]], world[v[0]]),
            geometry::sub(world[v[2]], world[v[0]]),
        ));
        // The side seen: a normal facing away is turned to the eye.
        let eye_dir = geometry::sub(to_eye, world[v[0]]);
        let flip = if geometry::dot(face, eye_dir) < 0.0 { -1.0 } else { 1.0 };
        let level: [f32; 3] = std::array::from_fn(|k| {
            let n = normals.get(v[k]).copied().unwrap_or([0.0; 3]);
            let n = if geometry::dot(n, n) > 1e-8 { n } else { face };
            let n = geometry::scale(n, flip);
            // A smoothed normal still faces the eye on a seen face.
            let n = if geometry::dot(n, eye_dir) < 0.0 { geometry::scale(face, flip) } else { n };
            shade(n, &lit)
        });
        let edge = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let area = edge(p[0], p[1], p[2][0], p[2][1]);
        if area.abs() < 1e-6 || !area.is_finite() {
            continue;
        }
        let lo = |k: usize| p.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min).floor().max(0.0);
        let hi = |k: usize, max: usize| p.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max).ceil().min(max as f32 - 1.0);
        let (x0, x1, y0, y1) = (lo(0), hi(0, w), lo(1), hi(1, h));
        if x0 > x1 || y0 > y1 {
            continue;
        }
        for y in y0 as usize..=y1 as usize {
            for x in x0 as usize..=x1 as usize {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = edge(p[1], p[2], fx, fy) / area;
                let w1 = edge(p[2], p[0], fx, fy) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2];
                let at = y * w + x;
                if z <= 0.0 || z >= depth[at] {
                    continue;
                }
                depth[at] = z;
                light[at] = (w0 * level[0] + w1 * level[1] + w2 * level[2]).max(0.05);
            }
        }
    }
    light
}

/// The CPU picture: [`SURFACE`] grey by the light, the clear elsewhere.
pub fn grey(light: &[f32]) -> Vec<u8> {
    let bg = BACKGROUND.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    light
        .iter()
        .flat_map(|&l| {
            if l > 0.0 {
                let c = SURFACE.map(|s| (s * l.min(1.3) * 255.0).round().clamp(0.0, 255.0) as u8);
                [c[0], c[1], c[2], 255]
            } else {
                [bg[0], bg[1], bg[2], 255]
            }
        })
        .collect()
}

/// `rgba` (`size`) box filtered down by `by` on each side.
pub fn downsample(rgba: &[u8], size: [u32; 2], by: u32) -> (Vec<u8>, u32, u32) {
    let by = by.max(1);
    let (w, h) = ((size[0] / by).max(1), (size[1] / by).max(1));
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    let n = by * by;
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..by {
                for dx in 0..by {
                    let (sx, sy) = ((x * by + dx).min(size[0] - 1), (y * by + dy).min(size[1] - 1));
                    let at = ((sy * size[0] + sx) * 4) as usize;
                    for k in 0..4 {
                        sum[k] += u32::from(rgba.get(at + k).copied().unwrap_or(0));
                    }
                }
            }
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    (out, w, h)
}

/// Fix the camera to the authored rest geometry. A moving jaw or brow
/// must never cause the head to zoom or drift while a line plays.
pub(super) fn rest_frame(piece: &preview::Piece) -> (([f32; 3], [f32; 3]), Framing) {
    let m = &piece.model.model;
    let rest = scenario_edit::native_view::rest_nodes(m, &Matrix::IDENTITY);
    let parents: Vec<_> = piece.skeleton.iter().map(|n| n.parent).collect();
    let mut positions = Vec::with_capacity(m.vertices.len());
    let mut dominant = Vec::with_capacity(m.vertices.len());
    for v in &m.vertices {
        let mut most: Option<(usize, f32)> = None;
        m.influences(v, |i, w| {
            if most.is_none_or(|(_, b)| w > b) {
                most = Some((i, w));
            }
        });
        positions.push(v.position);
        dominant.push(most.map(|(i, _)| i));
    }
    head_frame(&piece.node_names, &parents, &rest, &positions, &dominant)
}

/// Geometry and render targets shared by all the ticks of one actor.
pub struct FaceRenderer {
    piece: Arc<preview::Piece>,
    bounds: ([f32; 3], [f32; 3]),
    portrait: preview::Portrait,
}

impl FaceRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, model: &PoseModel, size: [u32; 2]) -> Self {
        Self {
            piece: Arc::clone(&model.piece),
            bounds: rest_frame(&model.piece).0,
            portrait: preview::Portrait::new(device, queue, &model.piece, size),
        }
    }

    pub fn matches(&self, model: &PoseModel, size: [u32; 2]) -> bool {
        Arc::ptr_eq(&self.piece, &model.piece)
            && [self.texture().width(), self.texture().height()] == size
    }

    pub fn texture(&self) -> &wgpu::Texture {
        self.portrait.texture()
    }

    /// Whether the next picture shows light (`App::lit`).
    pub fn set_lit(&mut self, lit: bool) {
        self.portrait.set_lit(lit);
    }

    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, model: &PoseModel, view: &FaceView) {
        let camera = face_camera(self.bounds, view, [self.texture().width(), self.texture().height()]);
        self.portrait.render(device, queue, &model.nodes, model.sphere, &camera, lights(&camera)[0].0, BACKGROUND);
    }
}

fn shaded(model: &PoseModel, camera: &Camera, drawn: [u32; 2]) -> Vec<u8> {
    let m = &model.piece.model.model;
    let reach = (model.sphere.1 * 1e-3).max(1e-5);
    let mut world = Vec::with_capacity(m.vertices.len());
    let mut normals = Vec::with_capacity(m.vertices.len());
    for v in &m.vertices {
        let p = m.skin(v, &model.nodes);
        let mut tip = *v;
        tip.position = geometry::add(v.position, geometry::scale(v.normal, reach));
        let n = geometry::normalize(geometry::sub(m.skin(&tip, &model.nodes), p));
        world.push(p);
        normals.push(if n.iter().all(|c| c.is_finite()) { n } else { [0.0; 3] });
    }
    grey(&light_buffer(&m.indices, &world, &normals, camera, drawn))
}

/// The size a face of `size` is drawn at before filtering down, the size
/// held so the drawn one fits [`MAX_DRAWN`].
pub fn sizes(size: [u32; 2]) -> ([u32; 2], [u32; 2]) {
    let most = MAX_DRAWN / SUPERSAMPLE;
    let out = size.map(|s| s.clamp(1, most));
    (out, out.map(|s| s * SUPERSAMPLE))
}

/// `model` drawn as the face: framed on the head from `view`, `size`
/// pixels, on `gpu` when given (module docs), with light or not `lit`.
#[cfg(feature = "native")]
pub fn draw(
    model: &PoseModel,
    view: &FaceView,
    size: [u32; 2],
    lit: bool,
    gpu: Option<(&wgpu::Device, &wgpu::Queue)>,
    notes: &mut Vec<String>,
) -> (Vec<u8>, u32, u32, [u32; 2], bool, Framing) {
    let (_, drawn) = sizes(size);
    let (bounds, framing) = rest_frame(&model.piece);
    let camera = face_camera(bounds, view, drawn);
    let textured = gpu.and_then(|(device, queue)| {
        let mut portrait = preview::Portrait::new(device, queue, &model.piece, drawn);
        portrait.set_lit(lit);
        portrait.render(device, queue, &model.nodes, model.sphere, &camera, lights(&camera)[0].0, BACKGROUND);
        match crate::headless::read_texture(device, queue, portrait.texture()) {
            Ok(rgba) if rgba.len() == (drawn[0] * drawn[1] * 4) as usize => Some(rgba),
            Ok(_) => {
                notes.push("the textured picture read back at another size: drawn shaded".into());
                None
            }
            Err(e) => {
                notes.push(format!("the textured picture did not read back ({e:#}): drawn shaded"));
                None
            }
        }
    });
    if gpu.is_none() {
        notes.push("drawn grey on the CPU: no GPU given".into());
    }
    let on_gpu = textured.is_some();
    let big = textured.unwrap_or_else(|| shaded(model, &camera, drawn));
    let (rgba, w, h) = downsample(&big, drawn, SUPERSAMPLE);
    (rgba, w, h, drawn, on_gpu, framing)
}

/// The words of a JSON value's strings and numbers, for a reference
/// search over a tag's fields.
fn mentions(v: &Value, want: &dyn Fn(&Value) -> bool) -> bool {
    match v {
        Value::Array(a) => a.iter().any(|x| mentions(x, want)),
        Value::Object(o) => o.values().any(|x| mentions(x, want)),
        other => want(other),
    }
}

/// The `dialogue_variants` block anywhere in a tag's fields.
fn dialogue_variants(v: &Value) -> Option<&Value> {
    match v {
        Value::Object(o) => o
            .get("dialogue_variants")
            .or_else(|| o.values().find_map(dialogue_variants)),
        Value::Array(a) => a.iter().find_map(dialogue_variants),
        _ => None,
    }
}

/// `udlg +0xc`: the vocalisations block, 0x10 bytes an element, the sound
/// datum at `+0xc` (defs/udlg.txt).
const VOCALIZATIONS: u32 = 0xc;
const VOCALIZATION_SIZE: u32 = 0x10;
const VOCALIZATION_SOUND: u32 = 0xc;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The actors the face can show: every biped of the shown map, and
    /// every character whose `unit` is one of them, by path.
    pub fn lipsync_actors(&self) -> Vec<Actor> {
        let doc = self.shown_tags();
        let mut out: Vec<Actor> = doc
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"bipd")
            .map(|t| Actor {
                tag: t.id,
                name: t.name.clone(),
                character: None,
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        let bipeds: HashMap<String, (TagId, String)> = out
            .iter()
            .map(|a| (format!("bipd:{}", a.name), (a.tag, a.name.clone())))
            .collect();
        let mut characters: Vec<Actor> = doc
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"char")
            .filter_map(|t| {
                let fields = super::tag_api::read_tag(doc, t.id).ok()?;
                let unit = fields["fields"]["unit"].as_str()?;
                let (tag, name) = bipeds.get(unit)?.clone();
                Some(Actor {
                    tag,
                    name,
                    character: Some(t.name.clone()),
                })
            })
            .collect();
        characters.sort_by(|a, b| a.character.cmp(&b.character));
        out.extend(characters);
        out
    }

    /// The bipeds whose dialogue says `sound`: a `udlg` whose
    /// vocalisations name it, named by a biped's `dialogue_variants`.
    pub fn lipsync_dialogue_speakers(&self, sound: TagId) -> Vec<TagId> {
        let doc = self.shown_tags();
        let says = |u: TagId| -> bool {
            let Some(t) = doc.tag(u) else { return false };
            let Some((n, at)) = doc.pair(u, t.address + VOCALIZATIONS) else {
                return false;
            };
            (0..n.min(4096)).any(|i| {
                doc.read(u, at + i * VOCALIZATION_SIZE + VOCALIZATION_SOUND, 4)
                    .is_some_and(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == sound.0)
            })
        };
        let dialogue: Vec<(u32, String)> = doc
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"udlg" && says(t.id))
            .map(|t| (t.id.0, format!("udlg:{}", t.name)))
            .collect();
        if dialogue.is_empty() {
            return Vec::new();
        }
        doc.tags()
            .iter()
            .filter(|t| t.group.0 == *b"bipd")
            .filter(|t| {
                let Ok(fields) = super::tag_api::read_tag(doc, t.id) else {
                    return false;
                };
                // The element's reference to its dialogue is not named in
                // the layout (defs/unit.txt): any word or reference in it
                // that is one of the dialogue tags counts.
                dialogue_variants(&fields["fields"]).is_some_and(|block| {
                    mentions(block, &|v| match v {
                        Value::Number(n) => n.as_u64().is_some_and(|n| dialogue.iter().any(|(id, _)| u64::from(*id) == n)),
                        Value::String(s) => dialogue.iter().any(|(_, name)| name == s),
                        _ => false,
                    })
                })
            })
            .map(|t| t.id)
            .collect()
    }

    /// The actor the face shows for `sound`, and why: the one chosen for
    /// it, else one its dialogue names, else one its path names.
    pub fn lipsync_actor(&self, sound: TagId) -> Option<(TagId, ActorSource)> {
        self.lipsync_chosen_actor(sound)
            .map(|id| (id, ActorSource::Chosen))
            .or_else(|| self.lipsync_implied_actor(sound))
    }

    /// The actor chosen for `sound`, while it is a biped of the shown map.
    pub fn lipsync_chosen_actor(&self, sound: TagId) -> Option<TagId> {
        let doc = self.shown_tags();
        self.anim
            .face_actors
            .get(&sound)
            .copied()
            .filter(|&id| doc.tag(id).is_some_and(|t| t.group.0 == *b"bipd"))
    }

    /// The actor `sound` implies with none chosen: one its dialogue
    /// names, else one its path names.
    pub fn lipsync_implied_actor(&self, sound: TagId) -> Option<(TagId, ActorSource)> {
        let doc = self.shown_tags();
        if let Some(&id) = self.lipsync_dialogue_speakers(sound).first() {
            return Some((id, ActorSource::Dialogue));
        }
        let name = doc.tag(sound)?.name.clone();
        let actors = self.lipsync_actors();
        // `x05_0110_mir`: a code for who, whose folders are named in full.
        let code = || speaker_from_path(&crate::voice::dataset::character_of(&name)?.folders.join("\\"), &actors);
        speaker_from_path(&name, &actors).or_else(code).map(|i| (actors[i].tag, ActorSource::Path))
    }

    /// Choose the actor the face shows for `sound` (`None`: back to the
    /// one the sound implies). Refused for a tag that is not a biped of
    /// the shown map.
    pub fn lipsync_choose_actor(&mut self, sound: TagId, actor: Option<TagId>) -> Result<(), String> {
        match actor {
            None => {
                self.anim.face_actors.remove(&sound);
            }
            Some(id) => {
                let t = self
                    .shown_tags()
                    .tag(id)
                    .ok_or_else(|| format!("no tag {:#010x} in the shown map", id.0))?;
                if t.group.0 != *b"bipd" {
                    return Err(format!(
                        "{}:{} is not a biped",
                        tags::defs::fourcc_text(t.group),
                        t.name
                    ));
                }
                self.anim.face_actors.insert(sound, id);
            }
        }
        Ok(())
    }

    /// `actor`'s face at mouth weight `weight` (0 to 1), `overlay` in
    /// place of `talk` when given, from `view`, `size` pixels (module
    /// docs).
    #[cfg(feature = "native")]
    pub fn lipsync_face(
        &mut self,
        actor: TagId,
        weight: f32,
        overlay: Option<usize>,
        view: &FaceView,
        size: [u32; 2],
        gpu: Option<(&wgpu::Device, &wgpu::Queue)>,
    ) -> Result<FaceShot, AnimError> {
        let face = self.face_pose_with(actor, weight, overlay, true)?;
        let Some(model) = face.pose.model.clone() else {
            let why = face.pose.notes.join("; ");
            return Err(AnimError::Refused(format!(
                "{:#010x}: no model to draw{}",
                actor.0,
                if why.is_empty() { String::new() } else { format!(" ({why})") }
            )));
        };
        let mut notes = face.pose.notes.clone();
        let (rgba, width, height, drawn, gpu, framing) = draw(&model, view, size, self.lit(), gpu, &mut notes);
        Ok(FaceShot {
            rgba,
            width,
            height,
            drawn,
            gpu,
            framing,
            face,
            notes,
        })
    }
}

#[cfg(test)]
#[path = "lipsync_face_tests.rs"]
mod tests;
