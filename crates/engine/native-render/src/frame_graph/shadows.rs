//! Object shadows in the frame graph (docs/engine/native-render/native-renderer.md,
//! "Object shadows"). Each game view's casters are the scene's
//! (`FrameScene::nearby_casters`, from `scene_extract::layout::
//! nearby_casters` over the sim's objects): the roots in its frustum and
//! those outside it whose shadow reaches it. A view with a caster above
//! retail's draw threshold gets one stage before its first layer-7 stage
//! (`anchors`, where retail draws its object shadows; the view's
//! last opaque stage when it has no base layer).
//!
//! The stage is the sun tiles' pass (`sun_tiles_gpu::SunShadows`, the
//! design in docs/engine/native-render/lighting/vibey-lighting-sun.md): each caster's skinned
//! mesh is drawn into its tile of one depth atlas along its lighting
//! sample's direction, and its receivers multiply the scene's colour
//! against the tile at the guest's W-buffer depth. The tile is fitted to
//! the skinned mesh's own sphere ([`sun_casters::tight_sphere`]). The
//! frame's first stage plans every view's tiles, then skins and uploads
//! only the casters whose tiles the plan draws again; each stage then
//! draws its own view's receivers: the structure parts of the view's
//! clusters and placements (`sun_casters::WorldReceivers::shadow_parts`),
//! and nothing else. Retail projects an object's shadow on the environment
//! and never on objects, the caster's own body included; a body re-skinned
//! as a receiver also differs from the body the frame drew (another
//! variant, LOD and pose source), so its depth test drew dark streaks and
//! whole black bodies across characters.
//!
//! A scene with no caster models or no world receivers for its map
//! (`sun_casters::models_for`, `world_for`) draws no object shadow: the
//! map's objects or BSP have not loaded for it. Shadows Off
//! (`options::Shadows::Off`, a knob of the Lighting row: `shadows.source` 4) plans no stage, and
//! neither does the Dynamic lighting, whose cascades carry the casters.
//! Glamour on (Settings graphics.glamour) deepens each caster's strength
//! (`glamour::shadow_strength`; docs/engine/native-render/post/glamour.md,
//! "Depth and contact"); off, the strength is retail's.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use frame_scene::{D24_SCALE, FrameScene, LayerOwner, NodeMatrix, RenderCamera, View, ViewKind};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, GUEST, guest_rect, last_stages, nothing, texel_viewport};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};
use crate::lighting::Lighting;
use crate::model::Model;
use crate::options::Shadows;
use crate::sun_casters::{self, CasterMesh, DRAW_THRESHOLD, ReceiverMesh, SharedModels, SharedWorld, Skinned, WorldReceivers};
use crate::sun_tap;
use crate::sun_tiles::{ATLAS_EDGE, SunCaster, SunPlan, SunWork, floats_hash};
use crate::sun_tiles_gpu::{ReceiverPass, SunFrame, SunMesh, SunReceiver, SunShadows, TilePass};

/// How far towards the eye a receiver meets the scene's depth, in view
/// depth (world units): the receivers are skinned and projected apart
/// from the draws that laid the depth, so they differ by rounding.
pub const RECEIVER_DEPTH_BIAS: f32 = 0.005;

/// For each game view, the index of the op retail draws its object shadows
/// after and the view: the last stage of layers 3 to 5 in its opaque slot before its
/// first stage of layer 7 or above. A view with no such stage has none.
pub(crate) fn anchors(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    // View, the anchor so far, whether a layer from 7 up has been met.
    let mut views: Vec<(u8, Option<usize>, bool)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        if slot.slot != Slot::Opaque {
            continue;
        }
        let Some(layer) = stage.layer() else { continue };
        let at = match views.iter().position(|(v, _, _)| *v == slot.view) {
            Some(at) => at,
            None => {
                views.push((slot.view, None, false));
                views.len() - 1
            }
        };
        let (_, anchor, closed) = &mut views[at];
        if *closed {
            continue;
        }
        match layer {
            3..=5 => *anchor = Some(i),
            7.. => *closed = true,
            _ => {}
        }
    }
    views.into_iter().filter_map(|(view, anchor, _)| anchor.map(|i| (i, view))).collect()
}

