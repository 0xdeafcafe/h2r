//! The native world's host (docs/engine/native-render/world/native-world.md, stage 1):
//! loads the active BSP's world from the loaded map's file when the BSP
//! changes, on a worker, and pushes each view's world pass as a frame
//! stage at its layer 3 (`render_bridge::native_world`). Inert with
//! `impl.render.native=off` (nothing asks).
//!
//! - **Load once.** On a new (map, BSP) the worker opens the map through
//!   the VFS, finds the scenario BSP whose tag data sits
//!   at the active BSP's address, builds the world (`native_render::load`),
//!   decodes each lightmap page, and translates each material's layer-3
//!   pass. The same worker uploads its buffers and material programs.
//!   Until it is ready, or when it fails, no world draws.
//! - **Per frame.** Completed stages publish before the views. A view supplies
//!   the camera and pushes one stage (`FrameOp::Stage`, slot opaque).
//! - **Material programs.** Each part needs a translated layer-3 pass with decoded
//!   stage bitmaps, the inputs of its vertex classification, and any
//!   sampled lightmap page (`program::part_fit`). The part draws with
//!   its own vertex program, pixel shader, stage textures,
//!   constants and render states, and the view's constants each frame.
//!   Every other material is left out of the world (the skip clears only
//!   the items of the parts the world draws, by owner and part index,
//!   whatever shares their shader). The load says the coverage and each
//!   reason once, with counts. A palettized stage bitmap (the bump map's
//!   P8) is expanded through the palette bound at its stage when the load
//!   started; while that palette is no longer bound the world refuses.
//! - **Lights**: the lights' part of the world, loaded with it
//!   (`native_lights_glue::load`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, mpsc};

use guest_layout::memory::GuestMemory;
use render_bridge::native_map_work::{self, Stage as MapStage};
use render_bridge::native_world::{Host, PartSet};
use map::{Map, TagId};
use native_render::camera::RenderCamera;
use native_render::gpu::{GpuWorld, Image, PassStencil, PassViewport, WorldSelection};
use native_render::layers_load::Layer3Materials;
use native_render::load::{self, LoadedWorld};
/// The decodes and the draw filter live in the renderer, where the editor
/// and Theater's host view share them.
pub use native_render::load::{decode_first, decode_lightmap};
pub use crate::world_read::decode_image;
pub use native_render::world::keep_draws;
pub(crate) use level_objects::view_token;
// The stage decoder moved to native-render, so the editor decodes stage
// images the same way (docs/apps/studio/editor.md).
pub use native_render::stage_images::{StageDecoder, StageImages, StagePalettes};
#[cfg(test)]
use native_render::stage_images::StageRefusal;
use native_render::stage_images::{stage_image, with_blocks};
use native_render::look::{self, Stage};
use native_render::program::{self, MaterialProgram, ProgramSet, ViewInputs};
use native_render::world::{LightmapKey, Owner, World, WorldDraw};

use native_render::stage_images::LayeredImages;

#[path = "native_world_setup.rs"]
mod setup;
pub use setup::MapState;
pub mod census;
use setup::StageReady;

/// One BSP's uploaded geometry. Each additional stage becomes visible at
/// a later frame boundary once its worker-built resources are complete.
#[derive(Default)]
pub struct Ready {
    /// Applied once, when this exact world becomes the drawn BSP.
    instance_preload: Mutex<Option<crate::instance_draw::Preload>>,
    material_probes_only: bool,
    pub(super) glows: crate::native_glow_lights::structure::Patches,
    retire: Option<crate::native_map::RetireQueue>,
    pub(super) sun_world: Option<native_render::sun_casters::SharedWorld>,
    gpu: Mutex<Option<GpuWorld>>,
    /// Published with the GPU bindings. A live edit clears it under the
    /// GPU lock. Testing scene ownership must never depend on lock contention.
    relit: AtomicBool,
    /// Some part reads the texture accumulation target
    /// (`GpuWorld::any_texaccum`), so a reflection of this world may: the
    /// world stage asks for the target from the first frame
    /// ([`world_samples`]). A shader edit's refresh sets it again.
    texaccum: AtomicBool,
    pub(crate) upload_device: Option<(wgpu::Device, wgpu::Queue)>,
    /// Resident layer-3 parts in each rigid placement or cluster, in section order.
    section_parts: HashMap<Owner, Vec<u32>>,
    missing_opaque: HashMap<Owner, Vec<u32>>,
    /// Each drawn part's world bounds, what the guest's admission culls
    /// by; a live edit's refresh recomputes an edited section's
    /// ([`refresh_world`]).
    pub(super) part_bounds: RwLock<HashMap<(Owner, u32), native_render::world::Aabb>>,
    /// The cluster transparent parts a Halo 3 look draws, which the sorted
    /// list keys with the structure's (`native_layers_glue/frame.rs`;
    /// docs/games/h3/materials.md, "Blend modes").
    pub(super) h3_transparents: Vec<(Owner, u32)>,
    /// The BSP's water, including placed surfaces, and its mirror planes
    /// (docs/engine/native-render/water.md, "Drawing"), drawn by
    /// `native_layers_glue::h3::H3WaterStage`.
    pub(super) h3_water: Option<Vec<native_render::world::WaterPlane>>,
    /// The identity used to read the current waves at draw time.
    pub(super) wave_structure: Option<sim_bridge::level_water::Structure>,
    pub(super) inlets: Option<crate::native_water_authored::inlets::Inlets>,
    pub(super) freshwater: Option<crate::native_water_authored::interaction::Interactions>,
    /// The draw must use the adapter that installed the water lighting
    /// bindings, even on a dry map with only Studio placements.
    pub(super) uses_h3_water_pack: bool,
    /// Structure parts replaced by water: its pools, and the foam of an open
    /// sea that is another game's. The sorted list skips them.
    pub(super) h2_water_parts: HashSet<(Owner, u32)>,
    /// A person chose another game's water for the open sea, so the pack has
    /// it and the guest's ocean is not drawn (`native_ocean_glue`;
    /// docs/engine/native-render/water.md, "The open sea").
    pub(super) sea_replaced: bool,
    /// The structure BSP tag this world was loaded from: what a live
    /// edit's `Section` names.
    bsp_tag: Option<TagId>,
    layer3: Layer3Materials,
    /// The lightmap pages that decoded at the load, which the program
    /// set holds: a refreshed program's parts may sample only these.
    pages: HashSet<LightmapKey>,
    /// The fog of this load (`native_fog_glue`): the compiled layer-16
    /// passes, their fog words and the parts the fog pass draws.
    pub fog: OnceLock<(Arc<crate::native_fog_glue::FogView>, StagePalettes)>,
    /// The water edge blend of this load (`native_water_glue`): the
    /// compiled layer-6 passes, their supplies and the parts the water
    /// pass draws.
    pub water: OnceLock<(Arc<crate::native_water_glue::WaterData>, StagePalettes)>,
    /// The BSP ocean of this load (`native_ocean_glue`): what its layer-3
    /// pass compiles from, or why it cannot.
    pub ocean: OnceLock<Arc<Result<crate::native_ocean_glue::OceanData, String>>>,
    /// The scene's layers 1, 2, 5, 7, 8, 17 and 20 of this load
    /// (`native_layers_glue`).
    pub layers: OnceLock<(Arc<crate::native_layers_glue::LayersView>, StagePalettes)>,
    /// The model decorators' passes of this load (`native_decorators_glue`).
    pub decorators: OnceLock<Arc<crate::native_decorators_glue::DecoratorLooks>>,
    /// What the native lights draw over this world
    /// (`native_lights_glue`), once the light resource worker publishes.
    pub lights: OnceLock<Arc<crate::native_lights_glue::LightsWorld>>,
    /// The worker that made this world has ended: every stage it
    /// publishes is in ([`Ready::stage`]).
    loader_ended: AtomicBool,
    /// The device palettes the load expanded palettized stage bitmaps
    /// through, at the stages it used them (the rest `None`): each ask
    /// checks they are still bound.
    pub palettes: StagePalettes,
    /// The BSP's lightmap bitmap and the palettes its pages expand
    /// through, when it has pages: what a live edit of a page decodes
    /// again ([`decode_pages`]).
    lightmaps: Option<(TagId, Vec<[u32; 256]>)>,
    /// The (material, shader level) pairs whose level has no layer-3
    /// pass: a part the guest puts at one draws nothing in layer 3.
    absent_levels: HashSet<(u16, u8)>,
    /// The cluster constants this load published
    /// ([`crate::render_cluster_glue`]), withdrawn when it drops.
    clusters: Option<native_render::cluster_light::SharedClusters>,
}

impl Drop for Ready {
    fn drop(&mut self) {
        // This world's cluster constants leave tooling with it (not a newer
        // world's, published before this one dropped).
        if let Some(set) = &self.clusters {
            crate::render_cluster_glue::withdraw_set(set);
        }
        // Detach the sender first. The empty shell here and the worker's
        // payload both drop normally without queueing another retirement.
        if let Some(send) = self.retire.take() {
            crate::native_map::retire(send, timeline::setup::Stage::World, self);
        }
    }
}

impl Ready {
    /// A stage the world's worker always publishes (the layers, the
    /// decorators), `None` while it loads. Once the worker has ended
    /// without it, the stage would wait for good and draw nothing: that
    /// stops the frame by name. The fog, water, ocean and lights are not
    /// published for a BSP with none of their parts (`load_ready`), so
    /// their cells are read directly.
    pub(crate) fn stage<'a, T>(&self, cell: &'a OnceLock<T>, stage: &str) -> Option<&'a T> {
        let value = cell.get();
        if value.is_none() && self.loader_ended.load(Ordering::Acquire) {
            panic!("one_frame: {stage}: the world's worker ended without publishing it");
        }
        value
    }

    fn owns_display_lightmaps(&self) -> bool {
        self.relit.load(Ordering::Acquire)
    }

    pub(crate) fn gpu(&self) -> std::sync::MutexGuard<'_, Option<GpuWorld>> {
        self.gpu.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The shader tag (by tag index) a world material draws, by the load's
/// own material slots.
fn shader_of(ready: &Ready, material: u16) -> Option<u32> {
    ready.layer3.shaders.get(usize::from(material)).map(|t| t.0 & 0xffff)
}

/// The renderer's device and queue, set once when the renderer is
/// installed (`render_glue::install_game`).
static RENDER_DEVICE: OnceLock<(wgpu::Device, wgpu::Queue)> = OnceLock::new();

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn texture_limit() -> u32 {
    RENDER_DEVICE.get().map_or(0, |(device, _)| device.limits().max_texture_dimension_2d)
}

/// Records the renderer's device and queue for the loads and stages.
pub(crate) fn set_render_device(device: wgpu::Device, queue: wgpu::Queue) {
    let _ = RENDER_DEVICE.set((device, queue));
}

/// The renderer's device and its scene colour and depth formats.
pub(crate) fn pipeline_target() -> (wgpu::Device, wgpu::TextureFormat, wgpu::TextureFormat) {
    let (device, _) = upload_device();
    use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
    (device, COLOUR_FORMAT, DEPTH_FORMAT)
}

/// The renderer's device and queue, which a load uploads on.
pub(crate) fn upload_device() -> (wgpu::Device, wgpu::Queue) {
    RENDER_DEVICE.get().cloned().unwrap_or_else(|| unimplemented!("world: a load with no renderer installed"))
}

/// The active BSP. The index and activation distinguish reused addresses
/// within a map and a reload of the same map.
#[derive(Clone, PartialEq, Eq)]
pub struct BspKey {
    map: String,
    bsp: u32,
    index: u16,
    generation: u64,
    bsp_generation: u64,
    /// The swap reloads asked for when the load started
    /// (`native_map_work::reload_bsp_swap`): a world loaded to replace the
    /// drawn one for new lightmaps is another key of the same activation.
    swap: u64,
}

impl BspKey {
    /// The name of the map this world loaded from: what a glue that
    /// decodes a live edit's images again opens.
    pub(crate) fn map(&self) -> &str {
        &self.map
    }

    /// Whether the world this key made is still the loaded one.
    pub(crate) fn current(&self) -> bool {
        self.generation == native_map_work::generation()
            && self.bsp_generation == native_map_work::bsp_generation()
    }
}

pub type State = Arc<Mutex<MapState>>;

/// Match the guest's active BSP even if it changed before the next layer 3.
///
/// The world drawn is [`MapState::drawn`]: while a swap reload loads, the
/// world it replaces, until the new one is complete.
pub fn current_ready<'a>(state: &'a MapState, mem: &dyn GuestMemory) -> Option<&'a Arc<Ready>> {
    let (key, ready) = state.drawn()?;
    (key.current()
        && mem.u32(render_bridge::native_world::ACTIVE_BSP).ok() == Some(key.bsp)
        && active_bsp_index(mem) == Some(key.index)
        && crate::health::read_map_name(mem, &mut [0; 32]).ok().as_deref() == Some(key.map.as_str()))
        .then_some(ready)
}

/// The current world for `stage`'s draw ([`current_ready`]); `None` while
/// one loads, which [`world_pending`] bounds.
pub fn ready_or_pending(
    state: &MapState,
    mem: &dyn GuestMemory,
    stage: &str,
) -> Option<Arc<Ready>> {
    if let Some(ready) = current_ready(state, mem) {
        return Some(Arc::clone(ready));
    }
    if let Err(why) = world_pending(
        state.in_flight(),
        render_bridge::native_map_work::bsp_load_pending(),
    ) {
        let bsp = mem.u32(render_bridge::native_world::ACTIVE_BSP).ok();
        panic!("one_frame: {stage}: {why} (active BSP {bsp:x?})");
    }
    // The map load has the world in (`render_bridge::map_load`): after it
    // this stops by name.
    render_bridge::map_load::not_resident(
        "world",
        format_args!("the active BSP's world for {stage}"),
    );
    None
}

/// Where the active BSP's world is for the map load: in once it is the
/// current world and its worker has published every stage it had
/// (`MapState::loaded`); loading while that load runs or is published but
/// not complete. With none in flight, none current and none started (no
/// active BSP), the map load has no world to wait for, and a world stage
/// that draws then stops by name ([`ready_or_pending`]).
fn world_poll(current: bool, loaded: bool, in_flight: bool) -> render_bridge::map_load::Poll {
    use render_bridge::map_load::Poll;
    match (current, loaded, in_flight) {
        (true, true, _) => Poll::Resident,
        (true, false, _) | (false, _, true) => Poll::Loading,
        (false, _, false) => Poll::Idle,
    }
}

/// The active BSP's world is part of the map load (`render_bridge::map_load`):
/// the poll publishes what the worker finished ([`Host::begin_frame`]) and
/// starts the load (`native_world::load_active_bsp`), as the frame's start
/// does.
impl render_bridge::map_load::Set for Glue {
    fn name(&self) -> &'static str {
        "world"
    }

    fn poll(&self, mem: &dyn GuestMemory) -> render_bridge::map_load::Poll {
        if !render_bridge::native_world::on(&self.switches) {
            return render_bridge::map_load::Poll::Idle;
        }
        // In the frame start's order (`native_map_work`'s `native_bsp_publish`).
        Host::begin_frame(self, mem);
        render_bridge::native_world::load_active_bsp(mem);
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        world_poll(
            current_ready(&state, mem).is_some(),
            state.loaded(),
            state.in_flight(),
        )
    }
}

/// Whether a draw with no current world waits for one: the active BSP's
/// load is in flight ([`MapState::in_flight`]), or requested and started
/// at the next frame (`native_map_work::bsp_load_pending`: a map change, a
/// BSP switch or a revert asks for it). With neither, nothing publishes a
/// world for the active BSP and every world stage would draw nothing.
fn world_pending(in_flight: bool, requested: bool) -> Result<(), &'static str> {
    if in_flight || requested {
        Ok(())
    } else {
        Err("no world load is in flight or requested for the active BSP")
    }
}

/// [`current_ready`] with its key, for a glue that applies a live edit to
/// the world's copies on a worker (it opens the key's map and checks
/// [`BspKey::current`] before it writes).
pub fn current_ready_keyed(state: &MapState, mem: &dyn GuestMemory) -> Option<(Arc<Ready>, BspKey)> {
    let ready = current_ready(state, mem)?;
    Some((Arc::clone(ready), state.drawn()?.0.clone()))
}

/// The host: the current world.
pub struct Glue {
    state: State,
    switches: hooks::Switches,
    relight_requested: bool,
    /// A live edit's refresh is running ([`refresh_world`]); edits wait
    /// in the queue until it ends, so they apply in order.
    refreshing: Arc<AtomicBool>,
}

