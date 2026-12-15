//! Vibey sun tiles' casters from a sealed scene
//! (docs/engine/native-render/lighting/vibey-lighting.md, "Sun shadows from objects").
//!
//! The object shadows' casters and receivers as the frame graph draws them
//! (`frame_graph::shadows`): each caster is a root object of the scene
//! (`FrameScene::nearby_casters`, from `scene_extract::layout::
//! nearby_casters`) whose model is loaded and whose nodes are written.
//! [`skin_within`] skins it on the CPU with those nodes: every opaque part
//! of the model as built (one permutation per region, the loader's LOD),
//! positions and normals in world space, and [`tight_sphere`] bounds the
//! mesh the tile is fitted to. A caster with no model, no usable nodes or
//! no triangle has no shadow.
//!
//! A shadow's receivers are the structure's parts the tile reaches: the
//! visible clusters' and the view's placements', from the world the loader
//! offers for the scene's BSP ([`SunWorld`]). [`gather`] and [`receivers`]
//! read the guest's per-shadow lists (`FrameScene::object_shadows`) the
//! same way for the tests that compare against them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};

use frame_scene::{FrameScene, InstanceKey, LayerOwner, NodeMatrix, RenderCamera, View};

use crate::model::Model;
use crate::sun_tiles::{SunCaster, floats_hash};
use crate::world::{Aabb, Owner, World};

/// Retail draws an object shadow only when its weight exceeds this
/// (`0x00032438`).
pub const DRAW_THRESHOLD: f32 = frame_scene::ObjectShadow::DRAW_THRESHOLD;

/// The loaded models, by object definition tag datum
/// ([`frame_scene::Instance::definition`]): each definition's render
/// model with its default variant's sections, as `crate::model_load`
/// picks them. A render model is shared by definitions whose variants
/// pick different sections, so the definition is the key.
pub trait CasterModels {
    fn model(&self, definition: u32) -> Option<&Model>;

    /// Share of the level lighting a projected object shadow can remove
    /// at the body's sphere. A level with no separate light fit keeps the
    /// sample's full strength. Live sun cascades never take this factor.
    fn tile_direct_share(&self, _centre: [f32; 3], _radius: f32) -> f32 {
        1.0
    }

    /// `definition`'s model's alpha tests, by model-local material
    /// ([`crate::model::ModelDraw::material`]): `None` for a material whose
    /// caster pass does not alpha-test, which casts solid. Past the end,
    /// every material is solid.
    fn cutouts(&self, _definition: u32) -> &[Option<Arc<Cutout>>] {
        &[]
    }
}

/// How a cutout's texture repeats past its edge: the stage's D3D
/// addressing (wrap, mirror, clamp, border, mirror once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutoutAddress {
    Repeat,
    Mirror,
    Clamp,
    /// Outside the image, the border colour's alpha.
    Border(u8),
    /// The coordinate's magnitude, then clamped.
    MirrorOnce,
}

/// The alpha test's comparison, the texel's alpha on the left and the
/// reference on the right (`D3DRS_ALPHAFUNC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaCompare {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

impl AlphaCompare {
    /// Whether a fragment of `alpha` passes against `reference`.
    pub fn passes(self, alpha: u8, reference: u8) -> bool {
        match self {
            Self::Never => false,
            Self::Less => alpha < reference,
            Self::Equal => alpha == reference,
            Self::LessEqual => alpha <= reference,
            Self::Greater => alpha > reference,
            Self::NotEqual => alpha != reference,
            Self::GreaterEqual => alpha >= reference,
            Self::Always => true,
        }
    }

    /// The code the caster program switches on (`sun_tiles_gpu`'s
    /// `fs_cut`).
    pub fn code(self) -> u32 {
        self as u32
    }
}

/// A caster's alpha image and the sampler and transform used to read it.
#[derive(Clone, Debug, PartialEq)]
pub struct CutoutMap {
    pub width: u32,
    pub height: u32,
    /// One alpha byte a texel, rows top first: the image's first level.
    pub alpha: Vec<u8>,
    /// The model's texture coordinate times `xy`, plus `zw`
    /// (`c[18 + stage]`).
    pub transform: [f32; 4],
    /// U, then V.
    pub address: [CutoutAddress; 2],
    /// Bilinear (the stage's magnification filter is not point).
    pub linear: bool,
}

impl CutoutMap {
    /// Filter the alpha in normalized units before any multiplication or test.
    fn sample(&self, uv: [f32; 2]) -> Option<f32> {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        if w == 0 || h == 0 || self.alpha.len() < (w as usize).checked_mul(h as usize)? {
            return None;
        }
        let coordinate = |k: usize, n: i64| {
            let c = uv[k] * self.transform[k] + self.transform[2 + k];
            let c = if self.address[k] == CutoutAddress::MirrorOnce { c.abs() } else { c };
            c * n as f32 - if self.linear { 0.5 } else { 0.0 }
        };
        let address = |k: usize, i: i64, n: i64| match self.address[k] {
            CutoutAddress::Repeat => Some(i.rem_euclid(n)),
            CutoutAddress::Mirror => {
                let t = i.rem_euclid(2 * n);
                Some(if t < n { t } else { 2 * n - 1 - t })
            }
            CutoutAddress::Border(_) if !(0..n).contains(&i) => None,
            _ => Some(i.clamp(0, n - 1)),
        };
        let texel = |x, y| {
            let a = match (address(0, x, w), address(1, y, h)) {
                (Some(u), Some(v)) => self.alpha[(v * w + u) as usize],
                _ => match self.address {
                    [CutoutAddress::Border(a), _] | [_, CutoutAddress::Border(a)] => a,
                    _ => 0,
                },
            };
            f32::from(a) / 255.0
        };
        let (u, v) = (coordinate(0, w), coordinate(1, h));
        let (x, y) = (u.floor() as i64, v.floor() as i64);
        if !self.linear {
            return Some(texel(x, y));
        }
        let mix = |a, b, t| a * (1.0 - t) + b * t;
        let row = |j| mix(texel(x, j), texel(x.saturating_add(1), j), u - u.floor());
        Some(mix(row(y), row(y.saturating_add(1)), v - v.floor()))
    }
}

/// A caster material's alpha test. Both maps use the mesh UV, each with
/// its own transform. The comparison applies once to their filtered product.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    pub map: CutoutMap,
    pub multiply: Option<CutoutMap>,
    pub compare: AlphaCompare,
    pub reference: u8,
}

impl Cutout {
    /// Whether a fragment at the mesh coordinate passes the caster's test.
    pub fn covers(&self, uv: [f32; 2]) -> bool {
        let Some(mut alpha) = self.map.sample(uv) else { return false };
        if let Some(map) = &self.multiply {
            let Some(other) = map.sample(uv) else { return false };
            alpha *= other;
        }
        self.compare.passes((alpha * 255.0).round_ties_even() as u8, self.reference)
    }

    /// A cutout that no fragment passes: the material casts nothing.
    pub fn empty() -> Self {
        Self {
            map: CutoutMap {
                width: 1,
                height: 1,
                alpha: vec![0],
                transform: [1.0, 1.0, 0.0, 0.0],
                address: [CutoutAddress::Clamp; 2],
                linear: false,
            },
            multiply: None,
            compare: AlphaCompare::Never,
            reference: 0,
        }
    }
}

/// What decides an alpha-tested caster pass's test
/// (docs/engine/native-render/lighting/native-shadows.md, "Cutout
/// casters"): [`alpha_source`].
#[cfg(feature = "gpu")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaSource {
    /// No sampled alpha changes the outcome and it passes: solid.
    Solid,
    /// No sampled alpha changes the outcome and it fails: nothing is cast.
    Empty,
    /// The alpha of this stage's image decides it.
    Stage(usize),
}

