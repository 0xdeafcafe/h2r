//! Object shadows in the frame graph (docs/rewrites/native-render/native-renderer.md,
//! "Object shadows"). Each game view's casters are the scene's
//! (`FrameScene::nearby_casters`, from `scene_extract::layout::
//! nearby_casters` over the sim's objects): the roots in its frustum and
//! those outside it whose shadow reaches it. A view with a caster above
//! retail's draw threshold gets one stage after its last opaque stage.
//!
//! The stage is the sun tiles' pass (`sun_tiles_gpu::SunShadows`, the
//! design in docs/rewrites/native-render/lighting/vibey-lighting-sun.md): each caster's skinned
//! mesh is drawn into its tile of one depth atlas along its lighting
//! sample's direction, and its receivers multiply the scene's colour
//! against the tile at the guest's W-buffer depth. The frame's first
//! stage plans every view's tiles and draws the changed ones; each stage
//! then draws its own view's receivers: the structure parts of the
//! view's clusters (`sun_casters::WorldReceivers::shadow_parts`), and
//! nothing else. Retail projects an object's shadow on the environment
//! and never on objects, the caster's own body included; a body re-skinned
//! as a receiver also differs from the body the frame drew (another
//! variant, LOD and pose source), so its depth test drew dark streaks and
//! whole black bodies across characters.
//!
//! A scene with no caster models or no world receivers for its map
//! (`sun_casters::models_for`, `world_for`) draws no object shadow: the
//! map's objects or BSP have not loaded for it. Shadows Off
//! (`options::Shadows::Off`, Settings graphics.shadows) plans no stage.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use frame_scene::{D24_SCALE, FrameScene, NodeMatrix, RenderCamera, ViewKind};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, GUEST, guest_rect, last_stages, nothing, texel_viewport};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};
use crate::options::Shadows;
use crate::sun_casters::{self, CasterMesh, DRAW_THRESHOLD, ReceiverMesh, SharedModels, SharedWorld, WorldReceivers};
use crate::sun_tiles::{ATLAS_EDGE, SunCaster, SunPlan, floats_hash};
use crate::sun_tiles_gpu::{ReceiverPass, SunFrame, SunMesh, SunReceiver, SunShadows, TilePass};

/// How far towards the eye a receiver meets the scene's depth, in view
/// depth (world units): the receivers are skinned and projected apart
/// from the draws that laid the depth, so they differ by rounding.
pub const RECEIVER_DEPTH_BIAS: f32 = 0.005;