impl Host for Glue {
    fn pick_structure(
        &self,
        mem: &dyn GuestMemory,
        origin: [f32; 3],
        dir: [f32; 3],
        max: f32,
    ) -> Result<render_bridge::native_world::StructurePick, String> {
        use render_bridge::native_world::{StructureHit, StructurePick};
        let (ready, key) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ready = current_ready(&state, mem)
                .ok_or("the active BSP's world is not resident (it is loading, or no BSP is active)")?;
            (Arc::clone(ready), state.drawn().map(|(key, _)| key.clone()).ok_or("the world has no key")?)
        };
        let guard = ready
            .gpu
            .try_lock()
            .map_err(|_| "the GPU world is busy with a frame: ask again".to_owned())?;
        let world = guard.as_ref().ok_or("the world's GPU resources are released")?.world();
        let hits = native_render::world_pick::pick(world, origin, dir, max)
            .into_iter()
            .map(|hit| {
                let shader = shader_of(&ready, hit.material);
                let mut same_material: Vec<(u8, u32)> = world
                    .draws
                    .iter()
                    .filter(|d| d.owner == hit.owner && shader.is_some() && shader_of(&ready, d.material) == shader)
                    .map(|d| (3, d.part))
                    .chain(
                        world
                            .transparents
                            .iter()
                            .filter(|d| d.owner == hit.owner && shader.is_some() && shader_of(&ready, d.material) == shader)
                            .map(|d| (15, d.part)),
                    )
                    .collect();
                same_material.sort_unstable();
                same_material.dedup();
                StructureHit { hit, shader, same_material }
            })
            .collect();
        Ok(StructurePick { map: key.map, bsp: key.index, hits })
    }

    fn pick_parts(
        &self,
        mem: &dyn GuestMemory,
        origin: [f32; 3],
        dir: [f32; 3],
        max: f32,
        extra: &[(native_render::world::Owner, u32)],
    ) -> Result<Vec<render_bridge::native_world::StructureHit>, String> {
        use render_bridge::native_world::StructureHit;
        let ready = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ready = current_ready(&state, mem)
                .ok_or("the active BSP's world is not resident (it is loading, or no BSP is active)")?;
            Arc::clone(ready)
        };
        let guard = ready
            .gpu
            .try_lock()
            .map_err(|_| "the GPU world is busy with a frame: ask again".to_owned())?;
        let world = guard.as_ref().ok_or("the world's GPU resources are released")?.world();
        Ok(
            native_render::world_pick::pick_where(world, origin, dir, max, |owner, part, transparent| {
                transparent || extra.contains(&(owner, part))
            })
            .into_iter()
            .map(|hit| StructureHit {
                shader: shader_of(&ready, hit.material),
                hit,
                same_material: Vec::new(),
            })
            .collect(),
        )
    }

    fn water_parts(&self, mem: &dyn GuestMemory) -> Vec<(Owner, u32)> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        current_ready(&state, mem).map(|ready| ready.h2_water_parts.iter().copied().collect()).unwrap_or_default()
    }

    fn retire_bsp(&self) {
        self.retire_stale_bsp();
    }

    fn load_bsp(&self, mem: &dyn GuestMemory, bsp: u32) -> bool {
        let generation = native_map_work::generation();
        let Ok(map) = crate::health::loaded_map_name(mem) else { return false };
        let Some(index) = active_bsp_index(mem) else { return false };
        if map.is_empty() {
            return false;
        }
        // The map's cloud layer and world, its `clds` and `wrld` tags
        // (docs/engine/native-render/post/clouds.md, "The cloud tag"), once
        // per map load, at its first BSP: a converted level's own layer when
        // the map has no `clds` tag.
        crate::sky_tags::ensure(mem, &map, generation);
        // Its sky light and atmosphere item, from the `content/sky` package.
        crate::sky_light_package::ensure(mem, &map, generation);
        // And its mist, from the fog document of a map made here.
        crate::level_mist::ensure(&map, generation);
        // And its weather, from the sky document.
        crate::level_air::ensure(&map, generation);
        // And its material looks (docs/engine/native-render/material-look.md).
        crate::material_look_package::ensure(&map, generation);
        if !render_bridge::native_world::on(&self.switches) {
            return true;
        }
        let key = BspKey {
            map,
            bsp,
            index,
            generation,
            bsp_generation: native_map_work::bsp_generation(),
            swap: native_map_work::bsp_swap(),
        };
        let (finished, pending) = mpsc::channel();
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !key.current() {
                return false;
            }
            // The same load again only once it waited for the editor map's
            // activation ([`MapState::retry_due`]).
            if state.key.as_ref() == Some(&key) && !state.retry_due() {
                return true;
            }
            // A swap reload keeps the world drawn now drawing until this
            // load is complete ([`MapState::loading_over`]).
            let old = std::mem::take(&mut *state);
            *state = MapState::loading_over(key.clone(), pending, &old);
            state.carry_wait(&old);
            old
        };
        retired.retire();
        let device = upload_device();
        let palettes = scene_load_palettes(mem);
        crate::native_objects_glue::install_function_tables(mem);
        let relight_requested = self.relight_requested;
        let wave_structure = sim_bridge::level_water::Structure::read(mem);
        let launched = background::spawn_load("native-world load", move || {
            let loaded = load_ready(&key, device, palettes, relight_requested, wave_structure, &finished);
            report_load(&key, &finished, loaded);
        });
        if let Err(error) = launched {
            panic!("one_frame: native-world: could not start the map loader ({error})");
        }
        true
    }

    fn begin_frame(&self, mem: &dyn GuestMemory) {
        crate::level_mist::frame();
        crate::level_air::frame(mem);
        let running = crate::native_map::running_name();
        let incursion = agent::hot::region::is_incursion(running.as_deref());
        let (retired, world) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let retired = state.take_stale();
            state.publish();
            let world = state.drawn()
                .filter(|(key, ready)| (incursion || ready.freshwater.is_some()) && running.as_deref() == Some(key.map()))
                .map(|(_, ready)| Arc::clone(ready));
            (retired, world)
        };
        if let Some(retired) = retired {
            retired.retire();
        }
        if let Some(water) = world.as_ref().and_then(|w| w.freshwater.as_ref()) {
            water.note_player(mem);
        }
        if let Some(world) = world.filter(|_| incursion) {
            let preload = world.instance_preload.lock().unwrap_or_else(|e| e.into_inner()).take();
            let mask = crate::instance_draw::frame_with_preload(preload, Some(mem));
            if let Some(inlets) = &world.inlets {
                inlets.publish(mask);
                inlets.effects.prepare(inlets.generated(mask), mem);
            }
        } else if incursion {
            // No current world yet. Retire the last map's bodies without
            // starting first-use reads ahead of the BSP's material set.
            native_render::bodies::publish_instances(Vec::new());
        } else {
            crate::instance_draw::frame();
        }
        self.refresh_edits();
    }

    fn draw_scene(&self, mem: &dyn GuestMemory, scene: &frame_scene::FrameScene,
        view: &frame_scene::View, placements: &[u16], select: Option<RenderCamera>) {
        let groups = native_render::bodies::published_instances();
        let live = || !groups.is_empty();
        // An empty cluster flood has no BSP work on ordinary maps.
        if view.clusters.is_empty() && !live() { return; }
        // The main view's camera cluster picks the setting a Halo 3 material
        // that follows the camera draws under (`h3_render::camera_atmosphere`).
        if let Some(main) = crate::render_object::main_view(scene).filter(|&i| scene.views[i].key == view.key) {
            let cluster = scene.cluster_gathers.get(main).and_then(Option::as_ref).and_then(|g| g.start);
            h3_render::camera_atmosphere::set_camera_cluster(cluster);
        }
        let ready = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // BSP residency is published at the frame boundary. A loading
            // frame has no resident world to submit.
            let Some(ready) = ready_or_pending(&state, mem, "world") else {
                return;
            };
            ready
        };
        let cull_camera = native_render::camera::display_camera(view.camera, projection_factor());
        let frustum = GpuWorld::draw_frustum(&select.unwrap_or(cull_camera).view_projection(), true);
        let owners = scene.clusters_of(view).iter().map(|&id| Owner::Cluster(id.into()))
            .chain(placements.iter().map(|&id| Owner::Instance(id.into())));
        let bounds = ready.part_bounds.read().unwrap_or_else(|e| e.into_inner());
        if let Some((owner, part)) = display_section_parts(owners.clone(), &ready.missing_opaque,
            &bounds, &frustum).first() {
            // The part is not among `section_parts`: it draws nothing.
            logging::gap!((), "one_frame: visible BSP {owner:?} part {part} has no opaque material program; it draws nothing");
        }
        let resident: usize = owners.clone().map(|o| ready.section_parts.get(&o).map_or(0, Vec::len)).sum();
        let mut parts = display_section_parts(owners, &ready.section_parts, &bounds, &frustum);
        if select.is_some() {
            native_render::vr_cull::note_parts(resident, resident.saturating_sub(parts.len()));
        }
        drop(bounds);
        // `render.toggle structure.layer3` and `structure.cluster<C>.part<P>`.
        native_render::structure_toggles::retain_drawn(3, &mut parts);
        let Some(work) = world_work(&parts, live) else { return };
        let stencil = (gfx::state::StencilState::default(), Vec::new());
        let (device, color, depth) = pipeline_target();
        // The materials' clock, which a mirror's own selection of this view
        // animates by too (`WorldPass::mirror_selection`).
        let time = native_render::layer_pass::render_time(&ReadMemory(mem));
        let selection = if work == WorldWork::LiveOnly {
            Arc::new(WorldSelection::default())
        } else {
            let mut guard = ready.gpu();
            let gpu = guard.as_mut().expect("one_frame: resident world missing GPU resources");
            configure_world(gpu, depth, Some(layer_3_cull()), &stencil);
            let levels = part_levels(gpu, &ready.absent_levels, scene.structure_levels_of(view), &mut parts);
            let mut selection = gpu.select_unculled_at(&parts, &levels).expect("one_frame: BSP part selection");
            let size = native_render::frame_graph::targets::game(1).expect("world: accumulation target").size;
            gpu.select_accumulation_size(&mut selection, Some(size));
            gpu.animate_selection(&mut selection, time)
                .expect("one_frame: BSP material animation");
            if let Some(missing) = gpu.prepare_refusal(&device, color, depth, &selection) {
                panic!("one_frame: BSP material bindings: {missing}");
            }
            Arc::new(selection)
        };
        native_render::frame_builder().push(native_render::stage::FrameOp::Stage {
            slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: view.key.view },
            stage: Box::new(WorldPass {
                work, groups, selection, ready, camera: view.camera, cull_camera, stencil, cull: Some(layer_3_cull()),
                token: view_token(scene.id.frame, view.key.view.into()),
                casters: scene.nearby_casters.iter()
                    .filter(|(i, _)| scene.views.get(*i as usize).is_some_and(|v| v.key == view.key))
                    .map(|(_, c)| c.clone())
                    .collect(),
                map_epoch: scene.id.map_epoch,
                view: view.key.view,
                time,
            }),
        });
    }
}

impl Glue {
    fn retire_stale_bsp(&self) {
        let retired = self.state.lock().unwrap_or_else(|e| e.into_inner()).take_stale();
        if let Some(retired) = retired {
            retired.retire();
        }
    }
}

impl Glue {
    /// Starts a live edit's refresh of the current world
    /// (docs/apps/studio/realtime-edits.md, "The native refresh") once the
    /// world is resident and no refresh is running: the queued edits are
    /// decoded again from the map file, which the raw overlay serves
    /// edited, on a worker, and applied under the world's GPU lock
    /// ([`refresh_world`]). While the world loads they wait: the load
    /// may have read the file before the edit.
    fn refresh_edits(&self) {
        use render_bridge::native_edits::{self, Consumer};
        if !native_edits::pending(Consumer::World) || self.refreshing.load(Ordering::Acquire) {
            return;
        }
        let Some((ready, key)) = self.state.lock().unwrap_or_else(|e| e.into_inner()).edit_target() else {
            return;
        };
        let edits = native_edits::drain(Consumer::World);
        if edits.is_empty() {
            return;
        }
        self.refreshing.store(true, Ordering::Release);
        let refreshing = Arc::clone(&self.refreshing);
        let worker_key = key.clone();
        let launched = background::spawn("native-world edits", move || {
            refresh_world(&worker_key, &ready, &edits);
            refreshing.store(false, Ordering::Release);
        });
        if let Err(e) = launched {
            self.refreshing.store(false, Ordering::Release);
            logging::warn!(target: "native_world", "could not start the live edit refresh ({e}); the world reloads");
            reload_for_edit(&key, "the refresh did not start");
        }
    }
}

/// What one drain of live edits asks of the world loaded from BSP tag
/// `bsp` ([`refresh_plan`]).
#[derive(Debug, Default, PartialEq)]
struct RefreshPlan {
    /// Why the world reloads instead, if it does.
    reload: Option<String>,
    /// Sections of this world replaced in place.
    sections: Vec<load::SectionOwner>,
    /// Images whose textures are rewritten in place.
    images: Vec<(TagId, u32)>,
    /// Shader, template, pass and vertex shader tags whose programs are
    /// refreshed ([`refresh_shaders`]).
    shaders: Vec<u32>,
}

impl RefreshPlan {
    /// Whether this plan invalidates the world's reconstructed lightmap
    /// pages (an offline bake over geometry and lightmap): a section it
    /// replaces in place, or a page of the BSP's lightmap bitmap
    /// `lightmap`. A shader's constants, another texture, and a reload
    /// (whose new world reads its own pages, the old one drawing as it
    /// was until the swap) keep them. A shader refresh that rebuilds a
    /// program drops them itself ([`refresh_shaders`]).
    fn relit_by(&self, lightmap: Option<TagId>) -> bool {
        let page = |(tag, _): &(TagId, u32)| lightmap.is_some_and(|l| l.0 & 0xffff == tag.0 & 0xffff);
        self.reload.is_none() && (!self.sections.is_empty() || self.images.iter().any(page))
    }
}

/// Drops the world's reconstructed lightmap pages: it draws retail's.
fn discard_relight(key: &BspKey, ready: &Ready) {
    let mut guard = ready.gpu();
    if let Some(gpu) = guard.as_mut() {
        gpu.discard_relight();
    }
    ready.relit.store(false, Ordering::Release);
    logging::warn!(target: "native_world", "{} BSP {}: live edit invalidates reconstructed pages, using retail", key.map, key.index);
}

/// Sorts `edits` for the world loaded from `bsp`: a section of it is
/// replaced in place, or reloads the world when its counts grew (or its
/// kind is unknown); another BSP's section waits for that BSP's own load,
/// which reads the edited file; an image is rewritten; an edited shader
/// refreshes the programs built from it. A field write to this BSP's
/// `sbsp`, or to the loaded `ltmp`, rebuilds the world from the overlaid
/// metadata (the load reads instances, materials, fog and lightmap
/// records from it), unless the same drain replaces a section of this
/// BSP: then the write is that section's record and bounds, which the
/// in-place refresh recomputes. Tags match by index, as
/// `native_map::tag_of` does.
fn refresh_plan(bsp: Option<TagId>, edits: &[render_bridge::native_edits::Edit]) -> RefreshPlan {
    use render_bridge::native_edits::{Edit, KIND_CLUSTER, KIND_INSTANCE_DEF, LTMP, SBSP};
    let ours = |tag: u32| bsp.is_some_and(|b| b.0 & 0xffff == tag & 0xffff);
    let mut plan = RefreshPlan::default();
    let mut structure = None;
    for &edit in edits {
        match edit {
            Edit::Tag { group: SBSP, tag } if ours(tag) => {
                structure.get_or_insert("a field of the structure BSP changed");
            }
            Edit::Tag { group: LTMP, .. } if bsp.is_some() => {
                structure.get_or_insert("a field of the BSP's lightmap changed");
            }
            Edit::Section { bsp, .. } if !ours(bsp) => {}
            Edit::Section { kind, index, grown: true, .. } => {
                plan.reload.get_or_insert(format!("section {kind}:{index} changed its counts"));
            }
            Edit::Section { kind: KIND_CLUSTER, index, .. } => plan.sections.push(load::SectionOwner::Cluster(index)),
            Edit::Section { kind: KIND_INSTANCE_DEF, index, .. } => {
                plan.sections.push(load::SectionOwner::InstanceDefinition(index));
            }
            Edit::Section { kind, index, .. } => {
                plan.reload.get_or_insert(format!("section {kind}:{index} is of an unknown kind"));
            }
            Edit::Image { bitmap, image } => plan.images.push((TagId(bitmap), image)),
            Edit::Shader { tag } => plan.shaders.push(tag),
            // Models are the objects' copy. Another tag's field write
            // changes nothing this copy reads from metadata live.
            Edit::Model { .. } | Edit::Tag { .. } => {}
        }
    }
    if let Some(why) = structure
        && plan.sections.is_empty()
    {
        plan.reload.get_or_insert_with(|| why.to_owned());
    }
    plan
}

/// The pages of the BSP's lightmap bitmap that `images` edits, each
/// decoded again through every palette the load held, as the load decodes
/// them ([`decode_lightmap`]); a page that does not decode says why.
/// Another bitmap's image is not a page.
fn decode_pages<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>, files: &mut assets::ResourceFiles, ready: &Ready, images: &[(TagId, u32)],
) -> Vec<(LightmapKey, Result<Image, String>)> {
    let Some((bitmap, palettes)) = ready.lightmaps.as_ref() else { return Vec::new() };
    let edited: Vec<u16> = images
        .iter()
        .filter(|(tag, _)| tag.0 & 0xffff == bitmap.0 & 0xffff)
        .filter_map(|&(_, image)| u16::try_from(image).ok())
        .collect();
    if edited.is_empty() {
        return Vec::new();
    }
    let read = tags::DecodedTag::read(map, *bitmap)
        .map_err(|e| format!("the BSP lightmap bitmap does not read ({e})"))
        .and_then(|tag| match tag.data {
            tags::TagData::Bitmap(b) => Ok(b),
            _ => Err("the BSP lightmap tag is not a bitmap".to_owned()),
        });
    let mut out = Vec::new();
    for page in edited {
        let image = read
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|b| b.images.get(usize::from(page)).ok_or_else(|| "no such lightmap bitmap page".to_owned()));
        // A colour page (the converted Halo 1 pages) has no palette.
        if image.as_ref().is_ok_and(|i| i.format != tags::PixelFormat::P8) {
            let decoded = image.and_then(|i| decode_lightmap(i, None, files, true));
            out.push((LightmapKey { page, palette: None }, decoded));
            continue;
        }
        for (n, palette) in palettes.iter().enumerate() {
            let Ok(palette_index) = u8::try_from(n) else { break };
            let decoded = image.clone().and_then(|i| decode_lightmap(i, Some(palette), files, true));
            out.push((LightmapKey { page, palette: Some(palette_index) }, decoded));
        }
    }
    out
}

/// Reloads the world for a live edit it cannot take in place, as a swap
/// (`native_map_work::reload_bsp_swap`): the world drawn now stays
/// current and keeps drawing until the reload is complete
/// ([`MapState::drawn`]), and the load is asked for in the same step, so
/// no frame finds the world gone with nothing in flight or asked for
/// ([`ready_or_pending`]). This runs on the refresh's worker, while the
/// guest thread draws: `reload_bsp` would make the drawn world stale
/// before it asks for the load.
fn reload_for_edit(key: &BspKey, why: &str) {
    logging::info!(target: "native_world", "{} BSP {}: a live edit reloads the world ({why}); the world drawn stays until the reload is complete", key.map, key.index);
    render_bridge::native_edits::applied("world", "drain(s) reloading the world", render_bridge::native_edits::Applied::Reload, 1);
    native_map_work::reload_bsp_swap();
}

/// `edits` without the metadata edits ([`Edit::Tag`], [`Edit::Shader`])
/// when the overlaid file does not hold them (`unbacked`, from
/// `native_edits::unbacked`), with why and how many were left out: the
/// world reads metadata from the file, so neither a refresh nor a reload
/// would show them. Raw edits go through the raw overlay and stay.
///
/// [`Edit::Tag`]: render_bridge::native_edits::Edit::Tag
/// [`Edit::Shader`]: render_bridge::native_edits::Edit::Shader
fn backed_edits(
    edits: &[render_bridge::native_edits::Edit],
    unbacked: Option<String>,
) -> (Vec<render_bridge::native_edits::Edit>, Option<(String, usize)>) {
    use render_bridge::native_edits::Edit;
    let Some(why) = unbacked else { return (edits.to_vec(), None) };
    let (kept, skipped): (Vec<Edit>, Vec<Edit>) =
        edits.iter().copied().partition(|e| !matches!(e, Edit::Tag { .. } | Edit::Shader { .. }));
    let skipped = (!skipped.is_empty()).then_some((why, skipped.len()));
    (kept, skipped)
}

/// Applies one drain of live edits to `ready`, the world of `key`: the
/// sections decoded again and replaced in place with their bounds
/// recomputed (the GPU world's and the admission's), the images decoded
/// again at each stage that samples them and their textures rewritten.
/// A section the world cannot take in place reloads the world
/// ([`reload_for_edit`]): the world drawn now keeps drawing until the
/// reload is complete, and a reload that fails keeps it
/// ([`MapState::publish`]). An image whose size, levels or format changed
/// triggers a swap for a larger pack texture, otherwise it keeps its
/// pixels until the map reloads and says so. Edited shaders go
/// first ([`refresh_shaders`]). Metadata edits the overlaid file does not
/// hold (`native_edits::unbacked`: a converted map with no file) are not
/// applied: a refresh or a reload from the file would read the old bytes.
fn refresh_world(key: &BspKey, ready: &Ready, edits: &[render_bridge::native_edits::Edit]) {
    let reload = |why: String| reload_for_edit(key, &why);
    let (edits, unbacked) = backed_edits(edits, render_bridge::native_edits::unbacked());
    if let Some((why, skipped)) = unbacked {
        logging::warn!(
            target: "native_world",
            "{} BSP {}: {skipped} live edit(s) not applied to the native world: the map's file does not hold them ({why}); the world drawn stays",
            key.map, key.index
        );
        render_bridge::native_edits::applied("world", "tag or shader edit(s)", render_bridge::native_edits::Applied::Skipped, skipped);
    }
    let edits = &edits[..];
    let plan = refresh_plan(ready.bsp_tag, edits);
    // The reconstructed pages hold while the geometry and the lightmap
    // do: a shader's constants or a texture keep them, and a reload's new
    // world reads its own (`relit_by`).
    if ready.owns_display_lightmaps() && plan.relit_by(ready.lightmaps.as_ref().map(|(bitmap, _)| *bitmap)) {
        discard_relight(key, ready);
    }
    if let Some(why) = &plan.reload {
        return reload(why.clone());
    }
    if !plan.shaders.is_empty() {
        if let Err(why) = refresh_shaders(key, ready, &plan.shaders) {
            return reload(why);
        }
    }
    if plan.sections.is_empty() && plan.images.is_empty() {
        return;
    }
    let Some((device, queue)) = ready.upload_device.as_ref() else { return };
    let (mut map, files) = match crate::native_map::open(&key.map) {
        Ok(opened) => opened,
        Err(e) => return reload(format!("the map does not open: {e}")),
    };
    let mut raw = Raw(files);
    let sections = match ready.bsp_tag.filter(|_| !plan.sections.is_empty()) {
        Some(bsp) => match load::wide_geometry(&mut map, &mut raw, bsp)
            .and_then(|wide| load::load_sections(&mut map, &mut raw, bsp, &plan.sections, wide.as_ref()))
        {
            Ok(sections) => sections,
            Err(e) => return reload(e.to_string()),
        },
        None => Vec::new(),
    };
    // Which stages sample each image, read under the lock; the decodes
    // run without it.
    let stages: Vec<((TagId, u32), Vec<usize>)> = {
        let gpu = ready.gpu();
        let Some(gpu) = gpu.as_ref() else { return };
        plan.images.iter().map(|&(bitmap, image)| ((bitmap, image), gpu.image_stages(bitmap, image))).collect()
    };
    let decoded: Vec<_> = stages
        .into_iter()
        .map(|((bitmap, image), at)| {
            ((bitmap, image), native_render::stage_images::decode_stages(&mut map, &mut raw.0, &ready.palettes, bitmap, image, &at))
        })
        .collect();
    let pages = decode_pages(&mut map, &mut raw.0, ready, &plan.images);
    #[cfg(not(target_arch = "wasm32"))]
    let packed = crate::upscale::selected(&map, &plan.images);
    // A gel is image 0 of its bitmap, uploaded as the lights' load decoded
    // it (no palette).
    let gels: Vec<(TagId, Image)> = plan
        .images
        .iter()
        .filter(|&&(bitmap, image)| image == 0 && ready.lights.get().is_some_and(|l| l.has_gel(bitmap.0)))
        .filter_map(|&(bitmap, _)| Some((bitmap, light_image(&mut map, &mut raw.0, bitmap, 0, 0, &None)?.0)))
        .collect();
    if !key.current() {
        return;
    }
    let mut guard = ready.gpu();
    let Some(gpu) = guard.as_mut() else { return };
    let mut edited = HashSet::new();
    for (owner, input) in &sections {
        match gpu.replace_section(queue, *owner, input) {
            Ok(_) => {
                edited.insert(*owner);
            }
            // It did not decode at load: the guest draws it.
            Err(native_render::world::SectionRefusal::NoSection) => {}
            Err(why) => {
                drop(guard);
                return reload(format!("{owner:?}: {why:?}"));
            }
        }
    }
    let mut rewritten = 0;
    for ((bitmap, image), pixels) in &decoded {
        match gpu.rewrite_image(queue, *bitmap, *image, pixels) {
            Ok(_) => rewritten += 1,
            #[cfg(not(target_arch = "wasm32"))]
            Err(native_render::gpu::ImageRefusal::Size) if packed.contains(&(*bitmap, *image)) => {
                drop(guard);
                return reload("the edited picture needs a different texture size".into());
            }
            Err(why) => logging::info!(
                target: "native_world", "{} BSP {}: bitmap {:#010x} image {image} keeps its pixels until the map reloads ({why:?})",
                key.map, key.index, bitmap.0
            ),
        }
    }
    for (page, decoded) in &pages {
        match decoded {
            Ok(pixels) => {
                match gpu.rewrite_page(queue, *page, pixels) {
                    Ok(_) => rewritten += 1,
                    Err(why) => logging::info!(
                        target: "native_world", "{} BSP {}: lightmap page {} palette {:?} keeps its pixels until the map reloads ({why:?})",
                        key.map, key.index, page.page, page.palette
                    ),
                }
            }
            // It did not decode at load either, or no longer does: the
            // the guest draws what used it.
            Err(why) if !gpu.page_textures(*page).is_empty() => {
                logging::warn!(
                    target: "native_world", "{} BSP {}: lightmap page {} palette {:?} does not decode ({why}); it keeps its pixels",
                    key.map, key.index, page.page, page.palette
                );
            }
            Err(_) => {}
        }
    }
    for (bitmap, pixels) in &gels {
        match gpu.rewrite_gel(device, queue, bitmap.0, pixels) {
            Ok(_) => rewritten += 1,
            Err(why) => logging::info!(
                target: "native_world", "{} BSP {}: gel {:#010x} keeps its pixels until the map reloads ({why:?})",
                key.map, key.index, bitmap.0
            ),
        }
    }
    if !edited.is_empty() {
        let mut bounds = ready.part_bounds.write().unwrap_or_else(|e| e.into_inner());
        for d in gpu.world().draws.iter().filter(|d| edited.contains(&d.owner)) {
            bounds.insert((d.owner, d.part), d.bounds);
        }
        for d in gpu.world().transparents.iter().filter(|d| edited.contains(&d.owner)) {
            bounds.insert((d.owner, d.part), d.bounds);
        }
    }
    drop(guard);
    render_bridge::native_edits::applied("world", "section(s) replaced", render_bridge::native_edits::Applied::InPlace, edited.len());
    render_bridge::native_edits::applied("world", "image(s), page(s) or gel(s) rewritten", render_bridge::native_edits::Applied::InPlace, rewritten);
    // Flush the writes before the next admitted draw.
    queue.submit([]);
}