/// The object-shadow stage of each game view with casters, by the index
/// of the op it follows ([`anchors`]). Empty when Shadows
/// is Off, the scene has no caster, or no caster models or world receivers are offered for its map.
/// The Dynamic `lighting` shadows objects in its cascades, which would
/// darken the same ground twice with these tiles: it plans none while the
/// cascades draw (`cascades`, [`crate::sun_world::cascades_live`]). A
/// level with no sun at all (no bundle and none in its sky) draws no
/// cascades under Dynamic and keeps these tiles.
/// `glamour`: the Glamour row is on, and the shadows are deepened.
pub(crate) fn plan(
    ops: &[FrameOp],
    cameras: &Cameras,
    scene: &Arc<FrameScene>,
    shadows: Shadows,
    lighting: Lighting,
    cascades: bool,
    glamour: bool,
) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    if shadows == Shadows::Off
        || (lighting == Lighting::Dynamic && cascades)
        || !scene.nearby_casters.iter().any(|(_, c)| casts(c.strength)) {
        return Vec::new();
    }
    let epoch = scene.id.map_epoch;
    let (Some(models), Some(world)) = (sun_casters::models_for(epoch), sun_casters::world_for(epoch)) else {
        return Vec::new();
    };
    // Before the view's first layer-7 stage, where retail draws its object
    // shadows; a view with no base layer takes its last opaque stage.
    let before_seven = anchors(ops);
    let last = last_stages(ops, |s| matches!(s, Slot::Opaque));
    let mut views = Vec::new();
    for (index, v) in scene.views.iter().enumerate() {
        if v.key.kind != ViewKind::Game
            || !scene.nearby_casters.iter().any(|(i, c)| *i as usize == index && casts(c.strength))
        {
            continue;
        }
        let Some(&(at, _)) = [&before_seven, &last].into_iter().find_map(|a| a.iter().find(|(_, view)| *view == v.key.view)) else {
            continue;
        };
        let Some(camera) = cameras.get(v.key.view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        views.push((at, ShadowView { index: index as u32, key: v.key.view, camera, rect }));
    }
    if views.is_empty() {
        return Vec::new();
    }
    // A two-eye draw plans its tiles once, from both eyes, and its walks
    // (each eye, a scope's ring) share the plan; a flat draw plans from its
    // own camera.
    let eyes = crate::immersive::walk_eyes();
    let frame = Arc::new(Mutex::new(FrameShadows {
        scene: Arc::clone(scene),
        models,
        world,
        sights: views.iter().map(|(_, v)| eyes.map_or_else(|| vec![v.camera], |w| w.eyes.to_vec())).collect(),
        views: views.iter().map(|(_, v)| *v).collect(),
        prepared: shared_prepared(eyes.map(|w| w.draw), scene),
        glamour,
    }));
    views
        .into_iter()
        .enumerate()
        .map(|(n, (at, v))| {
            let stage = ShadowStage { frame: Arc::clone(&frame), view: n, work: SunWork::default() };
            (at, SlotAt { slot: Slot::Opaque, view: v.key }, Box::new(stage) as Box<dyn Stage>)
        })
        .collect()
}

/// Retail draws an object shadow only above its threshold; a NaN never.
fn casts(strength: f32) -> bool {
    strength.partial_cmp(&DRAW_THRESHOLD) == Some(std::cmp::Ordering::Greater)
}

/// One game view with casters.
#[derive(Clone, Copy)]
struct ShadowView {
    /// Into `scene.views`.
    index: u32,
    key: u8,
    camera: RenderCamera,
    rect: (u32, u32, u32, u32),
}

/// The frame's object shadows, shared by its stages in op order.
struct FrameShadows {
    scene: Arc<FrameScene>,
    models: SharedModels,
    world: SharedWorld,
    views: Vec<ShadowView>,
    /// Each view's cameras the tiles are sized for, by `views`' order:
    /// both eyes of a two-eye draw, else the view's own camera.
    sights: Vec<Vec<RenderCamera>>,
    /// Made by the first stage to record, on its device and target size;
    /// shared by every walk of a two-eye draw ([`shared_prepared`]).
    prepared: SharedPrepared,
    /// The Glamour row is on: casters' strengths are deepened.
    glamour: bool,
}

type SharedPrepared = Arc<Mutex<Option<Prepared>>>;

/// The prepared tiles of the two-eye draw in progress, by its number and
/// its scene.
type EyeShare = Option<(u64, std::sync::Weak<FrameScene>, SharedPrepared)>;
static EYE_SHARE: Mutex<EyeShare> = Mutex::new(None);

/// Where a walk's tiles are prepared: for a walk of two-eye draw `draw`,
/// the one slot every walk of that draw over `scene` shares, so the plan,
/// the skinning, the uploads and the tile draws happen once for both eyes;
/// for a flat walk (`None`), a slot of its own.
fn shared_prepared(draw: Option<u64>, scene: &Arc<FrameScene>) -> SharedPrepared {
    let Some(draw) = draw else { return Arc::new(Mutex::new(None)) };
    let mut share = EYE_SHARE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((d, held, slot)) = share.as_ref()
        && *d == draw
        && held.upgrade().is_some_and(|held| Arc::ptr_eq(&held, scene))
    {
        return Arc::clone(slot);
    }
    let slot: SharedPrepared = Arc::new(Mutex::new(None));
    *share = Some((draw, Arc::downgrade(scene), Arc::clone(&slot)));
    slot
}

