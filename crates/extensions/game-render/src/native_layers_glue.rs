//! The host of the one frame's BSP layers (docs/engine/frame-scene/frame-scene.md,
//! slice 4): `one_frame` asks it for a layer's pass ([`Host::frame_layer`],
//! `native_layers_glue/frame.rs`); the plan takes each visible cluster's and
//! placement's parts from the layer sets the world's worker loaded
//! ([`load`], `native_render::layers_load`, with the fog's: each world
//! material's passes of each layer compiled with their own programs,
//! `fog_gpu::layer_passes` and `FogProgram`, all or nothing per material
//! and layer) and one stage records them ([`LayerViewPass`], pushed at the
//! layer's slot). A scene view's structure runs are culled on the GPU
//! instead (`LayerViewPass::encoded`, `GpuWorld::culled_layer_draws`;
//! docs/engine/native-render/world/native-world.md, "Cull"): recorded as commands, the layer
//! cull, then the passes of its segments ([`layer_segments`]).
//!
//! Each layer's outcomes are counted by layer and cause
//! (`render_bridge::native_layers::count`) for `render.scene`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::{LayerItem, LayerOwner, LayerPass, PartFlags};
use native_render::fog_gpu::{LayerSamples, sampled_constants};
use native_render::layer_pass;
use native_render::passes::Pass;
use native_render::object_program_gpu::{LitObjects, PlannedDraw};
use native_render::camera::RenderCamera;
use native_render::gpu::PassViewport;
use native_render::program::ViewInputs;
use native_render::stage::{FrameOp, Stage, StageWork, frame_builder};
use frame_types::{Slot, SlotAt, TargetRef};
use gfx::external::{ExternalAttachments, ExternalDraws, ExternalEncoded, TargetCopy};
use native_render::world::Owner;
use render_bridge::native_layers::Host;

use crate::native_fog_glue::fog_of;
use crate::native_world_glue::{Ready, State};

// The load moved to native-render, so the editor loads the same layers
// (docs/apps/studio/editor.md).
pub use native_render::layers_load::{LayerData, LayersView, load, upload_layers};
// The plan's view of the load's shaders and the refusal names, shared with
// the editor's game-free plan.
use native_render::layers_load::Resolved as Loaded;

/// The object models a layer's object items draw from: the scene's
/// (`native_objects_glue`) or the first person's
/// (`native_first_person_glue`), each the set its layer 3 draws from.
pub(crate) trait LayerModels: Send + Sync {
    fn lit(&self) -> &Mutex<Option<LitObjects>>;
}

struct Glue {
    state: State,
}

mod frame;
mod h3;
mod sorted_plan;

impl Host for Glue {
    fn frame_layer(&self, mem: &dyn GuestMemory, scene: &mut frame_scene::SceneBuilder, placements: &[u16],
        layer: u8, inputs: frame_scene::LayerInputs) {
        frame::draw(&self.state, mem, scene, placements, layer, inputs);
    }
}

/// Installs the host over the world's state (`native_world_glue::install`).
pub fn install(state: State) {
    render_bridge::native_layers::set_host(Arc::new(Glue { state }));
}

/// One object part's layer-15 pass draws, with its entry's key in the
/// sorted list (`native_objects_glue/frame.rs`).
pub(crate) struct SortedObject {
    pub key: native_render::layer_sort::SortKey,
    pub model: u32,
    pub draws: Vec<PlannedDraw>,
}

/// One view's object entries of the sorted list, in the record walk's
/// order: queued by the objects' producer ([`queue_transparents`]) before
/// slot 9's layer 15, which draws them in one order with the structure's
/// (`frame::draw`).
pub(crate) struct ObjectTransparents {
    /// The view in its frame (`native_world_glue::view_token`).
    pub token: u64,
    pub models: Option<Arc<dyn LayerModels>>,
    /// The accumulation target's guest size, when a draw samples it.
    pub texaccum: Option<(u32, u32)>,
    /// Each entry's key and model, and its draws once planned.
    pub entries: Vec<SortedObject>,
    /// Where the objects' plan leaves each entry's draws on the render
    /// thread (`native_objects_glue/plan.rs`): slot 9's layer 15 is then a
    /// plan of its own, run after it (`frame::TransparentsPlan`). `None`
    /// when `entries` hold their draws already.
    pub planned: Option<Arc<SortedCell>>,
    /// The Halo 1 object parts of the list (`h1_render::objects`),
    /// keyed as Halo 2's object entries are, and the parts they draw from.
    pub h1: Vec<SortedH1>,
    pub h1_objects: Option<h1_render::objects::Shared>,
    /// The structure's Halo 3 transparent parts of the view, keyed as the
    /// structure's own (docs/games/h3/materials.md, "Blend modes"), and
    /// the world they draw from.
    pub h3: Vec<SortedH3>,
    pub h3_ready: Option<Arc<Ready>>,
}

/// One Halo 1 object part's draw, with its entry's key in the sorted list
/// (docs/engine/native-render/h1-shaders.md, "Objects in the frame").
pub(crate) struct SortedH1 {
    pub key: native_render::layer_sort::SortKey,
    pub draw: h1_render::objects::Draw,
}

/// One Halo 3 transparent part of the structure, with its entry's key in
/// the sorted list ([`h3_render::world::sort_key`]).
pub(crate) struct SortedH3 {
    pub key: native_render::layer_sort::SortKey,
    pub part: (Owner, u32),
}

impl ObjectTransparents {
    fn empty(token: u64) -> Self {
        Self {
            token,
            models: None,
            texaccum: None,
            entries: Vec::new(),
            planned: None,
            h1: Vec::new(),
            h1_objects: None,
            h3: Vec::new(),
            h3_ready: None,
        }
    }

    /// Fills the entries' draws and the accumulation target from what the
    /// objects' plan left in `planned`. A plan that held, dropped or never
    /// ran leaves the entries without draws: they keep their keys' places
    /// in the order and draw nothing, as an entry whose draw returns early
    /// does in the game's list.
    fn take_planned(&mut self) {
        let Some(cell) = self.planned.take() else { return };
        let Some(SortedDraws { draws, texaccum }) = cell.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        if draws.len() != self.entries.len() {
            render_bridge::gap::once(format_args!(
                "one_frame: the objects' plan made draws for {} sorted entries of {}; none draw",
                draws.len(),
                self.entries.len()
            ));
            return;
        }
        for (entry, made) in self.entries.iter_mut().zip(draws) {
            entry.draws = made;
        }
        self.texaccum = texaccum;
    }
}