/// Whether shader `shader` is built from one of the `edited` tags (matched
/// by index): it is one, or its material uses one
/// (`tags_material::Material::uses`). A shader that no longer resolves
/// counts as built from them: the edit may be what broke it. Each answer
/// is kept in `known`.
pub(crate) fn shader_edited(
    lib: &mut tags_material::ShaderLibrary,
    known: &mut HashMap<TagId, bool>,
    edited: &[TagId],
    shader: TagId,
) -> bool {
    if let Some(&known) = known.get(&shader) {
        return known;
    }
    let same = edited.iter().any(|t| t.0 & 0xffff == shader.0 & 0xffff);
    let uses = same || lib.material(shader, None).map(|m| edited.iter().any(|&t| m.uses(t))).unwrap_or(true);
    known.insert(shader, uses);
    uses
}

/// The world materials (by index into `shaders`) whose shader `edited`
/// says is built from an edited tag, ascending.
fn edited_materials(shaders: &[TagId], edited: &mut dyn FnMut(TagId) -> bool) -> Vec<u16> {
    shaders
        .iter()
        .enumerate()
        .filter_map(|(m, &shader)| u16::try_from(m).ok().filter(|_| edited(shader)))
        .collect()
}

/// Refreshes the world's material programs built from the edited
/// `tags` (`Edit::Shader`: shaders, templates, passes, vertex shaders;
/// docs/apps/studio/realtime-edits.md, "The native refresh"). The shaders are
/// read again from the map file, which the metadata overlay serves
/// edited; each native material built from an edited tag is compiled
/// again as the load compiled it and put in place
/// (`GpuWorld::refresh_programs`): its uniform buffers rewritten when
/// only constants changed, its programs rebuilt otherwise. Materials the
/// load left on the guest stay there; their draws read the edit from
/// guest memory. Err says why the world reloads (as a swap): a refreshed
/// material would draw other parts than it does, or no longer compiles
/// (nothing refreshed), or another of this load's consumers (the fog, the
/// water, the layers, the lights, the decorators) draws an edited shader,
/// whose own copy the reload builds again (the world's materials took the
/// edit in place first).
fn refresh_shaders(key: &BspKey, ready: &Ready, tags: &[u32]) -> Result<(), String> {
    let Some((device, queue)) = ready.upload_device.as_ref() else { return Ok(()) };
    let (mut map, mut files) = crate::native_map::open(&key.map).map_err(|e| format!("the map does not open: {e}"))?;
    let mut lib = tags_material::ShaderLibrary::read(&mut map).map_err(|e| format!("the shader tags do not read ({e})"))?;
    let edited: Vec<TagId> = tags.iter().map(|&t| TagId(t)).collect();
    let mut known = HashMap::new();
    let affected = edited_materials(&ready.layer3.shaders, &mut |s| shader_edited(&mut lib, &mut known, &edited, s));
    if affected.is_empty() {
        return Ok(());
    }

    // The consumers that compile their own copy of a shader reload with
    // the world.
    let mut users = Vec::new();
    let draws = |programs: &dyn Fn(u16) -> bool| affected.iter().any(|&m| programs(m));
    if ready.fog.get().is_some_and(|(fog, _)| draws(&|m| fog.programs.contains_key(&m))) {
        users.push("the fog");
    }
    if ready.water.get().is_some_and(|(water, _)| draws(&|m| water.programs.contains_key(&m))) {
        users.push("the water");
    }
    if ready.layers.get().is_some_and(|(view, _)| draws(&|m| view.layers.values().any(|d| d.programs.contains_key(&m)))) {
        users.push("the layers");
    }
    if ready.lights.get().is_some_and(|lights| draws(&|m| lights.draws_material(m))) {
        users.push("the lights");
    }
    if let Some(decorators) = ready.decorators.get() {
        let ids: Vec<TagId> = decorators
            .shaders()
            .into_iter()
            .filter_map(|index| map.tags().get(usize::from(index)).map(|t| t.id))
            .collect();
        if ids.into_iter().any(|s| shader_edited(&mut lib, &mut known, &edited, s)) {
            users.push("the decorators");
        }
    }
    // Their copies reload with the world, after the world's own
    // materials have taken the edit in place: the world drawn shows it
    // until the swap.
    let others = (!users.is_empty()).then(|| format!("{} draw an edited shader", users.join(", ")));

    // The native materials among them, and the parts they draw.
    let (world, native, before) = {
        let gpu = ready.gpu();
        let Some(gpu) = gpu.as_ref() else { return others.map_or(Ok(()), Err) };
        let native: HashSet<u16> = affected.iter().copied().filter(|&m| gpu.material_program(m).is_some()).collect();
        // The refresh rebuilds level 0's programs only.
        if native.iter().any(|&m| (1..=7).any(|level| gpu.has_level(m, level))) {
            return Err("an edited material draws at later shader levels too, which a refresh does not rebuild".into());
        }
        let w = gpu.world();
        let world = World {
            draws: w.draws.iter().filter(|d| native.contains(&d.material)).cloned().collect(),
            batches: w.batches.iter().filter(|b| native.contains(&b.material)).cloned().collect(),
            placements: w.placements.clone(),
            ..Default::default()
        };
        let before: HashSet<(Owner, u32)> = world.draws.iter().map(|d| (d.owner, d.part)).collect();
        (world, native, before)
    };
    if native.is_empty() {
        return others.map_or(Ok(()), Err);
    }
    let page_ready = |page| {
        if ready.pages.contains(&page) {
            Ok(())
        } else {
            Err("a part's lightmap page does not decode (page unavailable)".to_owned())
        }
    };
    let mut decoder = StageDecoder::new(ready.palettes.clone());
    let mut layered = LayeredImages::new();
    // As the load compiles them: the arm at the lightmap stage.
    let _bundle = native_render::program::bundle_scope();
    let out = material_programs(&mut map, &mut files, &ready.layer3, &world, &page_ready, &mut decoder,
        &mut layered, key, Some(&native), true);
    if let Some((why, _)) = out.refused.iter().next() {
        return Err(format!("an edited material no longer compiles ({why})"));
    }
    if out.parts != before {
        return Err("an edited material would draw other parts".into());
    }
    if !key.current() {
        return others.map_or(Ok(()), Err);
    }
    let images = out.images;
    let mut guard = ready.gpu();
    let Some(gpu) = guard.as_mut() else { return others.map_or(Ok(()), Err) };
    let done = gpu.refresh_programs(device, queue, out.programs, &mut |stage| match stage {
        Stage::Bitmap { bitmap, image } => images.get(&(bitmap, image)).cloned(),
        _ => None,
    }, &layered)?;
    ready.texaccum.store(gpu.any_texaccum(), Ordering::Relaxed);
    // A rebuilt program binds the load's pages: the reconstructed ones
    // go (`RefreshPlan::relit_by`).
    if !done.rebuilt.is_empty() && ready.owns_display_lightmaps() {
        gpu.discard_relight();
        ready.relit.store(false, Ordering::Release);
        logging::warn!(target: "native_world", "{} BSP {}: a rebuilt material invalidates reconstructed pages, using retail", key.map, key.index);
    }
    drop(guard);
    {
        use render_bridge::native_edits::{Applied, applied};
        applied("world", "material(s) whose constants changed", Applied::InPlace, done.constants.len());
        applied("world", "material program(s) rebuilt", Applied::Refresh, done.rebuilt.len());
    }
    // Flush the writes before the next admitted draw.
    queue.submit([]);
    logging::info!(
        target: "native_world", "{} BSP {}: a shader edit refreshed {} materials' constants and rebuilt {} ({} unchanged)",
        key.map, key.index, done.constants.len(), done.rebuilt.len(), done.unchanged.len()
    );
    others.map_or(Ok(()), Err)
}

/// Installs the world host and the other native stages.
pub fn install() {
    // Dynamic's cluster constants build from Halo 2's source unless a
    // game's own (registered at startup) claims the level.
    crate::native_cluster_glue::register();
    let state: State = Arc::default();
    let switches = hooks::Switches::from_env().unwrap_or_default();
    let glue = Arc::new(Glue {
        state: Arc::clone(&state),
        relight_requested: native_render::lighting::lighting().is_ok_and(native_render::lighting::Lighting::is_relight),
        switches,
        refreshing: Arc::default(),
    });
    render_bridge::native_world::set_host(Arc::clone(&glue) as Arc<dyn Host>);
    render_bridge::map_load::register(glue);
    crate::native_fog_glue::install(Arc::clone(&state));
    crate::native_water_glue::install(Arc::clone(&state));
    crate::native_ocean_glue::install(Arc::clone(&state));
    crate::native_layers_glue::install(Arc::clone(&state));
    crate::native_decorators_glue::install(Arc::clone(&state));
    crate::native_lights_glue::install(state);
    // The post loads its own screen effects (`native_post_glue::EffectsSlot`).
    crate::native_post_glue::install();
    crate::native_hud_glue::install();
    #[cfg(feature = "movie-player")]
    crate::movie_display_glue::install();
}

/// Each of `parts` the guest's layer-3 list puts at a shader level past
/// the first (`levels`, `0x0001bf50`), with that level: the world draws
/// it with the level's layer-3 pass, as retail's sorted handler does. A
/// part at a level with no layer-3 pass (`absent`) leaves `parts`: retail
/// draws nothing for it in layer 3. One whose level has no native
/// program draws level 0's, said once.
fn part_levels(
    gpu: &GpuWorld, absent: &HashSet<(u16, u8)>, levels: &[frame_scene::StructureLevel], parts: &mut Vec<(Owner, u32)>,
) -> HashMap<(Owner, u32), u8> {
    let mut out = HashMap::new();
    if levels.is_empty() {
        return out;
    }
    let mut dropped = HashSet::new();
    for l in levels {
        let part = (l.owner, l.part);
        let Some(material) = gpu.part_material(part) else { continue };
        if absent.contains(&(material, l.level)) {
            dropped.insert(part);
        } else if gpu.has_level(material, l.level) {
            out.insert(part, l.level);
        } else {
            logging::gap!((), "one_frame: BSP material {material} has no native program at shader level {}; its parts there draw level 0's pass", l.level);
        }
    }
    if !dropped.is_empty() {
        parts.retain(|p| !dropped.contains(p));
    }
    out
}

/// The flood supplies newly visible clusters and fully opaque rigid placements.
fn display_section_parts(
    sections: impl Iterator<Item = Owner>, resident: &HashMap<Owner, Vec<u32>>,
    bounds: &HashMap<(Owner, u32), native_render::world::Aabb>, frustum: &native_render::cull::Frustum,
) -> Vec<(Owner, u32)> {
    let mut selected = Vec::new();
    for owner in sections {
        for &part in resident.get(&owner).into_iter().flatten() {
            if bounds.get(&(owner, part)).is_some_and(|b| frustum.may_see(b)) {
                selected.push((owner, part));
            }
        }
    }
    selected
}

/// One view's world pass.
/// Set once a mirror's (or probe face's) selection of the world sampled the
/// texture accumulation target: from then on the world stage asks the frame
/// for it ([`WorldPass::samples`]), so the mirror finds it bound. The frame
/// that finds it missing draws its reflection without the world.
static MIRROR_TEXACCUM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a game view's world stage samples: the accumulation target
/// (`Game(1)`) when its own selection reads it (`view`), when some part of
/// the world reads it (`world`, [`Ready::texaccum`]), or once a
/// reflection's selection has found it missing (`missed`,
/// [`MIRROR_TEXACCUM`]). A mirror or probe face draws parts of its own
/// choosing (`WorldPass::mirror_parts`), which may read it where the
/// view's do not; asked for only after a reflection missed it, the first
/// reflection that needs it draws no world (the first frame from a
/// `render.view` camera, whose mirror sees parts the player's did not).
fn world_samples(view: bool, world: bool, missed: bool) -> Vec<frame_types::TargetRef> {
    (view || world || missed).then_some(frame_types::TargetRef::Game(1)).into_iter().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorldWork {
    Geometry,
    LiveOnly,
}

/// A view looking away from Incursion's launch pad can still be full of
/// built ground. Its moving map is fitted to this camera on every walk.
fn world_work(parts: &[(Owner, u32)], live: impl FnOnce() -> bool) -> Option<WorldWork> {
    if parts.is_empty() { live().then_some(WorldWork::LiveOnly) } else { Some(WorldWork::Geometry) }
}

struct WorldPass {
    groups: Vec<Arc<native_render::bodies::InstanceGroup>>,
    work: WorldWork,
    selection: Arc<WorldSelection>,
    ready: Arc<Ready>,
    camera: RenderCamera,
    /// The lens the GPU culls the selection by (`display_camera` at the
    /// view's projection factor).
    cull_camera: RenderCamera,
    /// The stencil the pass draws with, and the sections it marks.
    stencil: (gfx::state::StencilState, Vec<Owner>),
    /// The cull at the layer-3 call ([`inherited_cull`]; `None`: it did
    /// not read).
    cull: Option<native_render::program::Cull>,
    /// This game view in this frame ([`view_token`]): its later layers'
    /// culls read the pyramid its cull builds.
    token: u64,
    /// The scene's objects that may cast the sun's shadow into this view
    /// (`FrameScene::nearby_casters`), and the map they are of: the
    /// Dynamic lighting row skins them into its cascades.
    casters: Vec<frame_scene::NearbyCaster>,
    map_epoch: u64,
    /// The game view, whose light stages offer the lights the Dynamic row
    /// shadows ([`native_render::local_shadows::offer`]).
    view: u8,
    /// The materials' clock the view's selection was animated at, which a
    /// mirror's selection takes too ([`WorldPass::mirror_selection`]).
    time: Option<f64>,
}

/// `CULLMODE` and `FRONTFACE` as a pipeline takes them
/// (`gfx::translate::primitive_state`).
pub fn inherited_cull((cull, front): (gfx::state::CullMode, gfx::state::FrontFace)) -> native_render::program::Cull {
    let rs = gfx::state::RenderState {
        cull_mode: cull,
        front_face: front,
        ..Default::default()
    };
    let p = gfx::translate::primitive_state(
        &rs,
        wgpu::PrimitiveTopology::TriangleList,
        gfx::translate::Capabilities::from_features(wgpu::Features::empty()),
    );
    (p.cull_mode, p.front_face)
}

/// The cull layer 3's passes that set no `CULLMODE` draw with. Layer 3 is a
/// layer draw (`0x00044550`, mask `0x00bffdee`, docs/engine/engine/layer-draw.md),
/// which sets `[0x004670bc]`, so the first shader draw after it (`0x0001bbf0`)
/// runs the layer setup: `CULLMODE` and `FRONTFACE` clockwise
/// ([`native_render::fog_gpu::layer_cull`]), a front-face cull. A one-sided
/// panel seen from behind (01a's `panel_mech_ext_window` outside the armour
/// room's window) is then never drawn.
pub(crate) fn layer_3_cull() -> native_render::program::Cull {
    inherited_cull(native_render::fog_gpu::layer_cull())
}

fn configure_world(
    gpu: &mut GpuWorld, depth: wgpu::TextureFormat, cull: Option<native_render::program::Cull>,
    stencil: &(gfx::state::StencilState, Vec<Owner>),
) {
    configure_world_as(gpu, depth, cull, stencil, false, false);
}

/// [`configure_world`] for a replay of the view (a mirror or a probe face,
/// `InheritedCull::replay`): a pass that tests `Equal` against the view's
/// earlier layers lays its own depth, and where the camera is mirrored
/// (`turned`: a planar mirror's, `native_render::frame_graph::mirror::turned`)
/// every culled pass draws with its winding turned.
fn configure_world_replay(
    gpu: &mut GpuWorld, depth: wgpu::TextureFormat, cull: Option<native_render::program::Cull>,
    stencil: &(gfx::state::StencilState, Vec<Owner>), turned: bool,
) {
    configure_world_as(gpu, depth, cull, stencil, turned, true);
}

fn configure_world_as(
    gpu: &mut GpuWorld, depth: wgpu::TextureFormat, cull: Option<native_render::program::Cull>,
    (state, marked): &(gfx::state::StencilState, Vec<Owner>), turned: bool, replay: bool,
) {
    gpu.set_inherited_cull(native_render::program::InheritedCull {
        device: cull,
        placements: true,
        clusters: true,
        turned,
        replay,
    });
    let mut stencil = PassStencil::from_device(state, depth);
    if stencil != PassStencil::default() {
        stencil.marked = marked.clone();
    }
    gpu.set_stencil(stencil);
}

/// The display lens over the retail one, for the one copy drawn: the
/// horizontal factor the present camera's views carry. A stage recorded
/// on the render thread takes its frame's, sealed with it
/// (`native_render::stage::drawing_projection_factor`); the frame step
/// takes what the retail callbacks last set (`render_glue::ui_state`),
/// which the next tick's views set again while a frame is drawn.
pub(crate) fn projection_factor() -> f32 {
    native_render::stage::drawing_projection_factor().unwrap_or_else(|| crate::render_glue::ui_state().projection_factor)
}

/// Recover the view rectangle from the clip-to-pixel scale and translation.
pub(crate) fn view_rect(view: &ViewInputs) -> (u32, u32, u32, u32) {
    let [sx, sy, ..] = view.constants[10];
    let [cx, cy, ..] = view.constants[11];
    ((cx - sx) as u32, (cy + sy) as u32, (2.0 * sx) as u32, (-2.0 * sy) as u32)
}

/// A stage that draws nothing: what a world stage returns after logging
/// the gap that stopped it.
pub(crate) fn skipped() -> native_render::stage::StageWork {
    native_render::stage::StageWork::Draws(gfx::external::ExternalDraws {
        ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new(),
    })
}

/// The viewport `(x, y, width, height)` in `texels` of a view whose
/// rectangle is in guest pixels of `view.guest_size`.
pub(crate) fn stage_viewport(view: &native_render::program::ViewInputs, texels: (u32, u32)) -> [f32; 4] {
    let Some(scale) = gfx::raster::RenderScale::between(view.guest_size, texels) else {
        return [0.0; 4];
    };
    let (x, y, w, h) = view_rect(view);
    scale.rect(x, y, w, h).map(|n| n as f32)
}

impl native_render::stage::Stage for WorldPass {
    fn name(&self) -> &'static str { "world" }

    fn live_probe(&self) -> bool { self.selection.live_probe }

    fn material_probes_only(&self) -> bool { self.ready.material_probes_only }

    /// The view's casters as the frame draws them: a display frame's
    /// blended nodes, and none under Shadows Off.
    fn set_casters(&mut self, scene: &frame_scene::FrameScene, shadows: native_render::options::Shadows) {
        self.casters = if shadows == native_render::options::Shadows::Off {
            Vec::new()
        } else {
            scene.nearby_casters.iter()
                .filter(|(i, _)| scene.views.get(*i as usize)
                    .is_some_and(|v| v.key.kind == frame_scene::ViewKind::Game && v.key.view == self.view))
                .map(|(_, c)| c.clone())
                .collect()
        };
    }

    fn layer(&self) -> Option<u8> { Some(3) }

    fn mirrors(&self) -> bool { self.work == WorldWork::Geometry }

    fn probe_groups(&self) -> &[Arc<native_render::bodies::InstanceGroup>] {
        &self.groups
    }

    fn record_mirrored(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        self.mirrored_draws(t, request, None)
    }

    fn record_mirrored_in(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs, rect: gfx::ScissorRect,
    ) -> native_render::stage::StageWork {
        self.mirrored_draws(t, request, Some(rect))
    }

    /// The accumulation target when the view's selection samples it, or a
    /// reflection of this world may ([`world_samples`]).
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        if self.work == WorldWork::LiveOnly { return Vec::new(); }
        world_samples(
            self.selection.texaccum.is_some(),
            self.ready.texaccum.load(Ordering::Relaxed),
            MIRROR_TEXACCUM.load(Ordering::Relaxed),
        )
    }

    /// The material programs' parts as commands for the frame's encoder:
    /// the view rows and the guest cull's inputs copied in draw order, the
    /// cull (`GpuWorld::culled_selection_draws`), then the packets in a
    /// pass that loads and keeps the attachments.
    fn record(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        // The Halo 3 surfaces drawn after it in the view take its lights.
        if self.work == WorldWork::Geometry { h3_render::lights::set_view(self.view); }
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { unimplemented!("world: geometry not uploaded at the stage") };
        if self.work == WorldWork::LiveOnly {
            return self.record_live(gpu, t, request);
        }
        if !gpu.has_programs() { unimplemented!("world: fixed stage with no material programs") }
        configure_world(gpu, t.depth_format, self.cull, &self.stencil);
        let selection = &self.selection;
        if !gpu.prepare_selection(&t.device, t.color_format, t.depth_format, selection) {
            return logging::gap!(skipped(), "world: a part or program binding is unavailable; the stage draws nothing");
        }
        let view = ViewInputs { size: t.size, ..*request };
        let accumulation = selection.texaccum.map(|_| {
            let level = t.sampled.first().and_then(Option::as_ref).expect("world: accumulation target is unbound");
            (&t.device, &level.view)
        });
        // The pyramid's screen: the lens into the request's rectangle.
        // While an eye walks (docs/extensions/game/vr-head-look.md,
        // "Culling"): the pyramid is that eye's depth, so the occlusion lens
        // is the eye's camera, and the frustum is both drawn eyes' cover.
        let lens = native_render::immersive::walking_camera()
            .unwrap_or_else(|| native_render::camera::display_camera(self.camera, projection_factor()));
        let cull_camera = native_render::immersive::cull_camera_or(self.cull_camera);
        let [x, y, width, height] = stage_viewport(request, t.size);
        let occlusion = Some((t.depth.texture(), &lens, PassViewport { x, y, width, height }, self.token));
        // A debug view (`render.mode`: flat, lightmap, density, ...) draws
        // this view's selection with the fixed pass through the lens.
        gpu.write_debug_frame(&lens, [x, y, width, height], t.size);
        let culled = gpu.culled_selection_draws(&t.uploads, &t.device, &t.queue, t.color_format, t.depth_format, t.size,
            selection, &view, &cull_camera, t.lighting, accumulation, occlusion);
        let sun = self.sun_frame(gpu, t, &view);
        // A stage that draws nothing drops the sun frame's writes: the kept
        // caster meshes and face rows are then written again in full.
        let has_sun = sun.is_some();
        let encoded = culled.map(|mut culled| {
            if let Some(sun) = &sun {
                culled.draws.writes.extend(sun.writes.iter().cloned());
            }
            native_render::level_world::encoded_world(t, culled.draws, culled.late, Some(culled.dispatch),
                gfx::ScissorRect { x: x as u32, y: y as u32, width: width as u32, height: height as u32 }, sun, None, Some((lens, &self.groups)))
        });
        match encoded {
            Ok(e) => native_render::stage::StageWork::Encoded(e),
            Err(why) => {
                if has_sun {
                    native_render::sun_world::writes_lost();
                }
                logging::gap!(skipped(), "world: {why}; the stage draws nothing")
            }
        }
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md)
    /// unless the view reads the texture accumulation target (the eye's
    /// own). Dynamic lighting's sun block holds both eyes' rows
    /// ([`Self::sun_frame`]), so the stages after this one read it
    /// ([`native_render::stereo::single_pass::sun_block_stereo`]). Every
    /// program of the selection needs its multiview pipeline made: until it
    /// is, the eyes are walked apart.
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        lighting: native_render::lighting::Lighting, _sharp_shadows: bool,
    ) -> bool {
        if !self.groups.is_empty() || self.selection.texaccum.is_some() {
            return false;
        }
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut().filter(|gpu| gpu.has_programs()) else { return false };
        configure_world(gpu, depth, self.cull, &self.stencil);
        let _multiview = native_render::program::multiview_scope();
        let ready = gpu.prewarm_world(device, color, depth, &self.selection);
        if ready && lighting == native_render::lighting::Lighting::Dynamic {
            native_render::stereo::single_pass::set_sun_block_stereo(true);
        }
        ready
    }

    /// [`Self::record`] for both eyes: the selection culled once against
    /// the eyes' cover (`immersive::stereo_cull_camera`) and drawn by the
    /// multiview pipelines on the two-layer targets. The eyes' depth is no
    /// one pyramid, so there is no occlusion test and no late pass; the
    /// later layers' culls of each eye find no pyramid of this view and
    /// test their frusta alone.
    fn record_stereo(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
    ) -> native_render::stage::StageWork {
        let _multiview = native_render::program::multiview_scope();
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { unimplemented!("world stereo: geometry not uploaded at the stage") };
        debug_assert!(self.groups.is_empty());
        configure_world(gpu, t.depth_format, self.cull, &self.stencil);
        let selection = &self.selection;
        if !gpu.prepare_selection(&t.device, t.color_format, t.depth_format, selection) {
            unimplemented!("world stereo: a multiview pipeline or binding unavailable");
        }
        let view = ViewInputs { size: t.size, ..*request };
        let cull_camera = native_render::immersive::stereo_cull_camera(self.cull_camera);
        let [x, y, width, height] = stage_viewport(request, t.size);
        let culled = gpu.culled_selection_draws(&t.uploads, &t.device, &t.queue, t.color_format, t.depth_format, t.size,
            selection, &view, &cull_camera, t.lighting, None, None);
        let sun = self.sun_frame(gpu, t, &view);
        // A stage that draws nothing drops the sun frame's writes: the kept
        // caster meshes and face rows are then written again in full.
        let has_sun = sun.is_some();
        let encoded = culled.map(|mut culled| {
            if let Some(sun) = &sun {
                culled.draws.writes.extend(sun.writes.iter().cloned());
            }
            native_render::level_world::encoded_world(t, culled.draws, culled.late, Some(culled.dispatch),
                gfx::ScissorRect { x: x as u32, y: y as u32, width: width as u32, height: height as u32 }, sun,
                Some(native_render::stereo::single_pass::MULTIVIEW_MASK), None)
        });
        match encoded {
            Ok(e) => native_render::stage::StageWork::Encoded(e),
            Err(why) => {
                if has_sun {
                    native_render::sun_world::writes_lost();
                }
                logging::gap!(skipped(), "world stereo: {why}; the stage draws nothing")
            }
        }
    }
}

