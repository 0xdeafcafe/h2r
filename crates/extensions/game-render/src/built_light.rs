//! The light of built ground: the live terrain patches and the live
//! instances (docs/engine/sim-collision/terrain-patches.md, "Draw").
//!
//! ```text
//! a patch or an instance set, removed, or the sun moved 2 degrees
//!        │  the keys within REACH of the change            game thread, frame()
//!        ▼
//! Job { points, Scene, to_light } ──> "built-light" thread ──> bake()
//!        │  a vertex: sky share (16 rays), sun share (1 ray)
//!        │  against  other patches (the height grids), the instances'
//!        │           hulls, the level's drawn triangles
//!        ▼
//! bodies::ModelLight (4 bytes a vertex)    uploaded alone, no mesh again
//!        ▼
//! models.wgsl: (sky colours by the normal) x sky share
//!            + sun x n.l x sun share        (the live sun maps under Dynamic)
//! ```
//!
//! The sky's and the sun's colours are Lighting Dynamic's outdoor record
//! ([`sky`]), read each frame, so the time of day costs no bake until the
//! sun's direction has moved [`SUN_STEP_COS`]. An object over built ground
//! is lit from the same rays at its own point ([`BuiltGround`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use agent::hot::instances::Instance;
use agent::hot::patches::Light as Report;
use engine::render::level_light::{LevelObjectLight, ObjectLight};
use native_render::bodies::{BodyModel, ModelLight};
use native_render::level_world::sky_view::{self, Occluders};
use native_render::model_gpu::{self, BuiltLight, Lighting};
use native_render::sun_tiles_gpu::SunMesh;
mod solids;
use solids::Solids;
use sim_collision::patches::{self as grids, Grid, Set};

/// How far a caster shades, in world units: a ray looks this far for built
/// ground, and a change relights what lies within it.
pub const REACH: f32 = 64.0;
/// How far off its surface a point's rays start.
pub const LIFT: f32 = 0.05;
/// The least share of the sky a point keeps: a crevice is never black.
pub const SKY_FLOOR: f32 = 0.2;
/// The share of the sky a face turned straight down takes: none of the
/// hemisphere's directions is on its side.
pub const SKY_UNDER: f32 = 0.5;
/// The cosine the sun's direction moves before every share is baked again:
/// 2 degrees.
pub const SUN_STEP_COS: f32 = 0.999_39;
/// How far a light fixture (a light well, a lit column, a console) lights
/// the built faces turned towards it: a stores room, 19 by 11, from its
/// well and column alone.
pub const GLOW_REACH: f32 = 12.0;
/// The most the fixtures add to a face's ambient share. Above what open
/// sky adds over a covered face in Incursion ([`Balance::ambient`]), as
/// Incursion's rooms are lit by a well and a focal piece alone, with no
/// trim strips (encyclopedia, forerunner-lighting).
const GLOW: f32 = 0.5;
/// How far under its sphere an object looks for built ground to stand on.
pub const STAND: f32 = 2.0;
/// How far from the camera a model is kept as a caster of the sun's maps.
pub const CASTER_REACH: f32 = 128.0;
/// The sky and the sun with no cluster record to read (no world loaded):
/// a plain day.
const PLAIN: BuiltLight =
    BuiltLight { upper: [0.30, 0.33, 0.40], ground: [0.14, 0.13, 0.12], bounce: [0.0; 3], sun: [0.50, 0.48, 0.44], receive: false };

/// Incursion builds its rooms beyond the pad's lightmap and probe volume.
/// Approximate their indirect light from the same outdoor record that
/// drives the direct light, so the fill follows dusk and the moving sun.
#[derive(Clone, Copy)]
pub(crate) enum Balance {
    Level,
    Incursion,
}

impl Balance {
    pub(crate) fn for_map(running: Option<&str>) -> Self {
        if agent::hot::region::is_incursion(running) { Self::Incursion } else { Self::Level }
    }

    pub(crate) fn light(self, mut sky: BuiltLight) -> BuiltLight {
        if let Self::Incursion = self {
            // Keep the direct key below clipping on pale plates. Diffuse
            // some of its energy into the cool sky and floor hemispheres,
            // strongest from below where the walls see the courtyard.
            for i in 0..3 {
                sky.upper[i] += [0.07, 0.095, 0.12][i] * sky.sun[i];
                sky.ground[i] += [0.21, 0.28, 0.35][i] * sky.sun[i];
                sky.bounce[i] += [0.095, 0.075, 0.05][i] * sky.sun[i];
                sky.sun[i] *= [0.55, 0.53, 0.50][i];
            }
        }
        sky
    }