/// `c`'s tile caster in scene view `index`, fitted to `sphere` (the
/// skinned mesh's, [`sun_casters::tight_sphere`]) and sized for the largest
/// view of it among `sights` ([`sun_casters::sight_diameter`]) on a view
/// `height` pixels tall. Limit the coverage to the direct light after
/// Glamour so even full coverage cannot black out the ambient.
fn sun_caster(
    index: u32,
    c: &frame_scene::NearbyCaster,
    sphere: ([f32; 3], f32),
    sights: &[RenderCamera],
    height: u32,
    glamour: bool,
    direct_share: f32,
) -> SunCaster {
    let (centre, radius) = sphere;
    SunCaster {
        id: caster_id(index, c),
        centre,
        radius,
        screen_diameter: sun_casters::sight_diameter(sights, height, centre, radius),
        towards_light: c.towards_light,
        strength: crate::glamour::shadow_strength(c.strength.min(1.0), glamour) * direct_share,
        rows: floats_hash(bytemuck::cast_slice(&c.nodes)),
    }
}

/// Whether a sphere is outside every one of `sights`' frusta: an
/// offscreen caster, drawn for the shadow it throws into view.
fn offscreen(sights: &[RenderCamera], centre: [f32; 3], radius: f32) -> bool {
    let b = crate::world::Aabb { min: centre.map(|v| v - radius), max: centre.map(|v| v + radius) };
    !sights.iter().any(|c| crate::cull::Frustum::sides(&c.view_projection()).may_see(&b))
}

/// The frame's tiles, planned and uploaded.
struct Prepared {
    shadows: Arc<Mutex<SunShadows>>,
    plan: SunPlan,
    /// The tiles' pass, taken by the first stage to record.
    tiles: Option<TilePass>,
    /// Each view's tiled casters, by `views`' order: the tile, whether its
    /// caster is offscreen ([`offscreen`]), and its receivers.
    receivers: Vec<Vec<(u64, bool, Vec<(SunMesh, [f32; 3], f32)>)>>,
}

/// Each device's atlas and planner, kept across frames.
static SHADOWS: Mutex<Vec<(wgpu::Device, Arc<Mutex<SunShadows>>)>> = Mutex::new(Vec::new());

fn shadows_for(device: &wgpu::Device) -> Arc<Mutex<SunShadows>> {
    let mut all = SHADOWS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(s);
    }
    let made = Arc::new(Mutex::new(SunShadows::new(device, ATLAS_EDGE)));
    all.push((device.clone(), Arc::clone(&made)));
    made
}

/// One device's uploads of structure receivers, by the address of the
/// world's mesh, which the entry holds so the address is not reused.
type WorldMeshes = HashMap<usize, (Arc<CasterMesh>, SunMesh)>;

/// Each device's [`WorldMeshes`], kept across frames.
static WORLD_MESHES: Mutex<Vec<(wgpu::Device, WorldMeshes)>> = Mutex::new(Vec::new());

/// A structure part's `mesh` on `device`, uploaded at its first frame;
/// `None` for a mesh with no triangle.
fn world_mesh(device: &wgpu::Device, mesh: &Arc<CasterMesh>) -> Option<SunMesh> {
    let mut all = WORLD_MESHES.lock().unwrap_or_else(|e| e.into_inner());
    let at = match all.iter().position(|(d, _)| d == device) {
        Some(at) => at,
        None => {
            all.push((device.clone(), WorldMeshes::new()));
            all.len() - 1
        }
    };
    let cache = &mut all[at].1;
    // A world gone: only the cache holds its meshes.
    cache.retain(|_, (held, _)| Arc::strong_count(held) > 1);
    let key = Arc::as_ptr(mesh) as usize;
    if let Some((_, uploaded)) = cache.get(&key) {
        return Some(uploaded.clone());
    }
    let uploaded = upload(device, mesh)?;
    cache.insert(key, (Arc::clone(mesh), uploaded.clone()));
    Some(uploaded)
}

/// `mesh` on `device`, its alpha-tested runs with their texture
/// coordinates ([`SunMesh::with_cutouts`]).
fn upload(device: &wgpu::Device, mesh: &CasterMesh) -> Option<SunMesh> {
    SunMesh::new(device, &mesh.positions, &mesh.normals, &mesh.indices)
        .and_then(|m| m.with_cutouts(device, &mesh.uvs, &mesh.cutouts))
        .ok()
}