impl WorldPass {
    /// With every static part offscreen the same world pass still draws
    /// live surfaces. Neither a sun nor a baked lightmap is required.
    fn record_live(
        &self, gpu: &GpuWorld, t: &gfx::external::ExternalAttachments, request: &ViewInputs,
    ) -> native_render::stage::StageWork {
        let view = ViewInputs { size: t.size, ..*request };
        let sun = self.sun_frame(gpu, t, &view);
        let draws = gfx::external::ExternalDraws {
            ranges: 0, packets: Vec::new(), discards: false,
            writes: sun.iter().flat_map(|s| s.writes.iter().cloned()).collect(),
        };
        let lens = native_render::immersive::walking_camera()
            .unwrap_or_else(|| native_render::camera::display_camera(self.camera, projection_factor()));
        let [x, y, width, height] = stage_viewport(request, t.size);
        let rect = gfx::ScissorRect { x: x as u32, y: y as u32, width: width as u32, height: height as u32 };
        native_render::stage::StageWork::Encoded(native_render::level_world::encoded_world(
            t, draws, Vec::new(), None, rect, sun, None, Some((lens, &self.groups)),
        ))
    }

    /// The Lighting row's Dynamic value: this view's cascades and block,
    /// from the lens the view shows; under any other value only the world's
    /// sun direction is noted. A level with no bundle draws the no-bake
    /// path (the sky's own sun and the live sky term); one whose sky names
    /// no sun either draws the sky term with no sun, said once. In a stereo run
    /// ([`Self::record_stereo`]) the block holds both eyes' rows.
    fn sun_frame(
        &self, gpu: &GpuWorld, t: &gfx::external::ExternalAttachments, view: &ViewInputs,
    ) -> Option<native_render::gpu::SunFrame> {
        // The sun's direction is the world's under every value (the Sun Glare
        // and the clouds read it); only Dynamic casts its shadows.
        if t.lighting != gfx::external::Lighting::Dynamic {
            return native_render::level_world::sun_frame(gpu, (&t.device, &t.queue, t.lighting), view, &self.cull_camera, |_| Vec::new(), &[]);
        }
        // The view's local lights (the light stages' offer) are planned
        // with it and published for the light passes after this stage;
        // a view with no sun withdraws the last frame's.
        let lights = native_render::local_shadows::take_offer(self.view);
        // The cascades are fitted to the depth slices the view's pixels
        // pick them by: an eye's own camera while one walks.
        let sun_camera = native_render::immersive::walking_camera().unwrap_or(self.cull_camera);
        // The casters are skinned only for a frame that draws the
        // cascades: a level with no sun of ours skins and uploads none.
        let casters = |writes: &mut Vec<native_render::sun_tiles_gpu::BufferWrite>| {
            let mut meshes = native_render::sun_world::caster_meshes(&t.device, self.map_epoch, self.view, &self.casters, writes);
            // Built ground near the view casts too (`built_light::casters`).
            meshes.extend(crate::built_light::casters(&t.device, self.cull_camera.position));
            meshes
        };
        // The world stage's sun, shared with a host with no game
        // (`native_render::level_world::sun_frame`).
        let frame = native_render::level_world::sun_frame(gpu, (&t.device, &t.queue, t.lighting), view, &sun_camera, casters, &lights);
        if frame.is_none() {
            note_no_sun(&self.ready, gpu.has_sun());
        }
        frame
    }
}

impl WorldPass {
    /// The world in a mirror (the ocean's or a lake's,
    /// `native_render::frame_graph::mirror`) or a face of the live
    /// environment probe (`native_render::frame_graph::probe`): the parts
    /// the replay's own volume meets ([`WorldPass::mirror_selection`]),
    /// drawn with no GPU cull (its frustum and pyramid are the view's), the
    /// inherited cull's winding turned for a mirror, then the view's cull
    /// put back for the layers after.
    fn mirrored_draws(
        &mut self, t: &gfx::external::ExternalAttachments, request: &native_render::program::ViewInputs,
        scissor: Option<gfx::ScissorRect>,
    ) -> native_render::stage::StageWork {
        // The parts are chosen before the GPU lock, as the view's are.
        let frustum = match scissor {
            Some(rect) => native_render::frame_graph::mirror::frustum_in(request, t.size, rect),
            None => native_render::frame_graph::mirror::frustum_of(request),
        };
        let parts = self.mirror_parts(&frustum);
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { unimplemented!("world mirror: geometry not uploaded at the stage") };
        if !gpu.has_programs() { unimplemented!("world mirror: fixed stage with no material programs") }
        // A mirror's camera is mirrored, so its winding turns; a probe
        // face's camera is an ordinary one (`mirror::turned`).
        // Every culled pass turns, the inherited cull's and a pass's own
        // (`InheritedCull::turned`).
        configure_world_replay(gpu, t.depth_format, self.cull, &self.stencil, native_render::frame_graph::mirror::turned(request));
        let Some(selection) = self.mirror_selection(gpu, &parts) else {
            if parts.is_empty() && native_render::frame_graph::mirror::turned(request) {
                logging::warn_once!(
                    target: "native_world",
                    key: "mirror: no part",
                    "world mirror: no resident part meets the mirror's volume ({} sections resident; clip row {:?}); the reflection has no world",
                    self.ready.section_parts.len(),
                    request.constants[2]
                );
            }
            configure_world(gpu, t.depth_format, self.cull, &self.stencil);
            return native_render::stage::StageWork::Draws(gfx::external::ExternalDraws {
                ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new(),
            });
        };
        let selection = &selection;
        // A reflection (a mirror or a probe face) that cannot draw the world
        // shows nothing of it; the frame goes on (a gap, logged once).
        let none = |gpu: &mut _, why: &str| {
            configure_world(gpu, t.depth_format, self.cull, &self.stencil);
            logging::gap!(
                native_render::stage::StageWork::Draws(gfx::external::ExternalDraws {
                    ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new(),
                }),
                "world mirror: {why}; the reflection draws no world"
            )
        };
        if !gpu.prepare_selection(&t.device, t.color_format, t.depth_format, selection) {
            return none(gpu, "part or program binding unavailable");
        }
        let view = ViewInputs { size: t.size, ..*request };
        let accumulation = match selection.texaccum {
            None => None,
            Some(_) => match t.sampled.first().and_then(Option::as_ref) {
                Some(level) => Some((&t.device, &level.view)),
                // The first frame to need it: asked for from the next one.
                None if !MIRROR_TEXACCUM.swap(true, Ordering::Relaxed) => {
                    configure_world(gpu, t.depth_format, self.cull, &self.stencil);
                    return native_render::stage::StageWork::Draws(gfx::external::ExternalDraws {
                        ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new(),
                    });
                }
                None => return none(gpu, "the accumulation target is unbound"),
            },
        };
        // The frame graph supplies the replay's pixel-to-world rows while
        // these packets draw, sharing the main view's light and shadow maps.
        // A debug view (`render.mode`) draws the reflection with the fixed
        // pass too, from the mirrored view's clip rows, keeping the
        // water's side of a mirror's plane (`c[2]`).
        let c = &request.constants;
        let clip = if native_render::frame_graph::mirror::turned(request) { c[2] } else { [0.0; 4] };
        gpu.write_debug_frame_rows([c[0], c[1], c[3]], self.camera.far, clip, stage_viewport(request, t.size), t.size);
        let drawn = gpu.selection_draws_bound(t.color_format, t.depth_format, t.size, selection, &view, t.lighting, accumulation);
        configure_world(gpu, t.depth_format, self.cull, &self.stencil);
        match drawn {
            Ok(draws) => native_render::stage::StageWork::Draws(draws),
            Err(why) => none(gpu, why),
        }
    }

    /// The mirror's own parts, not the view's: the resident parts of every
    /// section whose bounds meet the mirrored view's volume and the water's
    /// side of its plane (`mirror::frustum_in` for a scissored lake,
    /// `mirror::frustum_of` for the complete view), so a
    /// wall above the view's own screen is in the reflection of a view that
    /// looks down. No portal flood is made: the depth buffer settles what
    /// the mirror's walls hide.
    fn mirror_parts(&self, frustum: &native_render::cull::Frustum) -> Vec<(Owner, u32)> {
        let bounds = self.ready.part_bounds.read().unwrap_or_else(|e| e.into_inner());
        let mut parts = display_section_parts(self.ready.section_parts.keys().copied(), &self.ready.section_parts, &bounds, frustum);
        drop(bounds);
        native_render::structure_toggles::retain_drawn(3, &mut parts);
        parts
    }

    /// The selection of the mirror's `parts` ([`WorldPass::mirror_parts`]),
    /// animated at the view's clock. `None` for no part.
    fn mirror_selection(&self, gpu: &mut GpuWorld, parts: &[(Owner, u32)]) -> Option<WorldSelection> {
        if parts.is_empty() {
            return None;
        }
        let Some(mut selection) = gpu.select_unculled(parts) else {
            return logging::gap!(None, "world mirror: a part chosen for the mirror has no resident draw; the reflection has no world");
        };
        selection.replay = true;
        let size = native_render::frame_graph::targets::game(1).expect("world mirror: accumulation target").size;
        gpu.select_accumulation_size(&mut selection, Some(size));
        gpu.animate_selection(&mut selection, self.time).expect("world mirror: BSP material animation");
        Some(selection)
    }
}

/// Says once for each loaded world that the Dynamic row draws no live sun
/// there, and why: neither a bundle nor the level's sky names a sun (the
/// sky term alone), or the view could not be given the sun.
fn note_no_sun(ready: &Arc<Ready>, installed: bool) {
    static NOTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let at = Arc::as_ptr(ready) as usize;
    if NOTED.swap(at, Ordering::Relaxed) != at {
        let why = if installed {
            "the view's clip rows cannot be inverted"
        } else {
            "neither a bundle of ours nor the level's sky names a sun; the live sky term alone"
        };
        logging::info!(target: "native_world", "the Dynamic lighting row draws no live sun here: {why}");
    }
}


/// The palette bound at stage `stage` now, as the game records it
/// (`native_targets_glue::stage_palette`).
pub fn stage_palette(mem: &dyn GuestMemory, stage: usize) -> Option<Vec<u32>> {
    crate::native_targets_glue::stage_palette(mem, stage)
}

/// The palettes bound at stages 0..3 now.
pub fn stage_palettes(mem: &dyn GuestMemory) -> StagePalettes {
    std::array::from_fn(|s| stage_palette(mem, s))
}

/// Guest pointer to the palette header read by the scene's texture reset (0x00015b70).
const DEFAULT_SCENE_PALETTE: u32 = crate::native_targets_glue::DEFAULT_PALETTE;

/// A loading/UI boundary may not have the scene's palette bound yet.
/// The scene reset binds this palette; each native draw still checks its bindings.
pub fn scene_load_palettes(mem: &dyn GuestMemory) -> StagePalettes {
    let mut bound = stage_palettes(mem);
    supply_scene_palette(&mut bound, || default_scene_palette(mem));
    bound
}