/// The sorted list's object draws a view's objects' plan makes on the
/// render thread, by entry of its queued [`ObjectTransparents`], and the
/// accumulation target's guest size when a draw samples it.
pub(crate) struct SortedDraws {
    pub draws: Vec<Vec<PlannedDraw>>,
    pub texaccum: Option<(u32, u32)>,
}

/// Where a view's objects' plan leaves its [`SortedDraws`] for the view's
/// layer 15: empty until the plan runs.
pub(crate) type SortedCell = Mutex<Option<SortedDraws>>;

/// The view's queued object entries, until its layer 15 takes them.
static TRANSPARENTS: Mutex<Option<ObjectTransparents>> = Mutex::new(None);

/// Queues a view's object entries for its layer 15. A view's entries
/// that its layer 15 never took stop the frame by name.
pub(crate) fn queue_transparents(queued: ObjectTransparents) {
    let mut slot = TRANSPARENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(left) = slot.as_ref() {
        panic!(
            "one_frame: view {:#x}'s {} object transparents were never drawn: its layer 15 did not run",
            left.token,
            left.entries.len()
        );
    }
    *slot = Some(queued);
}

/// The object entries queued for the view `token`, taken by its layer 15.
fn take_transparents(token: u64) -> Option<ObjectTransparents> {
    match TRANSPARENTS.lock().unwrap_or_else(|e| e.into_inner()).take() {
        Some(q) if q.token != token => {
            panic!("one_frame: view {:#x}'s object transparents met the layer 15 of view {token:#x}", q.token)
        }
        queued => queued,
    }
}

/// The slot a world layer's stage draws in, the structure's and the
/// objects': layer 2 after the lights, 17 with the transparents, the rest
/// in the opaque slot.
pub(crate) fn layer_slot(layer: u8) -> Slot {
    match layer {
        2 => Slot::AfterLights,
        17 => Slot::Transparents,
        _ => Slot::Opaque,
    }
}

/// The ops of a view's object items of world layer `layer` (1, 5, 7, 8,
/// 20, 2 or 17, `native_objects_glue/frame.rs`): one stage in its slot,
/// layer 1's into the accumulation target as the structure's
/// (`frame::draw`). `texaccum`: the target's guest size, when a draw
/// samples it.
pub(crate) fn object_layer_ops(
    view: u8, token: u64, layer: u8, models: Arc<dyn LayerModels>, draws: Vec<(u32, PlannedDraw)>,
    texaccum: Option<(u32, u32)>,
) -> Vec<FrameOp> {
    let slot = layer_slot(layer);
    let pass = if slot == Slot::Transparents { Pass::TransparentObjects } else { Pass::Objects };
    object_layer_ops_at(SlotAt { slot, view }, token, layer, models, draws, texaccum, pass)
}

/// [`object_layer_ops`] in `slot`, pushed to the open frame: the first
/// person's layers draw in its view's transparents slot, around its layer
/// 3 (`native_first_person_glue`).
/// `pass`: the `render.toggle` pass the object runs belong to.
pub(crate) fn push_object_layer_at(
    slot: SlotAt, token: u64, layer: u8, models: Arc<dyn LayerModels>, draws: Vec<(u32, PlannedDraw)>,
    texaccum: Option<(u32, u32)>, pass: Pass,
) {
    let frames = frame_builder();
    for op in object_layer_ops_at(slot, token, layer, models, draws, texaccum, pass) {
        frames.push(op);
    }
}

fn object_layer_ops_at(
    slot: SlotAt, token: u64, layer: u8, models: Arc<dyn LayerModels>, draws: Vec<(u32, PlannedDraw)>,
    texaccum: Option<(u32, u32)>, pass: Pass,
) -> Vec<FrameOp> {
    use frame_types::TargetRef;
    let mut ops = Vec::with_capacity(3);
    if layer == 1 {
        ops.push(FrameOp::Bind { colour: TargetRef::Game(1), depth: TargetRef::SceneDepth });
    }
    ops.push(FrameOp::Stage {
        slot,
        stage: Box::new(LayerViewPass {
            ready: None, objects: Some(models), texaccum, layer, runs: vec![LayerRun::Objects(draws)],
            samples: LayerSamples::new(), fogs: HashMap::new(), stencil: gfx::state::StencilState::default(),
            copy_at: None, camera: None, token, targets: Vec::new(), engines: Vec::new(), world_view: false,
            objects_pass: pass,
        }),
    });
    if layer == 1 {
        ops.push(FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth });
    }
    ops
}

/// The display's projection factor: the lens the layer culls and the
/// objects draw by.
fn display_factor() -> f32 {
    crate::native_world_glue::projection_factor()
}

/// A run of the list's items the masks surrendered.
#[derive(Clone)]
enum LayerRun {
    /// Structure parts, drawn by the world's layer set.
    World(Vec<(Owner, u32)>),
    /// Object pass draws, each with its model.
    Objects(Vec<(u32, PlannedDraw)>),
}