    /// Scattered light still reaches a covered surface. Leave the reported
    /// ray visibility and direct shadow intact, including under a roof.
    fn ambient(self, seen: f32) -> f32 {
        match self {
            Self::Level => seen,
            Self::Incursion => 0.61 + 0.39 * seen,
        }
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// One source per inset hull, just below the lower face. Adjacent strips
/// can share a draw, so its aggregate bounds are not a light position.
pub(crate) fn fixtures(instances: &[Instance]) -> impl Iterator<Item = [f32; 3]> + '_ {
    instances.iter().filter(|i| i.light == "quick").flat_map(|i| &i.hulls).filter_map(|h| {
        let mut points = h.faces.iter().filter(|f| f.material == "starter/forerunner_light").flat_map(|f| &f.ring);
        let mut lo = *points.next()?;
        let mut hi = lo;
        for p in points {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        Some([(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, lo[2] - 0.04])
    })
}

/// What a ray is traced against: every patch (solid or not), every
/// instance's hulls and the level's drawn triangles where it has any.
pub struct Scene {
    patches: Set,
    solids: Solids,
    level: Option<Arc<Occluders>>,
    balance: Balance,
    fixtures: Vec<[f32; 3]>,
}

impl Scene {
    pub fn new(grids: &[Arc<Grid>], instances: &[Instance], level: Option<Arc<Occluders>>) -> Self {
        let solids = Solids::new(instances);
        Self { patches: Set::new().with(grids), solids, level, balance: Balance::Level, fixtures: fixtures(instances).collect() }
    }

    /// Whether anything is built.
    pub fn built(&self) -> bool {
        !self.patches.is_empty() || !self.solids.is_empty()
    }

    /// Whether anything stands along unit `dir` from `from`: built ground
    /// within [`REACH`], the level at any distance.
    pub fn blocked(&self, from: [f32; 3], dir: [f32; 3]) -> bool {
        self.built_blocks(from, dir.map(|d| d * REACH))
            || self.level.as_ref().is_some_and(|l| l.blocked(from, dir))
    }

    fn built_blocks(&self, from: [f32; 3], delta: [f32; 3]) -> bool {
        grids::segment(&self.patches, from, delta, 1.0).is_some()
            || self.solids.blocks(from, delta)
    }

    /// The share of the sun (towards `to_light`) the point `at` with unit
    /// normal `normal` sees: 0 where it faces away or something stands
    /// between, else 1.
    pub fn sun(&self, at: [f32; 3], normal: [f32; 3], to_light: [f32; 3]) -> f32 {
        if dot(normal, to_light) <= 0.0 {
            return 0.0;
        }
        let from = std::array::from_fn(|k| at[k] + normal[k] * LIFT);
        if self.blocked(from, to_light) { 0.0 } else { 1.0 }
    }

    /// The share of the open sky the point sees, among every `step`th of
    /// the hemisphere's directions that is on its side: at least
    /// [`SKY_FLOOR`], and [`SKY_UNDER`] for a face none is on the side of.
    pub fn sky(&self, at: [f32; 3], normal: [f32; 3], step: usize) -> f32 {
        let from = std::array::from_fn(|k| at[k] + normal[k] * LIFT);
        let (mut open, mut all) = (0u32, 0u32);
        for d in directions().iter().step_by(step.max(1)) {
            if dot(*d, normal) <= 0.05 {
                continue;
            }
            all += 1;
            if !self.blocked(from, *d) {
                open += 1;
            }
        }
        if all == 0 {
            return SKY_UNDER;
        }
        (open as f32 / all as f32).max(SKY_FLOOR)
    }

    /// The light Incursion's lamp strips ([`fixtures`]) add to each of
    /// `points` (position, unit normal) on top of its ambient share: a face
    /// turned towards an unblocked fixture within [`GLOW_REACH`] takes up
    /// to the share open sky would give it, so a roofed room near its
    /// lamps reads as lit and one without them stays dim. It is baked with
    /// the shares, once per change of the built set, never per frame.
    pub fn glow(&self, points: &[([f32; 3], [f32; 3])]) -> Vec<f32> {
        let mut glow = vec![0.0; points.len()];
        if !matches!(self.balance, Balance::Incursion) || self.fixtures.is_empty() || points.is_empty() {
            return glow;
        }
        // Only the fixtures within reach of the points' box are candidates.
        let (mut lo, mut hi) = (points[0].0, points[0].0);
        for (p, _) in points {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let near: Vec<[f32; 3]> = self
            .fixtures
            .iter()
            .copied()
            .filter(|f| (0..3).all(|k| f[k] > lo[k] - GLOW_REACH && f[k] < hi[k] + GLOW_REACH))
            .collect();
        if near.is_empty() {
            return glow;
        }
        let reach2 = GLOW_REACH * GLOW_REACH;
        for (g, &(at, normal)) in glow.iter_mut().zip(points) {
            let from: [f32; 3] = std::array::from_fn(|k| at[k] + normal[k] * LIFT);
            let mut sum = 0.0;
            for &f in &near {
                let d = sub(f, from);
                let d2 = dot(d, d);
                let facing = dot(d, normal);
                if d2 >= reach2 || facing <= 0.0 || self.solids.blocks(from, d) {
                    continue;
                }
                sum += facing / d2.sqrt() * (1.0 - d2 / reach2).powi(2);
            }
            *g = GLOW * sum.min(1.0);
        }
        glow
    }

    /// Whether the nearest ground under `centre` (an object's sphere of
    /// `radius`) within [`STAND`] of the sphere is built, not the level's.
    pub fn stands_on_built(&self, centre: [f32; 3], radius: f32) -> bool {
        let depth = radius.max(0.0) + STAND;
        let delta = [0.0, 0.0, -depth];
        let patch = grids::segment(&self.patches, centre, delta, 1.0).map(|h| h.fraction);
        let solid = self.solids.nearest(centre, delta);
        let Some(built) = [patch, solid].into_iter().flatten().reduce(f32::min) else { return false };
        let level = self.level.as_ref().and_then(|l| l.nearest(centre, [0.0, 0.0, -1.0])).map(|h| h.distance);
        level.is_none_or(|d| d >= built * depth)
    }
}

fn directions() -> &'static [[f32; 3]; sky_view::DIRECTIONS] {
    static DIRS: OnceLock<[[f32; 3]; sky_view::DIRECTIONS]> = OnceLock::new();
    DIRS.get_or_init(sky_view::directions)
}

/// A bake's shares: the stream a vertex, and their means.
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    pub light: Vec<[u8; 4]>,
    pub sky_seen: f32,
    pub sun_seen: f32,
}

/// The sky and sun shares of `points` (position, unit normal) in `scene`
/// under the sun towards `to_light`. Points that are a `lattice` by
/// `lattice` grid in row order (a patch's samples) take the sky at every
/// other sample both ways and the mean of their neighbours between, the sun
/// at every one. Any additional rim vertices use their own positions and normals.
pub fn bake(scene: &Scene, points: &[([f32; 3], [f32; 3])], lattice: Option<usize>, to_light: [f32; 3]) -> Baked {
    let n = points.len();
    let mut sky = vec![1.0f32; n];
    let tail = match lattice.filter(|s| *s >= 3 && s % 2 == 1 && s * s <= n) {
        Some(side) => {
            for r in (0..side).step_by(2) {
                for c in (0..side).step_by(2) {
                    let i = r * side + c;
                    sky[i] = scene.sky(points[i].0, points[i].1, 1);
                }
                for c in (1..side).step_by(2) {
                    let i = r * side + c;
                    sky[i] = 0.5 * (sky[i - 1] + sky[i + 1]);
                }
            }
            for r in (1..side).step_by(2) {
                for c in 0..side {
                    let i = r * side + c;
                    sky[i] = 0.5 * (sky[i - side] + sky[i + side]);
                }
            }
            side * side
        }
        None => 0,
    };
    for (sample, &(at, normal)) in sky[tail..].iter_mut().zip(&points[tail..]) {
        *sample = scene.sky(at, normal, 1);
    }
    let sun: Vec<f32> = points.iter().map(|(at, normal)| scene.sun(*at, *normal, to_light)).collect();
    let glow = scene.glow(points);
    let mean = |v: &[f32]| if v.is_empty() { 0.0 } else { v.iter().sum::<f32>() / v.len() as f32 };
    Baked {
        light: sky
            .iter()
            .zip(&sun)
            .zip(&glow)
            .map(|((k, s), g)| model_gpu::vertex_light(scene.balance.ambient(*k) + g, *s))
            .collect(),
        sky_seen: mean(&sky),
        sun_seen: mean(&sun),
    }
}

/// What is lit as one: a patch, or the instances of one light model.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Patch(String),
    Group(&'static str),
}

/// Draw-only coastal triangles in the patch model's coordinates.
#[derive(Clone)]
pub(crate) struct Skirt {
    pub mesh: Arc<Occluders>,
    pub drop: f32,
}

/// One thing to light this frame: its model (world space, one body at the
/// origin) and its box.
pub struct Item {
    pub key: Key,
    pub model: Arc<BodyModel>,
    /// Side of the regular grid at the start of a patch's vertices.
    pub lattice: Option<usize>,
    pub(crate) skirt: Option<Skirt>,
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

/// Ambient illumination is independent of the direction of the sun.
/// Preserve the packed byte as well as the unquantized mean in reports.
#[derive(Clone)]
struct SkyShares {
    light: Arc<Vec<[u8; 4]>>,
    seen: f32,
}

impl SkyShares {
    fn under(&self, scene: &Scene, points: &[([f32; 3], [f32; 3])], sun: [f32; 3]) -> Baked {
        assert_eq!(self.light.len(), points.len());
        let mut total = 0.0;
        let light = points.iter().zip(self.light.iter()).map(|(&(at, normal), previous)| {
            let direct = scene.sun(at, normal, sun);
            total += direct;
            let mut value = model_gpu::vertex_light(0., direct);
            value[0] = previous[0];
            value
        }).collect();
        let sun_seen = total / points.len().max(1) as f32;
        Baked { light, sky_seen: self.seen, sun_seen }
    }
}

struct Job {
    sky: Option<SkyShares>,
    key: Key,
    generation: u64,
    scene: Arc<Scene>,
    points: Vec<([f32; 3], [f32; 3])>,
    lattice: Option<usize>,
    to_light: [f32; 3],
}

struct Done {
    key: Key,
    generation: u64,
    baked: Baked,
    to_light: [f32; 3],
    ms: f32,
}

/// The newest job's generation a key: the worker skips an older one.
static NEWEST: Mutex<Option<HashMap<Key, u64>>> = Mutex::new(None);
static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

fn newest(key: &Key) -> Option<u64> {
    NEWEST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(key).copied())
}

/// Hands `job` to the baking thread, started at the first job.
fn send(job: Job) {
    static WORK: OnceLock<Option<Mutex<mpsc::Sender<Job>>>> = OnceLock::new();
    let work = WORK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("built-light".into())
            .spawn(move || {
                for job in rx {
                    if newest(&job.key) != Some(job.generation) {
                        continue;
                    }
                    let start = timeline::host_clock::Instant::now();
                    let baked = match job.sky {
                        Some(sky) => sky.under(&job.scene, &job.points, job.to_light),
                        None => bake(&job.scene, &job.points, job.lattice, job.to_light),
                    };
                    let ms = start.elapsed().as_secs_f32() * 1000.0;
                    DONE.lock().unwrap_or_else(|e| e.into_inner()).push(Done {
                        key: job.key,
                        generation: job.generation,
                        baked,
                        to_light: job.to_light,
                        ms,
                    });
                }
            })
            .inspect_err(|e| logging::warn!(target: "built_light", "no baking thread: {e}"))
            .ok()
            .map(|_| Mutex::new(tx))
    });
    if let Some(tx) = work {
        NEWEST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(job.key.clone(), job.generation);
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(job);
    }
}