/// The object-shadow stage of each game view with casters, by the index
/// of its last opaque op. Empty when Shadows is Off, the scene has no
/// caster, or no caster models or world receivers are offered for its map.
pub(crate) fn plan(
    ops: &[FrameOp],
    cameras: &Cameras,
    scene: &Arc<FrameScene>,
    shadows: Shadows,
) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    if shadows == Shadows::Off || !scene.nearby_casters.iter().any(|(_, c)| casts(c.strength)) {
        return Vec::new();
    }
    let epoch = scene.id.map_epoch;
    let (Some(models), Some(world)) = (sun_casters::models_for(epoch), sun_casters::world_for(epoch)) else {
        return Vec::new();
    };
    let anchors = last_stages(ops, |s| matches!(s, Slot::Opaque));
    let mut views = Vec::new();
    for (index, v) in scene.views.iter().enumerate() {
        if v.key.kind != ViewKind::Game
            || !scene.nearby_casters.iter().any(|(i, c)| *i as usize == index && casts(c.strength))
        {
            continue;
        }
        let Some(&(at, _)) = anchors.iter().find(|(_, view)| *view == v.key.view) else { continue };
        let Some(camera) = cameras.get(v.key.view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        views.push((at, ShadowView { index: index as u32, key: v.key.view, camera, rect }));
    }
    if views.is_empty() {
        return Vec::new();
    }
    let frame = Arc::new(Mutex::new(FrameShadows {
        scene: Arc::clone(scene),
        models,
        world,
        views: views.iter().map(|(_, v)| *v).collect(),
        prepared: None,
    }));
    views
        .into_iter()
        .enumerate()
        .map(|(n, (at, v))| {
            let stage = ShadowStage { frame: Arc::clone(&frame), view: n };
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
    /// Made by the first stage to record, on its device and target size.
    prepared: Option<Prepared>,
}

/// The frame's tiles, planned and uploaded.
struct Prepared {
    shadows: Arc<Mutex<SunShadows>>,
    plan: SunPlan,
    /// The tiles' pass, taken by the first stage to record.
    tiles: Option<TilePass>,
    /// Each view's tiled casters, by `views`' order: the tile and its
    /// receivers.
    receivers: Vec<Vec<(u64, Vec<(SunMesh, [f32; 3], f32)>)>>,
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

fn upload(device: &wgpu::Device, mesh: &CasterMesh) -> Option<SunMesh> {
    SunMesh::new(device, &mesh.positions, &mesh.normals, &mesh.indices).ok()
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
    /// Plans every view's tiles on `device` for targets of `size`, uploads
    /// the casters and receivers, and prepares the tiles' pass.
    fn prepare(&self, device: &wgpu::Device, size: (u32, u32)) -> Prepared {
        let scene = &*self.scene;
        let models = &*self.models;
        let mut casters = Vec::new();
        let mut meshes = Vec::new();
        for (n, view) in self.views.iter().enumerate() {
            let v = &scene.views[view.index as usize];
            let height = view.rect.3 * size.1 / GUEST.1;
            for (_, c) in scene.nearby_casters.iter().filter(|(i, c)| *i == view.index && casts(c.strength)) {
                let Some(model) = models.model(c.definition) else { continue };
                if !posed(&c.nodes) {
                    continue;
                }
                let Some(mesh) = upload(device, &sun_casters::skin(model, &c.nodes)) else { continue };
                let (centre, radius) = c.sphere;
                casters.push((n, SunCaster {
                    id: (u64::from(view.index) << 32) | u64::from(c.handle),
                    centre,
                    radius,
                    screen_diameter: sun_casters::view_diameter(v, height, centre, radius),
                    towards_light: c.towards_light,
                    strength: c.strength.min(1.0),
                    rows: floats_hash(bytemuck::cast_slice(&c.nodes)),
                }));
                meshes.push(((u64::from(view.index) << 32) | u64::from(c.handle), mesh));
            }
        }
        let shadows = shadows_for(device);
        let mut held = shadows.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<SunCaster> = casters.iter().map(|(_, c)| *c).collect();
        let mut plan = held.plan(&list);
        let refs: Vec<(u64, &SunMesh)> = meshes.iter().map(|(id, m)| (*id, m)).collect();
        let tiles = held.prepare_tiles(device, &mut plan, &refs).unwrap_or_else(|why| {
            logging::error_once!(target: "native_render", "frame graph: object shadow tiles {why:?}; the tiles are not drawn");
            None
        });
        drop(held);
        let mut receivers = vec![Vec::new(); self.views.len()];
        for (n, caster) in &casters {
            if !plan.tiles.iter().any(|t| t.id == caster.id) {
                continue;
            }
            let v = &scene.views[self.views[*n].index as usize];
            let mut on = Vec::new();
            for part in receiver_parts(&*self.world, scene, v, caster) {
                if let Some(mesh) = world_mesh(device, &part.mesh) {
                    on.push((mesh, part.centre, part.radius));
                }
            }
            if !on.is_empty() {
                receivers[*n].push((caster.id, on));
            }
        }
        Prepared { shadows, plan, tiles, receivers }
    }
}

/// What `caster`'s tile is multiplied onto in view `v`: the structure
/// parts of the view's clusters. No object receives, the caster included:
/// retail projects object shadows on the environment only.
fn receiver_parts(world: &dyn WorldReceivers, scene: &FrameScene, v: &frame_scene::View, caster: &SunCaster) -> Vec<ReceiverMesh> {
    world.shadow_parts(scene.clusters_of(v), caster)
}

/// One view's object shadows; the frame's first also draws the tiles.
struct ShadowStage {
    frame: Arc<Mutex<FrameShadows>>,
    /// Into the frame's `views`.
    view: usize,
}

impl Stage for ShadowStage {
    fn name(&self) -> &'static str {
        "object shadows"
    }

    fn pass(&self) -> Option<crate::passes::Pass> {
        Some(crate::passes::Pass::Shadows)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t))
    }
}