/// World to clip as the sun program's rows: the camera's column-major
/// view-projection, transposed.
fn clip_rows(m: &frame_scene::Mat4) -> [[f32; 4]; 4] {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

fn posed(nodes: &[NodeMatrix]) -> bool {
    !nodes.is_empty() && nodes.iter().all(NodeMatrix::is_finite)
}

impl FrameShadows {
    /// Plans every view's tiles on `device` for targets of `size`, then
    /// skins and uploads the casters whose tiles it draws again, and
    /// prepares the tiles' pass. A caster whose pose, sphere and model are
    /// as they were keeps its tile's sphere without being skinned
    /// ([`Fit`]).
    fn prepare(&self, device: &wgpu::Device, size: (u32, u32)) -> Prepared {
        let scene = &*self.scene;
        let models = &*self.models;
        let mut cands: Vec<Cand<'_>> = Vec::new();
        {
            let mut fits = FITS.lock().unwrap_or_else(|e| e.into_inner());
            let mut seen = Vec::new();
            for (n, view) in self.views.iter().enumerate() {
                let height = view.rect.3 * size.1 / GUEST.1;
                for (_, c) in scene.nearby_casters.iter().filter(|(i, c)| *i == view.index && casts(c.strength)) {
                    let Some(model) = models.model(c.definition) else { continue };
                    if !posed(&c.nodes) {
                        continue;
                    }
                    let id = caster_id(view.index, c);
                    let key = fit_key(c, scene.id.map_epoch);
                    seen.push(id);
                    let kept = fits.get(&id).filter(|fit| fit.key == key).map(|fit| fit.sphere);
                    let (sphere, skinned) = match kept {
                        Some(sphere) => (sphere, None),
                        None => {
                            // Triangles reaching past the sphere the object has are left out.
                            let skinned = sun_casters::skin_cut(model, models.cutouts(c.definition), &c.nodes, Some(c.sphere));
                            sun_casters::report_skin(c.definition, &skinned);
                            let sphere = sun_casters::tight_sphere(&skinned.mesh);
                            fits.insert(id, Fit { key, sphere });
                            (sphere, Some(skinned))
                        }
                    };
                    let Some(sphere) = sphere else { continue };
                    let share = models.tile_direct_share(c.sphere.0, c.sphere.1);
                    let caster = sun_caster(view.index, c, sphere, &self.sights[n], height, self.glamour, share);
                    if !casts(caster.strength) {
                        continue;
                    }
                    cands.push(Cand { n, c, model, caster, skinned });
                }
            }
            fits.retain(|id, _| seen.contains(id));
        }
        let shadows = shadows_for(device);
        let mut held = shadows.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<SunCaster> = cands.iter().map(|k| k.caster).collect();
        let mut plan = held.plan(&list);
        // Only a tile the plan draws again needs its mesh, unless
        // `render.sun_tiles` has asked for the meshes' measures.
        let measure = sun_tap::asked();
        let mut meshes: Vec<(u64, SunMesh)> = Vec::new();
        let mut shapes: Vec<Shape> = Vec::new();
        for tile in &plan.tiles {
            let Some(k) = cands.iter_mut().find(|k| k.caster.id == tile.id) else { continue };
            let mut facts = None;
            if tile.redraw || measure {
                let skinned = k.skinned.take().unwrap_or_else(|| {
                    sun_casters::skin_cut(k.model, models.cutouts(k.c.definition), &k.c.nodes, Some(k.c.sphere))
                });
                if tile.redraw
                    && let Some(mesh) = upload(device, &skinned.mesh)
                {
                    meshes.push((tile.id, mesh));
                }
                if measure {
                    facts = Some((skinned.mesh, skinned.far));
                }
            }
            shapes.push(Shape { id: tile.id, handle: k.c.handle, definition: k.c.definition, sphere: k.c.sphere, facts });
        }
        let refs: Vec<(u64, &SunMesh)> = meshes.iter().map(|(id, m)| (*id, m)).collect();
        let tiles = held.prepare_tiles(device, &mut plan, &refs).unwrap_or_else(|why| {
            logging::error_once!(target: "native_render", "frame graph: object shadow tiles {why:?}; the tiles are not drawn");
            None
        });
        let atlas_edge = held.atlas_edge();
        drop(held);
        sun_tap::publish(snapshot(scene.id.frame, atlas_edge, &plan, &shapes));
        let mut receivers = vec![Vec::new(); self.views.len()];
        for k in &cands {
            let caster = &k.caster;
            if !plan.tiles.iter().any(|t| t.id == caster.id) {
                continue;
            }
            let n = k.n;
            let v = &scene.views[self.views[n].index as usize];
            let mut on = Vec::new();
            for part in receiver_parts(&*self.world, scene, v, caster) {
                if let Some(mesh) = world_mesh(device, &part.mesh) {
                    on.push((mesh, part.centre, part.radius));
                }
            }
            if !on.is_empty() {
                receivers[n].push((caster.id, offscreen(&self.sights[n], caster.centre, caster.radius), on));
            }
        }
        Prepared { shadows, plan, tiles, receivers }
    }
}

/// The key a caster's tile is planned under: the scene view in the high
/// 32 bits, the object's handle in the low.
fn caster_id(index: u32, c: &frame_scene::NearbyCaster) -> u64 {
    (u64::from(index) << 32) | u64::from(c.handle)
}

/// What a caster's [`Fit`] was made from: its nodes, its sim sphere, its
/// definition and the map.
fn fit_key(c: &frame_scene::NearbyCaster, map_epoch: u64) -> u64 {
    let nodes = floats_hash(bytemuck::cast_slice(&c.nodes));
    let [x, y, z] = c.sphere.0;
    let own = [x.to_bits(), y.to_bits(), z.to_bits(), c.sphere.1.to_bits(), c.definition];
    nodes ^ floats_hash(bytemuck::cast_slice(&own)).rotate_left(17) ^ map_epoch.rotate_left(41)
}

/// A caster's tile sphere, kept while what it was made from is. It is the
/// sphere of the skinned mesh, so keeping it saves skinning a caster the
/// planner will not draw again.
#[derive(Clone, Copy)]
struct Fit {
    key: u64,
    /// `None`: the mesh has no triangle, and the caster has no tile.
    sphere: Option<([f32; 3], f32)>,
}

/// Each tiled caster's [`Fit`], by its planner id, across frames.
static FITS: std::sync::LazyLock<Mutex<HashMap<u64, Fit>>> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// One caster of the frame: its scene caster, its model, its tile caster
/// and the mesh skinned while fitting it, when it was fitted this frame.
struct Cand<'a> {
    /// Into the frame's `views`.
    n: usize,
    c: &'a frame_scene::NearbyCaster,
    model: &'a Model,
    caster: SunCaster,
    skinned: Option<Skinned>,
}