/// A key's last bake.
struct Lit {
    light: Arc<Vec<[u8; 4]>>,
    rev: u64,
    sun: [f32; 3],
    sky_seen: f32,
    sun_seen: f32,
    ms: f32,
    relit: usize,
}

struct Entry {
    /// The newest job's generation and how many keys its change relit.
    asked: (u64, usize),
    lit: Option<Lit>,
    /// A geometry edit can leave the old light on screen while the
    /// replacement is pending. Never propagate that stale ambient term.
    sky_valid: bool,
    model: Arc<BodyModel>,
}

// Vertices are grouped by material. Changing one face can move a sample
// without changing the number of vertices. Compare only after a rebuild.
fn same_samples(a: &Arc<BodyModel>, b: &Arc<BodyModel>) -> bool {
    if Arc::ptr_eq(a, b) {
        return true;
    }
    let (a, b) = (&a.model.vertices, &b.model.vertices);
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.position == b.position && a.normal == b.normal)
}

#[derive(Default)]
struct State {
    map: Option<String>,
    entries: HashMap<Key, Entry>,
    /// Map epoch, terrain mesh revision and live instance revision.
    revision: Option<(u64, u64, u64)>,
    /// The patches' grids and the instances the scene was made of.
    grids: HashMap<String, Arc<Grid>>,
    instances: Vec<Instance>,
    level: Option<Arc<Occluders>>,
    /// The sun the last full bake was asked for.
    sun: Option<[f32; 3]>,
    scene: Option<Arc<Scene>>,
    generation: u64,
    /// The open light of a model with no bake yet, by vertex count.
    open: HashMap<usize, Arc<Vec<[u8; 4]>>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static LEVEL: Mutex<Option<Arc<Occluders>>> = Mutex::new(None);
/// Object lighting and the current draw's additional sky occluders.
/// A reveal or a change to the sand paint can move or retire a skirt
/// without invalidating the lighting scene.
#[derive(Default)]
struct Current {
    light: Option<(Arc<Scene>, [f32; 3])>,
    skirts: Vec<Skirt>,
}

impl Current {
    fn publish(&mut self, light: Option<(Arc<Scene>, [f32; 3])>, items: &[Item]) {
        self.light = light;
        self.skirts.clear();
        self.skirts.extend(items.iter().filter_map(|item| item.skirt.clone()));
    }

    fn sky_blocked(&self, [x, y, z]: [f32; 3], sun: [f32; 3]) -> bool {
        self.light.as_ref().is_some_and(|(scene, _)| {
            scene.built_blocks([x, y, z], sun.map(|d| d * SKY_REACH))
        }) || self.skirts.iter().any(|skirt| {
            // Undo the body's reveal translation before testing its mesh.
            skirt.mesh.blocked([x, y, z + skirt.drop], sun)
        })
    }
}

static CURRENT: Mutex<Current> = Mutex::new(Current { light: None, skirts: Vec::new() });
static ANY_BUILT: AtomicBool = AtomicBool::new(false);

/// Incursion fits the whole play space at planning time. Other levels
/// can have a mix of ordinary records and isolated patches.
pub(crate) fn fitted_scene() -> bool {
    ANY_BUILT.load(Ordering::Acquire)
        && CURRENT.lock().unwrap_or_else(|e| e.into_inner()).light.as_ref()
            .is_some_and(|(scene, _)| matches!(scene.balance, Balance::Incursion))
}

/// One ray per view through the current geometry, independent of pending
/// bakes. The diagonal of the full Incursion volume fits inside 1536 units.
/// The flare must see distant ridges even outside the local shadow radius.
const SKY_REACH: f32 = 1536.;

pub(crate) fn sky_blocked(eye: [f32; 3], sun: [f32; 3]) -> bool {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).sky_blocked(eye, sun)
}

/// The level's drawn triangles, from its load (`native_world_glue`): `None`
/// for a level with none.
pub fn set_level(level: Option<Occluders>) {
    *LEVEL.lock().unwrap_or_else(|e| e.into_inner()) = level.map(Arc::new);
}

/// Incursion can cull its entire static BSP (the pad). A walk clears its
/// light notes before the world pass that would restore them. Resolve the
/// casting light from the map's persistent tag and clock even on that walk.
fn direction(
    balance: Balance,
    dynamic: bool,
    walk: impl FnOnce() -> Option<[f32; 3]>,
    map_light: impl FnOnce() -> [f32; 3],
) -> [f32; 3] {
    if dynamic && matches!(balance, Balance::Incursion) {
        map_light()
    } else {
        walk().unwrap_or(Lighting::DEFAULT.direction)
    }
}

/// Snapshot once for the patch and instance draws and their shadow rays.
pub(crate) fn to_light(balance: Balance) -> [f32; 3] {
    use native_render::{glamour, sky_visibility, sun_live, sun_world};
    let dynamic = sun_world::receive_enabled();
    direction(
        balance,
        dynamic,
        || dynamic.then(sun_live::noted_light).flatten().map(|l| l.to_light).or_else(glamour::sun),
        || {
            // Same source and pre-tag direction as GpuWorld::sky_frame.
            let tag = sun_live::noted_tag().unwrap_or(sky_visibility::STAND_IN_SUN);
            sun_live::light(tag).to_light
        },
    )
}

/// The sky and the sun built ground draws with this frame: Lighting
/// Dynamic's outdoor record of the loaded world
/// (`native_render::cluster_light::ClusterSet::outdoor`, followed through
/// the day under Dynamic and the authored day's otherwise), reading the
/// live sun's block and maps while Dynamic draws its cascades.
pub fn sky() -> BuiltLight {
    let receive = native_render::sun_world::receive_enabled() && native_render::sun_world::cascades_live();
    match crate::render_cluster_glue::active() {
        Some((_, _, set)) => {
            let set = set.lock().unwrap_or_else(|e| e.into_inner());
            let o = set.outdoor();
            BuiltLight { upper: o.upper(), ground: o.ground(), bounce: o.bounce(), sun: o.sun(), receive }
        }
        None => PLAIN,
    }
}

fn box_near(a: ([f32; 3], [f32; 3]), b: ([f32; 3], [f32; 3])) -> bool {
    (0..2).all(|k| a.0[k] - REACH < b.1[k] && a.1[k] + REACH > b.0[k])
}

fn instance_box(i: &Instance) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in i.hulls.iter().flat_map(|h| h.faces.iter()).flat_map(|f| f.ring.iter()) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// Geometry and fully glazed hulls determine which rays a piece blocks.
/// Paint and lamp colour have no effect on a visibility ray.
fn same_caster(a: &Instance, b: &Instance) -> bool {
    a.hulls.len() == b.hulls.len() && a.hulls.iter().zip(&b.hulls).all(|(a, b)| {
        a.faces.len() == b.faces.len()
            && solids::opaque(a) == solids::opaque(b)
            && a.faces.iter().zip(&b.faces).all(|(a, b)| a.ring == b.ring)
    })
}