/// The default palette's entries: those of the palette `[0x484DBC]` names,
/// or, while it names none, the 256 words the rasterizer's start-up copies
/// into it (`render_bridge::rasterizer::PALETTE_SOURCE`, `0x468848`). An
/// editor hold prepares the objects as the VFS mounts
/// (`native_objects_glue::prepare_editor_objects`), before the game's
/// start-up has made the palette; without the table, every `P8Bump`
/// bump map and cutout on stages 0..2 was refused there. The draw still
/// checks the live binding (`palettes_hold`).
fn default_scene_palette(mem: &dyn GuestMemory) -> Option<Vec<u32>> {
    match mem.u32(DEFAULT_SCENE_PALETTE).ok()? {
        0 => {
            let bytes = mem.bytes(render_bridge::rasterizer::PALETTE_SOURCE, 4 * 256).ok()?;
            Some(bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
        }
        header => palette_entries(mem, header),
    }
}

/// The entries of the palette whose header is `header`
/// (`native_targets_glue::palette_entries`).
fn palette_entries(mem: &dyn GuestMemory, header: u32) -> Option<Vec<u32>> {
    crate::native_targets_glue::palette_entries(mem, header)
}

fn supply_scene_palette(bound: &mut StagePalettes, default: impl FnOnce() -> Option<Vec<u32>>) {
    let scene_stages = &mut bound[..3];
    let incomplete = |p: &Option<Vec<u32>>| p.as_ref().is_none_or(|p| p.len() != 256);
    if scene_stages.iter().any(incomplete)
        && let Some(default) = default().filter(|p| p.len() == 256)
    {
        for palette in scene_stages.iter_mut().filter(|p| incomplete(p)) {
            *palette = Some(default.clone());
        }
    }
}

/// Whether each palette a world expanded through is still the one bound
/// at its stage (`bound`).
pub fn palettes_hold(used: &StagePalettes, bound: &dyn Fn(usize) -> Option<Vec<u32>>) -> bool {
    used.iter().enumerate().all(|(s, p)| p.is_none() || bound(s) == *p)
}

// `Raw` and `ReadMemory` live in `crate::world_read`, where the models that
// are not render glue read them too.
pub use crate::world_read::{Raw, ReadMemory, active_bsp_index};

/// Loads the world of map `name`'s BSP whose tag data sits at `bsp`.
/// Which of the scenario's BSPs (`addresses`: each one's load address, in
/// block order) is the active one: the game's index, when that BSP loads
/// at the active BSP's address. Not the first BSP at that address: a
/// level's BSPs share it.
fn active_scenario_bsp(addresses: &[Option<u32>], index: u16, bsp: u32) -> Option<usize> {
    let i = usize::from(index);
    (addresses.get(i).copied().flatten() == Some(bsp)).then_some(i)
}

/// A world load's end. A failed load of the current BSP is logged and its
/// reason sent down the stage channel before the worker's sender drops, so
/// the frame's publish stops with it (`MapState::publish`) rather than with
/// a bare disconnect: the browser has no log subscriber to show the
/// warning (docs/apps/web-runtime/web-runtime.md).
fn report_load(key: &BspKey, finished: &mpsc::Sender<StageReady>, loaded: Result<(), load::Error>) {
    if let Err(e) = loaded
        && key.current()
    {
        if crate::native_map::awaiting_activation(e.as_ref()) {
            let _ = finished.send(StageReady::Waiting);
            return;
        }
        logging::warn!(target: "native_world", "{} BSP {} at {:#010x}: not loaded ({e})", key.map, key.index, key.bsp);
        let _ = finished.send(StageReady::Failed(e.to_string()));
    }
}

fn load_ready(
    key: &BspKey, (device, queue): (wgpu::Device, wgpu::Queue), palettes: StagePalettes,
    relight_requested: bool, wave_structure: Option<sim_bridge::level_water::Structure>, finished: &mpsc::Sender<StageReady>,
) -> Result<(), load::Error> {
    use timeline::setup::Stage as Setup;
    let Some(_load) = crate::native_map::begin_load(Setup::World, || key.current()) else {
        return Ok(());
    };
    let started = timeline::host_clock::Instant::now();
    let world_setup = Setup::World.worker();
    let _scope = mem_watch::scope("native.world.load");
    if !key.current() { return Ok(()); }
    let retire = crate::native_map::retire_queue()?;
    let (mut map, files, origin) = crate::native_map::open_with_origin(&key.map)?;
    let bsps = load::scenario_bsps(&mut map)?;
    // A Halo 3 level's fog: Halo 2's where its content authored one (the
    // scenario's atmosphere block), else Halo 3's own (docs/games/h3/scenario.md,
    // "Fog and the structure").
    let fades = load::scenario_atmosphere_fades(&mut map);
    let h3_fog = match &fades {
        Ok(fades) => h3_render::world::LevelFog::of_scenario(fades),
        Err(e) => {
            logging::warn!(target: "native_world", "{}: the scenario's atmosphere block does not read ({e}): halo 3 materials take halo 2's fog", key.map);
            h3_render::world::LevelFog::Halo2
        }
    };
    // A level whose block holds camera atmosphere slots, not fog: its
    // clusters' `+0x6f` are the slots a camera-following material's setting
    // is picked by (`h3_render::camera_atmosphere`).
    let h3_camera_slots = matches!(&fades, Ok(f) if !f.is_empty() && h3_render::world::LevelFog::camera_slots(f));
    let addresses: Vec<Option<u32>> = bsps
        .iter()
        .map(|(id, _)| map.tag(*id).ok().and_then(|t| t.location).map(|l| l.address))
        .collect();
    let index = active_scenario_bsp(&addresses, key.index, key.bsp).ok_or("the active BSP index is not a scenario BSP at the active BSP's address")?;
    let bsp_tag = bsps[index].0;
    let mut raw = Raw(files);
    // A wide map's structure takes its sections from its `wgeo` tag's render
    // block (docs/engine/wide-geometry.md, "One store, two sources"); a map
    // with none loads the `sbsp`'s own.
    let wide = load::wide_geometry(&mut map, &mut raw, bsp_tag)?;
    let LoadedWorld {
        checksum,
        mut world,
        per_vertex_placements,
        shaders,
        lightmap_bitmap,
        lightmap_error,
        palettes: lightmap_palettes,
        failed_sections,
        cluster_atmospheres,
        ..
    } = load::load_world(&mut map, &mut raw, index, wide.as_ref())?;
    let mut files = raw.0;
    if !key.current() { return Ok(()); }
    let mut instance_preload = crate::instance_draw::preload_incursion(key, &mut map, &mut files);

    // Lightmap pages through their palettes, with their mip chains.
    let mut lightmaps = HashMap::new();
    let mut rejected_pages = HashMap::new();
    let page_keys = world.lightmap_keys();
    if !page_keys.is_empty() {
        let bitmap = lightmap_bitmap
            .ok_or_else(|| "the BSP has no matching lightmap bitmap".to_owned())
            .and_then(|id| {
                let tag = tags::DecodedTag::read(&mut map, id)
                    .map_err(|e| format!("the BSP lightmap bitmap does not read ({e})"))?;
                match tag.data {
                    tags::TagData::Bitmap(bitmap) => Ok(bitmap),
                    _ => Err("the BSP lightmap tag is not a bitmap".into()),
                }
            });
        for page_key in page_keys {
            if !key.current() { return Ok(()); }
            let page = bitmap.as_ref().map_err(Clone::clone).and_then(|b| {
                let image = b.images.get(usize::from(page_key.page)).ok_or("no such lightmap bitmap page")?;
                let palette = native_render::load::page_palette(&lightmap_palettes, page_key)?;
                decode_lightmap(image, palette, &mut files, true)
            });
            match page {
                Ok(page) => {
                    lightmaps.insert(page_key, page);
                }
                Err(why) => {
                    rejected_pages.insert(page_key, why);
                }
            }
        }
    }
    let page_ready = |key| {
        if lightmaps.contains_key(&key) {
            Ok(())
        } else {
            let why = rejected_pages.get(&key).map_or("page unavailable", String::as_str);
            Err(format!("a part's lightmap page does not decode ({why})"))
        }
    };
    // What draws natively: a part whose layer-3 program translates and
    // whose streams and images supply that program.
    let mut decoder = StageDecoder::new(palettes);
    let mut layered_images = LayeredImages::new();
    // The later shader walks use part descriptors and placement rows. Keep
    // those before filtering layer 3, without copying any vertex or index data.
    let stage_world = World {
        light_parts: world.light_parts.clone(),
        draws: world.draws.clone(),
        batches: world.batches.clone(),
        transparents: world.transparents.clone(),
        placements: world.placements.clone(),
        ..Default::default()
    };
    // Every opaque part, before the layer-3 filter: Vibey's sun tiles draw
    // object shadows on the structure (docs/engine/native-render/lighting/vibey-lighting.md, "Sun
    // shadows from objects"). Retail never reads it.
    let sun_world = native_render::sun_casters::SunWorld::new(&world);
    // Its roofs keep the weather out, and its own `weat` says what falls.
    if key.current() {
        crate::level_air::built(&key.map, key.generation, &mut map, bsp_tag, &world);
    }
    let layer3 = Layer3Materials::group(&mut world, &shaders, lightmap_bitmap.is_some(), &per_vertex_placements);
    let declared = world.materials().len();
    // Only a custom level can install a Studio bake. Imported lighting
    // is part of the shipped level and is loaded separately below.
    let level_light::relight::LevelBake { expected, recipe, chosen } =
        crate::relight::level_bake(&mut map, origin, key.index, checksum);
    crate::lightmap_state::loaded(&map.header().name, key.index, &chosen, expected, recipe);
    let bundle_path = chosen.path;
    let bundle = chosen.bundle.map(Arc::new);
    // The objects' lighting samples the last BSP's bundle no more; this
    // BSP's is installed once it draws.
    if key.current() {
        engine::sim_lightmap::bundle::install(None);
    }
    let out = match lightmap_error {
        Some(reason) => Programs {
            refused: BTreeMap::from([(format!("lightmap group does not decode ({reason})"), world.materials())]),
            ..Default::default()
        },
        None => {
            // The lit passes put the arm at their lightmap stage, with a
            // bundle or not: the bundle's light, or under Lighting Dynamic
            // with none the live sky term (`ProgramSet::install_sky`); the
            // same program draws the retail page under the other values.
            let _bundle = native_render::program::bundle_scope();
            material_programs(&mut map, &mut files, &layer3, &world, &page_ready, &mut decoder,
                &mut layered_images, key, None, true)
        }
    };
    if !key.current() { return Ok(()); }
    // The alpha tests the sun's cascades draw the structure's parts with
    // (native-shadows.md, "Cutout casters"), read for a BSP with no bundle
    // of ours (a level whose family names its sun); a bundle's sun map
    // keeps the parts solid.
    let mut sun_cutouts = if bundle.is_none() {
        native_render::cutouts::world_cutouts(&mut map, &mut files, &mut decoder, &layer3.shaders, &world)
    } else {
        HashMap::new()
    };
    // The debug views' fixed pass keeps each material's layer-3 holes
    // (`cutouts::world_layer3_cutouts`), read only once one is asked.
    let debug_cutouts = if native_render::debug_mode::maps_wanted() {
        let cut = native_render::cutouts::world_layer3_cutouts(&mut map, &mut files, &mut decoder, &layer3.shaders, &world);
        logging::info!(target: "native_world", "debug views: {} of the structure's {} materials alpha-test", cut.len(), world.materials().len());
        cut
    } else {
        HashMap::new()
    };
    let native: HashSet<u16> = out.programs.keys().copied().collect();
    let absent_opaque = out.absent_opaque;
    // A material whose template has no layer-3 pass draws nothing there in
    // retail either: it is covered, with no program to build.
    let covered = native.len() + absent_opaque.len();
    let prepared_parts = out.parts;
    let palettized = out.palettized;
    let h1_looks = out.h1_looks;
    let h3_looks = out.h3_looks;
    // The materials other games' renderers draw (h1_render, h3_render):
    // they have no Halo 2 program, and count as drawn natively below.
    let foreign: HashSet<u16> = h1_looks.keys().chain(h3_looks.keys()).copied().collect();
    let covered = covered + foreign.len();
    // The BSP's water: the transparent parts of a water template's
    // materials are Halo 2's water, which the game-neutral water renderer
    // draws (`native_water_h2`); the layer 6 edge blend does not see
    // their materials, and the layers' sorted list skips the parts.
    let h2_shaders = crate::native_water_h2::discover(&mut map, &mut files, &mut decoder, &shaders, &world, &foreign);
    // Built for every BSP: a level with no water shader has an empty pack
    // (it binds no water), which the placed water of the packages is laid
    // into at the install (`native_water_authored::lay`).
    let mut h2_water = crate::native_water_h2::build(&world, &h2_shaders, checksum);
    h2_water.sea = open_sea(&mut map, bsp_tag);
    let mut sea_replaced = false;
    let mut sea_parts = HashSet::<(Owner, u32)>::new();
    let mut h2_water_parts: HashSet<(Owner, u32)> = h2_water.parts.clone();
    let edge_foreign: HashSet<u16> = foreign.iter().chain(h2_shaders.keys()).copied().collect();
    // Both conversions use the same lightmap writer and carry its h1lm
    // word. The installed family knows which surfaces actually read a cube.
    let material_probes_only = !h3_looks.is_empty();
    if material_probes_only {
        let pages = h3_looks.values().filter(|l| l.shader.page.is_some()).count();
        let vertex = h3_looks.values().filter(|l| l.shader.per_vertex).count();
        let phong = h3_looks.values().filter(|l| l.shader.phong.is_some()).count();
        logging::info!(target: "native_world", "{} BSP {}: {} Halo 3 materials ({pages} page, {vertex} vertex, {phong} two-lobe Phong)", key.map, key.index, h3_looks.len());
    }
    let h3_bundle = if h3_looks.is_empty() { None } else { halo3_import(key, checksum).map(Arc::new) };
    if h3_bundle.is_none() && !h3_looks.is_empty() {
        logging::info!(target: "native_world", "{} BSP {}: no halo 3 lightmap bundle for structure {checksum:#010x}; halo 3 materials draw in white light", key.map, key.index);
    }
    let h3_pack = if h3_looks.is_empty() { None } else { halo3_textures(key, checksum).map(Arc::new) };
    if let Some(pack) = h3_pack.as_deref() {
        sun_cutouts.extend(h3_render::world::sun_cutouts(&h3_looks, pack));
    }
    if !h1_looks.is_empty() && hooks::native_verbose() {
        let mut by_group = BTreeMap::<&str, usize>::new();
        for look in h1_looks.values() {
            *by_group.entry(look.group.name()).or_default() += 1;
        }
        logging::info!(target: "native_world", "{} BSP {}: {} materials name Halo 1 shader groups: {by_group:?}", key.map, key.index, h1_looks.len());
    }
    let rigid_refused = out.rigid_refused;
    let (mut programs, mut stage_images, refused) = (out.programs, out.images, out.refused);
    let (level_programs, absent_levels) = (out.level_programs, out.absent_levels);
    if !out.level_refused.is_empty() {
        logging::info!(target: "native_world", "{} BSP {}: shader levels past the first that do not draw natively (their parts draw level 0's pass): {:?}",
            key.map, key.index, top_rejections(&out.level_refused));
    }
    let accepts = |d: &WorldDraw| prepared_parts.contains(&(d.owner, d.part));
    if hooks::native_verbose() {
        log_coverage(&mut map, &world, &layer3.shaders, &native, &refused, prepared_parts.len());
        let placed = world.draws.iter().filter(|d| native.contains(&d.material) && matches!(d.owner, Owner::Instance(_)));
        let (with, without) = placed.fold((0, 0), |(w, wo), d| if accepts(d) { (w + 1, wo) } else { (w, wo + 1) });
        logging::info!(
            target: "native_world", "{with} instanced-geometry parts draw natively with their rigid programs (the placement's rows in c[50..52] per draw, as 0x0004d830 uploads them); the guest keeps {without} of native materials without one"
        );
        for (why, ms) in &rigid_refused {
            let parts = world.draws.iter().filter(|d| ms.contains(&d.material) && matches!(d.owner, Owner::Instance(_))).count();
            logging::info!(target: "native_world", "the guest keeps the placements of {} materials ({parts} parts): {why}", ms.len());
        }
        if !palettized.is_empty() {
            // The materials whose look depends on a device palette (the
            // bump maps' normals): the ones to compare first in an A/B.
            let parts = world.draws.iter().filter(|d| palettized.contains(&d.material)).count();
            logging::info!(
                target: "native_world", "{} native materials ({parts} parts) sample a palettized stage bitmap (P8 bump or P8) through the device's stage palette: {:?}",
                palettized.len(),
                palettized
            );
        }
    }
    if !key.current() { return Ok(()); }
    // The relit pages, the sun split and the bundle bind every batch that
    // samples a lightmap page, so each page the world samples must have
    // decoded. A part with no native program (unowned) or in a section
    // that did not read draws nothing under any source, so it holds none
    // of them back: it is the gap `draw_scene` names
    // (docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3 draws").
    let unread_pages = (!rejected_pages.is_empty()).then(|| format!("{} lightmap pages did not decode", rejected_pages.len()));
    let mut missing_opaque = HashMap::<Owner, Vec<u32>>::new();
    for draw in world.draws.iter().filter(|d| !accepts(d) && !absent_opaque.contains(&d.material)) {
        missing_opaque.entry(draw.owner).or_default().push(draw.part);
    }
    let mut world = keep_draws(world, &accepts);
    native_render::program::split_lighting_clusters(&mut world, |m| programs.contains_key(&m));
    let reflections = h3_render::world::split_reflections(
        &mut world, &h3_looks, h3_bundle.as_deref(), h3_pack.as_deref(),
    );
    // Each native material's later shader levels: a batch of their own
    // over its draws, which a game view draws the parts the guest puts at
    // that level through (`GpuWorld::select_unculled_at`).
    let mut levels = HashMap::<u16, Vec<u8>>::new();
    for &slot in level_programs.keys() {
        let Some((base, level)) = native_render::world::material_level(slot) else { continue };
        if programs.contains_key(&base) {
            levels.entry(base).or_default().push(level);
        }
    }
    for l in levels.values_mut() { l.sort_unstable(); }
    world.add_level_batches(&levels);
    programs.extend(level_programs.into_iter().filter(|(slot, _)| {
        native_render::world::material_level(*slot).is_some_and(|(base, l)| levels.get(&base).is_some_and(|v| v.contains(&l)))
    }));
    let parts = part_set(&world, &layer3.shaders);
    let mut section_parts = HashMap::<Owner, Vec<u32>>::new();
    for &(owner, part) in parts.keys() {
        section_parts.entry(owner).or_default().push(part);
    }
    for group in section_parts.values_mut() { group.sort_unstable(); }
    let part_bounds = RwLock::new(stage_world.draws.iter().map(|d| ((d.owner, d.part), d.bounds))
        .chain(stage_world.transparents.iter().map(|d| ((d.owner, d.part), d.bounds))).collect());
    let empty_world = parts.is_empty();
    let stage_bitmap = |images: &StageImages, stage: Stage| match stage {
        Stage::Bitmap { bitmap, image } => images.get(&(bitmap, image)).cloned(),
        _ => None,
    };
    let page_set: HashSet<LightmapKey> = lightmaps.keys().copied().collect();
    let h3_transparents: Vec<(Owner, u32)> = world
        .transparents
        .iter()
        .filter(|t| matches!(t.owner, Owner::Cluster(_)) && h3_looks.contains_key(&t.material))
        .map(|t| (t.owner, t.part))
        .collect();
    let published: Option<native_render::cluster_light::SharedClusters>;
    let mut glows = crate::native_glow_lights::structure::Patches::default();
    let uses_h3_water_pack;
    let mut inlets = None;
    let mut freshwater = None;
    let gpu = {
        let mut set = ProgramSet::with_layered(&device, &queue, &world, programs, &mut |s| stage_bitmap(&stage_images, s),
            &mut |k| lightmaps.get(&k).cloned(), &layered_images);
        h1_render::world::install(&mut set, &device, &queue, &world, h1_looks, &mut |s| stage_bitmap(&stage_images, s), &mut |k| lightmaps.get(&k).cloned());
        // The level the Halo 3 object parts draw in: the pack's maps and
        // the probes under them (docs/games/h3/materials.md, "Object
        // materials"); a BSP with no Halo 3 material removes it.
        if key.current() {
            if h3_looks.is_empty() {
                h3_render::objects::remove_level();
                h3_render::camera_atmosphere::remove();
            } else {
                h3_render::camera_atmosphere::install_level(
                    if h3_camera_slots { cluster_atmospheres.clone() } else { Vec::new() },
                    h3_fog,
                    &h3_looks,
                );
                // Objects and surfaces use the same imported pages.
                let probes = h3_render::probe::Probes::new(&world, &h3_looks, h3_bundle.as_deref());
                logging::info!(target: "native_world", "{} BSP {}: halo 3 object probes over {} triangles", key.map, key.index, probes.triangles());
                h3_render::objects::install_level(h3_pack.clone(), h3_bundle.clone(), probes, None, h3_fog);
                logging::info!(target: "native_world", "{} BSP {}: halo 3 surfaces under {}", key.map, key.index, match h3_fog {
                    h3_render::world::LevelFog::Halo2 => "halo 2's authored fog",
                    h3_render::world::LevelFog::Halo3 => "their materials' halo 3 atmosphere",
                });
            }
        }
        let water_atmosphere = h3_render::water::level_atmosphere(&h3_looks, h3_fog);
        let bc = h3_render::world::takes_bc(&device);
        h3_render::world::install(&mut set, &device, &queue, &world, h3_looks, &mut |k| h3_pack.as_deref().and_then(|p| h3_render::world::pack_image(p, k, bc)), h3_bundle.as_deref(), None, h3_fog, &reflections);
        // The packages' placed water joins the level's own water in either
        // game's pack (`native_water_authored`, docs/engine/native-render/water.md,
        // "Placed water").
        let imported_water = halo3_water(key, checksum);
        let ground = level_water::shore::ground_of(&world);
        uses_h3_water_pack = imported_water.is_some();
        if let Some(mut water) = imported_water {
            let maps = h3_pack.clone().or_else(|| halo3_textures(key, checksum).map(Arc::new));
            let (_, extra) = crate::native_water_authored::lay(&key.map, &mut water, &crate::native_water_h2::plain_look, &ground);
            let combined = crate::native_water_authored::water_maps(&water, maps.as_deref(), extra);
            h3_render::water::install(&mut set, &device, &queue, &water, combined.as_ref().or(maps.as_deref()), h3_bundle.as_deref(), &water_atmosphere);
        } else {
            let mut built = h2_water;
            if built.dropped > 0 {
                logging::info!(target: "native_world", "{} BSP {}: {} water triangles name vertices the world lacks and are left out", key.map, key.index, built.dropped);
            }
            let baked = || {
                let parts = world.draws.iter().map(|d| (d.lightmap, d.first_index, d.index_count));
                level_water::light::Baked::of(&world.vertices, &world.indices, parts, &|k| lightmaps.get(&k).cloned())
            };
            freshwater = crate::native_water_authored::lay_h2(&key.map, &mut built, &ground, &baked);
            if let Some(sea) = &built.sea {
                sea_replaced = true;
                sea_parts = level_water::sea::parts_of(&stage_world, &built.parts, sea.height);
                for (owner, parts) in &mut section_parts {
                    parts.retain(|part| !sea_parts.contains(&(*owner, *part)));
                }
                logging::info!(target: "native_world", "{} BSP {}: the open sea is another game's, and {} parts along it are not drawn", key.map, key.index, sea_parts.len());
                h2_water_parts.extend(sea_parts.iter().copied());
            }
            if agent::hot::region::is_incursion(Some(&key.map)) {
                inlets = Some(crate::native_water_authored::inlets::Inlets::bind(
                    &mut built.pack, &mut built.textures.textures,
                    instance_preload.as_mut().and_then(|p| p.water.take()),
                ));
            }
            crate::native_water_h2::install(&mut set, &device, &queue, &built, &|k| lightmaps.get(&k).cloned());
        }
        if relight_requested && origin == level_light::relight::MapOrigin::Custom {
            let header = map.header();
            let loaded = crate::relight::load(&header.name, key.index, checksum, header.checksum, &lightmaps)
                .and_then(|pages| {
                    let Some(pages) = pages else { return Ok(false) };
                    if let Some(why) = &unread_pages {
                        return Err(why.clone());
                    }
                    set.install_relight(&device, &queue, &world, &pages).map_err(str::to_owned)?;
                    Ok(true)
                });
            match loaded {
                Ok(true) => logging::info!(target: "native_world", "{} BSP {}: both reconstructed display lightmaps ready", key.map, key.index),
                Ok(false) => {},
                Err(why) => logging::info!(target: "native_world", "{} BSP {}: using retail lightmaps ({why})", key.map, key.index),
            }
        }
        // Our bundle, else the no-bake path's sky groups: the shared install
        // (`level_world::install_light`), which Studio's World view runs too.
        let baked = bundle.as_ref().map(|b| native_render::level_world::Baked { bundle: Arc::clone(b), path: bundle_path.clone() });
        let light = native_render::level_world::install_light(&mut set, &device, &queue, &world, baked.as_ref(), unread_pages.as_deref(), || {
            native_render::level_world::sky_sun(&mut map, index)
        });
        if let (Some(bundle), Some(installed)) = (&bundle, &light.bundle) {
            // `lighting.state` says whether the bundle it names is bound.
            if key.current() {
                crate::lightmap_state::installed(&map.header().name, key.index, installed.clone());
            }
            match installed {
                Ok(()) => {
                    logging::info!(target: "native_world", "{} BSP {}: lightmap bundle {} ready for the Lightmaps row", key.map, key.index, bundle.manifest.state_hash);
                    // The object lighting query samples it too
                    // (native-objects.md, "Object lighting").
                    if key.current() {
                        engine::sim_lightmap::bundle::install(Some(Arc::new(crate::relight::ObjectLight::new(bundle))));
                    }
                }
                Err(why) => logging::warn!(target: "native_world", "{} BSP {}: using retail lightmaps, the bundle is refused ({why}); the Lightmaps row changes nothing here", key.map, key.index),
            }
        }
        // No bundle of ours drawn: Lighting Dynamic draws the live sky term
        // and no baked page in the world; the objects take retail's path.
        // The Halo 2 lightmap arm has no work on a world drawn entirely
        // through imported materials. Those shaders handle their own sun.
        if let Some(sky) = &light.sky && !(material_probes_only && native.is_empty()) {
            // The no-bake path's sun: the one the level's sky names
            // (dynamic-live-gi.md, "No bake"); with none, the sky term alone.
            if light.sky_sun.is_none() {
                logging::info!(target: "native_world", "{} BSP {}: the level's sky names no sun; Dynamic draws the sky term and local lights alone until a bundle names one", key.map, key.index);
            }
            match sky {
                Ok(_) => {
                    // Every lit surface off Dynamic, once each by its shader's name.
                    for (material, why) in set.sky_gaps() {
                        let name = shader_name(&mut map, &layer3.shaders, material);
                        logging::gap!((), "{} BSP {}: {name} is not lit by Dynamic ({why}); it draws retail's lightmap page under Dynamic", key.map, key.index);
                    }
                    for material in native_render::level_world::vertex_lit_materials(&layer3.implementations, native.iter().copied()) {
                        let name = shader_name(&mut map, &layer3.shaders, material);
                        logging::gap!((), "{} BSP {}: {name} is not lit by Dynamic (a per-vertex lit placement: its pass reads the baked vertex colour, which has no Dynamic arm); it draws retail's vertex light under Dynamic", key.map, key.index);
                    }
                }
                Err(why) => logging::warn!(target: "native_world", "{} BSP {}: Dynamic cannot draw the live sky term ({why}); it draws retail's lightmaps here", key.map, key.index),
            }
        }
        // The level's drawn triangles shade ground built on it
        // (`built_light`: the live terrain patches and instances).
        if key.current() {
            crate::built_light::set_level(native_render::level_world::sky_view::occluders(&world));
        }
        // Lighting Dynamic's per-cluster constants (dynamic-cluster-light.md),
        // from the level's clusters, sky and baked light placements by the
        // registered game's source; Retail draws none of them.
        let sun = light.cluster_sun(baked.as_ref());
        let clusters = crate::native_cluster_glue::install(&mut set, &device, crate::native_cluster_glue::Level {
            map: &mut map,
            world: &world,
            pages: &lightmaps,
            name: &key.map,
            bsp_tag,
            lightmap: bsps.get(index).and_then(|b| b.1),
            index,
            halo3: h3_bundle.is_some(),
            sun,
        });
        published = match clusters {
            Ok((source, shared)) => {
                logging::debug!(target: "native_world", "{} BSP {}: Dynamic's cluster constants built by the {source} source", key.map, key.index);
                Some(shared)
            }
            Err(why) => {
                logging::warn!(target: "native_world", "{} BSP {}: no Dynamic cluster constants ({why}); Dynamic draws the sky term", key.map, key.index);
                let open = native_render::level_world::clusters::open(&world, sun);
                let records = native_render::cluster_light::ClusterSet::from_inputs(&open);
                set.install_clusters(&device, Arc::new(Mutex::new(records)), open.day);
                None
            }
        };
        // Lighting Dynamic's irradiance probe volume (dynamic-cluster-light.md,
        // "Probe volume"): the structure's own geometry, each material's
        // bounce colour and glow, and the baked lights the cluster set
        // holds, traced once a Dynamic frame wants it. A converted Halo 1 level's materials are
        // Halo 2 `shad`s carrying its radiosity emitters (h1-shaders.md,
        // "Radiosity emitters"); the few it keeps as Halo 1 tags read as
        // grey and emit nothing. A Halo 3 level has no Halo 2 shader
        // tags to read the materials from: its clusters keep their
        // hemisphere until its source supplies albedo.
        if !material_probes_only && h3_bundle.is_none() {
            let (lights, interiors) = published
                .as_ref()
                .map(|c| {
                    let set = c.lock().unwrap_or_else(|e| e.into_inner());
                    (set.lights(), set.interiors(native_render::level_world::gi_volume::INTERIOR_OPENNESS))
                })
                .unwrap_or_default();
            let to_sun = light.sky_sun.as_ref().map_or(native_render::sky_visibility::STAND_IN_SUN, |s| s.to_sun);
            glows = crate::native_glow_lights::structure::patches(&mut map, &mut files, bsp_tag, &world, &layer3.shaders);
            match native_render::level_world::gi_volume::for_level(&mut map, &mut files, &world, &layer3.shaders, interiors, lights, to_sun, true) {
                Some(volume) => set.install_volume(&device, &queue, Arc::new(volume)),
                None => logging::debug!(target: "native_world", "{} BSP {}: no structure triangle for Dynamic's probe volume", key.map, key.index),
            }
        }
        let rejections = top_rejections(&refused);
        let summary = format!(
            "{} BSP {} at {:#010x}: {} of {} materials native ({} of them drawn by the Halo 1/3 renderers; a material with no layer-3 pass counts: retail draws nothing for it); {} draws in {} batches, {} parts, in {:.1} s; {} BSP material slots, {} geometry sections skipped; top material rejections: {:?}",
            key.map, key.index, key.bsp, covered, declared, foreign.len(), world.draws.len(), world.batches.len(), parts.len(),
            started.elapsed().as_secs_f32(), shaders.len(), failed_sections, rejections,
        );
        // Only the load that is still current reports: a superseded load's
        // block is not the map's.
        if key.current() {
            if covered < declared || failed_sections != 0 || !rejections.is_empty() {
                logging::warn!(target: "native_world", "{summary}");
            } else {
                logging::debug!(target: "native_world", "{summary}");
            }
        }
        // Once a debug view was asked (`render.mode`: flat, lightmap,
        // density, ...), each batch's base map and lightmap page are bound
        // for the fixed pass those views draw; a game that never asks pays
        // nothing for them.
        let mut gpu = if native_render::debug_mode::maps_wanted() {
            let mut base_map = |material: u16| {
                let base = native_render::world::material_level(material).map_or(material, |(base, _)| base);
                let shader = *layer3.shaders.get(usize::from(base))?;
                let bitmap = native_render::load::base_map(&mut map, shader)?;
                stage_images.get(&(bitmap, 0)).cloned().or_else(|| native_render::load::decode_first(&mut map, &mut files, bitmap))
            };
            GpuWorld::with_programs_and_debug_maps(&device, &queue, world, set, &mut base_map, &mut |k| lightmaps.get(&k).cloned(), &debug_cutouts)
        } else {
            GpuWorld::with_programs(&device, &queue, world, set)
        };
        if key.current() {
            native_render::debug_mode::world_has_maps(gpu.has_debug_maps());
        }
        gpu.attach_sun(&device, &queue, &sun_cutouts);
        gpu
    };
    let h3_water = gpu.level_water_planes();
    let send = |stage| {
        if !key.current() { return false; }
        // Flush writes on the producing queue before the first admitted draw.
        queue.submit([]);
        finished.send(stage).is_ok()
    };
    let bsp = key.clone();
    let sun_world = Arc::new(sun_world.with_current(move || bsp.current()));
    if !send(StageReady::World(Arc::new(Ready {
        instance_preload: Mutex::new(instance_preload),
        material_probes_only,
        glows,
        sun_world: Some(sun_world),
        relit: AtomicBool::new(gpu.has_relight()),
        texaccum: AtomicBool::new(gpu.any_texaccum()),
        retire: Some(retire),
        part_bounds,
        h3_transparents,
        h3_water,
        wave_structure: wave_structure.filter(|structure| structure.checksum == checksum),
        inlets,
        freshwater,
        uses_h3_water_pack,
        h2_water_parts,
        sea_replaced,
        bsp_tag: Some(bsp_tag),
        gpu: Mutex::new(Some(gpu)),
        section_parts,
        missing_opaque,
        layer3,
        pages: page_set,
        upload_device: Some((device.clone(), queue.clone())),
        palettes: decoder.used().clone(),
        fog: OnceLock::new(),
        water: OnceLock::new(),
        ocean: OnceLock::new(),
        layers: OnceLock::new(),
        decorators: OnceLock::new(),
        lights: OnceLock::new(),
        loader_ended: AtomicBool::new(false),
        lightmaps: lightmap_bitmap.map(|bitmap| (bitmap, lightmap_palettes.clone())),
        absent_levels,
        clusters: published,
    }))) {
        return Ok(());
    }
    drop(world_setup);
    drop(layered_images);

    // Each result owns all of its GPU resources before it enters the mailbox.
    // No map walk or upload takes a lock used by an admitted draw.
    let empty_lights = {
        let _scope = mem_watch::scope("native.lights.load");
        let _setup = Setup::Lights.worker();
        let lights = crate::native_lights_glue::load(
            &key.map, &mut map, &mut files, &shaders, &stage_world, decoder.palettes(), &device, &queue,
        );
        if let Some(lights) = lights {
            let lights = Arc::new(lights);
            let set = lights.upload_engine_textures(&device, &queue);
            if !send(StageReady::Lights(lights, Box::new(set))) {
                return Ok(());
            }
            false
        } else {
            true
        }
    };
    if !key.current() { return Ok(()); }

    let empty_fog = {
        let _scope = mem_watch::scope("native.fog.load");
        let _setup = Setup::Fog.worker();
        let mut fog = crate::native_fog_glue::load(
            &mut map, &mut files, &shaders, &stage_world, &lightmaps, &mut stage_images, &mut decoder,
        );
        let mut empty = fog.part_set.is_empty();
        if !empty {
            let set = crate::native_fog_glue::upload_fog(&fog, &device, &queue, &stage_world,
                &mut |s| stage_bitmap(&stage_images, s), &mut |k| lightmaps.get(&k).cloned());
            fog.part_set.retain(|&(owner, part), _| set.draws_part(owner, part));
            empty = fog.part_set.is_empty();
            if !empty && !send(StageReady::Fog(Arc::new(fog), decoder.used().clone(), set)) {
                return Ok(());
            }
        }
        empty
    };
    if !key.current() { return Ok(()); }

    let empty_water = {
        let _scope = mem_watch::scope("native.water.load");
        let _setup = Setup::Water.worker();
        let mut water = crate::native_water_glue::load(
            &mut map, &mut files, &shaders, &stage_world, &lightmaps, &mut stage_images, &mut decoder, &edge_foreign,
        );
        // What is blended along a sea that is another game's went with it.
        water.parts.retain(|(part, _)| !sea_parts.contains(part));
        water.part_set.retain(|part, _| !sea_parts.contains(part));
        let mut empty = water.part_set.is_empty();
        render_bridge::water_stats::set_found("edge_parts", water.part_set.len() as u64);
        if !empty || !water.pools.is_empty() {
            let set = crate::native_water_glue::upload_water(&water, &device, &queue, &stage_world,
                &mut |s| stage_bitmap(&stage_images, s), &mut |k| lightmaps.get(&k).cloned());
            let loaded = water.part_set.len();
            water.part_set.retain(|&(owner, part), _| set.draws_part(owner, part));
            crate::native_water_glue::refuse_parts("upload", loaded - water.part_set.len());
            render_bridge::water_stats::set_found("edge_parts", water.part_set.len() as u64);
            empty = water.part_set.is_empty();
            if (!empty || !water.pools.is_empty()) && !send(StageReady::Water(Arc::new(water), decoder.used().clone(), Box::new(set))) {
                return Ok(());
            }
        }
        empty
    };
    if !key.current() { return Ok(()); }

    {
        let _scope = mem_watch::scope("native.ocean.load");
        let (found, ocean) = crate::native_ocean_glue::load(&mut map, &mut files, bsp_tag, &mut stage_images, &mut decoder);
        // Found counts the BSP's water definition whether or not it loads
        // or has a shader; a load that fails is counted by name (and logged
        // with its reason).
        render_bridge::water_stats::set_found("oceans", u64::from(found));
        if matches!(ocean, Some(Err(_))) {
            render_bridge::water_stats::refused("ocean_load", 1);
        }
        if let Some(ocean) = ocean
            && !send(StageReady::Ocean(Arc::new(ocean)))
        {
            return Ok(());
        }
    }
    if !key.current() { return Ok(()); }

    {
        let _scope = mem_watch::scope("native.layers.load");
        let _setup = Setup::Layers.worker();
        let mut layers = crate::native_layers_glue::load(
            &mut map, &mut files, &shaders, &stage_world, &lightmaps, &mut stage_images, &mut decoder,
        );
        let sets = crate::native_layers_glue::upload_layers(&mut layers, &device, &queue, &stage_world,
            &mut |s| stage_bitmap(&stage_images, s), &mut |k| lightmaps.get(&k).cloned());
        if !send(StageReady::Layers(Arc::new(layers), decoder.used().clone(), sets)) {
            return Ok(());
        }
    }
    if !key.current() { return Ok(()); }
    // The world's passes, fog, water, ocean and layers have uploaded what
    // they built from the decoded stage images: the CPU copies go here, as
    // the objects' and first-person loads release theirs. The decorators
    // re-decode what their own passes sample and upload it in their load.
    native_render::stage_images::release_decoded(&mut stage_images, &mut LayeredImages::new());

    drop(lightmaps);
    let decorators = {
        let _scope = mem_watch::scope("native.decorators.load");
        let _setup = Setup::Decorators.worker();
        crate::native_decorators_glue::load(&mut map, &mut files, &mut decoder, stage_images, bsp_tag, &device, &queue)
    };
    if key.current() && finished.send(StageReady::Decorators(decorators)).is_ok() {
        native_map_work::bsp_loaded(key.generation, &key.map, index, bsps.len(), [
            empty_world.then_some(MapStage::World), empty_lights.then_some(MapStage::Lights),
            empty_fog.then_some(MapStage::Fog), empty_water.then_some(MapStage::Water),
        ]);
    }
    Ok(())
}

/// The open sea of the BSP `bsp` as its tags have it: none where its draw has
/// none, which is every BSP whose definition the game skips.
fn open_sea<R: std::io::Read + std::io::Seek>(map: &mut Map<R>, bsp: TagId) -> Option<level_water::sea::Open> {
    let ocean = match tags::ocean::read(map, bsp) {
        Ok(ocean) => ocean?,
        Err(why) => {
            logging::warn!(target: "native_world", "the open sea of {bsp:?} does not read, so it stays the game's own: {why}");
            return None;
        }
    };
    let look = map.tag(ocean.shader).ok().and_then(|tag| tag.name.clone()).unwrap_or_default();
    let fog = ocean.fog.map(|f| level_water::sea::Fog { near: f.near, far: f.far, colour: f.colour });
    Some(level_water::sea::Open { look, height: ocean.height, far: ocean.far, fog })
}

/// The skip's table: each part the world draws (by owner and part index),
/// with its material's full shader datum. `world` holds only native
/// materials' draws ([`keep_draws`]).
fn part_set(world: &World, shaders: &[TagId]) -> PartSet {
    world
        .draws
        .iter()
        .filter_map(|d| Some(((d.owner, d.part), shaders.get(usize::from(d.material))?.0)))
        .collect()
}

/// Materials left to the guest, by reason.
type Refused = BTreeMap<String, Vec<u16>>;

fn top_rejections(refused: &Refused) -> Vec<(String, usize)> {
    const LIMIT: usize = 5;
    let mut counts: Vec<_> = refused.iter().map(|(why, materials)| (why, materials.len())).collect();
    counts.sort_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.cmp(b)));
    counts.into_iter().take(LIMIT).map(|(why, count)| (why.clone(), count)).collect()
}