/// A caster's skinned mesh and what it came from.
struct Shape {
    id: u64,
    handle: u32,
    definition: u32,
    /// The object's own sphere, which the skin's guard measures against.
    sphere: ([f32; 3], f32),
    /// The skinned mesh and the triangles the guard left out, measured
    /// only while `render.sun_tiles` asks ([`sun_tap::asked`]).
    facts: Option<(CasterMesh, u32)>,
}

/// `plan`'s tiles as `render.sun_tiles` reports them.
fn snapshot(frame: u64, atlas_edge: u32, plan: &SunPlan, shapes: &[Shape]) -> sun_tap::Snapshot {
    let tiles = plan
        .tiles
        .iter()
        .map(|t| {
            let shape = shapes.iter().find(|s| s.id == t.id);
            sun_tap::TileFacts {
                id: t.id,
                handle: shape.map_or(t.id as u32, |s| s.handle),
                definition: shape.map_or(0, |s| s.definition),
                rect: t.rect,
                sphere: [t.centre[0], t.centre[1], t.centre[2], t.radius],
                towards_light: t.towards_light,
                strength: t.strength,
                redrawn: t.redraw,
                mesh: shape.and_then(|s| s.facts.as_ref().map(|(mesh, dropped)| sun_tap::mesh_facts(mesh, &t.rows, s.sphere, *dropped))),
            }
        })
        .collect();
    sun_tap::Snapshot { frame, atlas_edge, tiles }
}

/// The sun tiles' atlas on `device`, once the stage has made one.
pub(crate) fn atlas_for(device: &wgpu::Device) -> Option<wgpu::Texture> {
    let all = SHADOWS.lock().unwrap_or_else(|e| e.into_inner());
    let (_, s) = all.iter().find(|(d, _)| d == device)?;
    let s = s.lock().unwrap_or_else(|e| e.into_inner());
    Some(s.atlas().clone())
}

/// What `caster`'s tile is multiplied onto in view `v`: the structure
/// parts of the view's clusters. No object receives, the caster included:
/// retail projects object shadows on the environment only.
fn receiver_parts(world: &dyn WorldReceivers, scene: &FrameScene, v: &View, caster: &SunCaster) -> Vec<ReceiverMesh> {
    world.shadow_parts(scene.clusters_of(v), &view_placements(scene, v), caster)
}

/// The instanced placements `v` draws layer items for, ascending: the
/// scene's own list of them.
fn view_placements(scene: &FrameScene, v: &View) -> Vec<u16> {
    let mut placements: Vec<u16> = scene
        .layers_of(v)
        .iter()
        .flat_map(|pass| scene.items_of(pass))
        .filter_map(|item| match item.owner {
            LayerOwner::Placement(p) => Some(p),
            _ => None,
        })
        .collect();
    placements.sort_unstable();
    placements.dedup();
    placements
}

/// One view's object shadows; the frame's first also draws the tiles.
struct ShadowStage {
    frame: Arc<Mutex<FrameShadows>>,
    /// Into the frame's `views`.
    view: usize,
    /// What its last record did ([`Stage::sun_work`]).
    work: SunWork,
}

impl Stage for ShadowStage {
    fn name(&self) -> &'static str {
        "object shadows"
    }

    fn pass(&self) -> Option<crate::passes::Pass> {
        Some(crate::passes::Pass::Shadows)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let (encoded, work) = self.encode_on(t);
        self.work = work;
        StageWork::Encoded(encoded)
    }

    fn sun_work(&self) -> Option<SunWork> {
        Some(self.work)
    }
}