/// The stage whose texel alpha the pass's alpha test (or texkill) reads,
/// found by running the pass (`shaders::psh::interp`) with every stage
/// sampling opaque white and then each candidate stage (`candidates`: the
/// stages that sample a 2D bitmap) with its alpha alone at zero: the
/// first whose zero changes the outcome is the cutout's image. A pass
/// whose outcome no stage changes is [`AlphaSource::Solid`] or
/// [`AlphaSource::Empty`] by that outcome. The texel's colour stays white,
/// so a pass that tests a colour channel (blue to alpha) is not taken
/// for an alpha cutout.
#[cfg(feature = "gpu")]
pub fn alpha_source(
    def: &shaders::psh::PixelShaderDef,
    options: &shaders::psh::PixelOptions,
    uniforms: &shaders::psh::interp::Uniforms,
    candidates: [bool; 4],
) -> AlphaSource {
    use shaders::psh::interp;
    struct Probe(Option<usize>);
    impl interp::Sampler for Probe {
        fn sample(&self, stage: usize, _: shaders::psh::TextureDim, _: [f32; 3]) -> interp::Vec4 {
            [1.0, 1.0, 1.0, if self.0 == Some(stage) { 0.0 } else { 1.0 }]
        }
    }
    let inputs = interp::Inputs { d0: [1.0; 4], d1: [1.0; 4], front: true, ..Default::default() };
    let passes = |zero: Option<usize>| interp::run(def, options, &inputs, uniforms, &Probe(zero)).is_some();
    let opaque = passes(None);
    match (0..4).find(|&s| candidates[s] && passes(Some(s)) != opaque) {
        Some(s) => AlphaSource::Stage(s),
        None if opaque => AlphaSource::Solid,
        None => AlphaSource::Empty,
    }
}

/// Whether the pass passes with stage `stage` sampling alpha `a / 255`
/// (white colour, every other stage opaque white), for each `a`: the test
/// as the pass's combiners see the texel, which may not be its raw alpha
/// (a combiner that inverts it, as Coagulation's cedar boughs' layer 3
/// does under `ALPHAFUNC` Less 255).
#[cfg(feature = "gpu")]
pub fn alpha_passes(
    def: &shaders::psh::PixelShaderDef,
    options: &shaders::psh::PixelOptions,
    uniforms: &shaders::psh::interp::Uniforms,
    stage: usize,
) -> [bool; 256] {
    use shaders::psh::interp;
    struct Probe(usize, f32);
    impl interp::Sampler for Probe {
        fn sample(&self, stage: usize, _: shaders::psh::TextureDim, _: [f32; 3]) -> interp::Vec4 {
            [1.0, 1.0, 1.0, if stage == self.0 { self.1 } else { 1.0 }]
        }
    }
    let inputs = interp::Inputs { d0: [1.0; 4], d1: [1.0; 4], front: true, ..Default::default() };
    std::array::from_fn(|a| interp::run(def, options, &inputs, uniforms, &Probe(stage, a as f32 / 255.0)).is_some())
}

/// A run of a caster mesh's indices drawn under one cutout.
#[derive(Clone, Debug, PartialEq)]
pub struct CutoutRange {
    pub first: u32,
    pub count: u32,
    pub cutout: Arc<Cutout>,
}

/// The caster models one map's loader shares with the render thread.
pub type SharedModels = Arc<dyn CasterModels + Send + Sync>;

/// The current map's caster models with the map epoch they load for
/// (`frame_scene::SceneId::map_epoch`).
static MODELS: Mutex<Option<(u64, Weak<dyn CasterModels + Send + Sync>)>> = Mutex::new(None);

/// The game's object loader offers map `map_epoch`'s caster models to the
/// render thread, or withdraws them (`None`). The frame graph's object
/// shadows read them ([`models_for`], `frame_graph::shadows`).
pub fn set_models(map_epoch: u64, models: Option<&SharedModels>) {
    let mut slot = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    match models {
        Some(m) => *slot = Some((map_epoch, Arc::downgrade(m))),
        // An older map's loader does not withdraw a newer map's models.
        None => {
            if slot.as_ref().is_some_and(|(epoch, _)| *epoch == map_epoch) {
                *slot = None;
            }
        }
    }
}

/// The caster models for a scene of map `map_epoch`; `None` until that
/// map's objects have loaded, and for any other map's scene.
pub fn models_for(map_epoch: u64) -> Option<SharedModels> {
    let slot = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    slot.as_ref()
        .filter(|(epoch, _)| *epoch == map_epoch)
        .and_then(|(_, m)| m.upgrade())
}

/// The structure's parts as sun tile receivers: a structure cluster's or
/// an instanced placement's part, by the owner and part index a layer
/// item names ([`frame_scene::LightStream::part`]).
pub trait WorldReceivers {
    /// Whether this is still the world of the BSP the guest has active.
    /// A world of another BSP names other clusters by the same indices.
    fn current(&self) -> bool {
        true
    }

    /// Opaque parts of the visible `clusters` and of the view's instanced
    /// `placements` whose bounds meet the shadow projection.
    fn shadow_parts(&self, _clusters: &[u16], _placements: &[u16], _caster: &SunCaster) -> Vec<ReceiverMesh> {
        Vec::new()
    }

    /// Opaque parts of visible clusters whose bounds meet a light's cone
    /// (`cone_shadows`): its tile's casters and receivers both.
    fn cone_parts(
        &self,
        _clusters: &[u16],
        _cone: &crate::cone_shadows::Cone,
    ) -> Vec<ReceiverMesh> {
        Vec::new()
    }

    /// Part `part` of `owner`'s section in world space, when held.
    fn part(&self, owner: Owner, part: u32) -> Option<WorldPart>;
}

/// One structure part a tile may fall on.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldPart {
    pub mesh: Arc<CasterMesh>,
    /// The sphere around the part's bounds.
    pub centre: [f32; 3],
    pub radius: f32,
}

/// The world one BSP's loader shares with the render thread.
pub type SharedWorld = Arc<dyn WorldReceivers + Send + Sync>;

/// The current map's world receivers with the map epoch they load for.
static WORLD: Mutex<Option<(u64, Weak<dyn WorldReceivers + Send + Sync>)>> = Mutex::new(None);

/// The world loader offers map `map_epoch`'s structure to the render
/// thread, or withdraws it (`None`). The frame graph's object shadows
/// read it ([`world_for`], `frame_graph::shadows`).
pub fn set_world(map_epoch: u64, world: Option<&SharedWorld>) {
    let mut slot = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    match world {
        Some(w) => *slot = Some((map_epoch, Arc::downgrade(w))),
        // An older map's loader does not withdraw a newer map's world.
        None => {
            if slot.as_ref().is_some_and(|(epoch, _)| *epoch == map_epoch) {
                *slot = None;
            }
        }
    }
}

/// The world receivers for a scene of map `map_epoch`; `None` until that
/// map's BSP has loaded, for any other map's scene, and once the guest
/// has left the BSP it was loaded for ([`WorldReceivers::current`]).
pub fn world_for(map_epoch: u64) -> Option<SharedWorld> {
    let slot = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    slot.as_ref()
        .filter(|(epoch, _)| *epoch == map_epoch)
        .and_then(|(_, w)| w.upgrade())
        .filter(|w| w.current())
}

/// One structure part's triangles in [`SunWorld`]'s lists.
#[derive(Clone, Debug)]
struct HeldPart {
    owner: Owner,
    part: u32,
    indices: Range<u32>,
    bounds: Aabb,
}

/// A loaded BSP's opaque parts, placed, as [`WorldReceivers`]: every
/// opaque part the world was built with, whether or not the native
/// lightmap pass draws it. A part's mesh is built at its first ask and
/// kept.
pub struct SunWorld {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    /// Sorted by (owner, part).
    parts: Vec<HeldPart>,
    meshes: Mutex<HashMap<(Owner, u32), Arc<CasterMesh>>>,
    current: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl SunWorld {
    /// `world`'s opaque draws over its placed vertices.
    pub fn new(world: &World) -> Self {
        let mut indices = Vec::new();
        let mut parts = Vec::with_capacity(world.draws.len());
        for d in &world.draws {
            let start = d.first_index as usize;
            let end = start
                .saturating_add(d.index_count as usize)
                .min(world.indices.len());
            if start >= end {
                continue;
            }
            let first = indices.len() as u32;
            indices.extend_from_slice(&world.indices[start..end]);
            parts.push(HeldPart {
                owner: d.owner,
                part: d.part,
                indices: first..indices.len() as u32,
                bounds: d.bounds,
            });
        }
        parts.sort_by_key(|p| (p.owner, p.part));
        parts.dedup_by_key(|p| (p.owner, p.part));
        Self {
            positions: world.vertices.iter().map(|v| v.position).collect(),
            normals: world.vertices.iter().map(|v| v.normal).collect(),
            indices,
            parts,
            meshes: Mutex::new(HashMap::new()),
            current: None,
        }
    }

    /// The world, offered only while `current` holds: the loader's test
    /// that its BSP is still the guest's.
    pub fn with_current(mut self, current: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.current = Some(Box::new(current));
        self
    }

    /// The parts of `owners` whose bounding sphere `meets` accepts.
    fn parts_meeting(
        &self,
        owners: impl IntoIterator<Item = Owner>,
        meets: impl Fn([f32; 3], f32) -> bool,
    ) -> Vec<ReceiverMesh> {
        let mut receivers = Vec::new();
        for owner in owners {
            let first = self.parts.partition_point(|p| p.owner < owner);
            for p in self.parts[first..].iter().take_while(|p| p.owner == owner) {
                let (centre, radius) = box_sphere(&p.bounds);
                if meets(centre, radius)
                    && let Some(part) = self.part(owner, p.part)
                {
                    receivers.push(ReceiverMesh {
                        key: ReceiverKey::World(owner, p.part),
                        mesh: part.mesh,
                        centre,
                        radius,
                    });
                }
            }
        }
        receivers
    }

    fn mesh_of(&self, held: &HeldPart) -> CasterMesh {
        let mut mesh = CasterMesh::default();
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let range = held.indices.start as usize..held.indices.end as usize;
        for tri in self.indices[range].chunks_exact(3) {
            if tri.iter().any(|&i| i as usize >= self.positions.len()) {
                continue;
            }
            for &i in tri {
                let slot = *remap.entry(i).or_insert_with(|| {
                    mesh.positions.push(self.positions[i as usize]);
                    mesh.normals.push(self.normals[i as usize]);
                    mesh.positions.len() as u32 - 1
                });
                mesh.indices.push(slot);
            }
        }
        mesh
    }
}

impl WorldReceivers for SunWorld {
    fn current(&self) -> bool {
        self.current.as_ref().is_none_or(|f| f())
    }