/// One view's replacement of one layer.
struct LayerViewPass {
    /// The world (the scene's caller).
    ready: Option<Arc<Ready>>,
    /// The object models the object runs draw from.
    objects: Option<Arc<dyn LayerModels>>,
    /// The texture accumulation target's guest size, when an object draw
    /// samples it (engine texture 3, bound as layer 3's objects bind it).
    texaccum: Option<(u32, u32)>,
    layer: u8,
    /// The surrendered items' runs, in the list's order.
    runs: Vec<LayerRun>,
    /// Sampled world constants in each material's compiled pass order.
    samples: LayerSamples,
    /// Each material's fog unit and colour, the device's at the ask under
    /// the material's own words.
    fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    /// The stencil the structure's draws take (`layer_pass::item_stencil`,
    /// `fog_gpu::layer_stencil`).
    stencil: gfx::state::StencilState,
    /// The object draw before which the bound colour is copied into the
    /// refraction target, the plan's slot 0.
    copy_at: Option<usize>,
    /// The scene view's camera: its display lens culls the structure on
    /// the GPU. Without one the structure runs draw unculled.
    camera: Option<RenderCamera>,
    /// This view in this frame (`native_world_glue::view_token`): the
    /// pyramid its layer 3 built, which the structure's cull may read.
    token: u64,
    /// The game targets the structure's passes sample as engine textures
    /// (`native_render::layers_load::LayerData::engine_textures`), as the
    /// frame graph's targets, in `Stage::samples`' order.
    targets: Vec<TargetRef>,
    /// Each engine texture id the structure samples, with its index in
    /// `targets` (and so in `ExternalAttachments::sampled`).
    engines: Vec<(u8, usize)>,
    /// A structure pass samples the view's own colour (engine texture 5):
    /// the bound colour is copied before the structure's first run, as
    /// the water edge blend's is.
    world_view: bool,
    /// The `render.toggle` pass the object runs belong to: switched off,
    /// the stage draws its structure runs alone ([`passes::drawn`]).
    ///
    /// [`passes::drawn`]: native_render::passes::drawn
    objects_pass: Pass,
}

/// The scratch textures of the view's colour copies for structure passes
/// that sample it, kept per device.
static WORLD_COPIES: Mutex<Option<(wgpu::Device, native_render::snapshot_gpu::ColourCopies)>> = Mutex::new(None);

/// The copy of the bound colour `color` a structure pass samples.
fn world_colour_copy(device: &wgpu::Device, color: &wgpu::TextureView) -> native_render::snapshot_gpu::ColourCopy {
    let mut guard = WORLD_COPIES.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_none_or(|(d, _)| d != device) {
        *guard = Some((device.clone(), Default::default()));
    }
    guard.as_mut().map(|(_, copies)| copies.take(device, color, TargetCopy::Display)).expect("world colour copies")
}

/// Submit model-only geometry through the sorted handler, including its view
/// and downsampled scene copies.
pub(crate) fn push_holograms(view: u8, models: Arc<dyn LayerModels>, draws: Vec<(u32, PlannedDraw)>,
    texaccum: Option<(u32, u32)>) {
    frame_builder().push(FrameOp::Stage {
        slot: SlotAt { slot: Slot::Transparents, view },
        stage: Box::new(LayerViewPass {
            ready: None, objects: Some(models), texaccum,
            layer: native_render::object_program_gpu::HOLOGRAM_LAYER, runs: vec![LayerRun::Objects(draws)],
            samples: LayerSamples::new(), fogs: HashMap::new(), stencil: Default::default(),
            copy_at: None, camera: None, token: crate::native_world_glue::view_token(0, u32::from(view)),
            targets: texaccum.map(|_| TargetRef::Game(1)).into_iter().collect(), engines: Vec::new(),
            world_view: false, objects_pass: Pass::TransparentObjects,
        }),
    });
}

impl LayerViewPass {
    /// Whether the structure runs are culled on the GPU
    /// ([`LayerViewPass::encoded`]), whatever else the layer copies.
    fn culls(&self) -> bool {
        self.world_runs().next().is_some() && self.camera.is_some()
    }

    /// Whether the load found flat water among the layer's parts
    /// (`LayerData::water`): its water passes read the march's group.
    fn has_water(&self) -> bool {
        self.ready.as_ref().and_then(|r| r.layers.get()).is_some_and(|(layers, _)| {
            layers.layers.get(&self.layer).is_some_and(|d| !d.water.is_empty())
        })
    }

    fn world_runs(&self) -> impl Iterator<Item = &[(Owner, u32)]> {
        self.runs.iter().filter_map(|r| match r {
            LayerRun::World(parts) => Some(parts.as_slice()),
            LayerRun::Objects(_) => None,
        })
    }

    fn object_draws(&self) -> impl Iterator<Item = &PlannedDraw> {
        self.runs.iter().flat_map(|r| match r {
            LayerRun::Objects(draws) => draws.as_slice(),
            LayerRun::World(_) => &[][..],
        }).map(|(_, d)| d)
    }

    /// Whether a draw samples the view's own target, the scene copy or
    /// layer 1's accumulation target, or the pass makes the frame's
    /// structure target copy: it is then recorded as commands
    /// ([`LayerViewPass::encoded`]).
    fn samples_view(&self) -> bool {
        self.accumulates() || self.world_view || self.copy_at.is_some() || self.object_draws().any(|d| d.view || d.scene_copy)
    }

    /// Whether this is layer 1 and a draw samples the accumulation target
    /// it draws into ([`layer_segments`]).
    fn accumulates(&self) -> bool {
        self.layer == 1 && self.object_draws().any(|d| d.texaccum)
    }
}