/// The coverage of one load on stderr: how many materials (and parts)
/// draw natively, then one line per reason the rest stay on the guest,
/// most parts first, with a material that has it.
/// The tag name of material `material`'s shader, else its index.
/// A material's shader tag name for the log; a shader-level slot
/// (`native_render::world::level_material`) is named by its base material
/// and level.
fn shader_name<R: std::io::Read + std::io::Seek>(map: &mut Map<R>, shaders: &[TagId], material: u16) -> String {
    let (base, level) = native_render::world::material_level(material).unwrap_or((material, 0));
    let name = shaders
        .get(usize::from(base))
        .and_then(|&s| map.tag(s).ok().and_then(|t| t.name.clone()))
        .unwrap_or_else(|| format!("material {base}"));
    if level == 0 { name } else { format!("{name} (level {level})") }
}

fn log_coverage<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    world: &World,
    shaders: &[TagId],
    native: &HashSet<u16>,
    refused: &Refused,
    drawn_parts: usize,
) {
    let mut parts: HashMap<u16, usize> = HashMap::new();
    for d in &world.draws {
        *parts.entry(d.material).or_default() += 1;
    }
    let count = |ms: &[u16]| ms.iter().map(|m| parts.get(m).copied().unwrap_or(0)).sum::<usize>();
    let materials = world.materials();
    logging::debug!(
        target: "native_world", "{} of {} materials draw natively with their own programs ({} of {} parts); {} stay on the guest for {} reasons",
        native.len(),
        materials.len(),
        drawn_parts,
        world.draws.len(),
        materials.len().saturating_sub(native.len()),
        refused.len()
    );
    let mut lines: Vec<_> = refused.iter().map(|(why, ms)| (count(ms), why, ms)).collect();
    lines.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    for (n, why, ms) in lines {
        let example = ms
            .first()
            .and_then(|&m| shaders.get(usize::from(m)))
            .and_then(|&s| map.tag(s).ok().and_then(|t| t.name.clone()))
            .unwrap_or_default();
        logging::debug!(target: "native_world", "the guest keeps {} materials ({n} parts): {why}; e.g. {example}", ms.len());
    }
}

/// What [`material_programs`] gives.
#[derive(Default)]
struct Programs {
    absent_opaque: HashSet<u16>,
    parts: HashSet<(Owner, u32)>,
    programs: HashMap<u16, MaterialProgram>,
    images: StageImages,
    refused: Refused,
    /// Native materials whose placements stay on the guest, by reason
    /// (their rigid program does not translate or fit).
    rigid_refused: Refused,
    /// Materials with a palettized stage bitmap.
    palettized: Vec<u16>,
    /// The materials whose shader tag is one of Halo 1's nine groups and
    /// have a part the look draws, by the look the family gives them (never
    /// in `programs`).
    h1_looks: HashMap<u16, h1_render::look::H1Look>,
    /// The materials whose shader tag is a stored Halo 3 shader (group
    /// `rmsh`) and have a part the family draws, by their look (never in
    /// `programs`).
    h3_looks: HashMap<u16, h3_render::world::H3Look>,
    /// Each material's layer-3 programs at the shader levels past the
    /// first that have a layer-3 pass, by level slot
    /// (`native_render::world::level_material`): what a part draws with
    /// when the guest puts it at that level (`0x0001bf50`).
    level_programs: HashMap<u16, MaterialProgram>,
    /// The (material, level) pairs whose level draws nothing in layer 3:
    /// the level's layer mask has no layer 3, so retail draws no layer-3
    /// pass for a part at it.
    absent_levels: HashSet<(u16, u8)>,
    /// Level programs that do not translate or fit, by reason, as level
    /// slots: a part at that level stays at level 0 (said once a frame
    /// view meets one).
    level_refused: Refused,
}

/// Only the converted level's original lightmaps, written by the importer.
fn halo3_import(key: &BspKey, checksum: u32) -> Option<level_packs::lightmap_bundle::Bundle> {
    use level_packs::lightmap_bundle::{self as lm, Basis};
    let root = crate::native_map::data_root()?;
    let found = lm::of_structure(&root, key.index, checksum, Basis::Halo3);
    if found.is_empty() {
        return None;
    }
    let read = |path: &std::path::Path| match lm::Bundle::read(path) {
        Ok(b) => Some(b),
        Err(e) => {
            logging::info!(target: "native_world", "{}: {e}", path.display());
            None
        }
    };
    let own = found.iter().filter(|(_, m)| m.is_import()).find_map(|(path, _)| read(path.as_path()));
    match &own {
        Some(b) => {
            logging::info!(target: "native_world", "{} BSP {}: halo 3 lighting from the import (tier {})", key.map, key.index, b.manifest.tier);
            match &b.manifest.exposure {
                Some(e) => logging::info!(target: "native_world", "{} BSP {}: camera exposure {e:?}, {:?}", key.map, key.index, h3_render::world::Camera::of(Some(b))),
                None => logging::info!(target: "native_world", "{} BSP {}: the bundle carries no camera exposure (the scenario's passes on, or an import before it was read); halo 3 materials draw at exposure {}", key.map, key.index, h3_render::world::EXPOSURE),
            }
        }
        None => logging::info!(target: "native_world", "{} BSP {}: no halo 3 import bundle for structure {checksum:#010x}; Retail draws halo 3 materials in white light", key.map, key.index),
    }
    own
}