    fn shadow_parts(&self, clusters: &[u16], placements: &[u16], caster: &SunCaster) -> Vec<ReceiverMesh> {
        let rows = crate::sun_tiles::tile_rows(caster.centre, caster.radius, caster.towards_light);
        let owners = clusters
            .iter()
            .map(|&c| Owner::Cluster(u32::from(c)))
            .chain(placements.iter().map(|&p| Owner::Instance(u32::from(p))));
        self.parts_meeting(owners, |centre, radius| {
            crate::sun_tiles::meets(&rows, caster.radius, centre, radius)
        })
    }

    fn cone_parts(&self, clusters: &[u16], cone: &crate::cone_shadows::Cone) -> Vec<ReceiverMesh> {
        self.parts_meeting(
            clusters.iter().map(|&c| Owner::Cluster(u32::from(c))),
            |centre, radius| cone.meets(centre, radius),
        )
    }

    fn part(&self, owner: Owner, part: u32) -> Option<WorldPart> {
        let at = self
            .parts
            .binary_search_by_key(&(owner, part), |p| (p.owner, p.part))
            .ok()?;
        let held = &self.parts[at];
        let mesh = {
            let mut meshes = self.meshes.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(
                meshes
                    .entry((owner, part))
                    .or_insert_with(|| Arc::new(self.mesh_of(held))),
            )
        };
        if mesh.indices.is_empty() {
            return None;
        }
        let (centre, radius) = box_sphere(&held.bounds);
        Some(WorldPart {
            mesh,
            centre,
            radius,
        })
    }
}

/// The sphere through a box's corners.
fn box_sphere(b: &Aabb) -> ([f32; 3], f32) {
    let centre = [0, 1, 2].map(|k| 0.5 * (b.min[k] + b.max[k]));
    let radius = (0..3)
        .map(|k| (b.max[k] - centre[k]).powi(2))
        .sum::<f32>()
        .sqrt();
    (centre, radius)
}

/// Why an object shadow has no sun tile. It keeps retail's mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CasterRefusal {
    /// The ground-shadow branch `0x00032ce0`: the design keeps it.
    Creature,
    /// The caster is not an instance of the view.
    NoInstance,
    /// The instance has no node matrices, or one is not finite.
    NoNodes,
    /// No model is loaded for the instance.
    NoModel,
    /// Its layers read no projection.
    NoDirection,
    /// Its layer 11 read no weight.
    NoWeight,
    /// The weight is at or under [`DRAW_THRESHOLD`]: retail draws nothing.
    Faint,
    /// The skinned mesh has no triangle.
    Empty,
    /// Its layer 11 is not in the scene whole, or has no entry: what
    /// retail's receivers draw is not known.
    NoReceivers,
    /// A layer-11 receiver is a structure cluster's or an instanced
    /// placement's part the world receivers do not hold: no world is
    /// offered for the scene's BSP, or it has no such opaque part.
    WorldReceiver,
}

/// What a receiver is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReceiverKey {
    /// An object, by its handle.
    Object(InstanceKey),
    /// A structure cluster's or placement's part.
    World(Owner, u32),
}

/// One receiver of an object shadow's tile, in world space.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceiverMesh {
    pub key: ReceiverKey,
    /// An object's is skinned for this scene. A structure part's is the
    /// world's own, the same allocation every frame while that world is
    /// offered.
    pub mesh: Arc<CasterMesh>,
    pub centre: [f32; 3],
    pub radius: f32,
}

/// What object shadow `shadow` (into `scene.object_shadows`) draws its
/// receivers on, as layer 11 lists them: each object once, skinned like
/// a caster, and each structure part once, from `world`. Refused when
/// the layer is not in the scene whole, when an object entry is not an
/// instance of the view with nodes and a loaded model, or when `world`
/// does not hold a structure entry's part.
pub fn receivers(
    scene: &FrameScene,
    shadow: usize,
    models: &dyn CasterModels,
    world: Option<&dyn WorldReceivers>,
) -> Result<Vec<ReceiverMesh>, CasterRefusal> {
    let o = scene
        .object_shadows
        .get(shadow)
        .ok_or(CasterRefusal::NoReceivers)?;
    let v = scene
        .views
        .get(o.view as usize)
        .ok_or(CasterRefusal::NoInstance)?;
    let group = scene
        .shadow_groups_of(o)
        .iter()
        .find(|g| g.layer == 11 && g.whole())
        .ok_or(CasterRefusal::NoReceivers)?;
    let entries = scene.entries_of(group);
    if entries.is_empty() {
        return Err(CasterRefusal::NoReceivers);
    }
    let instances = scene.instances_of(v);
    let mut out: Vec<ReceiverMesh> = Vec::new();
    for entry in entries {
        let part = u32::from(entry.stream.part);
        let receiver = match entry.owner {
            LayerOwner::Object(key) => ReceiverKey::Object(key),
            LayerOwner::Cluster(c) => ReceiverKey::World(Owner::Cluster(u32::from(c)), part),
            LayerOwner::Placement(p) => ReceiverKey::World(Owner::Instance(u32::from(p)), part),
        };
        if out.iter().any(|r| r.key == receiver) {
            continue;
        }
        let key = match receiver {
            ReceiverKey::Object(key) => key,
            ReceiverKey::World(owner, part) => {
                let held = world
                    .and_then(|w| w.part(owner, part))
                    .ok_or(CasterRefusal::WorldReceiver)?;
                out.push(ReceiverMesh {
                    key: receiver,
                    mesh: held.mesh,
                    centre: held.centre,
                    radius: held.radius,
                });
                continue;
            }
        };
        let instance = instances
            .iter()
            .find(|i| i.key == key)
            .ok_or(CasterRefusal::NoInstance)?;
        let nodes = scene.nodes_of(instance);
        if nodes.is_empty() || !nodes.iter().all(NodeMatrix::is_finite) {
            return Err(CasterRefusal::NoNodes);
        }
        let loaded = models
            .model(instance.definition)
            .ok_or(CasterRefusal::NoModel)?;
        let mesh = skin(loaded, nodes);
        if mesh.indices.is_empty() {
            return Err(CasterRefusal::Empty);
        }
        let (centre, radius) = instance.sphere;
        out.push(ReceiverMesh {
            key: receiver,
            mesh: Arc::new(mesh),
            centre,
            radius,
        });
    }
    Ok(out)
}

/// A caster's world-space triangles, for `sun_tiles_gpu::SunMesh::new`.
/// The indices before the first of `cutouts` are solid; each cutout range
/// follows, to the end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CasterMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// The model's texture coordinate at each vertex, when it has
    /// `cutouts` (empty for a structure part).
    pub uvs: Vec<[f32; 2]>,
    /// The alpha-tested materials' triangles, after the solid ones.
    pub cutouts: Vec<CutoutRange>,
}

/// One admitted object shadow.
#[derive(Clone, Debug, PartialEq)]
pub struct Admitted {
    /// Into `FrameScene::object_shadows`.
    pub shadow: usize,
    pub caster: SunCaster,
    pub mesh: CasterMesh,
}