impl Stage for LayerViewPass {
    fn name(&self) -> &'static str {
        "layers"
    }

    /// The object draws bind the display frame's pose, as layer 3's do:
    /// its `Equal` passes test the depth layer 1 wrote.
    fn set_model_rows(&mut self, rows: &[frame_scene::Row]) {
        for run in &mut self.runs {
            if let LayerRun::Objects(draws) = run {
                for (_, draw) in draws {
                    draw.set_model_rows(rows);
                }
            }
        }
    }

    /// The object draws toggling the auxiliary state draw the display
    /// frame's rows, as layer 3's do.
    fn set_aux_depth(&mut self, swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {
        for run in &mut self.runs {
            if let LayerRun::Objects(draws) = run {
                for (_, draw) in draws {
                    draw.set_aux_depth(swaps);
                }
            }
        }
    }

    /// The layer the stage draws: the frame graph's reflection copy goes
    /// before layer 8's first stage of a view.
    fn layer(&self) -> Option<u8> {
        Some(self.layer)
    }

    /// Layer 8's env-map passes march the reflection copies
    /// (`shaders::psh::ssr`); the layer's time is the march's.
    fn marches(&self) -> bool {
        self.layer == native_render::frame_graph::reflections::LAYER
    }

    /// The layer's lakes and pools (layer 8's, layer 15's): the planes of
    /// the structure parts this view draws that the load found to be flat
    /// water (`LayerData::water`), which the frame graph mirrors
    /// (`native_render::frame_graph::lake`).
    fn water_planes(&self) -> Vec<native_render::world::WaterPlane> {
        let Some((layers, _)) = self.ready.as_ref().and_then(|r| r.layers.get()) else { return Vec::new() };
        let Some(data) = layers.layers.get(&self.layer).filter(|d| !d.water.is_empty()) else { return Vec::new() };
        self.world_runs().flatten().filter_map(|part| data.water.get(part).copied()).collect()
    }

    /// Layer 8's reflective floors: the planes of the structure parts this
    /// view draws that the load found to be flat and reflective
    /// (`LayerData::floors`), of which the frame graph mirrors the
    /// dominant one (`native_render::frame_graph::lake`).
    fn reflective_planes(&self) -> Vec<native_render::world::WaterPlane> {
        let Some((layers, _)) = self.ready.as_ref().and_then(|r| r.layers.get()) else { return Vec::new() };
        let Some(data) = layers.layers.get(&self.layer).filter(|d| !d.floors.is_empty()) else { return Vec::new() };
        self.world_runs().flatten().filter_map(|part| data.floors.get(part).copied()).collect()
    }

    /// The engine textures the structure's passes sample, and the
    /// accumulation target an object draw samples in place, except in
    /// layer 1, which draws into it and samples a copy
    /// ([`LayerViewPass::accumulates`]); each once. Then the weapon screen
    /// copy, target `0x10`, when an object draw samples it (the first
    /// person's engine texture 27, [`LayerViewPass::weapon_screen`]).
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        let mut samples = layer_samples(&self.targets, self.texaccum.is_some(), self.accumulates());
        if self.samples_weapon_screen() {
            samples.push(frame_types::TargetRef::Slot(native_render::frame_graph::targets::WEAPON_SCREEN_SLOT));
        }
        samples
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md)
    /// when nothing the layer draws reads the eye's own but layered peeks:
    /// the structure's render targets and the objects' accumulation target
    /// (the frame graph copies both eyes' into two layers,
    /// [`native_render::fog_gpu::peeked_stages`]) and the copies of the
    /// bound colour (made in the run as two-layer copies of the two-layer
    /// colour, one layer per eye's): the view's, layer 1's accumulation
    /// copies (between the draws) and the scene copy. Not the frame's
    /// structure target copy (`copy_at`: its refraction target is not
    /// the stage's to make a two-layer one of, see `encoded`), nor a march of the
    /// reflections' copies. The structure's
    /// passes read their view registers from the eye block
    /// (`FogProgram::compile`) and the object draws as the objects stage's
    /// do (`LitObjects::stereo_ready`), under Dynamic lighting when the
    /// run's world stage wrote the sun's block for both eyes. Every pass
    /// needs its multiview pipeline made; until then the eyes are walked
    /// apart.
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        lighting: native_render::lighting::Lighting, _sharp_shadows: bool,
    ) -> bool {
        if self.runs.is_empty()
            || self.copy_at.is_some()
            || self.marches()
        {
            return false;
        }
        let _multiview = native_render::program::multiview_scope();
        if self.world_runs().next().is_some() {
            let Some(ready) = self.ready.as_ref() else { return false };
            let mut guard = ready.gpu();
            let Some(gpu) = guard.as_mut() else { return false };
            let bound = gpu.layer(self.layer).is_some_and(|set| {
                self.world_runs().flatten().all(|&(owner, part)| set.draws_part(owner, part))
            });
            if !bound || !gpu.prewarm_layer(self.layer, device, color, depth, &self.stencil) {
                return false;
            }
        }
        if self.object_draws().next().is_some() {
            let sun_unshared = lighting == native_render::lighting::Lighting::Dynamic
                && !native_render::stereo::single_pass::sun_block_stereo();
            let Some(models) = self.objects.as_ref().filter(|_| !sun_unshared) else { return false };
            let mut lit = models.lit().lock().unwrap_or_else(|e| e.into_inner());
            let Some(lit) = lit.as_mut() else { return false };
            for run in &self.runs {
                if let LayerRun::Objects(draws) = run
                    && !(lit.stereo_ready(draws) && lit.prewarm_draws(device, color, depth, draws))
                {
                    return false;
                }
            }
        }
        true
    }

    /// [`Self::record`] for both eyes: the same draws, by the multiview
    /// pipelines in the passes drawn on the two-layer targets, the
    /// structure culled once against both eyes' cover with no pyramid.
    fn record_stereo(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let _multiview = native_render::program::multiview_scope();
        self.record(t, view)
    }

    /// The layer's draws appended to the pass open on these attachments,
    /// run by run in the list's order; a layer that samples the view or
    /// culls on the GPU as commands ([`LayerViewPass::encoded`]).
    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        // The switches below drop runs for this frame only: a stage kept and
        // recorded again (a retained frame, a return to the lit view) draws
        // the runs it was made with.
        let filtering = !native_render::passes::drawn(self.objects_pass)
            || native_render::structure_toggles::any_hidden()
            || native_render::debug_mode::world_debug_view();
        let held = filtering.then(|| (self.runs.clone(), self.copy_at));
        let mut body = || -> StageWork {
        // A pass switched off live (`render.toggle pass.*`) drops the
        // object runs for this frame; the structure's still draw.
        if !native_render::passes::drawn(self.objects_pass) {
            self.runs.retain(|r| matches!(r, LayerRun::World(_)));
            self.copy_at = None;
            if self.runs.is_empty() {
                return nothing();
            }
        }
        // Structure parts switched off live (`render.toggle structure.*`):
        // the layer's, or single parts in any layer. The structure-target
        // copy's position counts draws, so it is left out with them.
        if native_render::structure_toggles::any_hidden() {
            let layer = self.layer;
            let mut removed = false;
            for run in &mut self.runs {
                if let LayerRun::World(parts) = run {
                    let before = parts.len();
                    native_render::structure_toggles::retain_drawn(layer, parts);
                    removed |= parts.len() != before;
                }
            }
            self.runs.retain(|r| !matches!(r, LayerRun::World(parts) if parts.is_empty()));
            if removed {
                self.copy_at = None;
            }
            if self.runs.is_empty() {
                return nothing();
            }
        }
        // A debug view (`render.mode`: flat, lightmap, ...) draws the
        // structure with the fixed pass in layer 3 alone; its passes in the
        // other layers (texaccum's layer 1 writes depth the fixed pass does
        // not match) stand aside, as in Studio's own view of the level.
        if native_render::debug_mode::world_debug_view() {
            self.runs.retain(|r| !matches!(r, LayerRun::World(_)));
            self.copy_at = None;
            if self.runs.is_empty() {
                return nothing();
            }
        }
        // The draws made here march the frame's copies (Reflections: Full)
        // and read the view's lake mirrors: layer 8's, and the water passes
        // of any layer (a pool's in layer 15).
        let _march = (self.layer == native_render::frame_graph::reflections::LAYER || self.has_water())
            .then(|| native_render::frame_graph::reflections::bind(t));
        if self.world_runs().next().is_some() {
            if let Err(why) = self.parts_bind() {
                logging::error_once!(target: "native_layers", "layers: {why}; the layer draws nothing");
                return nothing();
            }
        }
        let work = if self.culls() || self.samples_view() {
            self.encoded(t, view).map(StageWork::Encoded)
        } else {
            self.draws(t, view).map(StageWork::Draws)
        };
        work.unwrap_or_else(|why| {
            logging::error_once!(target: "native_layers", "layers: {why}; the layer draws nothing");
            nothing()
        })
        };
        let work = body();
        if let Some((runs, copy_at)) = held {
            self.runs = runs;
            self.copy_at = copy_at;
        }
        work
    }
}