/// The old and new boxes of changed shadow casters, including arrivals and removals.
pub fn changed(
    old_grids: &HashMap<String, Arc<Grid>>,
    new_grids: &HashMap<String, Arc<Grid>>,
    old: &[Instance],
    new: &[Instance],
) -> Vec<([f32; 3], [f32; 3])> {
    let mut out = Vec::new();
    for (id, g) in new_grids {
        match old_grids.get(id) {
            Some(was) if was == g => {}
            Some(was) => out.extend([was.bounds(), g.bounds()]),
            None => out.push(g.bounds()),
        }
    }
    out.extend(old_grids.iter().filter(|(id, _)| !new_grids.contains_key(*id)).map(|(_, g)| g.bounds()));
    for i in new {
        match old.iter().find(|o| o.id == i.id) {
            Some(was) if same_caster(was, i) => {}
            Some(was) => out.extend([instance_box(was), instance_box(i)]),
            None => out.push(instance_box(i)),
        }
    }
    out.extend(old.iter().filter(|o| !new.iter().any(|i| i.id == o.id)).map(instance_box));
    out
}

/// The light a vertex of each of `items`' models, in their order
/// (`ModelLight::model` is the item's index: the caller puts the model's
/// index in its own group there), and whether a report changed. Once a
/// frame, on the game thread: takes the
/// finished bakes, and asks for the bake of every item a change reaches
/// (a patch or an instance set or removed within [`REACH`], the level's
/// triangles, the map, or the sun moved [`SUN_STEP_COS`]). An item with no
/// bake that fits its vertices draws open to the whole sky and sun.
pub fn frame(
    running: Option<&str>, revision: (u64, u64, u64),
    grids: &HashMap<String, Arc<Grid>>, instances: &[Instance], items: &[Item], sun: [f32; 3],
) -> (Vec<ModelLight>, bool) {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| engine::render::level_light::register(Box::new(BuiltGround)));
    let mut held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = held.get_or_insert_with(State::default);
    let mut reported = false;
    if state.map.as_deref() != running {
        *state = State { map: running.map(str::to_owned), generation: state.generation, ..State::default() };
        reported = true;
    }
    let finished = std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()));
    for done in finished {
        let Some(entry) = state.entries.get_mut(&done.key) else { continue };
        if entry.asked.0 != done.generation {
            continue;
        }
        entry.sky_valid = true;
        entry.lit = Some(Lit {
            light: Arc::new(done.baked.light),
            rev: done.generation,
            sun: done.to_light,
            sky_seen: done.baked.sky_seen,
            sun_seen: done.baked.sun_seen,
            ms: done.ms,
            relit: entry.asked.1,
        });
        reported = true;
    }
    let level = LEVEL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let same_level = match (&state.level, &level) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    let new_scene = !same_level || state.scene.is_none();
    let all = new_scene || state.sun.is_none_or(|was| dot(was, sun) < SUN_STEP_COS);
    let edited = state.revision != Some(revision);
    let mut boxes = Vec::new();
    let mut fixtures_changed = false;
    if edited {
        boxes = changed(&state.grids, grids, &state.instances, instances);
        fixtures_changed = fixtures(&state.instances).ne(fixtures(instances));
        state.grids.clone_from(grids);
        instances.clone_into(&mut state.instances);
        state.revision = Some(revision);
        reported = true;
    }
    if new_scene || !boxes.is_empty() || fixtures_changed {
        state.level = level.clone();
        let all_grids: Vec<Arc<Grid>> = grids.values().cloned().collect();
        let scene = Arc::new(Scene { balance: Balance::for_map(running), ..Scene::new(&all_grids, instances, level) });
        ANY_BUILT.store(scene.built(), Ordering::Release);
        state.scene = Some(scene);
    }
    if all {
        state.sun = Some(sun);
    }
    let baked_for = state.sun.unwrap_or(sun);
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).publish(state.scene.clone().map(|s| (s, baked_for)), items);
    state.entries.retain(|key, _| items.iter().any(|i| i.key == *key));
    let dirty: Vec<&Item> = items
        .iter()
        .filter(|i| {
            let Some(entry) = state.entries.get_mut(&i.key) else { return true };
            if new_scene || boxes.iter().any(|b| box_near(*b, (i.lo, i.hi))) || !same_samples(&entry.model, &i.model) {
                entry.sky_valid = false;
                return true;
            }
            // Remember a repaint so the following frames take the pointer fast path.
            if !Arc::ptr_eq(&entry.model, &i.model) {
                entry.model = Arc::clone(&i.model);
            }
            all
        })
        .collect();
    if let Some(scene) = state.scene.clone() {
        for item in &dirty {
            state.generation += 1;
            let generation = state.generation + 1;
            let old = state.entries.remove(&item.key);
            let sky_valid = old.as_ref().is_some_and(|e| e.sky_valid);
            let lit = old.and_then(|e| e.lit);
            let sky = lit.as_ref().filter(|_| sky_valid).map(|l| SkyShares {
                light: Arc::clone(&l.light), seen: l.sky_seen,
            });
            state.entries.insert(item.key.clone(), Entry {
                asked: (generation, dirty.len()), lit, sky_valid, model: Arc::clone(&item.model),
            });
            send(Job {
                sky,
                key: item.key.clone(),
                generation,
                scene: Arc::clone(&scene),
                points: item.model.model.vertices.iter().map(|v| (v.position, v.normal)).collect(),
                lattice: item.lattice,
                to_light: baked_for,
            });
            reported = true;
        }
    }
    let lights = items
        .iter()
        .enumerate()
        .map(|(model, item)| {
            let n = item.model.model.vertices.len();
            match state.entries.get(&item.key).and_then(|e| e.lit.as_ref()).filter(|l| l.light.len() == n) {
                Some(lit) => ModelLight { model, rev: lit.rev, light: Arc::clone(&lit.light) },
                None => {
                    let open = state.open.entry(n).or_insert_with(|| Arc::new(vec![model_gpu::vertex_light(1.0, 1.0); n]));
                    ModelLight { model, rev: 1, light: Arc::clone(open) }
                }
            }
        })
        .collect();
    (lights, reported)
}

/// What `world.patches` and `world.instances` say of `key` under `sky`:
/// `None` for a key no frame has lit.
pub fn report(key: &Key, sky: &BuiltLight) -> Option<Report> {
    let held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = held.as_ref()?;
    let entry = state.entries.get(key)?;
    let vertices = entry.model.model.vertices.len();
    let lit = entry.lit.as_ref().filter(|l| l.light.len() == vertices);
    Some(Report {
        source: if lit.is_some() { "rebake" } else { "pending" },
        sun: lit.map(|l| l.sun).or(state.sun)?,
        sun_colour: sky.sun,
        sky: sky.upper,
        vertices,
        sky_seen: lit.map_or(1.0, |l| l.sky_seen),
        sun_seen: lit.map_or(1.0, |l| l.sun_seen),
        ms: lit.map_or(0.0, |l| l.ms),
        relit: lit.map_or(entry.asked.1, |l| l.relit),
        live: sky.receive,
    })
}

/// The light of an object at `centre` in `scene` under `sky` and the sun
/// towards `to_light`: the sky it sees as its ambient and a light from
/// above, the sun where nothing stands between as its primary. The
/// colours are the record's (the page's units); the directions the way the
/// light travels.
pub fn object_light(scene: &Scene, sky: &BuiltLight, centre: [f32; 3], to_light: [f32; 3]) -> ObjectLight {
    let sky = scene.balance.light(*sky);
    // At a vertical surface the generated ground shader sees half of
    // each hemisphere, including the bounce off the floor. Fit the same
    // horizon and retain the upward colour where the fill can reach it.
    let mut lower = sky.ground;
    if matches!(scene.balance, Balance::Incursion) {
        lower = std::array::from_fn(|k| lower[k] + sky.bounce[k]);
    }
    let seen = scene.balance.ambient(scene.sky(centre, [0.0, 0.0, 1.0], 3));
    let sun = if scene.blocked(centre, to_light) { 0.0 } else { 1.0 };
    let mut spill = 0.0;
    if matches!(scene.balance, Balance::Incursion) {
        for &p in &scene.fixtures {
            let d = sub(p, centre);
            let d2 = dot(d, d);
            if d[2] > 0. && d2 < 49. && !scene.solids.blocks(centre, d) {
                let t = ((d[2] / d2.sqrt() - 0.22) / 0.63).clamp(0., 1.);
                spill += t * t * (3. - 2. * t) * (1. - d2 / 49.).powi(2);
            }
        }
    }
    ObjectLight {
        ambient: std::array::from_fn(|k| 0.5 * (sky.upper[k] + lower[k]) * seen + [0.115, 0.1925, 0.245][k] * spill),
        primary: sky.sun.map(|c| c * sun),
        primary_direction: to_light.map(|d| -d),
        secondary: std::array::from_fn(|k| 0.5 * (sky.upper[k] - lower[k]).max(0.0) * seen),
        secondary_direction: [0.0, 0.0, -1.0],
    }
}