/// The texture pack of the BSP whose structure checksum is `checksum`:
/// the first `<data>/materials/*-bsp<index>/textures.h2tp` that names it,
/// as the import writes them, its pixels read from the store's raw files
/// (docs/games/h3/materials.md, "The texture pack"). Only the index of a
/// pack for another structure is read. `None`, logged, when there is none:
/// the materials draw their family's default maps.
fn halo3_textures(key: &BspKey, checksum: u32) -> Option<level_packs::texture_pack::Pack> {
    use level_packs::{imported_structure, texture_pack::DIRECTORY};
    let root = crate::native_map::data_root()?;
    match imported_structure::textures(&root, key.index, checksum, None, |path, error| {
        logging::info!(target: "native_world", "{}: {error}", path.display());
    }) {
        Some((path, pack)) => {
            logging::info!(target: "native_world", "{} BSP {}: halo 3 maps from {} ({} maps)", key.map, key.index, path.display(), pack.textures.len());
            Some(pack)
        }
        None => {
            logging::info!(target: "native_world", "{} BSP {}: no halo 3 texture pack for structure {checksum:#010x} under {}; halo 3 materials draw their default maps", key.map, key.index, root.join(DIRECTORY).display());
            None
        }
    }
}

/// The water pack of the BSP whose structure checksum is `checksum`: the
/// first `<data>/materials/*-bsp<index>/water.h2wp` that names it, as the
/// import writes them (docs/engine/native-render/water.md, "The water
/// pack"). `None` when there is none (a BSP with no water); one that
/// does not read is logged.
fn halo3_water(key: &BspKey, checksum: u32) -> Option<level_packs::water_pack::Pack> {
    let root = crate::native_map::data_root()?;
    let (path, pack) = level_packs::imported_structure::water(&root, key.index, checksum, |path, error| {
        logging::info!(target: "native_world", "{}: {error}", path.display());
    })?;
    logging::info!(target: "native_world", "{} BSP {}: water from {} ({} looks, {} surfaces)", key.map, key.index, path.display(), pack.looks.len(), pack.surfaces.len());
    Some(pack)
}

/// The world's layer-3 programs, the parts that supply their inputs
/// (`program::part_fit`), the images their stages sample, and the
/// others by the reason they stay on the guest. Stage images go
/// through `decoder` (a palettized one expanded through its stage's
/// palette, [`StageDecoder`]).
fn material_programs<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    layer3: &Layer3Materials,
    world: &World,
    page_ready: &dyn Fn(LightmapKey) -> Result<(), String>,
    decoder: &mut StageDecoder,
    layered: &mut LayeredImages,
    key: &BspKey,
    only: Option<&HashSet<u16>>,
    sun: bool,
) -> Programs {
    let mut out = Programs::default();
    let Programs {
        absent_opaque,
        parts,
        programs,
        images,
        refused,
        rigid_refused,
        palettized,
        h1_looks,
        h3_looks,
        level_programs,
        absent_levels,
        level_refused,
    } = &mut out;
    let placed: HashSet<u16> = world
        .draws
        .iter()
        .filter(|d| matches!(d.owner, Owner::Instance(_)))
        .map(|d| d.material)
        .collect();
    let mut materials = world.materials();
    // The materials only transparent parts draw: a Halo 3 look among them
    // draws in the sorted pass (docs/games/h3/materials.md, "Blend
    // modes"); the rest are the layers' (`native_layers_glue`).
    let transparent_only: HashSet<u16> = world.transparent_materials().into_iter().filter(|m| !materials.contains(m)).collect();
    materials.extend(transparent_only.iter().copied());
    if let Some(only) = only {
        materials.retain(|m| only.contains(m));
    }
    // The game's compile, shared with a host with no game
    // (`native_render::level_world`).
    let mut compiler = match native_render::level_world::Layer3Compiler::read(map) {
        Ok(c) => c,
        Err(why) => {
            refused.insert(why, materials);
            return out;
        }
    };
    // Each material at level 0, then at each later shader level whose
    // layer mask draws layer 3 (queued from level 0's template read): a
    // part draws the layer-3 pass of the level the guest puts it at
    // (`0x0001bf50`, docs/engine/native-render/world/native-world-materials.md,
    // "Shader levels").
    let mut work: std::collections::VecDeque<(u16, u8)> = materials.into_iter().map(|m| (m, 0)).collect();
    while let Some((m, level)) = work.pop_front() {
        if !key.current() { break; }
        let mut uses_palette = false;
        let Some(&shader) = layer3.shaders.get(usize::from(m)).filter(|_| m != u16::MAX) else {
            refused.entry("no layer 3 material slot".into()).or_default().push(m);
            continue;
        };
        // A Halo 1 shader tag by its group alone (h1-shaders.md): its look
        // is the family's, never a translated program. A cluster part
        // draws through the look in the world pass (`h1_render::world::install`);
        // a placement of it and a part the look cannot read stay on the
        // guest, said by name.
        if let Ok(tags_material::Drawn::Halo1 { group, tag }) = compiler.lib.drawn(shader) {
            let look = h1_render::look::placeholder(group, tag, h1_render::look::Origin::World, false);
            let mut any = false;
            let mut reasons = BTreeMap::<String, usize>::new();
            for d in world.draws.iter().filter(|d| d.material == m) {
                let fit = match d.owner {
                    Owner::Instance(_) => Err("a placement of a halo 1 material stays on the guest".to_owned()),
                    Owner::Cluster(_) if d.inputs & 0b11 != 0b11 => Err("a part has no positions or texture coordinates".to_owned()),
                    Owner::Cluster(_) => d.lightmap.map_or(Ok(()), page_ready),
                };
                match fit {
                    Ok(()) => { parts.insert((d.owner, d.part)); any = true; }
                    Err(why) => *reasons.entry(why).or_default() += 1,
                }
            }
            if any {
                h1_looks.insert(m, look);
                if hooks::native_verbose() {
                    for (why, count) in reasons {
                        logging::info!(target: "native_world", "halo 1 {} material {m} leaves {count} parts to the guest: {why}", group.name());
                    }
                }
            } else {
                for why in reasons.into_keys() {
                    refused.entry(format!("halo 1 {}: {why}", group.name())).or_default().push(m);
                }
            }
            continue;
        }
        // A stored Halo 3 shader by its group alone (docs/games/h3/materials.md,
        // "In the world pass"): its family draws a cluster part with
        // positions and texture coordinates; its maps are the BSP's texture
        // pack's and its lighting the BSP's Halo 3 bundle, both beside the
        // map.
        if let Some(look) = h3_render::world::H3Look::read(&compiler.lib, shader) {
            let Ok(look) = look else {
                refused.entry("halo 3 shader: its root does not read".into()).or_default().push(m);
                continue;
            };
            let mut any = false;
            let mut reasons = BTreeMap::<String, usize>::new();
            // Its opaque parts draw in the world pass, its transparent
            // ones in the sorted pass.
            let opaque = world.draws.iter().filter(|d| d.material == m).map(|d| (d.owner, d.part, d.inputs, false));
            let transparent = world.transparents.iter().filter(|t| t.material == m).map(|t| (t.owner, t.part, t.inputs, true));
            for (owner, part, inputs, sorted) in opaque.chain(transparent) {
                let fit = match owner {
                    Owner::Instance(_) => Err("a placement of a halo 3 material stays undrawn".to_owned()),
                    Owner::Cluster(_) if inputs & 0b11 != 0b11 => Err("a part has no positions or texture coordinates".to_owned()),
                    Owner::Cluster(_) => Ok(()),
                };
                match fit {
                    Ok(()) => {
                        if !sorted {
                            parts.insert((owner, part));
                        }
                        any = true;
                    }
                    Err(why) => *reasons.entry(why).or_default() += 1,
                }
            }
            if any {
                h3_looks.insert(m, look);
                if hooks::native_verbose() {
                    for (why, count) in reasons {
                        logging::info!(target: "native_world", "halo 3 material {m} leaves {count} parts undrawn: {why}");
                    }
                }
            } else {
                for why in reasons.into_keys() {
                    refused.entry(format!("halo 3: {why}")).or_default().push(m);
                }
            }
            continue;
        }
        // Any other material only transparent parts draw is the layers'.
        if transparent_only.contains(&m) {
            continue;
        }
        // An animated pass compiles at clock 0 and keeps its animation,
        // sampled at the render clock each frame (`GpuWorld::animate_selection`).
        if level == 0
            && let Ok(instance) = compiler.lib.shader(shader)
            && let Ok(template) = compiler.lib.template(instance.template.id)
            && let Ok(compiled) = template.compiled()
        {
            if compiled.lods.first().is_some_and(|lod| lod.layer_mask & (1 << look::LIGHTMAP_LAYER) == 0) {
                absent_opaque.insert(m);
                continue;
            }
            for (later, draws) in later_levels(&compiled.lods) {
                match (draws, native_render::world::level_material(m, later)) {
                    (false, _) => { absent_levels.insert((m, later)); }
                    (true, Some(_)) => work.push_back((m, later)),
                    (true, None) => {
                        level_refused.entry(format!("level {later} has no material slot")).or_default().push(m);
                    }
                }
            }
        }
        // The program's slot: the material's own at level 0, else its
        // level slot.
        let slot = native_render::world::level_material(m, level).unwrap_or(m);
        let implementation = layer3.implementations[usize::from(m)];
        let compiled = compiler
            .compile(map, files, shader, level, implementation, placed.contains(&m), sun, layered, decoder, images)
            .map(|c| {
                if let Some(why) = c.rigid_refused {
                    rigid_refused.entry(why).or_default().push(m);
                }
                uses_palette |= c.uses_palette;
                c.program
            });
        match compiled {
            Ok(p) if level != 0 => {
                // Every part of the material must fit the level's program,
                // as it may be put at that level.
                let fit = world.draws.iter().filter(|d| d.material == m).try_for_each(|d| {
                    let inputs = match d.owner {
                        Owner::Cluster(_) => Ok(p.inputs),
                        Owner::Instance(_) => p.rigid.as_ref().map(|r| r.inputs)
                            .ok_or_else(|| "rigid vertex program unavailable".to_owned()),
                    };
                    inputs.and_then(|inputs| program::part_fit(d, inputs, &p, page_ready))
                });
                match fit {
                    Ok(()) => { level_programs.insert(slot, p); }
                    Err(why) => level_refused.entry(why).or_default().push(slot),
                }
            }
            Err(why) if level != 0 => level_refused.entry(why).or_default().push(slot),
            Ok(p) => {
                let mut any = false;
                let mut reasons = BTreeMap::<String, usize>::new();
                for d in world.draws.iter().filter(|d| d.material == m) {
                    let inputs = match d.owner {
                        Owner::Cluster(_) => Ok(p.inputs),
                        Owner::Instance(i) if world.rows(i).is_none() => Err("placement rows unavailable".to_owned()),
                        Owner::Instance(_) => p.rigid.as_ref().map(|r| r.inputs)
                            .ok_or_else(|| "rigid vertex program unavailable".to_owned()),
                    };
                    match inputs.and_then(|inputs| program::part_fit(d, inputs, &p, page_ready)) {
                        Ok(()) => { parts.insert((d.owner, d.part)); any = true; }
                        Err(why) => *reasons.entry(why).or_default() += 1,
                    }
                }
                if !any {
                    for why in reasons.into_keys() {
                        refused.entry(why).or_default().push(m);
                    }
                    continue;
                }
                if hooks::native_verbose() {
                    for (why, count) in reasons {
                        logging::info!(target: "native_world", "material {m} leaves {count} parts to the guest: {why}");
                    }
                }
                programs.insert(m, p);
                if uses_palette {
                    palettized.push(m);
                }
            }
            Err(why) => refused.entry(why).or_default().push(m),
        }
    }
    palettized.sort_unstable();
    #[cfg(not(target_arch = "wasm32"))]
    crate::upscale::stages(map, images, layered);
    out
}

/// The shader levels past the first of a template's level table, each
/// with whether its layer mask draws layer 3 (`0x0001666d`).
fn later_levels(lods: &[tags::shader::TemplateLod]) -> Vec<(u8, bool)> {
    lods.iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, lod)| Some((u8::try_from(i).ok()?, lod.layer_mask & (1 << look::LIGHTMAP_LAYER) != 0)))
        .collect()
}