/// One render pass of a layer recorded as commands ([`layer_segments`]):
/// whether the bound colour is copied before it, whether the frame's
/// structure target copy is made before it, and its draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    pub copies_colour: bool,
    pub copies_target: bool,
    pub units: std::ops::Range<usize>,
}

/// A layer's draws (structure parts and object pass draws, in the list's
/// order) split where a draw reads the bound colour as the draws before
/// it left it: each draw sampling the view's own target or layer 1's
/// accumulation target starts a segment the bound colour is copied
/// before, as the game's draw reads the attachment it samples, and
/// the draw the frame's structure target copy is made before starts one.
/// `units` is each draw's: whether it samples the colour, whether the copy
/// is made before it.
pub(crate) fn layer_segments(units: impl IntoIterator<Item = (bool, bool)>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for (n, (samples, copy)) in units.into_iter().enumerate() {
        match out.last_mut() {
            Some(s) if !samples && !copy => s.units.end = n + 1,
            _ => out.push(Segment { copies_colour: samples, copies_target: copy, units: n..n + 1 }),
        }
    }
    out
}

/// Records `encoder`'s render pass on the bound attachments, loaded and
/// stored.
fn load_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder, color: &'a wgpu::TextureView, depth: &'a wgpu::TextureView, stencil: bool,
    multiview: Option<std::num::NonZeroU32>,
) -> wgpu::RenderPass<'a> {
    fn keep<V>() -> wgpu::Operations<V> {
        wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
    }
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("native layer segment"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: keep(),
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(keep()),
            stencil_ops: stencil.then(keep),
        }),
        timestamp_writes: gfx::timing::pass_stamps("native layer segment").render(),
        occlusion_query_set: None,
        multiview_mask: multiview,
    })
}

/// The targets a layer stage samples (`Stage::samples`): the structure's
/// engine-texture targets in order, then the accumulation target (`Game(1)`)
/// an object draw samples in place, unless the structure's already names it
/// or the layer draws into it ([`LayerViewPass::accumulates`]).
fn layer_samples(targets: &[frame_types::TargetRef], texaccum: bool, accumulates: bool) -> Vec<frame_types::TargetRef> {
    let mut samples = targets.to_vec();
    let accum = frame_types::TargetRef::Game(1);
    if texaccum && !accumulates && !samples.contains(&accum) {
        samples.push(accum);
    }
    samples
}

/// Where an object draw's engine texture 3 sits in [`layer_samples`]: the
/// index of `Game(1)`. The structure's targets come first, so it is not
/// always 0.
fn texaccum_index(targets: &[frame_types::TargetRef], texaccum: bool, accumulates: bool) -> usize {
    layer_samples(targets, texaccum, accumulates).iter().position(|r| *r == frame_types::TargetRef::Game(1)).unwrap_or(0)
}

impl LayerViewPass {
    /// Whether an object draw samples the weapon screen copy (engine
    /// texture 27 in the first person).
    fn samples_weapon_screen(&self) -> bool {
        self.object_draws().any(|d| d.weapon_screen)
    }