/// A view's object shadows, admitted and refused, in the guest's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gathered {
    pub admitted: Vec<Admitted>,
    /// Into `FrameScene::object_shadows`, with the cause.
    pub refused: Vec<(usize, CasterRefusal)>,
}

impl Gathered {
    pub fn casters(&self) -> Vec<SunCaster> {
        self.admitted.iter().map(|a| a.caster).collect()
    }

    /// Whether object shadow `shadow` has a tile candidate: the frame
    /// draws its tile in place of retail's mask.
    pub fn admits(&self, shadow: usize) -> bool {
        self.admitted.iter().any(|a| a.shadow == shadow)
    }
}

/// A sphere's diameter in pixels of a view `height` pixels tall, under
/// `view`'s perspective camera.
pub fn view_diameter(view: &View, height: u32, centre: [f32; 3], radius: f32) -> f32 {
    camera_diameter(&view.camera, height, centre, radius)
}

/// [`view_diameter`] under `c`, an eye's off-centre lens included: the
/// half height is `1 / ys` of its `projection_xy`.
pub fn camera_diameter(c: &RenderCamera, height: u32, centre: [f32; 3], radius: f32) -> f32 {
    // The ranked shadow rows use absolute depth. A caster behind the eye
    // still has a finite apparent size for choosing its tile.
    let depth = c.depth_of(centre).abs().max(c.near.max(1e-3));
    let half = match c.projection_xy {
        Some([_, ys, ..]) if ys.is_finite() && ys > 0.0 => 1.0 / ys,
        _ => (0.5 * c.fov).tan(),
    }
    .max(1e-6);
    radius * height as f32 / (depth * half)
}

/// A caster's diameter for its tile when `sights` all draw (both eyes of
/// a two-eye draw, or the one camera of a flat one): the largest among
/// the sights it stands in front of, so the eye that sees it nearest sets
/// its texels; a caster behind every sight (an offscreen caster whose
/// shadow reaches the view) takes the smallest, as the ground it shades
/// is seen no nearer than that.
pub fn sight_diameter(sights: &[RenderCamera], height: u32, centre: [f32; 3], radius: f32) -> f32 {
    let ahead = sights
        .iter()
        .filter(|c| c.depth_of(centre) > c.near)
        .map(|c| camera_diameter(c, height, centre, radius))
        .fold(None, |m: Option<f32>, d| Some(m.map_or(d, |m| m.max(d))));
    ahead.unwrap_or_else(|| {
        sights
            .iter()
            .map(|c| camera_diameter(c, height, centre, radius))
            .fold(f32::INFINITY, f32::min)
            .min(f32::MAX)
    })
}

/// A caster triangle with a vertex farther than this many radii from its
/// sphere's centre is left out of its mesh ([`skin_within`]).
pub const FAR_RADII: f32 = 1.5;

/// What [`skin_within`] made of a model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skinned {
    pub mesh: CasterMesh,
    /// Triangles left out for a vertex [`placed`] cannot place.
    pub unplaced: u32,
    /// Triangles left out for a vertex beyond [`FAR_RADII`] radii of the
    /// sphere.
    pub far: u32,
}

/// `model` skinned by `nodes`: its opaque parts in world space. A
/// triangle with a vertex [`placed`] cannot place is left out (logged
/// once): skinned, it would reach to the world origin, a long
/// streak of shadow across the view.
pub fn skin(source: &Model, nodes: &[NodeMatrix]) -> CasterMesh {
    let skinned = skin_within(source, nodes, None);
    log_unplaced(skinned.unplaced);
    skinned.mesh
}

fn log_unplaced(unplaced: u32) {
    if unplaced != 0 {
        logging::error_once!(
            target: "native_render",
            "object shadows: a skinned mesh has triangles weighted on a node matrix the scene does not hold or no build wrote (all axes zero); {unplaced} left out of its shadow, not drawn to the world origin"
        );
    }
}

/// [`skin`] for a caster whose tile is fitted to `sphere` (centre,
/// radius): a triangle with a vertex beyond [`FAR_RADII`] radii of it is
/// also left out and counted. The tile's depth covers the sphere alone, so
/// such a triangle is clipped, and a long one (a vertex weighted wrongly,
/// a stretched part) draws a straight stripe of coverage across the tile
/// that the receivers read as a long dark band. Nothing is logged here;
/// the caller reports what was left out ([`report_skin`]).
pub fn skin_within(source: &Model, nodes: &[NodeMatrix], sphere: Option<([f32; 3], f32)>) -> Skinned {
    skin_cut(source, &[], nodes, sphere)
}

/// [`skin_within`] with the model's alpha tests by material
/// ([`CasterModels::cutouts`]): an alpha-tested material's triangles go
/// after the solid ones, a [`CutoutRange`] for each cutout, and every
/// vertex keeps its texture coordinate.
pub fn skin_cut(
    source: &Model,
    cutouts: &[Option<Arc<Cutout>>],
    nodes: &[NodeMatrix],
    sphere: Option<([f32; 3], f32)>,
) -> Skinned {
    let mut cut: Vec<(Arc<Cutout>, Vec<u32>)> = Vec::new();
    let reach = sphere
        .filter(|(c, r)| r.is_finite() && *r > 0.0 && c.iter().all(|v| v.is_finite()))
        .map(|(c, r)| (c, (FAR_RADII * r).powi(2)));
    let mut out = Skinned::default();
    let mut remap = vec![u32::MAX; source.vertices.len()];
    for draw in &source.draws {
        let cutout = cutouts.get(usize::from(draw.material)).cloned().flatten();
        let start = draw.first_index as usize;
        let end = start
            .saturating_add(draw.index_count as usize)
            .min(source.indices.len());
        for tri in source.indices[start.min(end)..end].chunks_exact(3) {
            if tri.iter().any(|&i| i as usize >= source.vertices.len()) {
                continue;
            }
            if !tri.iter().all(|&i| placed(source, &source.vertices[i as usize], nodes)) {
                out.unplaced += 1;
                continue;
            }
            if let Some((c, limit)) = reach {
                let beyond = tri.iter().any(|&i| {
                    let p = source.skin(&source.vertices[i as usize], nodes);
                    // A vertex that skins to a NaN is far.
                    !((0..3).map(|k| (p[k] - c[k]).powi(2)).sum::<f32>() <= limit)
                });
                if beyond {
                    out.far += 1;
                    continue;
                }
            }
            let mut corners = [0u32; 3];
            for (corner, &i) in corners.iter_mut().zip(tri) {
                let slot = &mut remap[i as usize];
                if *slot == u32::MAX {
                    let v = &source.vertices[i as usize];
                    *slot = out.mesh.positions.len() as u32;
                    out.mesh.positions.push(source.skin(v, nodes));
                    out.mesh.normals.push(skin_normal(source, v, nodes));
                    out.mesh.uvs.push(v.uv);
                }
                *corner = *slot;
            }
            match &cutout {
                None => out.mesh.indices.extend(corners),
                Some(c) => match cut.iter_mut().find(|(held, _)| Arc::ptr_eq(held, c)) {
                    Some((_, run)) => run.extend(corners),
                    None => cut.push((Arc::clone(c), corners.to_vec())),
                },
            }
        }
    }
    for (cutout, run) in cut {
        let first = out.mesh.indices.len() as u32;
        out.mesh.indices.extend(&run);
        out.mesh.cutouts.push(CutoutRange { first, count: run.len() as u32, cutout });
    }
    out
}

/// The sphere a caster's tile is fitted to: the centre of `mesh`'s box
/// and the distance to its farthest vertex, padded a little so the
/// farthest vertex is not on the tile's edge; `None` for a mesh with no
/// vertex or a non-finite one. The sim's sphere is the object's own and
/// can be smaller than a posed body's reach or far larger than what is
/// drawn, so the tile is fitted to the triangles it holds: none is cut off
/// the tile, and none of its texels are wasted on empty space.
pub fn tight_sphere(mesh: &CasterMesh) -> Option<([f32; 3], f32)> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for p in &mesh.positions {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if mesh.positions.is_empty() || !lo.iter().chain(&hi).all(|v| v.is_finite()) {
        return None;
    }
    let centre = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
    let farthest = mesh
        .positions
        .iter()
        .map(|p| (0..3).map(|k| (p[k] - centre[k]).powi(2)).sum::<f32>())
        .fold(0.0f32, f32::max);
    Some((centre, farthest.sqrt() * 1.01 + 1e-3))
}