impl ShadowStage {
    fn encode_on(&self, target: &ExternalAttachments) -> ExternalEncoded {
        let mut frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        if frame.prepared.is_none() {
            let prepared = frame.prepare(&target.device, target.size);
            frame.prepared = Some(prepared);
        }
        let view = frame.views[self.view];
        let Some(prepared) = frame.prepared.as_mut() else { return nothing() };
        let tiles = prepared.tiles.take();
        let [x, y, width, height] = texel_viewport(view.rect, target.size);
        let sun = SunFrame {
            clip: clip_rows(&view.camera.view_projection()),
            depth: [D24_SCALE, 1.0 / view.camera.far, 1.0, RECEIVER_DEPTH_BIAS],
            viewport: Some([x, y, width, height]),
        };
        let formats = (target.color_format, target.depth_format);
        let mut lit: Vec<ReceiverPass> = Vec::new();
        {
            let mut shadows = prepared.shadows.lock().unwrap_or_else(|e| e.into_inner());
            for (tile, on) in &prepared.receivers[self.view] {
                let receivers: Vec<SunReceiver<'_>> = on
                    .iter()
                    .map(|(mesh, centre, radius)| SunReceiver { mesh, centre: *centre, radius: *radius })
                    .collect();
                lit.extend(shadows.prepare_receivers(&target.device, formats, &sun, &mut prepared.plan, Some(*tile), &receivers));
            }
        }
        if tiles.is_none() && lit.is_empty() {
            return nothing();
        }
        let draws = tiles.as_ref().map_or(0, TilePass::draws) + lit.iter().map(ReceiverPass::draws).sum::<usize>();
        let passes = usize::from(tiles.is_some()) + lit.len();
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        ExternalEncoded {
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
        }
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

    struct Models;
    impl CasterModels for Models {
        fn model(&self, _: u32) -> Option<&Model> {
            None
        }
    }

    struct World;
    impl WorldReceivers for World {
        fn shadow_parts(&self, _: &[u16], _: &SunCaster) -> Vec<ReceiverMesh> {
            Vec::new()
        }
        fn part(&self, _: Owner, _: u8) -> Option<WorldPart> {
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
        fn shadow_parts(&self, _: &[u16], _: &SunCaster) -> Vec<ReceiverMesh> {
            let mesh = Arc::new(CasterMesh { positions: vec![[0.0; 3]; 3], normals: vec![[0.0, 0.0, 1.0]; 3], indices: vec![0, 1, 2] });
            vec![ReceiverMesh { key: ReceiverKey::World(Owner::Cluster(0), 0), mesh, centre: [4.0, 0.0, -1.0], radius: 3.0 }]
        }
        fn part(&self, _: Owner, _: u8) -> Option<WorldPart> {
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
        assert!(plan(&ops, &cameras, &with, Shadows::Retail).is_empty(), "no models or world offered for the map");

        let models: SharedModels = Arc::new(Models);
        let world: SharedWorld = Arc::new(World);
        sun_casters::set_models(epoch, Some(&models));
        sun_casters::set_world(epoch, Some(&world));
        let planned = plan(&ops, &cameras, &with, Shadows::Retail);
        let at: Vec<_> = planned.iter().map(|(i, slot, s)| (*i, *slot, s.name())).collect();
        assert_eq!(
            at,
            [(1, SlotAt { slot: Slot::Opaque, view: 0 }, "object shadows")],
            "view 0's caster casts after its last opaque stage; view 1's is under the threshold"
        );

        for on in [Shadows::Retail, Shadows::High, Shadows::Ultra] {
            assert_eq!(plan(&ops, &cameras, &with, on).len(), 1, "{on:?} draws object shadows");
        }
        assert!(plan(&ops, &cameras, &with, Shadows::Off).is_empty(), "Shadows Off: no object shadows");

        let without = scene(epoch, &[]);
        assert!(plan(&ops, &Cameras::of(&without, None), &without, Shadows::Retail).is_empty(), "no caster, no stage");
        let other = scene(epoch + 1, &[(0, 0.5)]);
        assert!(plan(&ops, &Cameras::of(&other, None), &other, Shadows::Retail).is_empty(), "another map's models are not read");
        sun_casters::set_models(epoch, None);
        sun_casters::set_world(epoch, None);
    }
}