    /// The weapon screen copy the object draws bind, last in
    /// `Stage::samples`; `None` when none samples it.
    fn weapon_screen(&self, t: &ExternalAttachments) -> Result<Option<wgpu::TextureView>, &'static str> {
        if !self.samples_weapon_screen() {
            return Ok(None);
        }
        let at = layer_samples(&self.targets, self.texaccum.is_some(), self.accumulates()).len();
        let level = t.sampled.get(at).and_then(Option::as_ref).ok_or("object weapon screen unavailable")?;
        Ok(Some(level.view.clone()))
    }

    /// The accumulation level an object draw of this stage binds as engine
    /// texture 3, at its place in `Stage::samples`.
    fn accumulation<'t>(
        &self, t: &'t ExternalAttachments,
    ) -> Result<Option<native_render::object_program_gpu::Texaccum<'t>>, &'static str> {
        let at = texaccum_index(&self.targets, self.texaccum.is_some(), self.accumulates());
        crate::native_objects_glue::texaccum_level_at(t, self.texaccum, at)
    }

    /// The frame graph's view of each engine texture the structure's
    /// passes sample (`LayerViewPass::engines`, in `Stage::samples`'
    /// order), by engine texture id.
    fn sampled_views(
        &self, t: &ExternalAttachments, colour: Option<&wgpu::TextureView>,
    ) -> Result<HashMap<u8, wgpu::TextureView>, &'static str> {
        let mut views: HashMap<u8, wgpu::TextureView> = self.engines.iter().map(|&(id, at)| {
            let level = t.sampled.get(at).and_then(Option::as_ref).ok_or("an engine texture's target is not sampled in place")?;
            // The target as the array its stage's layout declares
            // (`FogProgram::compile_structure`): both eyes' in a stereo run.
            Ok((id, level.layers.clone()))
        }).collect::<Result<_, &'static str>>()?;
        if self.world_view {
            let colour = colour.ok_or("the structure's view copy was not made")?;
            views.insert(native_render::object_program::VIEW_TEXTURE, colour.clone());
        }
        Ok(views)
    }

    /// Whether every selected structure part binds in the world's layer set.
    fn parts_bind(&self) -> Result<(), &'static str> {
        let ready = self.ready.as_ref().ok_or("world geometry unavailable")?;
        let mut guard = ready.gpu();
        let gpu = guard.as_mut().ok_or("world geometry unavailable")?;
        let set = gpu.layer(self.layer).ok_or("layer materials unavailable")?;
        if self.world_runs().flatten().any(|&(owner, part)| !set.draws_part(owner, part)) {
            return Err("a selected layer part did not bind");
        }
        Ok(())
    }

    /// The packets of `runs`, in order: the structure's from the world's
    /// layer set, the objects' with the accumulation target's level.
    fn draws(&self, t: &ExternalAttachments, view: &ViewInputs) -> Result<ExternalDraws, &'static str> {
        let texaccum = self.accumulation(t)?;
        let mut out = ExternalDraws { ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new() };
        // The structure runs carry the cull from one to the next
        // (`fog_gpu::RunningCull`).
        let mut cull = native_render::fog_gpu::RunningCull::layer_start();
        for run in &self.runs {
            let draws = match run {
                LayerRun::World(selected) => self.world_run(t, view, selected, &mut cull, None)?,
                LayerRun::Objects(draws) => self.object_run(t, view, draws, texaccum, None, None)?,
            };
            out.ranges += draws.ranges;
            out.packets.extend(draws.packets);
            out.discards |= draws.discards;
            out.writes.extend(draws.writes);
        }
        Ok(out)
    }

    /// One run of structure parts, from the world's layer set, unculled,
    /// from the cull the runs before it left (`cull`).
    fn world_run(
        &self, t: &ExternalAttachments, view: &ViewInputs, selected: &[(Owner, u32)],
        cull: &mut native_render::fog_gpu::RunningCull, colour: Option<&wgpu::TextureView>,
    ) -> Result<ExternalDraws, &'static str> {
        let ready = self.ready.as_ref().ok_or("world geometry unavailable")?;
        let mut guard = ready.gpu();
        let gpu = guard.as_mut().ok_or("world geometry unavailable")?;
        gpu.layer_draws_from(
            self.layer, &t.device, t.color_format, t.depth_format, t.size, selected, view,
            &self.fogs, &self.stencil, &self.samples, &self.sampled_views(t, colour)?, cull,
        )
    }

    /// One run of object pass draws, from the models, with the
    /// accumulation target, the view copy and the scene copy each binds.
    #[allow(clippy::too_many_arguments)]
    fn object_run(
        &self, t: &ExternalAttachments, view: &ViewInputs,
        draws: &[(u32, PlannedDraw)],
        texaccum: Option<native_render::object_program_gpu::Texaccum<'_>>,
        view_copy: Option<native_render::object_program_gpu::Texaccum<'_>>,
        scene_copy: Option<native_render::object_program_gpu::Texaccum<'_>>,
    ) -> Result<ExternalDraws, &'static str> {
        let models = self.objects.as_ref().ok_or("layer object geometry unavailable")?;
        let mut lit = models.lit().lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.as_mut().ok_or("layer object geometry unavailable")?;
        if draws.iter().any(|(model, d)| !lit.has_draw_assets(*model, d) || d.indices.is_empty()) {
            return Err("layer object geometry or material unavailable");
        }
        lit.set_debug_grey(native_render::debug_mode::objects_grey());
        lit.set_weapon_screen(self.weapon_screen(t)?);
        let atmosphere = if self.objects_pass == Pass::Objects && native_render::surface_fog::object_layer(self.layer) {
            let camera = native_render::surface_fog::current();
            if self.layer == native_render::frame_graph::reflections::LAYER {
                native_render::surface_fog::scene_scale(t.lighting, camera)
            } else {
                camera
            }
        } else if self.objects_pass == Pass::TransparentObjects && self.layer == native_render::layers_load::TRANSPARENT_LAYER {
            // The sorted handler draws reflective panes over the lit scene.
            // Only bitmap cubes opt in. Leave the handler's own fog alone.
            native_render::surface_fog::scene_scale(t.lighting, None)
        } else {
            None
        };
        // The low word of view_token is the view, including in sorted
        // runs interleaved with world parts and reflection replays.
        let _tap = native_render::object_tap::pass_scope(native_render::object_tap::Pass::Layer {
            view: self.token as u32,
            layer: self.layer,
        });
        lit.draws_with_view(
            &t.device, &t.queue, &t.uploads, t.color_format, t.depth_format, t.size, view,
            display_factor(), draws, texaccum, view_copy, scene_copy, None, atmosphere, None,
            self.layer == native_render::layers_load::TRANSPARENT_LAYER,
        )
    }

    /// The layer as commands: their uniforms' writes; where the structure
    /// is culled on the GPU ([`LayerViewPass::culls`]), the layer cull by
    /// the camera's display lens (and, where this view's layer 3 built one on this
    /// target, its pyramid, `GpuWorld::culled_layer_draws`); the scene
    /// copy once (a sorted handler's call, the guest's `0x000352e0` at its
    /// entry); then per segment ([`layer_segments`]) the bound colour
    /// copied when it starts with a draw sampling the view's own target or
    /// layer 1's accumulation target, the frame's structure target copy
    /// downsampled into the refraction target (the plan's slot 0) when it
    /// starts at [`LayerViewPass::copy_at`], and a render pass on the bound
    /// attachments with the segment's structure and object draws in the
    /// list's order. A segment starts only at an object draw, so each
    /// structure run lies in one.
    fn encoded(&self, t: &ExternalAttachments, view: &ViewInputs) -> Result<ExternalEncoded, &'static str> {
        use native_render::object_program_gpu::Texaccum;
        if t.color.texture().format() != t.color_format {
            return Err("the bound colour's format is not the pass's");
        }
        // Per draw (each structure part, each object pass draw): whether it
        // reads the bound colour, whether the structure copy is made
        // before it.
        let mut units: Vec<(bool, bool)> = Vec::new();
        let mut object = 0usize;
        for run in &self.runs {
            match run {
                // The copy is made before the run's pass, so it is the
                // run's first draw that starts the segment.
                LayerRun::World(parts) => units.extend((0..parts.len()).map(|n| (self.world_view && n == 0, false))),
                LayerRun::Objects(draws) => {
                    for (_, d) in draws {
                        units.push((d.view || (self.layer == 1 && d.texaccum), self.copy_at == Some(object)));
                        object += 1;
                    }
                }
            }
        }
        let segments = layer_segments(units.iter().copied());
        let copies_colour = segments.iter().any(|s| s.copies_colour);
        let needs_scene = self.object_draws().any(|d| d.scene_copy);
        if copies_colour && !LitObjects::can_copy_view(&t.color, t.size) {
            return Err("the bound colour cannot be copied for the view stages");
        }
        if (needs_scene || self.copy_at.is_some()) && !t.color.texture().usage().contains(wgpu::TextureUsages::TEXTURE_BINDING) {
            return Err("the bound colour cannot be sampled for a snapshot");
        }
        let target: Option<&gfx::external::ExternalColor> = match self.copy_at {
            // A stereo run would hand a two-layer target (the peek's), into
            // which `Snapshots::into_target` downsamples each eye's layer.
            Some(_) => unimplemented!("layers: refraction target from the frame graph"),
            None => None,
        };
        let (mut copy, mut scene, mut structure) = (None, None, None);
        if copies_colour {
            copy = Some(match self.objects.as_ref() {
                Some(models) => {
                    let mut lit = models.lit().lock().unwrap_or_else(|e| e.into_inner());
                    let lit = lit.as_mut().ok_or("layer object geometry unavailable")?;
                    lit.view_copy(&t.device, &t.color, TargetCopy::Display)
                }
                None => world_colour_copy(&t.device, &t.color),
            });
        }
        if needs_scene || target.is_some() {
            let models = self.objects.as_ref().ok_or("layer object geometry unavailable")?;
            let mut lit = models.lit().lock().unwrap_or_else(|e| e.into_inner());
            let lit = lit.as_mut().ok_or("layer object geometry unavailable")?;
            // Once for the handler's call: its layers 18 and 21 draw from
            // one downsample, made before they draw.
            if needs_scene {
                scene = Some(lit.scene_copy(&t.device, &t.color, view.guest_size, TargetCopy::Display));
            }
            if let Some(target) = target {
                structure = Some(lit.structure_copy(&t.color, &target.attachment, target.format));
            }
        }
        let texaccum = match (&copy, self.accumulates()) {
            (Some(c), true) => {
                let guest_size = self.texaccum.ok_or("texture accumulation target unavailable")?;
                Some(Texaccum { view: &c.view, layers: &c.layers, guest_size })
            }
            _ => self.accumulation(t)?,
        };
        let view_copy = copy.as_ref().filter(|_| self.object_draws().any(|d| d.view))
            .map(|c| Texaccum { view: &c.view, layers: &c.layers, guest_size: view.guest_size });
        let scene_copy = scene.as_ref().map(|c| Texaccum { view: &c.view, layers: &c.layers, guest_size: native_render::object_program::SCENE_COPY_SIZE });
        // The structure runs culled at once, in order, with the dispatch
        // recorded before every pass.
        let (mut culled, dispatch) = if self.culls() {
            let camera = self.camera.ok_or("layer camera unavailable")?;
            let ready = self.ready.as_ref().ok_or("world geometry unavailable")?;
            let lens = native_render::camera::display_camera(camera, display_factor());
            let [x, y, width, height] = [0.0, 0.0, t.size.0 as f32, t.size.1 as f32];
            let occlusion = Some((t.depth.texture(), &lens, PassViewport { x, y, width, height }, self.token));
            let world_runs: Vec<&[(Owner, u32)]> = self.world_runs().collect();
            let mut guard = ready.gpu();
            let gpu = guard.as_mut().ok_or("world geometry unavailable")?;
            let (world, dispatch) = gpu.culled_layer_draws(
                self.layer, &t.uploads, &t.device, &t.queue, t.color_format, t.depth_format, t.size, &world_runs, view,
                &self.fogs, &self.stencil, &self.samples, &lens, occlusion,
                &self.sampled_views(t, copy.as_ref().map(|c| &c.layers))?,
            )?;
            (Some(world.into_iter()), Some(dispatch))
        } else {
            (None, None)
        };
        let mut writes = Vec::new();
        let mut recorded = Vec::with_capacity(segments.len());
        // The unculled structure runs carry the cull from one to the next,
        // as `culled_layer_draws` does (`fog_gpu::RunningCull`).
        let mut cull = native_render::fog_gpu::RunningCull::layer_start();
        let (mut ranges, mut count) = (0, 0);
        for s in &segments {
            let mut out = ExternalDraws { ranges: 0, packets: Vec::new(), discards: false, writes: Vec::new() };
            // Each run's draws within the segment, by their unit offsets.
            let mut at = 0usize;
            for run in &self.runs {
                let len = match run {
                    LayerRun::World(parts) => parts.len(),
                    LayerRun::Objects(draws) => draws.len(),
                };
                let (from, to) = (at.max(s.units.start), (at + len).min(s.units.end));
                let first = at;
                at += len;
                if from >= to {
                    continue;
                }
                let draws = match run {
                    LayerRun::World(parts) => {
                        if (from, to) != (first, first + len) {
                            return Err("a structure run split by a segment");
                        }
                        match culled.as_mut() {
                            Some(world) => world.next().ok_or("a structure run drew nothing")?,
                            None => self.world_run(t, view, parts, &mut cull, copy.as_ref().map(|c| &c.layers))?,
                        }
                    }
                    LayerRun::Objects(draws) => {
                        self.object_run(t, view, &draws[from - first..to - first], texaccum, view_copy, scene_copy)?
                    }
                };
                out.ranges += draws.ranges;
                // A split view's draws stay in its window, as the frame
                // graph clips the packets it records.
                out.packets.extend(draws.packets.into_iter().map(|mut p| {
                    if let Some(w) = t.window {
                        p.intersect_scissor(w);
                    }
                    p
                }));
                // A discarding draw (every structure run's: its programs'
                // alpha tests and kills) records in the segment's pass as
                // the frame graph records one in its own: no renderer path
                // splits a pass at a discard any more.
                out.writes.extend(draws.writes);
            }
            for (dst, offset, bytes) in out.writes {
                let (src, from) = t.uploads.stage(&t.device, &t.queue, &bytes);
                writes.push((src, from, dst, offset, bytes.len() as u64));
            }
            ranges += out.ranges;
            count += out.packets.len();
            recorded.push((s.copies_colour, s.copies_target, out.packets));
        }
        let snapshots = usize::from(scene.is_some()) + usize::from(structure.is_some());
        let passes = recorded.len() + snapshots;
        let (color, depth) = (t.color.clone(), t.depth.clone());
        let stencil = t.depth_format.has_stencil_aspect();
        let device = t.device.clone();
        let copy = copy.map(|c| (c.from, c.to, c.extent));
        // Both eyes in one multiview pass: the commands run after the
        // stage's record, so the scope's answer is taken now.
        let multiview = native_render::program::drawing_multiview().then_some(native_render::stereo::single_pass::MULTIVIEW_MASK);
        let commands = move |encoder: &mut wgpu::CommandEncoder| {
            for (src, at, dst, offset, len) in &writes {
                encoder.copy_buffer_to_buffer(src, *at, dst, *offset, *len);
            }
            if let Some(dispatch) = &dispatch {
                dispatch.record(encoder);
            }
            if let Some(scene) = &scene {
                scene.record(&device, encoder);
            }
            for (copies_colour, copies_target, packets) in &recorded {
                if *copies_colour && let Some((from, to, extent)) = &copy {
                    encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), *extent);
                }
                if *copies_target && let Some(structure) = &structure {
                    structure.record(&device, encoder);
                }
                let mut pass = load_pass(encoder, &color, &depth, stencil, multiview);
                // Checked when the packets were made: every pipeline
                // built, no counted draw.
                let _ = gfx::renderer::encode_in_pass(&mut pass, packets);
            }
        };
        Ok(ExternalEncoded { ranges, draws: count + snapshots, passes, commands: Box::new(commands) })
    }
}