/// A light stage uses normalized 2D coordinates. Decode all mip levels
/// with the same palette and BC rules as the world's material pass.
pub fn light_image<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    index: usize,
    stage: usize,
    palette: &Option<Vec<u32>>,
) -> Option<(Image, bool)> {
    let tags::TagData::Bitmap(b) = tags::DecodedTag::read(map, id).ok()?.data else { return None };
    let image = b.images.get(index)?;
    if image.kind != tags::TextureKind::D2 {
        return None;
    }
    let (d, blocks) = assets::decode_image_blocks(image, files).ok()?;
    if d.desc.format.layout() == gfx::format::Layout::Linear {
        return None;
    }
    let (image, palettized) = stage_image(image.format, d.levels, stage, palette).ok()?;
    let base = with_blocks(image, blocks);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = map.tag(id).ok().and_then(|t| t.name.as_deref())
        && let Some(large) = crate::upscale::picture(&map.header().name, path, index as u32, &base)
    {
        return Some((large, palettized));
    }
    Some((base, palettized))
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};

    /// The map load waits for the world until it is current with every
    /// stage its worker had in; a BSP whose load never started (no active
    /// BSP) is not waited for.
    #[test]
    fn the_map_load_waits_for_the_whole_world() {
        use render_bridge::map_load::Poll;
        assert_eq!(world_poll(true, true, false), Poll::Resident);
        assert_eq!(
            world_poll(true, false, false),
            Poll::Loading,
            "world in, stages still publishing"
        );
        assert_eq!(
            world_poll(false, false, true),
            Poll::Loading,
            "load in flight"
        );
        assert_eq!(world_poll(false, false, false), Poll::Idle);
    }

    #[test]
    fn the_display_flood_selects_only_resident_parts_inside_its_frustum() {
        use native_render::{cull::Frustum, world::Aabb};
        let resident = HashMap::from([(Owner::Cluster(2), vec![0, 1, 2]), (Owner::Cluster(3), vec![0])]);
        let point = |x| Aabb { min: [x, 0., 0.5], max: [x, 0., 0.5] };
        let bounds = HashMap::from([
            ((Owner::Cluster(2), 0), point(1.25)),
            ((Owner::Cluster(2), 1), point(1.75)),
            ((Owner::Cluster(3), 0), point(1.25)),
        ]);
        let frustum = |scale| Frustum::from_view_projection(&[
            [scale, 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.],
        ]);
        assert!(display_section_parts([Owner::Cluster(2)].into_iter(), &resident, &bounds, &frustum(1.)).is_empty());
        assert_eq!(display_section_parts([Owner::Cluster(2)].into_iter(), &resident, &bounds, &frustum(0.75)), [(Owner::Cluster(2), 0)]);
    }

    #[test]
    fn live_geometry_keeps_the_world_pass_when_the_starting_pad_leaves_view() {
        use native_render::{cull::Frustum, world::Aabb};
        let pad = Owner::Cluster(0);
        let resident = HashMap::from([(pad, vec![0])]);
        let bounds = HashMap::from([((pad, 0), Aabb { min: [-1., -1., 0.], max: [1., 1., 0.1] })]);
        let select = |offset, live| {
            let frustum = Frustum::from_view_projection(&[
                [1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [offset, 0., 0., 1.],
            ]);
            let parts = display_section_parts([pad].into_iter(), &resident, &bounds, &frustum);
            world_work(&parts, || live)
        };
        assert_eq!(select(0., true), Some(WorldWork::Geometry));
        assert_eq!(select(-96., true), Some(WorldWork::LiveOnly));
        assert_eq!(select(0., true), Some(WorldWork::Geometry));
        assert_eq!(select(-96., false), None);
        assert_eq!(world_work(&[], || true), Some(WorldWork::LiveOnly), "empty cluster flood");
    }

    /// A world whose parts read the accumulation target asks for it
    /// before any reflection has missed it: the first mirror from a
    /// `render.view` camera, which sees parts the player's view did not,
    /// draws its world.
    #[test]
    fn the_world_asks_for_the_accumulation_target_before_a_reflection_misses_it() {
        let target = vec![frame_types::TargetRef::Game(1)];
        assert_eq!(world_samples(false, true, false), target);
        assert_eq!(world_samples(true, false, false), target);
        assert_eq!(world_samples(false, false, true), target);
        assert!(world_samples(false, false, false).is_empty());
        assert!(!Ready::default().texaccum.load(Ordering::Relaxed));
    }

    #[test]
    fn relit_bsp_ownership_survives_an_encoding_worker_holding_the_gpu() {
        let ready = Ready::default();
        ready.relit.store(true, Ordering::Release);
        let _encoding = ready.gpu();
        assert!(ready.owns_display_lightmaps());
        ready.relit.store(false, Ordering::Release);
        assert!(!ready.owns_display_lightmaps());
    }

    /// A live edit's drain, sorted for the world of one BSP: its sections
    /// in place, another BSP's left for that BSP's load, a grown section
    /// (or one of an unknown kind) reloading the world, images rewritten,
    /// models left to the objects.
    #[test]
    fn a_drain_of_live_edits_sorts_into_in_place_refreshes_and_reloads() {
        use render_bridge::native_edits::{Edit, KIND_CLUSTER, KIND_INSTANCE_DEF};
        let bsp = Some(TagId(0xe2b4_0012));
        let section = |bsp, kind, index, grown| Edit::Section { bsp, kind, index, grown };
        let plan = refresh_plan(bsp, &[
            section(0xe2b4_0012, KIND_CLUSTER, 4, false),
            section(0x0000_0012, KIND_INSTANCE_DEF, 2, false),
            section(0xe2b4_0013, KIND_CLUSTER, 9, true),
            Edit::Image { bitmap: 0xe000_0100, image: 3 },
            Edit::Model { tag: 0xe000_0200 },
            Edit::Shader { tag: 0xe000_0300 },
            Edit::Tag { group: u32::from_be_bytes(*b"weap"), tag: 0xe000_0400 },
        ]);
        assert_eq!(plan, RefreshPlan {
            reload: None,
            sections: vec![load::SectionOwner::Cluster(4), load::SectionOwner::InstanceDefinition(2)],
            images: vec![(TagId(0xe000_0100), 3)],
            shaders: vec![0xe000_0300],
        });
        let grown = refresh_plan(bsp, &[section(0xe2b4_0012, KIND_CLUSTER, 4, true)]);
        assert!(grown.reload.is_some());
        let unknown = refresh_plan(bsp, &[section(0xe2b4_0012, 9, 4, false)]);
        assert!(unknown.reload.is_some());
        assert_eq!(refresh_plan(None, &[section(0xe2b4_0012, KIND_CLUSTER, 4, true)]), RefreshPlan::default(),
            "no world loaded from a BSP: nothing of it to refresh");
    }

    /// The path each live edit kind takes in the world, and whether it
    /// drops the reconstructed lightmap pages: a shader refreshes in
    /// place, a texture is rewritten, a light's or any other group's field
    /// is the guest's (nothing rebuilt), a section is replaced; only a
    /// grown section or a structure field reloads, and a reload keeps the
    /// pages the old world draws until the swap. Only geometry or a
    /// lightmap page drops them.
    #[test]
    fn each_live_edit_kind_takes_the_cheapest_path_and_keeps_the_bake_unless_it_changes_it() {
        use render_bridge::native_edits::{Edit, KIND_CLUSTER, SBSP};
        let bsp = Some(TagId(0xe2b4_0012));
        let lightmap = Some(TagId(0xe2b6_0020));
        let group = |g: &[u8; 4]| u32::from_be_bytes(*g);
        let cases: [(&str, Edit, bool, bool); 8] = [
            ("shader parameter", Edit::Shader { tag: 0xe000_0300 }, false, false),
            ("texture", Edit::Image { bitmap: 0xe000_0100, image: 0 }, false, false),
            ("lightmap page", Edit::Image { bitmap: 0xe2b6_0020, image: 2 }, false, true),
            ("light field", Edit::Tag { group: group(b"ligh"), tag: 0xe000_0500 }, false, false),
            ("fog field", Edit::Tag { group: group(b"fog "), tag: 0xe000_0600 }, false, false),
            ("section", Edit::Section { bsp: 0xe2b4_0012, kind: KIND_CLUSTER, index: 1, grown: false }, false, true),
            ("grown section", Edit::Section { bsp: 0xe2b4_0012, kind: KIND_CLUSTER, index: 1, grown: true }, true, false),
            ("structure field", Edit::Tag { group: SBSP, tag: 0xe2b4_0012 }, true, false),
        ];
        for (kind, edit, reloads, drops_bake) in cases {
            let plan = refresh_plan(bsp, &[edit]);
            assert_eq!(plan.reload.is_some(), reloads, "{kind}: {plan:?}");
            assert_eq!(plan.relit_by(lightmap), drops_bake, "{kind}: {plan:?}");
        }
    }

    /// A field write to the loaded BSP rebuilds its world, since the load
    /// reads its instances and records from metadata; with a section of
    /// it in the same drain the write is that section's bounds, which the
    /// in-place refresh recomputes; another BSP's write waits for its load.
    #[test]
    fn a_structure_field_write_rebuilds_the_world_unless_a_section_carries_it() {
        use render_bridge::native_edits::{Edit, KIND_CLUSTER, LTMP, SBSP};
        let bsp = Some(TagId(0xe2b4_0012));
        let ours = Edit::Tag { group: SBSP, tag: 0xe2b4_0012 };
        assert!(refresh_plan(bsp, &[ours]).reload.is_some());
        assert!(refresh_plan(bsp, &[Edit::Tag { group: LTMP, tag: 0xe2b5_0013 }]).reload.is_some());
        let with_section = refresh_plan(bsp, &[ours, Edit::Section { bsp: 0xe2b4_0012, kind: KIND_CLUSTER, index: 1, grown: false }]);
        assert_eq!(with_section.reload, None);
        assert_eq!(with_section.sections, vec![load::SectionOwner::Cluster(1)]);
        assert_eq!(refresh_plan(bsp, &[Edit::Tag { group: SBSP, tag: 0xe2b4_0014 }]), RefreshPlan::default());
        assert_eq!(refresh_plan(None, &[ours]), RefreshPlan::default());
    }

    /// Edit → reload refused: on a map whose file does not hold its
    /// metadata edits (a converted Halo 1 level), a shader or structure
    /// field edit is left out, so it neither refreshes nor reloads the
    /// world; raw edits, which the raw overlay serves, still apply.
    #[test]
    fn a_live_edit_of_metadata_the_file_does_not_hold_reloads_nothing() {
        use render_bridge::native_edits::{Edit, KIND_CLUSTER, SBSP};
        let bsp = Some(TagId(0xe2b4_0012));
        let shader = Edit::Shader { tag: 0xe3d4_0260 };
        let field = Edit::Tag { group: SBSP, tag: 0xe2b4_0012 };
        let image = Edit::Image { bitmap: 0xe000_0100, image: 3 };
        let section = Edit::Section { bsp: 0xe2b4_0012, kind: KIND_CLUSTER, index: 1, grown: false };
        let edits = [shader, field, image, section];

        let (kept, skipped) = backed_edits(&edits, Some("the loaded map's file is not found".into()));
        assert_eq!(kept, vec![image, section]);
        assert_eq!(skipped, Some(("the loaded map's file is not found".into(), 2)));
        let plan = refresh_plan(bsp, &kept);
        assert_eq!(plan.reload, None, "nothing reloads for an edit no reload would show");
        assert!(plan.shaders.is_empty());

        let (shader_only, skipped) = backed_edits(&[shader], Some("no file".into()));
        assert_eq!(refresh_plan(bsp, &shader_only), RefreshPlan::default());
        assert_eq!(skipped.map(|(_, n)| n), Some(1));

        let (all, skipped) = backed_edits(&edits, None);
        assert_eq!(all, edits.to_vec(), "a map whose file holds its edits keeps them all");
        assert_eq!(skipped, None);
        assert!(refresh_plan(bsp, &all).shaders == vec![0xe3d4_0260]);
    }

    /// A template edit picks every world material whose shader is built
    /// from it, and only those, each shader asked once.
    #[test]
    fn an_edited_template_picks_the_materials_built_from_it() {
        let shaders = [TagId(0xe000_0010), TagId(0xe000_0011), TagId(0xe000_0010), TagId(0xe000_0012)];
        let mut asked = Vec::new();
        let mut known = HashMap::new();
        let picked = edited_materials(&shaders, &mut |s| {
            *known.entry(s).or_insert_with(|| {
                asked.push(s);
                s.0 != 0xe000_0011
            })
        });
        assert_eq!(picked, vec![0, 2, 3]);
        assert_eq!(asked, vec![TagId(0xe000_0010), TagId(0xe000_0011), TagId(0xe000_0012)]);
    }

    /// Whether a native material's part was kept: a
    /// cluster's, and a placement's when the material has a rigid program
    /// (`rigid`). The passes after layer 3 (shadows 11, lights 12 and 13, fog
    /// 16, overlays 7) test `ZFUNC` equal against layer 3's depth, so the
    /// native pass must write the guest's bits: a cluster goes through the
    /// world program with the same position bits on both paths, and the guest
    /// path draws a placement with the rigid classification of the pass's
    /// vertex program, which places the definition's vertices on the GPU with
    /// the placement's rows in `c[50..52]` (`0x0004d830`: forward, left and up
    /// by column and the position, copied from the placement the render
    /// record points at, its scale not applied). The native pass does the
    /// same, with the same rows per placement (`program::rigid_vertex`).
    fn drawn_natively(d: &WorldDraw, rigid: &HashSet<u16>) -> bool {
        match d.owner {
            Owner::Cluster(_) => true,
            Owner::Instance(_) => rigid.contains(&d.material),
        }
    }

    #[test]
    fn material_rejection_summary_counts_and_ranks_the_top_reasons() {
        let refused = [
            ("missing page", vec![0, 1]),
            ("no palette", vec![2, 3, 4]),
            ("no shader", vec![5, 6]),
            ("linear", vec![7]),
            ("no program", vec![8]),
            ("unsupported stage", vec![9]),
        ];
        let refused = refused.into_iter().map(|(why, materials)| (why.into(), materials)).collect();
        let top = top_rejections(&refused);
        assert_eq!(
            top.iter().map(|(why, count)| (why.as_str(), *count)).collect::<Vec<_>>(),
            [("no palette", 3), ("missing page", 2), ("no shader", 2), ("linear", 1), ("no program", 1)],
        );
    }

    #[test]
    fn one_shader_batches_the_lightmap_and_vertex_lighting_implementations_separately() {
        let tri = |material| SectionInput {
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            parts: vec![PartInput { material, triangles: vec![[0, 1, 2]], ..Default::default() }],
            ..Default::default()
        };
        let mut builder = WorldBuilder::new();
        // Absence of UVs itself never changes the implementation selected by the record.
        builder.add_section(Owner::Cluster(3), &tri(0), &Placement::IDENTITY, None);
        builder.add_section(Owner::Instance(0), &tri(0), &Placement::IDENTITY, None);
        builder.add_section(Owner::Instance(1), &tri(0), &Placement::IDENTITY, None);
        builder.add_section(Owner::Instance(2), &tri(1), &Placement::IDENTITY, None);
        let mut world = builder.finish();
        let mut menu = world.clone();
        let shaders = [TagId(100), TagId(200)];
        let modes = [false, true, true];
        let slots = Layer3Materials::group(&mut world, &shaders, true, &modes);
        assert_eq!(slots.shaders, [TagId(100), TagId(200), TagId(100)]);
        assert_eq!(slots.implementations, [0, 1, 1]);
        let draws: Vec<_> = world.draws.iter().map(|d| {
            assert_eq!(world.batches[d.batch as usize].material, d.material);
            (d.owner, slots.implementations[d.material as usize])
        }).collect();
        assert_eq!(draws, [(Owner::Cluster(3), 0), (Owner::Instance(0), 0),
            (Owner::Instance(2), 1), (Owner::Instance(1), 1)]);
        assert_eq!(part_set(&world, &slots.shaders)[&(Owner::Instance(1), 0)], shaders[0].0);
        let mut full = menu.clone();
        let all_slots = vec![TagId(100); usize::from(u16::MAX)];
        let full_slots = Layer3Materials::group(&mut full, &all_slots, true, &modes);
        assert_eq!(full_slots.shaders.len(), all_slots.len());
        assert_eq!(full.draws.iter().find(|d| d.owner == Owner::Instance(1)).unwrap().material, u16::MAX);
        assert_eq!(full.draws.iter().find(|d| d.owner == Owner::Cluster(3)).unwrap().material, 0);
        let unlit = Layer3Materials::group(&mut menu, &shaders, false, &modes);
        assert_eq!(unlit.shaders, shaders);
        assert_eq!(unlit.implementations, [3, 3]);
    }

    /// Only the natively drawn per-vertex lit materials are named as off
    /// Dynamic: a per-pixel one takes the arm, a guest one is not drawn here.
    #[test]
    fn the_per_vertex_lit_native_materials_are_the_dynamic_gaps() {
        let implementations = [0, 1, 1, 3, 1];
        let native: HashSet<u16> = [0, 2, 3, 4].into_iter().collect();
        assert_eq!(native_render::level_world::vertex_lit_materials(&implementations, native.iter().copied()), [2, 4]);
    }

    #[test]
    fn materials_left_to_the_guest_leave_the_world() {
        let tri = |m| SectionInput {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            parts: vec![PartInput {
                material: m,
                transparent: false,
                triangles: vec![[0, 1, 2]],
            }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        for (i, m) in [1u16, 2, 2, 3].into_iter().enumerate() {
            b.add_section(Owner::Cluster(i as u32), &tri(m), &Placement::IDENTITY, None);
        }
        let native: HashSet<u16> = [2, 3].into_iter().collect();
        let w = keep_draws(b.finish(), &|d| native.contains(&d.material));
        let batches: Vec<_> = w.batches.iter().map(|b| (b.material, b.first_draw, b.draw_count)).collect();
        assert_eq!(batches, vec![(2, 0, 2), (3, 2, 1)]);
        assert_eq!(w.draws.iter().map(|d| (d.material, d.batch)).collect::<Vec<_>>(), vec![(2, 0), (2, 0), (3, 1)]);
    }

    #[test]
    fn an_untranslated_material_keeps_its_guest_draws_and_a_translated_one_is_skipped() {
        // The world as the loader leaves it with programs on: material 7
        // translated, materials 8 and 9 refused, 9 sharing 7's shader. 8
        // and 9 are neither drawn natively nor skipped, so the guest
        // still draws them; 7's cluster part is drawn natively and
        // skipped, the shader's other parts not, and 7's part on an
        // instanced placement stays on the guest without a rigid
        // program (the guest places it on the GPU), and is drawn
        // natively with one.
        let tri = |m| PartInput {
            material: m,
            transparent: false,
            triangles: vec![[0, 1, 2]],
        };
        let section = |parts| SectionInput {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            parts,
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &section(vec![tri(7), tri(9)]), &Placement::IDENTITY, None);
        b.add_section(Owner::Instance(3), &section(vec![tri(8), tri(7)]), &Placement::IDENTITY, None);
        let world = b.finish();
        let mut shaders = vec![TagId(0xe000_0000); 10];
        shaders[7] = TagId(0xe000_0107);
        shaders[8] = TagId(0xe000_0108);
        shaders[9] = TagId(0xe000_0107);
        let translated: HashSet<u16> = [7].into_iter().collect();
        let w = keep_draws(world.clone(), &|d| translated.contains(&d.material) && drawn_natively(d, &HashSet::new()));
        assert!(w.draws.iter().all(|d| d.material == 7), "8 and 9 are not drawn natively (no stage 1 look)");
        let parts = part_set(&w, &shaders);
        let want: PartSet = [((Owner::Cluster(0), 0), 0xe000_0107)].into_iter().collect();
        assert_eq!(parts, want, "7's cluster part by owner and index, with its shader; not 9's, which shares it, nor the placement's");
        // Batched again over what is left: one batch, one draw.
        let batches: Vec<_> = w.batches.iter().map(|b| (b.material, b.first_draw, b.draw_count)).collect();
        assert_eq!(batches, vec![(7, 0, 1)]);
        assert_eq!(w.draws[0].batch, 0);
        // With 7's rigid program its placement's part is drawn and skipped
        // too, in the same batch after the cluster's.
        let rigid: HashSet<u16> = [7].into_iter().collect();
        let w = keep_draws(world, &|d| translated.contains(&d.material) && drawn_natively(d, &rigid));
        let parts = part_set(&w, &shaders);
        let want: PartSet = [((Owner::Cluster(0), 0), 0xe000_0107), ((Owner::Instance(3), 1), 0xe000_0107)].into_iter().collect();
        assert_eq!(parts, want);
        let owners: Vec<_> = w.draws.iter().map(|d| (d.owner, d.batch)).collect();
        assert_eq!(owners, vec![(Owner::Cluster(0), 0), (Owner::Instance(3), 0)]);
    }

    /// 03a's intro cinematic: the level's BSPs load at one address, and the
    /// game's index says which is active. The first BSP at the address is
    /// not it (the address alone gave the play space's world, whose parts
    /// matched some of the cinematic BSP's items by cluster, part and
    /// shader: those items were skipped and nothing drew them).
    #[test]
    fn the_active_bsp_is_the_game_s_index_not_the_first_at_its_address() {
        let at = 0x800e_6010;
        let addresses = [Some(at), Some(at), Some(0x8010_0000), None];
        assert_eq!(active_scenario_bsp(&addresses, 1, at), Some(1));
        assert_eq!(active_scenario_bsp(&addresses, 0, at), Some(0));
        assert_eq!(active_scenario_bsp(&addresses, 2, at), None, "loads elsewhere");
        assert_eq!(active_scenario_bsp(&addresses, 3, at), None, "no location");
        assert_eq!(active_scenario_bsp(&addresses, 4, at), None, "past the block");
    }

    #[test]
    fn the_inherited_cull_is_the_pipeline_s() {
        // Placement 282 on 03a: `CULL_CW`, front face `CW`.
        use gfx::state::{CullMode, FrontFace};
        assert_eq!(inherited_cull((CullMode::Cw, FrontFace::Cw)), (Some(wgpu::Face::Front), wgpu::FrontFace::Cw));
        assert_eq!(inherited_cull((CullMode::Ccw, FrontFace::Cw)), (Some(wgpu::Face::Back), wgpu::FrontFace::Cw));
        assert_eq!(inherited_cull((CullMode::None, FrontFace::Ccw)), (None, wgpu::FrontFace::Ccw));
    }

    /// At an editor hold the objects load before the rasterizer's start-up
    /// made the default palette: stages 0..2 take the table it copies, so a
    /// P8 bump map there expands; stage 3 (a lightmap's) stays unbound.
    #[test]
    fn before_the_start_up_the_scene_stages_take_the_default_palettes_table() {
        let mut m = guest_layout::memory::FlatMemory::new(0x0040_0000, 0x0021_0000);
        let table = normals();
        for (i, w) in table.iter().enumerate() {
            m.set_u32(render_bridge::rasterizer::PALETTE_SOURCE + 4 * i as u32, *w).unwrap();
        }
        assert_eq!(m.u32(DEFAULT_SCENE_PALETTE).unwrap(), 0, "no palette made yet");
        let bound = scene_load_palettes(&m);
        assert_eq!(bound, [Some(table.clone()), Some(table.clone()), Some(table.clone()), None]);
        let mut decoder = StageDecoder::new(bound);
        let mut images = StageImages::new();
        let p8 = |pal: &Option<Vec<u32>>| stage_image(tags::PixelFormat::P8Bump, indexed([1; 4]), 2, pal);
        assert_eq!(decoder.take(&mut images, (TagId(0xe000_0001), 0), 2, &mut |pal| p8(pal)), Ok(true));
    }

    #[test]
    fn the_active_bsp_index_reads_the_game_globals() {
        let mut m = guest_layout::memory::FlatMemory::new(0x0040_0000, 0x0021_0000);
        assert_eq!(active_bsp_index(&m), None, "no globals yet");
        let globals = 0x0050_0000;
        m.set_u32(guest_layout::points::GAME_GLOBALS.base, globals).unwrap();
        m.set_u32(globals, 0x0001_0000).unwrap();
        assert_eq!(active_bsp_index(&m), Some(1));
        m.set_u32(globals, 0xffff_0000).unwrap();
        assert_eq!(active_bsp_index(&m), None, "-1: none active");
    }

    /// A 2x2 level and its 1x1 mip as `assets` decodes a P8 image: the
    /// index in every channel.
    fn indexed(indices: [u8; 4]) -> Vec<assets::Level> {
        let level = |level, width, idx: &[u8]| assets::Level {
            face: 0,
            level,
            width,
            height: width,
            depth: 1,
            rgba: idx.iter().flat_map(|&i| [i, i, i, 0xff]).collect(),
        };
        vec![level(1, 1, &indices[..1]), level(0, 2, &indices)]
    }

    /// A palette of tangent-space normals packed as colours, `A8R8G8B8`.
    fn normals() -> Vec<u32> {
        (0..256u32).map(|i| 0xff00_0000 | ((i ^ 0x80) << 16) | ((0xff - i) << 8) | 0xfe).collect()
    }

    #[test]
    fn scene_palette_supplies_an_unbound_stage_but_the_draw_still_checks_it() {
        let default = normals();
        let known = vec![0x1122_3344; 256];
        let lightmap = vec![0x5566_7788; 256];
        let mut bound = [Some(known.clone()), Some(vec![0; 64]), None, Some(lightmap.clone())];
        let before = bound.clone();
        supply_scene_palette(&mut bound, || Some(vec![0; 64]));
        assert_eq!(bound, before, "an incomplete default cannot supply a stage");
        supply_scene_palette(&mut bound, || Some(default.clone()));
        assert_eq!(bound, [Some(known), Some(default.clone()), Some(default.clone()), Some(lightmap)]);
        let mut decoder = StageDecoder::new(bound);
        let mut images = StageImages::new();
        let key = (TagId(0xe000_0001), 0);
        let p8 = |pal: &Option<Vec<u32>>| stage_image(tags::PixelFormat::P8Bump, indexed([1; 4]), 2, pal);
        assert_eq!(decoder.take(&mut images, key, 2, &mut |pal| p8(pal)), Ok(true));
        assert!(!palettes_hold(decoder.used(), &|stage| before[stage].clone()));
        assert!(palettes_hold(decoder.used(), &|stage| (stage == 2).then(|| default.clone())));
    }

    #[test]
    fn a_world_draws_only_while_the_palettes_it_expanded_through_are_bound() {
        let used: StagePalettes = [None, None, Some(normals()), None];
        assert!(palettes_hold(&used, &|s| (s == 2).then(normals)));
        // Other stages are not looked at.
        assert!(palettes_hold(&used, &|s| if s == 2 { Some(normals()) } else { Some(vec![1]) }));
        assert!(!palettes_hold(&used, &|_| None));
        let mut other = normals();
        other[5] = 0;
        assert!(!palettes_hold(&used, &|_| Some(other.clone())));
        assert!(palettes_hold(&StagePalettes::default(), &|_| None));
    }

    #[test]
    fn passes_share_a_palettized_image_only_through_the_same_stage_palette() {
        // Stages 1 and 2 hold the default palette, stage 0 none: as at
        // 03a's layer 3. The world's pass expands a P8 bump map at stage
        // 2; a transparent pass (sharing the decoder and its images)
        // takes it at stage 1, and at stage 3 (the same palette), and is
        // refused it at stage 0.
        let mut d = StageDecoder::new([None, Some(normals()), Some(normals()), Some(normals())]);
        let mut images = StageImages::new();
        let bump = (TagId(0xe000_0040), 0);
        let mut decodes = 0;
        let p8 = |stage: usize| {
            move |palette: &Option<Vec<u32>>| stage_image(tags::PixelFormat::P8Bump, indexed([1, 2, 3, 4]), stage, palette)
        };
        assert_eq!(d.take(&mut images, bump, 2, &mut |pal| { decodes += 1; p8(2)(pal) }), Ok(true));
        assert_eq!(images[&bump].rgba[..4], [0x81, 0xfe, 0xfe, 0xff], "palette entry 1, not grey 1");
        assert_eq!(d.used(), &[None, None, Some(normals()), None]);
        assert_eq!(d.take(&mut images, bump, 1, &mut |pal| { decodes += 1; p8(1)(pal) }), Ok(true));
        assert_eq!(decodes, 1, "expanded once");
        assert_eq!(d.used(), &[None, Some(normals()), Some(normals()), None]);
        assert!(!palettes_hold(d.used(), &|s| (s == 2).then(normals)));
        assert!(d.take(&mut images, bump, 0, &mut |pal| p8(0)(pal)).is_err(), "no palette at stage 0");
        assert_eq!(d.take(&mut images, bump, 3, &mut |pal| p8(3)(pal)), Ok(true), "stage 3's palette is the same");
        assert_eq!(decodes, 1, "still expanded once");

        // A transparent's own palettized bitmap at a stage without a
        // palette is refused, and not cached as failed: it still expands
        // at a stage that has one.
        let other = (TagId(0xe000_0041), 0);
        let err = d.take(&mut images, other, 0, &mut |pal| p8(0)(pal)).unwrap_err();
        assert!(err.starts_with("stage 0 bitmap is palettized"), "{err}");
        assert!(!images.contains_key(&other));
        assert_eq!(d.take(&mut images, other, 1, &mut |pal| p8(1)(pal)), Ok(true));
        assert_eq!(d.used()[1], Some(normals()));

        // A direct format is no palette's business; an image that does
        // not decode fails at every stage after.
        let plain = (TagId(0xe000_0042), 0);
        let argb = |pal: &Option<Vec<u32>>| stage_image(tags::PixelFormat::Argb8888, indexed([5; 4]), 0, pal);
        assert_eq!(d.take(&mut images, plain, 0, &mut |pal| argb(pal)), Ok(false));
        let broken = (TagId(0xe000_0043), 0);
        let why = format!("does not decode ({})", assets::Error::MissingResource(map::ResourceFile::MainMenu));
        let err = d.take(&mut images, broken, 1, &mut |_| Err(StageRefusal::Image(why.clone()))).unwrap_err();
        assert_eq!(err, format!("stage 1 bitmap {why}"));
        let err = d.take(&mut images, broken, 2, &mut |_| unreachable!("cached as failed")).unwrap_err();
        assert_eq!(err, format!("stage 2 bitmap {why}"));
    }
}