/// Models whose far triangles have been reported, by definition datum.
static REPORTED: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Whether `definition`'s far triangles are reported now: the first time
/// only, per model.
fn first_report(definition: u32) -> bool {
    let mut seen = REPORTED.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&definition) {
        return false;
    }
    seen.push(definition);
    true
}

/// Reports what [`skin_within`] left out of `definition`'s caster mesh:
/// the unplaced triangles (once for any model) and, once per model, the
/// far ones as a gap naming it.
pub fn report_skin(definition: u32, skinned: &Skinned) {
    log_unplaced(skinned.unplaced);
    if skinned.far != 0 && first_report(definition) {
        logging::gap!(
            (),
            "object shadows: model {definition:#010x} has {} triangles with a vertex beyond {FAR_RADII} radii of its caster's sphere; they are left out of its shadow",
            skinned.far
        );
    }
}

/// Whether every node `v` is weighted on has a matrix in `nodes` that a
/// build wrote, and an inverse rest frame. A matrix past the scene's
/// nodes, or one whose three axes are all zero (never written: a built
/// node, even one scaled to nothing, keeps unit axes), sends the
/// vertex's share to the world origin ([`Model::skin`]).
fn placed(source: &Model, v: &crate::model::ModelVertex, nodes: &[NodeMatrix]) -> bool {
    let mut all = true;
    source.influences(v, |i, _| {
        all &= source.inverse_binds.get(i).is_some()
            && nodes
                .get(i)
                .is_some_and(|n| [n.forward, n.left, n.up].iter().any(|axis| axis.iter().any(|&c| c != 0.0)));
    });
    all
}

/// A vertex normal through its nodes' rotations, as [`Model::skin`] does
/// a position.
fn skin_normal(source: &Model, v: &crate::model::ModelVertex, nodes: &[NodeMatrix]) -> [f32; 3] {
    let mut out = [0.0; 3];
    source.influences(v, |i, w| {
        let (Some(n), Some(inv)) = (nodes.get(i), source.inverse_binds.get(i)) else {
            return;
        };
        let r = n.vector(inv.vector(v.normal));
        for c in 0..3 {
            out[c] += w * r[c];
        }
    });
    out
}

