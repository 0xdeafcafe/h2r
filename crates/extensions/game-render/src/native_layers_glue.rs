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
//! cull, then the passes of its segments. The stage and its layer rules
//! are `level_objects::layers`, which Studio's hosts and `level-view`
//! share.
//!
//! Each layer's outcomes are counted by layer and cause
//! (`render_bridge::native_layers::count`) for `render.scene`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::{LayerItem, LayerOwner, LayerPass, PartFlags};
use native_render::fog_gpu::{LayerSamples, sampled_constants};
use native_render::gpu::GpuWorld;
use native_render::layer_pass;
use native_render::object_program_gpu::PlannedDraw;
use native_render::stage::{FrameOp, frame_builder};
use frame_types::SlotAt;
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

pub(crate) use level_objects::layers::*;

/// The scene's world, as a layer's stage draws it.
impl LayerWorld for Ready {
    fn gpu(&self) -> std::sync::MutexGuard<'_, Option<GpuWorld>> {
        Ready::gpu(self)
    }

    fn layers(&self) -> Option<&LayersView> {
        self.layers.get().map(|(layers, _)| &**layers)
    }

    fn projection_factor(&self) -> f32 {
        crate::native_world_glue::projection_factor()
    }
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