/// A stage's empty work: a logged gap draws nothing.
fn nothing() -> StageWork {
    StageWork::Encoded(gfx::external::ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
}

#[cfg(test)]
mod accumulation_tests {
    use super::{HashMap, LayerRun, LayerSamples, LayerViewPass, Pass, Segment, TargetRef, layer_segments, texaccum_index};
    use native_render::stage::Stage;

    /// Each draw sampling the accumulation target starts a segment with a
    /// copy of the bound colour, so it reads every draw before it; the
    /// draws after it up to the next one join its segment; leading draws
    /// that sample nothing take no copy.
    #[test]
    fn each_draw_sampling_the_accumulation_target_reads_a_copy_made_just_before_it() {
        let seg = |copies_colour, copies_target, units| Segment { copies_colour, copies_target, units };
        let got = layer_segments([false, false, true, false, true, true, false].map(|s| (s, false)));
        assert_eq!(got, [seg(false, false, 0..2), seg(true, false, 2..4), seg(true, false, 4..5), seg(true, false, 5..7)]);
        assert_eq!(layer_segments([(true, false)]), [seg(true, false, 0..1)]);
        assert!(layer_segments([]).is_empty());
        // The structure target copy starts a segment of its own, and a
        // draw that samples there takes both.
        let got = layer_segments([(false, false), (false, true), (false, false), (true, false)]);
        assert_eq!(got, [seg(false, false, 0..1), seg(false, true, 1..3), seg(true, false, 3..4)]);
        assert_eq!(layer_segments([(true, true)]), [seg(true, true, 0..1)]);
    }

    fn pass(layer: u8, texaccum: bool, targets: Vec<TargetRef>) -> LayerViewPass {
        LayerViewPass {
            ready: None, objects: None, texaccum: texaccum.then_some((1, 1)), layer, runs: Vec::new(),
            samples: LayerSamples::new(), fogs: HashMap::new(), stencil: gfx::state::StencilState::default(),
            copy_at: None, camera: None, token: 0, targets, engines: Vec::new(), world_view: false,
            objects_pass: Pass::Objects,
        }
    }

    /// Beaver Creek's layer 15 sorts objects with the structure and samples
    /// engine texture 20's target: its pass names that target and, for the
    /// objects' accumulation draws, target 1, each once.
    #[test]
    fn a_layer_15_pass_with_objects_samples_the_engine_target_and_the_accumulation_target() {
        let refraction = TargetRef::Game(5);
        let mut p = pass(15, true, vec![refraction]);
        p.runs = vec![LayerRun::World(Vec::new()), LayerRun::Objects(Vec::new())];
        assert_eq!(p.samples(), [refraction, TargetRef::Game(1)]);
        // An engine target that is already the accumulation target is not repeated.
        assert_eq!(pass(15, true, vec![TargetRef::Game(1)]).samples(), [TargetRef::Game(1)]);
        // Without an accumulating draw, only the engine targets.
        assert_eq!(pass(15, false, vec![refraction]).samples(), [refraction]);
    }

    /// The objects' engine texture 3 is `Game(1)` at its place in the
    /// stage's samples, not the first sample: a layer 15 pass that also
    /// samples the refraction target bound that target as the accumulation
    /// level, so the objects multiplied by the wrong texture.
    #[test]
    fn an_object_draws_engine_texture_3_is_game_1_not_the_first_sample() {
        let refraction = TargetRef::Game(0x16);
        for targets in [vec![], vec![refraction], vec![refraction, TargetRef::Game(0x13)], vec![TargetRef::Game(0x13), TargetRef::Game(1)]] {
            let p = pass(15, true, targets);
            let samples = p.samples();
            let at = texaccum_index(&p.targets, true, p.accumulates());
            assert_eq!(samples[at], TargetRef::Game(1), "{:?}", p.targets);
        }
        assert_eq!(texaccum_index(&[refraction], true, false), 1);
    }
}