/// The object shadows of view `view` (an index into `scene.views`) as
/// sun tile casters, for a view `height` pixels tall.
pub fn gather(scene: &FrameScene, view: u32, height: u32, models: &dyn CasterModels) -> Gathered {
    let mut out = Gathered::default();
    let Some(v) = scene.views.get(view as usize) else {
        return out;
    };
    let first = scene.object_shadows.partition_point(|o| o.view < view);
    let instances = scene.instances_of(v);
    for (k, shadow) in scene.object_shadows_of(view).iter().enumerate() {
        let index = first + k;
        let admitted = (|| {
            if shadow.creature {
                return Err(CasterRefusal::Creature);
            }
            let key = shadow.caster();
            let (definition, sphere, nodes) =
                if let Some(i) = instances.iter().find(|i| i.key == key) {
                    (i.definition, i.sphere, scene.nodes_of(i))
                } else {
                    let (_, c) = scene
                        .nearby_casters
                        .iter()
                        .find(|(v, c)| *v == view && c.handle == key.0)
                        .ok_or(CasterRefusal::NoInstance)?;
                    (c.definition, c.sphere, c.nodes.as_slice())
                };
            if nodes.is_empty() || !nodes.iter().all(NodeMatrix::is_finite) {
                return Err(CasterRefusal::NoNodes);
            }
            let loaded = models.model(definition).ok_or(CasterRefusal::NoModel)?;
            let towards_light = shadow
                .towards_light(scene)
                .ok_or(CasterRefusal::NoDirection)?;
            let weight = shadow.weight().ok_or(CasterRefusal::NoWeight)?;
            // Anything not above the threshold is refused, a NaN weight too.
            if weight.partial_cmp(&DRAW_THRESHOLD) != Some(std::cmp::Ordering::Greater) {
                return Err(CasterRefusal::Faint);
            }
            let skinned = skin_within(loaded, nodes, Some(sphere));
            report_skin(definition, &skinned);
            let mesh = skinned.mesh;
            if mesh.indices.is_empty() {
                return Err(CasterRefusal::Empty);
            }
            let (centre, radius) = sphere;
            let words: &[f32] = bytemuck::cast_slice(nodes);
            Ok(Admitted {
                shadow: index,
                caster: SunCaster {
                    id: u64::from(key.0),
                    centre,
                    radius,
                    screen_diameter: view_diameter(v, height, centre, radius),
                    towards_light,
                    strength: weight.min(1.0),
                    rows: floats_hash(words),
                },
                mesh,
            })
        })();
        match admitted {
            Ok(a) => out.admitted.push(a),
            Err(cause) => out.refused.push((index, cause)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelDraw, ModelVertex};
    use frame_scene::{
        GroupSite, InstanceInput, InstanceKey, LightBinding, LightEntry, LightGroup, LightPose,
        LightStream, PROJECTION_ROWS, RenderCamera, Row, SceneBuilder, SceneId, Stamp, Topology,
        ViewKey, ViewKind,
    };
    use std::collections::HashMap;

    struct Models(HashMap<u32, Model>);

    impl CasterModels for Models {
        fn model(&self, definition: u32) -> Option<&Model> {
            self.0.get(&definition)
        }
    }

    const DEFINITION: u32 = 0xe500_0001;

    /// One triangle on node 0, its normal up.
    fn triangle_model() -> Model {
        let v = |p: [f32; 3]| ModelVertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            nodes: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        Model {
            vertices: vec![v([0.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 1.0, 0.0])],
            indices: vec![0, 1, 2],
            draws: vec![ModelDraw {
                material: 0,
                first_index: 0,
                index_count: 3,
            }],
            inverse_binds: vec![NodeMatrix::IDENTITY],
            ..Default::default()
        }
    }

    /// A vertex weighted on a node no build wrote (all zeros) or one past
    /// the scene's nodes would skin to the world origin: its triangles
    /// are left out, the others kept.
    #[test]
    fn a_triangle_on_an_unwritten_or_missing_node_is_left_out_of_the_mesh() {
        let mut model = triangle_model();
        // A second triangle, its far corner on node 1.
        let mut far = model.vertices[1];
        far.nodes = [1, 0, 0, 0];
        model.vertices.push(far);
        model.indices.extend([0, 2, 3]);
        model.draws[0].index_count = 6;
        model.inverse_binds.push(NodeMatrix::IDENTITY);
        let at = |x: f32| NodeMatrix { position: [x, 0.0, 0.0], ..NodeMatrix::IDENTITY };
        let unwritten = NodeMatrix { scale: 0.0, forward: [0.0; 3], left: [0.0; 3], up: [0.0; 3], position: [0.0; 3] };

        let both = skin(&model, &[at(10.0), at(20.0)]);
        assert_eq!(both.indices.len(), 6);
        assert!(both.positions.iter().all(|p| p[0] >= 10.0), "{:?}", both.positions);

        for nodes in [vec![at(10.0), unwritten], vec![at(10.0)]] {
            let mesh = skin(&model, &nodes);
            assert_eq!(mesh.indices.len(), 3, "only the triangle on node 0");
            assert!(
                mesh.positions.iter().all(|p| p[0] >= 10.0),
                "no corner at the origin: {:?}",
                mesh.positions
            );
        }

        // A node scaled to nothing is written: its triangle stays, at the node.
        let hidden = NodeMatrix { scale: 0.0, ..at(20.0) };
        assert_eq!(skin(&model, &[at(10.0), hidden]).indices.len(), 6);
    }

    /// An alpha-tested material's triangles follow the solid ones as one
    /// run, and every kept vertex carries its texture coordinate.
    #[test]
    fn an_alpha_tested_materials_triangles_run_after_the_solid_ones() {
        let mut model = triangle_model();
        model.vertices[1].uv = [1.0, 0.0];
        model.indices.extend([0, 2, 1]);
        model.draws = vec![
            ModelDraw { material: 1, first_index: 0, index_count: 3 },
            ModelDraw { material: 0, first_index: 3, index_count: 3 },
        ];
        let cutout = Arc::new(Cutout {
            map: CutoutMap {
                width: 2,
                height: 1,
                alpha: vec![0, 255],
                transform: [1.0, 1.0, 0.0, 0.0],
                address: [CutoutAddress::Clamp; 2],
                linear: false,
            },
            multiply: None,
            compare: AlphaCompare::Greater,
            reference: 127,
        });
        let out = skin_cut(&model, &[None, Some(Arc::clone(&cutout))], &[NodeMatrix::IDENTITY], None);
        assert_eq!(out.mesh.indices, vec![0, 2, 1, 0, 1, 2], "the solid triangle first");
        assert_eq!(out.mesh.cutouts, vec![CutoutRange { first: 3, count: 3, cutout: Arc::clone(&cutout) }]);
        assert_eq!(out.mesh.uvs.len(), out.mesh.positions.len());
        assert_eq!(out.mesh.uvs[1], [1.0, 0.0]);
        // Without cutouts every triangle is solid.
        let solid = skin_cut(&model, &[], &[NodeMatrix::IDENTITY], None);
        assert!(solid.mesh.cutouts.is_empty());
        assert_eq!(solid.mesh.indices.len(), 6);
        // The test: texel 0 (alpha 0) fails `Greater 127`, texel 1 passes.
        assert!(!cutout.covers([0.25, 0.5]));
        assert!(cutout.covers([0.75, 0.5]));
        assert!(!cutout.covers([-3.0, 0.5]), "clamped to texel 0");
    }

    #[test]
    fn cutout_filters_each_transformed_map_before_testing_the_product() {
        let map = CutoutMap {
            width: 2,
            height: 1,
            alpha: vec![0, 255],
            transform: [2.0, 1.0, -0.25, 0.0],
            address: [CutoutAddress::Repeat; 2],
            linear: true,
        };
        let other = CutoutMap {
            width: 1,
            height: 2,
            alpha: vec![255, 0],
            transform: [1.0, 2.0, 0.0, -0.25],
            address: [CutoutAddress::Clamp; 2],
            linear: true,
        };
        let cut = Cutout { map, multiply: Some(other), compare: AlphaCompare::Greater, reference: 127 };
        assert!(cut.covers([0.375, 0.25]), "half alpha times one passes");
        assert!(!cut.covers([0.40625, 0.34375]), "two individually passing 5/8 samples multiply below half");
        assert!(cut.covers([0.4375, 0.3125]), "two 3/4 samples multiply above half");
        assert!(cut.covers([-0.0625, -0.25]), "U repeats and V clamps independently");
    }

    /// The triangle model with a second triangle whose far corner is
    /// `reach` along x from the first's origin.
    fn long_triangle_model(reach: f32) -> Model {
        let mut model = triangle_model();
        let mut far = model.vertices[1];
        far.position = [reach, 0.0, 0.0];
        model.vertices.push(far);
        model.indices.extend([0, 2, 3]);
        model.draws[0].index_count = 6;
        model
    }

    /// A triangle with a vertex beyond 1.5 radii of the caster's sphere is
    /// left out and counted: a tile covers the sphere alone, and the
    /// triangle would draw a straight stripe across it. One inside, or any
    /// at all without a sphere, is kept.
    #[test]
    fn a_triangle_beyond_one_and_a_half_radii_of_the_sphere_is_dropped_and_counted() {
        let model = long_triangle_model(100.0);
        let nodes = [NodeMatrix::IDENTITY];
        // A unit sphere on the near triangle: the far corner is 100 away.
        let kept = skin_within(&model, &nodes, Some(([0.3, 0.3, 0.0], 1.0)));
        assert_eq!((kept.mesh.indices.len(), kept.far, kept.unplaced), (3, 1, 0));
        assert!(kept.mesh.positions.iter().all(|p| p[0] <= 1.0), "{:?}", kept.mesh.positions);
        assert_eq!(skin_within(&model, &nodes, None).mesh.indices.len(), 6, "no sphere, no guard");
        assert_eq!(skin(&model, &nodes).indices.len(), 6);
        // A sphere that holds both triangles: 1.5 radii of 70 reaches 100.
        let big = skin_within(&model, &nodes, Some(([50.0, 0.0, 0.0], 70.0)));
        assert_eq!((big.mesh.indices.len(), big.far), (6, 0));
        // The line is 1.5 radii exactly: kept at it, dropped past it.
        let edge = long_triangle_model(1.5);
        assert_eq!(skin_within(&edge, &nodes, Some(([0.0; 3], 1.0))).far, 0);
        assert_eq!(skin_within(&edge, &nodes, Some(([0.0; 3], 0.99))).far, 1);
        // A sphere that is not one guards nothing.
        for bad in [([0.0; 3], 0.0), ([0.0; 3], f32::NAN), ([f32::NAN, 0.0, 0.0], 1.0)] {
            assert_eq!(skin_within(&model, &nodes, Some(bad)).far, 0, "{bad:?}");
        }
    }

    /// A model's far triangles are reported once, whatever count a later
    /// frame finds.
    #[test]
    fn far_triangles_are_reported_once_per_model() {
        assert!(first_report(0xe5ff_0001));
        assert!(!first_report(0xe5ff_0001));
        assert!(first_report(0xe5ff_0002), "another model");
        // Nothing to report: no gap (a gap panics under the test runner).
        report_skin(0xe5ff_0003, &Skinned::default());
        assert!(first_report(0xe5ff_0003), "a clean model has not been reported");
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: std::f32::consts::FRAC_PI_2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    fn projection(c41: [f32; 3]) -> Option<[[u32; 4]; PROJECTION_ROWS]> {
        let mut p = [[0u32; 4]; PROJECTION_ROWS];
        p[1] = [c41[0].to_bits(), c41[1].to_bits(), c41[2].to_bits(), 0];
        Some(p)
    }

    /// A view with instances `keys` at x = 10, each moved up a unit, and
    /// object shadows for `shadows` (caster handle, creature, weight).
    fn shadow_scene(keys: &[u32], shadows: &[(u32, bool, Option<f32>)]) -> FrameScene {
        shadow_scene_on(keys, shadows, &[])
    }

    /// An entry of a layer 11 drawn on `owner`.
    fn receiver_entry(owner: LayerOwner) -> (LightEntry, Vec<Row>) {
        let entry = LightEntry {
            slot: 0,
            record: 0,
            owner,
            model: 0,
            stream: LightStream {
                section: 0,
                part: 0,
                vertex_class: 0,
                first_index: 0,
                index_count: 3,
                topology: Topology::List,
            },
            pose: LightPose::World,
            binding: LightBinding {
                shader: 0,
                selector: 0,
                variant: 0,
                implementation: 3,
            },
            state: Default::default(),
            subparts: None,
        };
        (entry, Vec::new())
    }

    /// [`shadow_scene`], each shadow's layer 11 drawn on `on`.
    fn shadow_scene_on(
        keys: &[u32],
        shadows: &[(u32, bool, Option<f32>)],
        on: &[LayerOwner],
    ) -> FrameScene {
        let entries: Vec<_> = on.iter().map(|&o| receiver_entry(o)).collect();
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey {
                kind: ViewKind::Game,
                player: 0,
                view: 0,
            },
            camera(),
        )
        .unwrap();
        let nodes = [NodeMatrix {
            position: [10.0, 0.0, 1.0],
            ..NodeMatrix::IDENTITY
        }];
        for &key in keys {
            b.push_instance(InstanceInput {
                key: InstanceKey(key),
                definition: DEFINITION,
                model: 0xe600_0002,
                nodes: &nodes,
                sphere: ([10.5, 0.5, 1.0], 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap();
        }
        for &(caster, creature, weight) in shadows {
            b.push_object_shadow([caster, 0x3f80_0000], creature)
                .unwrap();
            let group = LightGroup {
                light: 0,
                layer: 11,
                site: GroupSite::ObjectShadow,
                projection: projection([1.0, 0.0, 1.0]),
                pass: None,
                entries: 0..0,
                remainder: 0,
            };
            b.push_shadow_group(group, &entries).unwrap();
            if let Some(w) = weight {
                b.set_shadow_weight(w).unwrap();
            }
        }
        (*b.seal(Stamp::default()).unwrap()).clone()
    }

    #[test]
    fn a_drawn_object_shadow_becomes_a_skinned_caster_with_its_light() {
        let models = Models(HashMap::from([(DEFINITION, triangle_model())]));
        let s = shadow_scene(&[0x8001_0001], &[(0x8001_0001, false, Some(0.75))]);
        let got = gather(&s, 0, 480, &models);
        assert!(got.refused.is_empty(), "{:?}", got.refused);
        assert!(got.admits(0));
        let a = &got.admitted[0];
        assert_eq!(a.caster.id, 0x8001_0001);
        assert_eq!(a.caster.towards_light, [1.0, 0.0, 1.0]);
        assert_eq!(a.caster.strength, 0.75);
        assert_eq!(
            a.mesh.positions,
            [[10.0, 0.0, 1.0], [11.0, 0.0, 1.0], [10.0, 1.0, 1.0]]
        );
        assert_eq!(a.mesh.normals, [[0.0, 0.0, 1.0]; 3]);
        assert_eq!(a.mesh.indices, [0, 1, 2]);
        // A unit sphere 10.5 units ahead under a 90-degree view, 480 tall.
        assert!(
            (a.caster.screen_diameter - 480.0 / 10.5).abs() < 0.01,
            "{}",
            a.caster.screen_diameter
        );
    }

    #[test]
    fn same_rows_hash_the_same_and_moved_rows_do_not() {
        let models = Models(HashMap::from([(DEFINITION, triangle_model())]));
        let s = shadow_scene(&[1], &[(1, false, Some(0.75))]);
        let a = gather(&s, 0, 480, &models).admitted[0].caster.rows;
        assert_eq!(gather(&s, 0, 480, &models).admitted[0].caster.rows, a);
        let mut moved = s.clone();
        moved.nodes[0].position[2] = 1.5;
        assert_ne!(gather(&moved, 0, 480, &models).admitted[0].caster.rows, a);
    }

    /// A shadow's receivers are its layer 11's objects, each once, skinned.
    #[test]
    fn receivers_are_layer_11s_objects() {
        let models = Models(HashMap::from([(DEFINITION, triangle_model())]));
        let objects = [
            LayerOwner::Object(InstanceKey(1)),
            LayerOwner::Object(InstanceKey(2)),
            LayerOwner::Object(InstanceKey(1)),
        ];
        let s = shadow_scene_on(&[1, 2], &[(1, false, Some(0.5))], &objects);
        let got = receivers(&s, 0, &models, None).unwrap();
        assert_eq!(
            got.iter().map(|r| r.key).collect::<Vec<_>>(),
            [
                ReceiverKey::Object(InstanceKey(1)),
                ReceiverKey::Object(InstanceKey(2))
            ]
        );
        assert_eq!(got[0].mesh.positions[0], [10.0, 0.0, 1.0]);
        assert_eq!((got[0].centre, got[0].radius), ([10.5, 0.5, 1.0], 1.0));
        let s = shadow_scene(&[1], &[(1, false, Some(0.5))]);
        assert_eq!(
            receivers(&s, 0, &models, None),
            Err(CasterRefusal::NoReceivers)
        );
        let s = shadow_scene_on(&[1], &[(1, false, Some(0.5))], &objects[1..2]);
        assert_eq!(
            receivers(&s, 0, &models, None),
            Err(CasterRefusal::NoInstance)
        );
    }

    /// A world of two sections: cluster 4's part 1 a unit quad at z = 0
    /// (part 0 transparent), and placement 2's part 0 the same quad moved
    /// to x = 5 and turned a quarter about z.
    fn two_section_world() -> World {
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        let quad = |transparent_first: bool| SectionInput {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
            uvs: vec![[0.0; 2]; 4],
            normals: vec![[1.0, 0.0, 0.0]; 4],
            parts: if transparent_first {
                vec![
                    PartInput {
                        material: 1,
                        transparent: true,
                        triangles: vec![[0, 1, 2]],
                    },
                    PartInput {
                        material: 0,
                        transparent: false,
                        triangles: vec![[0, 1, 2], [1, 3, 2]],
                    },
                ]
            } else {
                vec![PartInput {
                    material: 0,
                    transparent: false,
                    triangles: vec![[0, 1, 2]],
                }]
            },
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(4), &quad(true), &Placement::IDENTITY, None);
        let turned = Placement {
            scale: 1.0,
            basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            position: [5.0, 0.0, 0.0],
        };
        b.add_section(Owner::Instance(2), &quad(false), &turned, None);
        b.finish()
    }

    /// Cluster and placement entries draw on the world's own parts, placed,
    /// each once and the same mesh every ask; a part the world does not
    /// hold, a transparent one, or no world at all refuses the shadow by
    /// name.
    #[test]
    fn world_entries_receive_from_the_loaded_structure() {
        let models = Models(HashMap::from([(DEFINITION, triangle_model())]));
        let world = SunWorld::new(&two_section_world());
        let entry = |owner, part| {
            let (mut e, rows) = receiver_entry(owner);
            e.stream.part = part;
            (e, rows)
        };
        let scene_with = |on: &[(LayerOwner, u8)]| {
            let mut s = shadow_scene_on(&[1], &[(1, false, Some(0.5))], &[]);
            let start = s.light_entries.len() as u32;
            for &(owner, part) in on {
                s.light_entries.push(entry(owner, part).0);
            }
            s.shadow_groups[0].entries = start..s.light_entries.len() as u32;
            s
        };
        let s = scene_with(&[
            (LayerOwner::Cluster(4), 1),
            (LayerOwner::Placement(2), 0),
            (LayerOwner::Cluster(4), 1),
            (LayerOwner::Object(InstanceKey(1)), 0),
        ]);
        let got = receivers(&s, 0, &models, Some(&world)).unwrap();
        assert_eq!(
            got.iter().map(|r| r.key).collect::<Vec<_>>(),
            [
                ReceiverKey::World(Owner::Cluster(4), 1),
                ReceiverKey::World(Owner::Instance(2), 0),
                ReceiverKey::Object(InstanceKey(1)),
            ]
        );
        let cluster = &got[0];
        assert_eq!(
            cluster.mesh.indices.len(),
            6,
            "the opaque part's two triangles"
        );
        assert_eq!(cluster.mesh.positions.len(), 4);
        assert_eq!(cluster.mesh.normals[0], [1.0, 0.0, 0.0]);
        assert_eq!(cluster.centre, [0.5, 0.5, 0.0]);
        assert!((cluster.radius - 0.5f32.sqrt()).abs() < 1e-6);
        let placed = &got[1];
        assert_eq!(
            placed.mesh.positions,
            [[5.0, 0.0, 0.0], [5.0, 1.0, 0.0], [4.0, 0.0, 0.0]],
            "placed by the placement's transform"
        );
        assert_eq!(placed.mesh.normals[0], [0.0, 1.0, 0.0], "and turned");
        let again = receivers(&s, 0, &models, Some(&world)).unwrap();
        assert!(Arc::ptr_eq(&again[0].mesh, &cluster.mesh), "built once");

        for missing in [(LayerOwner::Cluster(4), 0), (LayerOwner::Cluster(5), 1)] {
            let s = scene_with(&[missing]);
            assert_eq!(
                receivers(&s, 0, &models, Some(&world)),
                Err(CasterRefusal::WorldReceiver),
                "{missing:?}"
            );
        }
        let s = scene_with(&[(LayerOwner::Cluster(4), 1)]);
        assert_eq!(
            receivers(&s, 0, &models, None),
            Err(CasterRefusal::WorldReceiver)
        );
    }

    /// A tile reaches the view's placements as well as its clusters'
    /// parts: a caster over placement 2 shadows it only when the view's
    /// placements are asked for.
    #[test]
    fn a_shadow_falls_on_the_views_placements_as_well_as_its_clusters() {
        let world = SunWorld::new(&two_section_world());
        let caster = |x: f32| SunCaster {
            id: 1,
            centre: [x, 0.5, 2.0],
            radius: 1.0,
            screen_diameter: 100.0,
            towards_light: [0.0, 0.0, 1.0],
            strength: 0.5,
            rows: 0,
        };
        let keys = |parts: Vec<ReceiverMesh>| parts.into_iter().map(|r| r.key).collect::<Vec<_>>();
        assert_eq!(keys(world.shadow_parts(&[4], &[2], &caster(0.5))), [ReceiverKey::World(Owner::Cluster(4), 1)]);
        assert!(world.shadow_parts(&[4], &[], &caster(4.5)).is_empty(), "no placement is asked for");
        assert_eq!(
            keys(world.shadow_parts(&[4], &[2], &caster(4.5))),
            [ReceiverKey::World(Owner::Instance(2), 0)]
        );
        assert!(world.shadow_parts(&[4], &[3], &caster(4.5)).is_empty(), "a placement the world does not hold");
    }

    /// The tile's sphere holds every vertex of the mesh, however far from
    /// the object's own sphere it reaches, and is empty for no mesh.
    #[test]
    fn the_tight_sphere_holds_every_vertex_of_the_mesh() {
        let mesh = CasterMesh {
            positions: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 2.0, 0.0], [1.0, 1.0, 3.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 1, 2, 3],
            ..Default::default()
        };
        let (centre, radius) = tight_sphere(&mesh).expect("a sphere");
        assert_eq!(centre, [2.0, 1.0, 1.5], "the box's centre");
        for p in &mesh.positions {
            let d = (0..3).map(|k| (p[k] - centre[k]).powi(2)).sum::<f32>().sqrt();
            assert!(d < radius, "{p:?} is inside by a margin: {d} < {radius}");
        }
        assert!(radius < 4.0, "and no wider than the reach: {radius}");
        assert_eq!(tight_sphere(&CasterMesh::default()), None);
        let nan = CasterMesh { positions: vec![[f32::NAN, 0.0, 0.0]], ..Default::default() };
        assert_eq!(tight_sphere(&nan), None);
    }

    /// A cone over a cluster's opaque part gathers it, as caster and
    /// receiver both; a cone elsewhere, or a cluster the view does not
    /// hold, gathers nothing.
    #[test]
    fn a_cone_gathers_the_structure_under_it() {
        let world = SunWorld::new(&two_section_world());
        let cone_at = |x: f32| crate::cone_shadows::Cone {
            apex: [x, 0.5, 6.0],
            axis: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            slopes: [0.25, 0.25],
            near: 0.5,
            far: 8.0,
        };
        let keys = |parts: Vec<ReceiverMesh>| parts.into_iter().map(|r| r.key).collect::<Vec<_>>();
        assert_eq!(
            keys(world.cone_parts(&[4], &cone_at(0.5))),
            [ReceiverKey::World(Owner::Cluster(4), 1)]
        );
        assert!(world.cone_parts(&[4], &cone_at(20.0)).is_empty());
        assert!(world.cone_parts(&[5], &cone_at(0.5)).is_empty());
    }

    /// The render thread reads a map's world only for that map's scenes,
    /// and only while its BSP is the guest's.
    #[test]
    fn world_receivers_serve_only_their_maps_current_bsp() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let current = Arc::new(AtomicBool::new(true));
        let held = Arc::clone(&current);
        let world: SharedWorld = Arc::new(
            SunWorld::new(&two_section_world()).with_current(move || held.load(Ordering::Relaxed)),
        );
        set_world(0x5ca2_0001, Some(&world));
        assert!(world_for(0x5ca2_0001).is_some_and(|w| w.part(Owner::Cluster(4), 1).is_some()));
        assert!(world_for(0x5ca2_0002).is_none());
        current.store(false, Ordering::Relaxed);
        assert!(world_for(0x5ca2_0001).is_none(), "another BSP is active");
        current.store(true, Ordering::Relaxed);
        set_world(0x5ca2_0000, None);
        assert!(world_for(0x5ca2_0001).is_some());
        drop(world);
        assert!(world_for(0x5ca2_0001).is_none());
    }

    /// The render thread reads a map's caster models only for that map's
    /// scenes, and an older map's loader cannot withdraw a newer map's.
    #[test]
    fn caster_models_serve_only_their_maps_scenes() {
        let loaded: SharedModels =
            Arc::new(Models(HashMap::from([(DEFINITION, triangle_model())])));
        set_models(0x5ca1_0001, Some(&loaded));
        assert!(models_for(0x5ca1_0001).is_some_and(|m| m.model(DEFINITION).is_some()));
        assert!(models_for(0x5ca1_0002).is_none());
        set_models(0x5ca1_0000, None);
        assert!(models_for(0x5ca1_0001).is_some());
        let in_flight = models_for(0x5ca1_0001).unwrap();
        drop(loaded);
        assert!(in_flight.model(DEFINITION).is_some());
        drop(in_flight);
        assert!(models_for(0x5ca1_0001).is_none());
    }

    /// Each refused shadow names its cause and keeps retail's mask.
    #[test]
    fn every_other_object_shadow_is_refused_by_name() {
        let models = Models(HashMap::from([(DEFINITION, triangle_model())]));
        let s = shadow_scene(
            &[1, 2],
            &[
                (1, true, Some(0.75)),
                (9, false, Some(0.75)),
                (1, false, None),
                (2, false, Some(0.05)),
                (2, false, Some(0.5)),
            ],
        );
        let got = gather(&s, 0, 480, &models);
        assert_eq!(
            got.refused,
            [
                (0, CasterRefusal::Creature),
                (1, CasterRefusal::NoInstance),
                (2, CasterRefusal::NoWeight),
                (3, CasterRefusal::Faint)
            ]
        );
        assert!(!got.admits(0) && got.admits(4));
        let none = gather(&s, 0, 480, &Models(HashMap::new()));
        assert_eq!(
            none.refused[1..]
                .iter()
                .filter(|r| r.1 == CasterRefusal::NoModel)
                .count(),
            3
        );
        let mut flat = s.clone();
        for g in &mut flat.shadow_groups {
            g.projection = None;
        }
        assert_eq!(
            gather(&flat, 0, 480, &models).refused[4],
            (4, CasterRefusal::NoDirection)
        );
    }

    /// A pass whose one combiner stage puts `alpha` (a combiner input) in
    /// r0's alpha, `modes` its texture modes, under D3D's default final
    /// combiner.
    #[cfg(feature = "gpu")]
    #[allow(clippy::field_reassign_with_default)]
    fn alpha_pass(alpha: u8, modes: [u32; 4]) -> shaders::psh::PixelShaderDef {
        use shaders::psh::bits::*;
        let mut d = shaders::psh::PixelShaderDef::default();
        d.rgb_inputs[0] = inputs(REG_T0, ONE, 0, 0);
        d.rgb_outputs[0] = outputs(REG_R0, 0, 0, 0);
        d.alpha_inputs[0] = inputs(alpha, ONE, 0, 0);
        d.alpha_outputs[0] = outputs(REG_R0, 0, 0, 0);
        d.combiner_count = 1 | COUNT_UNIQUE_C0 | COUNT_UNIQUE_C1;
        d.texture_modes = texture_modes(modes);
        d.with_default_final_combiner(false, false)
    }

    #[cfg(feature = "gpu")]
    fn tested(reference: f32) -> (shaders::psh::PixelOptions, shaders::psh::interp::Uniforms) {
        let options = shaders::psh::PixelOptions {
            alpha_test: Some(shaders::psh::AlphaFunc::Greater),
            ..Default::default()
        };
        let uniforms = shaders::psh::interp::Uniforms { alpha_ref: [reference; 4], ..Default::default() };
        (options, uniforms)
    }

    /// A leaf's colour on stage 0 and its cutout in stage 1's alpha: the
    /// test reads stage 1, not the first stage that samples a bitmap (whose
    /// alpha, opaque everywhere, cast the card as a solid rectangle).
    #[cfg(feature = "gpu")]
    #[test]
    fn the_cutout_is_the_stage_whose_alpha_the_test_reads() {
        use shaders::psh::bits::*;
        let def = alpha_pass(REG_T1 | CHAN_ALPHA, [TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]);
        let (options, uniforms) = tested(127.0);
        assert_eq!(alpha_source(&def, &options, &uniforms, [true, true, false, false]), AlphaSource::Stage(1));
        // Stage 1 not a bitmap stage: nothing sampled decides the test,
        // and white passes it.
        assert_eq!(alpha_source(&def, &options, &uniforms, [true, false, false, false]), AlphaSource::Solid);
    }

    /// A test on an alpha no texture gives is uniform: the vertex's opaque
    /// alpha passes everywhere (solid), a zero alpha passes nowhere
    /// (nothing cast).
    #[cfg(feature = "gpu")]
    #[test]
    fn a_test_no_texture_decides_is_solid_or_empty() {
        use shaders::psh::bits::*;
        let modes = [TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE];
        let (options, uniforms) = tested(127.0);
        let vertex = alpha_pass(REG_V0 | CHAN_ALPHA, modes);
        assert_eq!(alpha_source(&vertex, &options, &uniforms, [true, true, false, false]), AlphaSource::Solid);
        let zero = alpha_pass(REG_ZERO, modes);
        assert_eq!(alpha_source(&zero, &options, &uniforms, [true, true, false, false]), AlphaSource::Empty);
        assert!(!Cutout::empty().covers([0.5, 0.5]));
    }

    /// A texkill on stage 2 with no render-state test cuts by stage 2.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_texkill_stage_is_the_cutout() {
        use shaders::psh::bits::*;
        let def = alpha_pass(REG_V0 | CHAN_ALPHA, [TEX_PROJECT2D, TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE]);
        let options = shaders::psh::PixelOptions { alpha_kill: [false, false, true, false], ..Default::default() };
        let uniforms = shaders::psh::interp::Uniforms::default();
        assert_eq!(alpha_source(&def, &options, &uniforms, [true, true, true, false]), AlphaSource::Stage(2));
    }
}