/// Lights an object that stands on built ground from the rays the ground
/// itself is lit by, at the object's own point
/// (`engine::render::level_light`). Any other object is the level's: its
/// record keeps the lightmap's sample.
struct BuiltGround;

impl LevelObjectLight for BuiltGround {
    fn name(&self) -> &'static str {
        "built_ground"
    }

    /// It lights no level whole: only the objects over what is built.
    fn claims(&self) -> bool {
        false
    }

    fn light(&self, centre: [f32; 3], radius: f32) -> Option<ObjectLight> {
        if !ANY_BUILT.load(Ordering::Acquire) {
            return None;
        }
        let (scene, sun) = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).light.clone()?;
        scene.stands_on_built(centre, radius).then(|| object_light(&scene, &sky(), centre, sun))
    }
}

/// The published instance groups' models within [`CASTER_REACH`] of
/// `camera` as casters of the live sun's moving map, so built ground
/// shadows the level and what stands on it under Lighting Dynamic. A
/// model's mesh is made once and kept while it is published and in reach.
pub fn casters(device: &wgpu::Device, camera: [f32; 3]) -> Vec<SunMesh> {
    static HELD: Mutex<Option<(wgpu::Device, Vec<(Arc<BodyModel>, SunMesh)>)>> = Mutex::new(None);
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = match held.take() {
        Some((d, kept)) if d == *device => kept,
        _ => Vec::new(),
    };
    let mut now = Vec::new();
    for group in native_render::bodies::published_instances() {
        for body in &group.set.bodies {
            let Some(model) = group.set.models.get(body.model) else { continue };
            let (centre, radius) = body.sphere;
            let far = (0..3).map(|k| (centre[k] - camera[k]).powi(2)).sum::<f32>().sqrt() - radius;
            // A body moved off its model's place (a patch being revealed)
            // casts nothing yet.
            if far > CASTER_REACH || body.position != [0.0; 3] {
                continue;
            }
            let mesh = match kept.iter().position(|(m, _)| Arc::ptr_eq(m, model)) {
                Some(i) => kept.swap_remove(i).1,
                None => {
                    let positions: Vec<[f32; 3]> = model.model.vertices.iter().map(|v| v.position).collect();
                    let normals: Vec<[f32; 3]> = model.model.vertices.iter().map(|v| v.normal).collect();
                    let indices = crate::instance_draw::caster_indices(model, group.glazing);
                    if indices.is_empty() { continue; }
                    let Ok(mesh) = SunMesh::new(device, &positions, &normals, &indices) else { continue };
                    mesh.with_sphere(body.sphere)
                }
            };
            now.push((Arc::clone(model), mesh));
        }
    }
    let out: Vec<SunMesh> = now.iter().map(|(_, m)| m.clone()).collect();
    *held = Some((device.clone(), now));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::hot::instances::{Face, Hull as Piece};
    use sim_collision::patches::{SAMPLES, SIZE};

    fn grid(at: [i32; 2], height: impl Fn(usize, usize) -> u16) -> Arc<Grid> {
        let heights = (0..SAMPLES * SAMPLES).map(|i| height(i % SAMPLES, i / SAMPLES)).collect();
        Arc::new(Grid::new(at, 0, heights, [0; 64]).unwrap())
    }

    /// A box from `lo` to `hi`, its faces counter-clockwise from outside.
    pub(super) fn cube(id: &str, lo: [f32; 3], hi: [f32; 3]) -> Instance {
        let p = |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
        let q = |a, b, c, d| Face { ring: vec![a, b, c, d], material: "dev".into() };
        Instance {
            id: id.into(),
            light: "quick".into(),
            hulls: vec![Piece {
                faces: vec![
                    q(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)),
                    q(p(0, 1, 0), p(1, 1, 0), p(1, 0, 0), p(0, 0, 0)),
                    q(p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)),
                    q(p(0, 1, 0), p(0, 0, 0), p(0, 0, 1), p(0, 1, 1)),
                    q(p(1, 1, 0), p(0, 1, 0), p(0, 1, 1), p(1, 1, 1)),
                    q(p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)),
                ],
                planes: Vec::new(),
            }],
        }
    }

    fn lattice(g: &Grid) -> Vec<([f32; 3], [f32; 3])> {
        (0..SAMPLES * SAMPLES).map(|i| (g.corner(i % SAMPLES, i / SAMPLES), [0.0, 0.0, 1.0])).collect()
    }

    const UP: [f32; 3] = [0.0, 0.0, 1.0];

    #[test]
    fn a_lamp_strip_lights_the_faces_turned_to_it_in_reach_and_unblocked() {
        let mut lamp = cube("lamp", [-0.5, -0.1, 3.9], [0.5, 0.1, 4.]);
        for face in &mut lamp.hulls[0].faces {
            face.material = "starter/forerunner_light".into();
        }
        let floor = ([0., 0., 0.], UP);
        let wall = ([2., 0., 2.], [-1., 0., 0.]);
        let away = ([2., 0., 2.], [1., 0., 0.]);
        let far = ([0., 0., -GLOW_REACH], UP);
        let points = [floor, wall, away, far];
        let scene = |items: &[Instance], balance| Scene { balance, ..Scene::new(&[], items, None) };
        let lit = scene(std::slice::from_ref(&lamp), Balance::Incursion).glow(&points);
        assert!(lit[0] > 0.2 && lit[0] <= GLOW, "{lit:?}");
        assert!(lit[1] > 0.0 && lit[1] < lit[0], "{lit:?}");
        assert_eq!(lit[2..], [0.0, 0.0]);
        // A slab between the floor and the lamp shades it; the same set
        // bakes the same glow every time, and only on Incursion.
        let slab = cube("slab", [-1., -1., 2.], [1., 1., 2.2]);
        let shaded = scene(&[lamp.clone(), slab], Balance::Incursion).glow(&points);
        assert_eq!(shaded[0], 0.0);
        assert_eq!(lit, scene(std::slice::from_ref(&lamp), Balance::Incursion).glow(&points));
        assert!(scene(std::slice::from_ref(&lamp), Balance::Level).glow(&points).iter().all(|g| *g == 0.0));
        // The bake carries it into the ambient share, capped at full.
        let sky = Scene { balance: Balance::Incursion, ..Scene::new(&[], std::slice::from_ref(&lamp), None) };
        let baked = bake(&sky, &[floor], None, UP);
        let dark = bake(&scene(&[], Balance::Incursion), &[floor], None, UP);
        assert!(baked.light[0][0] >= dark.light[0][0]);
    }

    #[test]
    fn flare_ray_distinguishes_a_roof_an_open_view_and_a_glazed_aperture() {
        let mut roof = cube("roof", [-2., -2., 3.], [2., 2., 3.25]);
        let sky = UP.map(|d| d * SKY_REACH);
        let inside = [0., 0., 1.];
        let scene = Scene::new(&[], std::slice::from_ref(&roof), None);
        assert!(scene.built_blocks(inside, sky));
        assert!(!scene.built_blocks([3., 0., 1.], sky));
        for face in &mut roof.hulls[0].faces {
            face.material = "starter/forerunner_glass".into();
        }
        roof.hulls.extend(cube("frame", [1., -2., 2.9], [1.5, 2., 3.3]).hulls);
        let scene = Scene::new(&[], &[roof], None);
        assert!(!scene.built_blocks(inside, sky));
        assert!(scene.built_blocks([1.25, 0., 1.], sky));
    }

    #[test]
    fn distant_ridges_hide_the_flare_beyond_the_bake_radius() {
        let ridge = grid([3, 0], |c, _| if (30..=34).contains(&c) { 24 * 512 } else { 0 });
        let scene = Scene::new(&[ridge], &[], None);
        let eye = [0., 16., 1.];
        let low = [0.995, 0., 0.1];
        assert!(!scene.blocked(eye, low));
        assert!(scene.built_blocks(eye, low.map(|d| d * SKY_REACH)));
        assert!(!scene.built_blocks(eye, [0.8 * SKY_REACH, 0., 0.6 * SKY_REACH]));
    }

    #[test]
    fn shore_flare_follows_the_drawn_rim_reveal_and_retirement() {
        use agent::hot::patches::Patch;
        use agent_proto::hot::BEACH_SAND;
        use crate::terrain_draw::Meshes;
        use sim_collision::patches::CELLS;

        for (row, sign) in [(-3, -1.), (2, 1.)] {
            // The camera at x=728 looks up at 45 degrees. At the exposed
            // rim the two rays pass at 78 and 36, either side of z=62.9004.
            let ground = grid([22, row], |_, r| {
                let height = if row < 0 { CELLS - r } else { r };
                (32_205 * height / CELLS) as u16
            });
            let mut p = Patch {
                id: format!("live.2.ground.22.{row}"),
                grid: Arc::clone(&ground),
                materials: vec!["grass".into(), "stone".into(), "cliff".into(), BEACH_SAND.into()],
                weights: Some(Arc::new([0, 0, 0, 255].repeat(CELLS * CELLS))),
                solid: true,
                reveal: 1.,
            };
            let d = std::f32::consts::FRAC_1_SQRT_2;
            let sun = [0., -sign * d, d];
            let eye = |z| [728., sign * 120., z];
            let scene = Arc::new(Scene::new(&[ground], &[], None));
            let mut current = Current::default();
            let mut meshes = Meshes::default();
            let mut publish = |current: &mut Current, rev, patches: &[Patch]| {
                meshes.refresh(rev, 0, patches, &|_| None);
                let (_, items) = meshes.group(rev, patches, sun, 0);
                current.publish(Some((Arc::clone(&scene), sun)), &items);
            };
            publish(&mut current, 1, std::slice::from_ref(&p));
            assert!(!scene.built_blocks(eye(12.), sun.map(|v| v * SKY_REACH)));
            assert_eq!([54., 12., 54.].map(|z| current.sky_blocked(eye(z), sun)), [false, true, false]);
            let mesh = Arc::clone(&current.skirts[0].mesh);
            p.reveal = 0.5;
            publish(&mut current, 1, std::slice::from_ref(&p));
            assert!(Arc::ptr_eq(&mesh, &current.skirts[0].mesh));
            assert!(!current.sky_blocked(eye(12.), sun));
            p.reveal = 1.;
            publish(&mut current, 1, std::slice::from_ref(&p));
            assert!(current.sky_blocked(eye(12.), sun));
            publish(&mut current, 2, &[]);
            assert!(current.skirts.is_empty());
            assert!(!current.sky_blocked(eye(12.), sun));
        }
    }

    #[test]
    fn incursion_window_passes_daylight_but_retains_footing_and_frame_shadow() {
        let mut window = cube("skylight", [-2., -2., 2.], [2., 2., 2.06]);
        for face in &mut window.hulls[0].faces {
            face.material = "starter/forerunner_glass".into();
        }
        let pane = Scene::new(&[], std::slice::from_ref(&window), None);
        assert_eq!(pane.sun([0.; 3], UP, UP), 1.);
        assert_eq!(pane.sky([0.; 3], UP, 1), 1.);
        assert!(pane.stands_on_built([0., 0., 2.26], 0.21));
        window.hulls.extend(cube("mullion", [0.8, -2., 1.9], [1.2, 2., 2.1]).hulls);
        let framed = Scene::new(&[], &[window], None);
        assert_eq!(framed.sun([0.; 3], UP, UP), 1.);
        assert_eq!(framed.sun([1., 0., 0.], UP, UP), 0.);
    }

    #[test]
    fn incursion_lamps_light_the_crew_below_but_not_through_an_intervening_deck() {
        let mut strip = cube("strip", [-1., -0.1, 4.], [1., 0.1, 4.1]);
        for face in &mut strip.hulls[0].faces {
            face.material = "starter/forerunner_light".into();
        }
        let below = |items: &[Instance], balance| {
            let scene = Scene { balance, ..Scene::new(&[], items, None) };
            object_light(&scene, &PLAIN, [0.; 3], UP).ambient
        };
        let base = below(&[], Balance::Incursion);
        let lit = below(std::slice::from_ref(&strip), Balance::Incursion);
        assert!(lit[2] > base[2] && lit[2] > lit[0]);
        let mut lens = cube("lens", [-2., -1., 3.8], [2., 1., 3.9]);
        for face in &mut lens.hulls[0].faces {
            face.material = "starter/forerunner_glass".into();
        }
        assert_eq!(below(&[strip.clone(), lens], Balance::Incursion), lit);
        let slab = cube("deck", [-3., -3., 1.], [3., 3., 2.]);
        let shaded = below(std::slice::from_ref(&slab), Balance::Incursion);
        assert_eq!(below(&[strip, slab], Balance::Incursion), shaded);
    }

    #[test]
    fn dynamic_incursion_keeps_the_same_light_when_the_pad_leaves_the_view() {
        let balance = Balance::for_map(Some("incursion"));
        let tag = [-0.6, 0.0, 0.8];
        let mut live = native_render::sun_live::Live::new();
        let scene = Scene::new(&[], &[], None);
        let wall = [([0.0; 3], [-1.0, 0.0, 0.0])];
        // A pad-facing walk, a walk with no BSP, then the pad again.
        // The model default would put this face in shadow on the middle walk.
        for (tick, note) in [(20, Some(tag)), (21, None), (22, Some(tag))] {
            let sun = direction(balance, true, || note, || live.direction_at(tag, tick));
            assert_eq!(sun, tag);
            assert_eq!(bake(&scene, &wall, None, sun).sun_seen, 1.0);
        }
        // An override while the pad is out of sight must still move the sun.
        live.set_yaw(Some(0.0));
        let sun = direction(balance, true, || None, || live.direction_at(tag, 23));
        assert!(dot(tag, sun) < SUN_STEP_COS);
        assert_eq!(bake(&scene, &wall, None, sun).sun_seen, 0.0);
    }

    #[test]
    fn other_maps_and_retail_incursion_keep_the_walk_direction() {
        for (balance, dynamic) in [(Balance::Level, true), (Balance::Level, false), (Balance::Incursion, false)] {
            let unused = || -> [f32; 3] { panic!("should not read the map clock") };
            assert_eq!(direction(balance, dynamic, || Some(UP), unused), UP);
            assert_eq!(direction(balance, dynamic, || None, unused), Lighting::DEFAULT.direction);
        }
    }

    #[test]
    fn incursion_keeps_a_cool_readable_wall_in_shade_and_headroom_on_sunlit_plate() {
        let day = BuiltLight {
            upper: [0.32, 0.34, 0.35],
            ground: [0.14, 0.13, 0.12],
            bounce: [0.11, 0.09, 0.07],
            sun: [0.93, 0.89, 0.86],
            receive: true,
        };
        for map in [None, Some("coagulation"), Some("incursion_test")] {
            let balance = Balance::for_map(map);
            assert_eq!(balance.light(day), day);
            assert_eq!(balance.ambient(SKY_FLOOR), SKY_FLOOR);
        }
        let balance = Balance::for_map(Some(r"scenarios\multi\Incursion.map"));
        let light = balance.light(day);
        assert!(light.receive);
        let wall = [-1.0, 0.0, 0.0];
        let shade = model_gpu::lit(&Lighting::DEFAULT, Some(&light), wall, Some([balance.ambient(SKY_FLOOR), 0.0]));
        let open = model_gpu::lit(&Lighting::DEFAULT, Some(&light), wall, Some([1.0, 0.0]));
        let deck = model_gpu::lit(&Lighting::DEFAULT, Some(&light), UP, Some([1.0, 1.0]));
        assert!(shade[2] > shade[1] && shade[1] > shade[0]);
        for i in 0..3 {
            assert!(shade[i] > 0.45 && shade[i] < open[i]);
            assert!(open[i] < deck[i] && deck[i] < 1.7);
        }
        let dark = BuiltLight { upper: [0.0; 3], ground: [0.0; 3], bounce: [0.0; 3], sun: [0.0; 3], receive: true };
        assert_eq!(balance.light(dark), dark, "fill dies with the source light");
    }

    #[test]
    fn incursion_fill_reaches_below_a_roof_without_leaking_the_sun() {
        let roof = cube("roof", [-30.0, -30.0, 1.0], [30.0, 30.0, 2.0]);
        let scene = Scene { balance: Balance::for_map(Some("incursion")), ..Scene::new(&[], &[roof], None) };
        let centre = [0.0; 3];
        let baked = bake(&scene, &[(centre, UP)], None, UP);
        assert_eq!((baked.sky_seen, baked.sun_seen), (SKY_FLOOR, 0.0));
        let [ambient, direct] = model_gpu::vertex_shares(baked.light[0]).unwrap();
        assert!(ambient > SKY_FLOOR && ambient < 1.0);
        assert_eq!(direct, 0.0);
        let object = object_light(&scene, &PLAIN, centre, UP);
        assert_eq!(object.primary, [0.0; 3]);
        let light = scene.balance.light(PLAIN);
        for i in 0..3 {
            let expected = (light.upper[i] + light.ground[i] + light.bounce[i]) * 0.5 * ambient;
            assert!((object.ambient[i] - expected).abs() < 1.0 / 255.0);
        }
    }

    #[test]
    fn incursion_bounce_matches_the_generated_horizon_without_doubling_the_sky() {
        let mut scene = Scene::new(&[], &[], None);
        let sky = BuiltLight {
            upper: [0.6, 0.7, 0.8],
            ground: [0.2; 3],
            bounce: [0.3, 0.2, 0.1],
            sun: [0.; 3],
            receive: false,
        };
        let level = object_light(&scene, &sky, [0.; 3], UP);
        scene.balance = Balance::Incursion;
        let built = object_light(&scene, &sky, [0.; 3], UP);
        for i in 0..3 {
            let horizon = (sky.upper[i] + sky.ground[i] + sky.bounce[i]) * 0.5;
            assert!((built.ambient[i] - horizon).abs() < 1e-5);
            assert!((built.ambient[i] + built.secondary[i] - sky.upper[i]).abs() < 1e-5);
            assert!((level.ambient[i] + 0.5 * sky.bounce[i] - horizon).abs() < 1e-5);
        }
    }

    #[test]
    fn shore_lighting_keeps_grid_interpolation_and_bakes_the_rim_directly() {
        let roof = cube("roof", [-20., -20., 1.], [20., 20., 2.]);
        let scene = Scene::new(&[], &[roof], None);
        let mut points = vec![([0.; 3], UP); 9];
        // A non-lattice sample sees the open sky when evaluated directly.
        points[1].0[0] = 100.;
        let grid = bake(&scene, &points, Some(3), UP);
        assert_ne!(grid.light[1], bake(&scene, &points, None, UP).light[1]);
        let rim = [([0.; 3], UP), ([100., 0., 0.], [1., 0., 0.])];
        let direct = bake(&scene, &rim, None, UP);
        points.extend(rim);
        let combined = bake(&scene, &points, Some(3), UP);
        assert_eq!(combined.light[..9], grid.light);
        assert_eq!(combined.light[9..], direct.light);
    }

    #[test]
    fn moving_sun_reuses_sky_exactly_at_grid_and_rim_vertices() {
        let roof = cube("shade", [1., -2., 0.7], [2., 3., 1.2]);
        let mut points = vec![([0., 0., 0.], UP); 10];
        for (i, p) in points.iter_mut().enumerate() {
            p.0 = [(i % 3) as f32, (i / 3) as f32, 0.];
        }
        points[9] = ([0., 0., -0.5], [1., 0., 0.]);
        for balance in [Balance::Level, Balance::Incursion] {
            let scene = Scene { balance, ..Scene::new(&[], std::slice::from_ref(&roof), None) };
            for lattice in [Some(3), None] {
                let first = bake(&scene, &points, lattice, UP);
                let sky = SkyShares { light: Arc::new(first.light), seen: first.sky_seen };
                let sun = [-0.8, 0., 0.6];
                let full = bake(&scene, &points, lattice, sun);
                assert_ne!(first.sun_seen, full.sun_seen);
                assert_eq!(sky.under(&scene, &points, sun), full);
            }
        }
    }

    #[test]
    fn open_flat_ground_sees_the_whole_sky_and_sun() {
        let g = grid([0, 0], |_, _| 0);
        let scene = Scene::new(&[Arc::clone(&g)], &[], None);
        let baked = bake(&scene, &lattice(&g), Some(SAMPLES), [0.6, 0.0, 0.8]);
        assert_eq!(baked.light.len(), SAMPLES * SAMPLES);
        assert!(baked.light.iter().all(|l| *l == [255, 255, 0, 255]), "every vertex open, with a light of its own");
        assert_eq!((baked.sky_seen, baked.sun_seen), (1.0, 1.0));
    }

    #[test]
    fn a_ridge_shades_the_ground_behind_it_and_the_sun_moved_shades_the_other_side() {
        // A wall of ground 8 wu high along x = 16, four samples wide.
        let g = grid([0, 0], |c, _| if (30..=34).contains(&c) { 8 * 512 } else { 0 });
        let scene = Scene::new(&[Arc::clone(&g)], &[], None);
        let (west, east) = ([10.0, 16.0, 0.0], [22.0, 16.0, 0.0]);
        let low_east = [0.8, 0.0, 0.6];
        assert_eq!(scene.sun(west, UP, low_east), 0.0, "the ridge stands between");
        assert_eq!(scene.sun(east, UP, low_east), 1.0);
        let low_west = [-0.8, 0.0, 0.6];
        assert_eq!(scene.sun(west, UP, low_west), 1.0);
        assert_eq!(scene.sun(east, UP, low_west), 0.0);
        // Under the ridge's foot less of the sky shows than in the open.
        assert!(scene.sky([14.0, 16.0, 0.0], UP, 1) < scene.sky([2.0, 16.0, 0.0], UP, 1));
        // A slope turned from the sun sees none of it, whatever stands about.
        assert_eq!(scene.sun(east, [-1.0, 0.0, 0.0], low_east), 0.0);
    }

    #[test]
    fn a_patch_on_the_next_cell_and_an_instance_shade_a_patch() {
        let near = grid([0, 0], |_, _| 0);
        // Rising from the shared edge: a height grid has no side walls.
        let hill = grid([1, 0], |c, _| c.min(40) as u16 * 512);
        let alone = Scene::new(&[Arc::clone(&near)], &[], None);
        let both = Scene::new(&[Arc::clone(&near), hill], &[], None);
        let (at, sun) = ([28.0, 16.0, 0.0], [0.8, 0.0, 0.6]);
        assert_eq!((alone.sun(at, UP, sun), both.sun(at, UP, sun)), (1.0, 0.0), "the neighbour's hill casts on this patch");
        let wall = cube("wall", [20.0, 10.0, 0.0], [21.0, 22.0, 6.0]);
        let walled = Scene::new(&[near], &[wall], None);
        assert_eq!(walled.sun([16.0, 16.0, 0.0], UP, sun), 0.0, "the wall's shadow");
        assert_eq!(walled.sun([24.0, 16.0, 0.0], UP, sun), 1.0, "past the wall");
        assert_eq!(walled.sun([16.0, 2.0, 0.0], UP, sun), 1.0, "beside the wall");
        // The wall's own sunward face is lit: a ray leaving a hull does not
        // enter it.
        assert_eq!(walled.sun([21.0, 16.0, 3.0], [1.0, 0.0, 0.0], sun), 1.0);
        assert_eq!(walled.sky([21.0, 16.0, 3.0], [1.0, 0.0, 0.0], 1), 1.0, "a wall sees the whole of its half of the sky");
        assert_eq!(walled.sky([20.5, 16.0, 0.0], [0.0, 0.0, -1.0], 1), SKY_UNDER);
    }

    #[test]
    fn the_levels_triangles_shade_built_ground() {
        let g = grid([0, 0], |_, _| 0);
        // A roof 10 wu up over the whole patch.
        let roof = Occluders::new(vec![
            [[-100.0, -100.0, 10.0], [200.0, -100.0, 10.0], [200.0, 200.0, 10.0]],
            [[-100.0, -100.0, 10.0], [200.0, 200.0, 10.0], [-100.0, 200.0, 10.0]],
        ]);
        let scene = Scene::new(&[g], &[], Some(Arc::new(roof)));
        assert_eq!(scene.sun([16.0, 16.0, 0.0], UP, UP), 0.0);
        assert_eq!(scene.sky([16.0, 16.0, 0.0], UP, 1), SKY_FLOOR, "never black");
    }

    #[test]
    fn repaint_keeps_shares_but_holes_glazing_and_reordered_samples_do_not() {
        let g = grid([0, 0], |_, _| 10);
        let old = [("a".to_owned(), g.clone())].into();
        let mut copy = (*g).clone();
        let mut new: HashMap<_, _> = [("a".to_owned(), Arc::new(copy.clone()))].into();
        assert!(changed(&old, &new, &[], &[]).is_empty());
        copy.holes[13] = 4;
        new.insert("a".to_owned(), Arc::new(copy));
        assert_eq!(changed(&old, &new, &[], &[]).len(), 2);

        let unit = cube("a", [0.; 3], [1.; 3]);
        let mut paint = unit.clone();
        let draw = |items: &[Instance]| {
            let groups = crate::instance_draw::groups(1, items, None, None, &|_| None);
            Arc::clone(&groups[0].1.set.models[0])
        };
        let original = draw(std::slice::from_ref(&unit));
        for face in &mut paint.hulls[0].faces {
            face.material = "starter/human_floor".into();
        }
        assert!(same_caster(&unit, &paint));
        assert!(same_samples(&original, &draw(std::slice::from_ref(&paint))));
        paint.hulls[0].faces[0].material = "starter/forerunner_light".into();
        assert!(same_caster(&unit, &paint));
        assert!(fixtures(std::slice::from_ref(&unit)).ne(fixtures(std::slice::from_ref(&paint))));
        for face in &mut paint.hulls[0].faces {
            face.material = "starter/forerunner_glass".into();
        }
        assert!(!same_caster(&unit, &paint));
        let next = cube("b", [2.; 3], [3.; 3]);
        let a = draw(&[unit.clone(), next.clone()]);
        let b = draw(&[next, unit]);
        assert_eq!(a.model.vertices.len(), b.model.vertices.len());
        assert!(!same_samples(&a, &b));
    }

    #[test]
    fn a_change_reaches_what_lies_within_the_shadow_reach() {
        let (a, b) = (grid([0, 0], |_, _| 0), grid([0, 0], |_, _| 512));
        let far = grid([9, 0], |_, _| 0);
        let old: HashMap<String, Arc<Grid>> = [("a".to_owned(), Arc::clone(&a)), ("far".to_owned(), Arc::clone(&far))].into();
        assert!(changed(&old, &old.clone(), &[], &[]).is_empty(), "the same grids and instances: nothing to relight");
        let new: HashMap<String, Arc<Grid>> = [("a".to_owned(), b), ("far".to_owned(), Arc::clone(&far))].into();
        let boxes = changed(&old, &new, &[], &[]);
        assert_eq!(boxes.len(), 2, "the patch as it was and as it is");
        let near_box = ([SIZE, 0.0, 0.0], [2.0 * SIZE, SIZE, 1.0]);
        assert!(boxes.iter().any(|x| box_near(*x, near_box)), "the next cell is in reach");
        assert!(!boxes.iter().any(|x| box_near(*x, far.bounds())), "nine cells off is not");
        // An instance set, changed and removed is its box each time.
        let (one, moved) = (cube("i", [0.0; 3], [1.0; 3]), cube("i", [5.0; 3], [6.0; 3]));
        assert_eq!(changed(&old, &old.clone(), &[], std::slice::from_ref(&one)).len(), 1);
        assert_eq!(changed(&old, &old.clone(), std::slice::from_ref(&one), &[moved]).len(), 2);
        assert_eq!(changed(&old, &old.clone(), std::slice::from_ref(&one), &[]).len(), 1);
        assert!(changed(&old, &old.clone(), std::slice::from_ref(&one), std::slice::from_ref(&one)).is_empty());
    }

    #[test]
    fn an_object_on_built_ground_is_lit_at_its_own_point() {
        let g = grid([0, 0], |c, _| if (30..=34).contains(&c) { 8 * 512 } else { 0 });
        let floor = Occluders::new(vec![
            [[-100.0, -100.0, -5.0], [200.0, -100.0, -5.0], [200.0, 200.0, -5.0]],
            [[-100.0, -100.0, -5.0], [200.0, 200.0, -5.0], [-100.0, 200.0, -5.0]],
        ]);
        let scene = Scene::new(&[g], &[cube("deck", [40.0, 0.0, 3.0], [50.0, 10.0, 3.5])], Some(Arc::new(floor)));
        assert!(scene.stands_on_built([10.0, 16.0, 0.5], 0.5), "on the patch, above the level's floor");
        assert!(scene.stands_on_built([45.0, 5.0, 4.0], 0.5), "on the deck");
        assert!(!scene.stands_on_built([10.0, 16.0, 20.0], 0.5), "in the air");
        assert!(!scene.stands_on_built([10.0, 16.0, -4.5], 0.5), "under the patch, on the level");
        assert!(!scene.stands_on_built([10.0, 100.0, -4.5], 0.5), "off the patch");
        let sky = BuiltLight { upper: [0.4; 3], ground: [0.2; 3], bounce: [0.0; 3], sun: [0.5, 0.4, 0.3], receive: false };
        let sun = [0.8, 0.0, 0.6];
        let shaded = object_light(&scene, &sky, [10.0, 16.0, 0.5], sun);
        let lit = object_light(&scene, &sky, [22.0, 16.0, 0.5], sun);
        assert_eq!(shaded.primary, [0.0; 3], "behind the ridge");
        assert_eq!(lit.primary, [0.5, 0.4, 0.3]);
        assert_eq!(lit.primary_direction, [-0.8, -0.0, -0.6], "the way the light travels");
        // A point high over the ridge sees the sun the ground under it does not.
        assert_eq!(object_light(&scene, &sky, [10.0, 16.0, 12.0], sun).primary, [0.5, 0.4, 0.3]);
        assert!(lit.ambient[0] > 0.0 && lit.ambient[0] <= 0.3 + 1e-6);
    }
}