impl ShadowStage {
    /// The stage's commands and what they did: the shared plan's counts on
    /// the walk's first view (every walk of a two-eye draw reports them),
    /// the tile draws on the walk that drew them, and this view's
    /// receivers and offscreen casters.
    fn encode_on(&self, target: &ExternalAttachments) -> (ExternalEncoded, SunWork) {
        let frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        let mut slot = frame.prepared.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(frame.prepare(&target.device, target.size));
        }
        let view = frame.views[self.view];
        let mut work = SunWork::default();
        let Some(prepared) = slot.as_mut() else { return (nothing(), work) };
        let Prepared { shadows, plan, tiles, receivers } = prepared;
        let tiles = tiles.take();
        if self.view == 0 {
            let p = plan.work;
            (work.sun_tiles, work.sun_tiles_redrawn, work.atlas_halved, work.refused) =
                (p.sun_tiles, p.sun_tiles_redrawn, p.atlas_halved, p.refused);
        }
        work.tile_draws = tiles.as_ref().map_or(0, TilePass::draws) as u32;
        let mine = receivers.get(self.view).map_or(&[][..], Vec::as_slice);
        work.sun_tiles_offscreen = mine.iter().filter(|(_, off, _)| *off).count() as u32;
        let [x, y, width, height] = texel_viewport(view.rect, target.size);
        let sun = SunFrame {
            clip: clip_rows(&view.camera.view_projection()),
            depth: [D24_SCALE, 1.0 / view.camera.far, 1.0, RECEIVER_DEPTH_BIAS],
            viewport: Some([x, y, width, height]),
        };
        let formats = (target.color_format, target.depth_format);
        let mut lit: Vec<ReceiverPass> = Vec::new();
        {
            let mut shadows = shadows.lock().unwrap_or_else(|e| e.into_inner());
            for (tile, _, on) in mine {
                let receivers: Vec<SunReceiver<'_>> = on
                    .iter()
                    .map(|(mesh, centre, radius)| SunReceiver { mesh, centre: *centre, radius: *radius })
                    .collect();
                lit.extend(shadows.prepare_receivers(&target.device, formats, &sun, plan, Some(*tile), &receivers));
            }
        }
        work.receiver_draws = lit.iter().map(ReceiverPass::draws).sum::<usize>() as u32;
        if tiles.is_none() && lit.is_empty() {
            return (nothing(), work);
        }
        let draws = tiles.as_ref().map_or(0, TilePass::draws) + lit.iter().map(ReceiverPass::draws).sum::<usize>();
        let passes = usize::from(tiles.is_some()) + lit.len();
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        let encoded = ExternalEncoded {
            ranges: lit.len().max(1),
            draws,
            passes,
            commands: Box::new(move |encoder| {
                if let Some(t) = &tiles {
                    t.record(encoder);
                }
                for r in &lit {
                    r.record(encoder, &colour, &depth);
                }
            }),
        };
        (encoded, work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;
    use crate::sun_casters::{CasterModels, ReceiverKey, WorldPart};
    use crate::world::Owner;
    use frame_scene::{InstanceInput, InstanceKey, NearbyCaster, SceneBuilder, SceneId, Stamp, ViewKey};

    struct Named;
    impl Stage for Named {
        fn name(&self) -> &'static str {
            "named"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    /// A stage of one guest layer.
    struct Layered(u8);
    impl Stage for Layered {
        fn name(&self) -> &'static str {
            "layered"
        }
        fn layer(&self) -> Option<u8> {
            Some(self.0)
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    struct Models;
    impl CasterModels for Models {
        fn model(&self, _: u32) -> Option<&Model> {
            None
        }
    }

    struct World;
    impl WorldReceivers for World {
        fn shadow_parts(&self, _: &[u16], _: &[u16], _: &SunCaster) -> Vec<ReceiverMesh> {
            Vec::new()
        }
        fn part(&self, _: Owner, _: u32) -> Option<WorldPart> {
            None
        }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    fn caster(strength: f32) -> NearbyCaster {
        NearbyCaster {
            handle: 7,
            definition: 1,
            nodes: vec![NodeMatrix::IDENTITY],
            sphere: ([4.0, 0.0, 0.0], 1.0),
            towards_light: [0.0, 0.0, 1.0],
            strength,
        }
    }

    fn scene(epoch: u64, casters: &[(u8, f32)]) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: epoch, ..SceneId::default() });
        for view in [0, 1] {
            b.open_view(ViewKey { kind: ViewKind::Game, player: view, view }, camera()).unwrap();
            let mine = casters.iter().filter(|(v, _)| *v == view).map(|(_, s)| caster(*s)).collect();
            b.add_nearby_casters(mine).unwrap();
        }
        b.seal(Stamp::default()).unwrap()
    }

    /// The ground: one structure part under every caster.
    struct Ground;
    impl WorldReceivers for Ground {
        fn shadow_parts(&self, _: &[u16], _: &[u16], _: &SunCaster) -> Vec<ReceiverMesh> {
            let mesh = Arc::new(CasterMesh { positions: vec![[0.0; 3]; 3], normals: vec![[0.0, 0.0, 1.0]; 3], indices: vec![0, 1, 2], ..Default::default() });
            vec![ReceiverMesh { key: ReceiverKey::World(Owner::Cluster(0), 0), mesh, centre: [4.0, 0.0, -1.0], radius: 3.0 }]
        }
        fn part(&self, _: Owner, _: u32) -> Option<WorldPart> {
            None
        }
    }

    /// Retail projects object shadows on the environment only: an object
    /// the tile reaches, the caster's own body included, receives nothing
    /// (a re-skinned body drew dark streaks across characters).
    #[test]
    fn only_the_structure_receives_an_object_shadow() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera()).unwrap();
        b.add_nearby_casters(vec![caster(0.5)]).unwrap();
        for (key, centre) in [(7, [4.0, 0.0, 0.0]), (8, [4.5, 0.0, 0.0])] {
            b.push_instance(InstanceInput {
                key: InstanceKey(key),
                definition: 1,
                model: 1,
                nodes: &[NodeMatrix::IDENTITY],
                sphere: (centre, 1.0),
                lighting: None,
                defaults: None,
            })
            .unwrap();
        }
        let scene = b.seal(Stamp::default()).unwrap();
        let v = &scene.views[0];
        assert_eq!(scene.instances_of(v).len(), 2, "the caster and a biped beside it are in the view");
        let caster = SunCaster {
            id: 7,
            centre: [4.0, 0.0, 0.0],
            radius: 1.0,
            screen_diameter: 100.0,
            towards_light: [0.0, 0.0, 1.0],
            strength: 0.5,
            rows: 0,
        };
        let parts = receiver_parts(&Ground, &scene, v, &caster);
        let keys: Vec<_> = parts.iter().map(|p| p.key).collect();
        assert_eq!(keys, [ReceiverKey::World(Owner::Cluster(0), 0)], "the ground alone receives");
    }

    /// The eyes of a head turned 45 degrees right of the hand-aimed retail
    /// camera, each with a 90-degree lens: a caster 45 degrees right of
    /// +x is in the right eye's frustum only and at the retail camera's
    /// side, where its depth along that camera is nothing.
    fn turned_eyes() -> ([RenderCamera; 2], RenderCamera) {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let lens = |position, forward| RenderCamera { position, forward, fov: std::f32::consts::FRAC_PI_2, ..camera() };
        let left = lens([0.0, 0.03, 0.0], [s, s, 0.0]);
        let right = lens([0.0, -0.03, 0.0], [s, -s, 0.0]);
        let retail = lens([0.0; 3], [s, s, 0.0]);
        ([left, right], retail)
    }

    /// Under hand aim the retail camera is not the head: a caster only the
    /// right eye sees gets a tile sized by that eye, where the retail
    /// camera, which sees it edge-on at no depth, would take the largest
    /// tile the atlas has.
    #[test]
    fn a_caster_seen_only_by_the_right_eye_gets_a_tile_sized_by_that_eye() {
        use crate::sun_tiles::{MAX_EDGE, SunTilePlanner, tile_edge};
        let ([left, right], retail) = turned_eyes();
        let c = NearbyCaster { sphere: ([5.0, -5.0, 0.0], 1.0), ..caster(0.5) };
        let (centre, radius) = c.sphere;
        assert!(offscreen(&[left], centre, radius), "the left eye does not see it");
        assert!(!offscreen(&[right], centre, radius), "the right eye does");
        assert!(!offscreen(&[left, right], centre, radius), "so the eyes' union does");
        let height = 640;
        let edge = |sights: &[RenderCamera]| {
            let plan = SunTilePlanner::new(ATLAS_EDGE).plan(&[sun_caster(0, &c, c.sphere, sights, height, false, 1.0)]);
            assert_eq!(plan.tiles.len(), 1, "it gets a tile");
            plan.tiles[0].edge
        };
        let by_right = tile_edge(sun_casters::camera_diameter(&right, height, centre, radius));
        assert_eq!(edge(&[left, right]), by_right, "both eyes: the right eye's size");
        assert!(by_right < MAX_EDGE);
        assert_eq!(edge(&[retail]), MAX_EDGE, "the retail camera alone sizes it for no depth");
    }

    /// Glamour on deepens a caster's strength towards its cap and never
    /// lightens it; off, the tile carries retail's strength.
    #[test]
    fn glamour_deepens_a_casters_strength_and_off_keeps_retails() {
        let ([left, right], _) = turned_eyes();
        let sights = [left, right];
        let strength = |s: f32, on: bool| sun_caster(0, &NearbyCaster { sphere: ([5.0, -5.0, 0.0], 1.0), ..caster(s) }, ([5.0, -5.0, 0.0], 1.0), &sights, 640, on, 1.0).strength;
        assert_eq!(strength(0.4, false), 0.4, "off: retail's");
        let on = strength(0.4, true);
        assert!(on > 0.55 && on <= crate::glamour::Look::GLAMOUR.shadow_cap, "on: deeper, capped: {on}");
        assert_eq!(strength(0.95, true), 0.95, "a caster past the cap keeps its own");
    }

    #[test]
    fn a_tile_can_only_shadow_the_direct_part_of_a_level_light() {
        let c = caster(1.0);
        for glamour in [false, true] {
            let tile = |share| sun_caster(0, &c, c.sphere, &[camera()], 640, glamour, share);
            assert_eq!(tile(0.25).strength, 0.25);
            assert!(!casts(tile(0.0).strength));
        }
        assert_eq!(c.strength, 1.0, "the live cascade still admits this caster");
    }

    /// The walks of one two-eye draw (both eyes, a scope's ring) share one
    /// slot for the prepared tiles, so the plan, the skinning and the tile
    /// draws happen once a draw; a flat walk, another draw or another
    /// scene gets a slot of its own.
    #[test]
    fn the_walks_of_a_two_eye_draw_share_one_plan() {
        let a = scene(0x5ad0_0002, &[(0, 0.5)]);
        let b = scene(0x5ad0_0002, &[(0, 0.5)]);
        // Draw numbers far above the ones `immersive::begin_eye_draw` gives.
        let draw = u64::MAX - 7;
        let left = shared_prepared(Some(draw), &a);
        let right = shared_prepared(Some(draw), &a);
        assert!(Arc::ptr_eq(&left, &right), "the second eye reuses the first eye's slot");
        assert!(!Arc::ptr_eq(&left, &shared_prepared(None, &a)), "a flat walk plans its own");
        assert!(!Arc::ptr_eq(&shared_prepared(Some(draw), &a), &shared_prepared(Some(draw), &b)), "another scene");
        let next = shared_prepared(Some(draw + 1), &a);
        assert!(!Arc::ptr_eq(&left, &next), "the next draw plans again");
    }

    fn stage(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Named) }
    }

    /// One test: the offered models and world are process-wide.
    #[test]
    fn a_view_with_casters_gets_the_shadow_stage_after_its_last_opaque_stage() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            stage(Slot::Opaque, 0),
            stage(Slot::AfterLights, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::Transparents, 1),
        ];
        let epoch = 0x5ad0_0001;
        let with = scene(epoch, &[(0, 0.5), (1, 0.05)]);
        let cameras = Cameras::of(&with, None);
        assert!(plan(&ops, &cameras, &with, Shadows::Retail, Lighting::Retail, false, false).is_empty(), "no models or world offered for the map");

        let models: SharedModels = Arc::new(Models);
        let world: SharedWorld = Arc::new(World);
        sun_casters::set_models(epoch, Some(&models));
        sun_casters::set_world(epoch, Some(&world));
        let planned = plan(&ops, &cameras, &with, Shadows::Retail, Lighting::Retail, false, false);
        let at: Vec<_> = planned.iter().map(|(i, slot, s)| (*i, *slot, s.name())).collect();
        assert_eq!(
            at,
            [(1, SlotAt { slot: Slot::Opaque, view: 0 }, "object shadows")],
            "view 0's caster casts after its last opaque stage; view 1's is under the threshold"
        );

        for on in [Shadows::Retail, Shadows::High, Shadows::Ultra] {
            assert_eq!(plan(&ops, &cameras, &with, on, Lighting::Dynamic, false, false).len(), 1, "{on:?} draws object shadows");
        }
        assert!(plan(&ops, &cameras, &with, Shadows::Off, Lighting::Retail, false, false).is_empty(), "Shadows Off: no object shadows");
        assert!(
            plan(&ops, &cameras, &with, Shadows::Retail, Lighting::Dynamic, true, false).is_empty(),
            "Dynamic lighting: its cascades shadow the objects, so no tile stage doubles them"
        );
        assert_eq!(
            plan(&ops, &cameras, &with, Shadows::Retail, Lighting::Dynamic, false, false).len(),
            1,
            "Dynamic on a level with no sun bake draws no cascades: the tiles keep its shadows"
        );

        // Where retail draws them: after the base layers, before layer 7.
        let layered = |layer| FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view: 0 }, stage: Box::new(Layered(layer)) };
        let ops_by_layer = vec![layered(3), layered(5), layered(7), layered(8), stage(Slot::Opaque, 0)];
        let planned = plan(&ops_by_layer, &cameras, &with, Shadows::Retail, Lighting::Retail, false, false);
        assert_eq!(planned.iter().map(|(i, _, _)| *i).collect::<Vec<_>>(), [1], "after layer 5, before layers 7 and 8");

        let without = scene(epoch, &[]);
        assert!(plan(&ops, &Cameras::of(&without, None), &without, Shadows::Retail, Lighting::Retail, false, false).is_empty(), "no caster, no stage");
        let other = scene(epoch + 1, &[(0, 0.5)]);
        assert!(plan(&ops, &Cameras::of(&other, None), &other, Shadows::Retail, Lighting::Retail, false, false).is_empty(), "another map's models are not read");
        sun_casters::set_models(epoch, None);
        sun_casters::set_world(epoch, None);
    }
}
