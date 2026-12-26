//! Third-person object programs for the scene's layer 3.
//!
//! The activation worker reads the mounted tag index and uploads each
//! supported mode once. The sorted scene walk resolves every part of a
//! run, then pushes it as one frame stage (`FrameOp::Stage`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};

use guest_layout::memory::GuestMemory;
use render_bridge::native_map_work;
use render_bridge::native_objects::Host;
use map::TagId;
use frame_scene::{FrameScene, InstanceKey, PartFlags, View, ViewSlot};
use native_render::gpu::Image;
use native_render::load;
use native_render::object_program_gpu::{LitObjects, PlannedDraw, Texaccum, uniform};
use native_render::object_state::EntryStates;
use native_render::object_streams::StreamFormats;
use scene_extract::layout::object_walk::Entry;
use timeline::native::{ObjectWalk, ReservationCause, Stage as NativeStage};
use native_render::program::ViewInputs;

use crate::native_map;
use crate::native_world_glue::{StagePalettes, palettes_hold, scene_load_palettes, stage_palette};

mod display;
mod formation;
pub use formation::set_opening_formation;
#[cfg(test)]
mod far_tests;
mod hologram;
mod sky;
mod frame;
mod plan;
pub(crate) mod model_view;
mod palette;

// The models, their load, their plans and stages, and the hosts with no
// game (docs/engine/native-render/objects/native-objects-host.md).
pub(crate) use level_objects::*;
pub use level_objects::{Seams, drawn_layer, host};

/// What the running game answers for the objects' load and draw.
pub const SEAMS: Seams = Seams {
    data_root: native_map::data_root,
    is_model_reflection: crate::cinematic_pass::is_model_reflection,
    tint_model_reflection: crate::cinematic_pass::tint_model_reflection,
    ready_map: native_map::open_ready,
    section_parts: render_bridge::native_scene_lists::section_parts,
    fitted_scene: crate::built_light::fitted_scene,
    projection_factor: crate::native_world_glue::projection_factor,
};

/// [`Models::retire`] over the game's retire worker.
fn retired_to(send: native_map::RetireQueue) -> Box<dyn FnOnce(&mut Models) + Send + Sync> {
    Box::new(move |models| native_map::retire(send, timeline::setup::Stage::Objects, models))
}

struct MapState {
    name: String,
    generation: u64,
    job: Arc<()>,
    /// Held only to keep the scenario palette alive: the game-view gate
    /// reaches it through a weak handle ([`palette::activate`]).
    _palette: Arc<palette::Palette>,
    /// The frame during which the worker finished, and its resident models.
    published: Option<(u64, Arc<Models>)>,
    /// The definitions (by index, `definition as u16`) the published models
    /// have resolved as a model, no model or a failure: the scenario's
    /// palettes, once the first publication is out. `None` once the second
    /// is, which covers every definition ([`covers`]).
    covered: Option<HashSet<u32>>,
}

/// Whether every live object's definition (its datum, `live`) is one the
/// published models have resolved: the map load waits for it before the
/// game's first frame. An object whose definition is not covered would draw
/// from the guest until the rest of the tag index uploads. `None` covers
/// every definition.
fn covers(covered: Option<&HashSet<u32>>, live: impl IntoIterator<Item = u32>) -> bool {
    covered.is_none_or(|covered| live.into_iter().all(|definition| covered.contains(&(definition as u16 as u32))))
}

/// The memory the sim's objects are read from ([`covers`]'s live set).
struct SimRo<'a>(&'a dyn GuestMemory);

impl scene_extract::GuestRead for SimRo<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }

    fn with_sim_objects(&self, f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
        render_bridge::sim_view::with_objects_of(self.0, f)
    }
}

impl MapState {
    fn resident(&self, frame: u64) -> Option<Arc<Models>> {
        let (finished, models) = self.published.as_ref()?;
        (frame > *finished).then(|| Arc::clone(models))
    }

    /// Published models that are not resident wait for the next `Swap`,
    /// which ticks the frame clock (`render_bridge::frame_wait::swapped`).
    /// A clock behind the `Swap` count would hold them back for good, and
    /// every object and the sky would draw nothing: that stops the frame
    /// by name (`render_bridge::frame_wait::check_clock`).
    fn check_held_back(&self, what: &str) {
        if self.published.is_some() {
            render_bridge::frame_wait::check_clock(format_args!(
                "{what} for {} published but never resident",
                self.name
            ));
        }
    }

    fn owns(&self, job: &Arc<()>, generation: u64) -> bool {
        self.generation == generation && Arc::ptr_eq(&self.job, job)
    }
}

/// The draw state at the layer-3 call: the render states the items' draws
/// inherit ([`EntryStates`]) and whether its draws are W-buffered.
#[derive(Clone, Debug)]
struct LayerEntry {
    states: EntryStates,
    w_buffered: bool,
}

static STATE_TABLE: std::sync::LazyLock<gfx::xdk::RenderStateTable> =
    std::sync::LazyLock::new(gfx::xdk::RenderStateTable::default);

impl LayerEntry {
    fn read(mem: &dyn GuestMemory) -> Self {
        Self::read_with(&|slot| device_state::render_state(mem, slot))
    }

    /// The render states from `states`, by guest slot, and the W buffer
    /// their `ZENABLE` sets ([`device_state::w_buffered_with`]). A fill
    /// mode word never stored reads as the device's solid fill
    /// ([`device_fill_mode`]).
    fn read_with(states: &dyn Fn(u32) -> Option<u32>) -> Self {
        let table = &*STATE_TABLE;
        Self {
            states: EntryStates::read(|t| device_fill_mode(t, table.canonical_to_guest(t.index()).and_then(states))),
            w_buffered: device_state::w_buffered_with(states),
        }
    }
}

/// The fill mode a draw takes from a shadow word `word` of state `t`. Only
/// `SetRenderState_FillMode` (`0x003f5ba0`, slot 139, `[0x004076c4]`) and
/// `SetRenderState_BackFillMode` (`0x003f5bf0`, slot 140, `[0x004076c8]`)
/// store those words, and only a pass's render-state list calls them
/// (`0x00017b60`, `0x00018ee0`, `0x0001a170`, `0x000222d0`): neither
/// `Direct3D_CreateDevice` (`0x003f5240`) nor its device set-up writes
/// them, and the shadow is not in the image's file (zero at load). A word
/// still 0 has never been pushed, so the hardware fills as it was set up:
/// solid (`D3DFILL_SOLID`, `0x1b02`). Any other word, and every other
/// state, is the shadow's as it stands.
fn device_fill_mode(t: gfx::state::RenderStateType, word: Option<u32>) -> Option<u32> {
    use gfx::state::{FillMode, RenderStateType as R};
    match (t, word) {
        (R::FillMode | R::BackFillMode, Some(0)) => Some(FillMode::Solid.xbox_value()),
        _ => word,
    }
}

/// The draw state the guest's D3D library keeps in its own memory, which
/// the object, layer and first-person plans check and inherit. There is
/// no device behind it: the render-state and texture-stage shadows, the
/// vertex-constant shadow and the device object's stored fields are the
/// state (docs/engine/native-render/objects/native-objects.md, "The entry state"). Each read
/// is of guest memory; `None` where a word does not read.
pub(crate) mod device_state {
    use guest_layout::memory::GuestMemory;
    use engine::render_loop::states::SHADOW;

    /// Render-state slots in the shadow (`D3D__RenderState`).
    pub(crate) const RENDER_STATE_SLOTS: u32 = 166;
    /// `D3D__TextureState`: four stages of [`STAGE_SLOTS`] words.
    pub(crate) const TEXTURE_STATE: u32 = 0x0040_4dd0;
    pub(crate) const STAGES: u32 = 4;
    pub(crate) const STAGE_SLOTS: u32 = 32;
    /// The vertex-constant shadow, 16 bytes per register in hardware
    /// numbering, which `SetVertexShaderConstant1` keeps (`0x003f71d0`:
    /// `0x407738 + 16·ECX`).
    pub(crate) const CONSTANTS: u32 = 0x0040_7738;
    pub(crate) const CONSTANT_REGISTERS: usize = 192;
    /// The guest's MXCSR: nearest, every exception masked.
    const MXCSR: u32 = 0x1f80;
    /// `D3DZB_USEW`.
    const USEW: u32 = 2;

    /// The render state at guest slot `slot`, from the shadow at
    /// `0x00407498` the inline setters, the restore lists
    /// (`native_layers_glue::restore_list`) and every `SetRenderState_*`
    /// store to.
    pub(crate) fn render_state(mem: &dyn GuestMemory, slot: u32) -> Option<u32> {
        (slot < RENDER_STATE_SLOTS).then(|| mem.u32(SHADOW + 4 * slot).ok()).flatten()
    }

    /// Whether the draws are W-buffered: `SetRenderState_ZEnable`
    /// (`0x003f54f0`) stores `ZENABLE` at slot 143 and redoes
    /// `SET_CONTROL0`'s z-perspective from it (`0x003f6840`), set exactly
    /// when it is `D3DZB_USEW`.
    pub(crate) fn w_buffered(mem: &dyn GuestMemory) -> bool {
        w_buffered_with(&|slot| render_state(mem, slot))
    }

    /// [`w_buffered`] from `states`, by guest slot.
    pub(crate) fn w_buffered_with(states: &dyn Fn(u32) -> Option<u32>) -> bool {
        let zenable = super::STATE_TABLE.canonical_to_guest(gfx::state::RenderStateType::ZEnable.index());
        zenable.and_then(states) == Some(USEW)
    }

    /// The stencil the next draw takes, decoded from the shadow
    /// ([`super::stencil_with`]).
    pub(crate) fn stencil(mem: &dyn GuestMemory) -> Option<gfx::state::StencilState> {
        super::stencil_with(&|slot| render_state(mem, slot))
    }

    /// Vertex constant `c[register]` (hardware numbering) from the
    /// shadow ([`CONSTANTS`]).
    pub(crate) fn constant(mem: &dyn GuestMemory, register: usize) -> Option<[f32; 4]> {
        if register >= CONSTANT_REGISTERS {
            return None;
        }
        let at = CONSTANTS + 16 * register as u32;
        let mut row = [0.0; 4];
        for (lane, value) in row.iter_mut().enumerate() {
            *value = f32::from_bits(mem.u32(at + 4 * lane as u32).ok()?);
        }
        Some(row)
    }

    /// The polygon stipple pattern the draws hold. There is no device to
    /// keep it: `SetStipple` (`0x003f8cc0`) is never answered, and the
    /// pattern is always the engine's table entry for the fade the game
    /// caches (`0x004b8494`), which its prologue sets and caches together
    /// (`opaque_material::stipple`). `None` when the cached fade or the
    /// table does not read, or the rounding modes pick different entries.
    pub(crate) fn stipple_pattern(mem: &dyn GuestMemory) -> Option<[u32; 32]> {
        use engine::render_loop::opaque_material::{CACHED_FADE, fade_stipple_table};
        let at = fade_stipple_table(mem, mem.u32(CACHED_FADE).ok()?, MXCSR)?;
        let mut rows = [0; 32];
        for (n, row) in rows.iter_mut().enumerate() {
            *row = mem.u32(at + 4 * n as u32).ok()?;
        }
        Some(rows)
    }

    /// Texture stage `stage`'s state `state` from `D3D__TextureState`.
    pub(crate) fn texture_state(mem: &dyn GuestMemory, stage: u32, state: u32) -> Option<u32> {
        if stage >= STAGES || state >= STAGE_SLOTS {
            return None;
        }
        mem.u32(TEXTURE_STATE + 4 * (stage * STAGE_SLOTS + state)).ok()
    }

    /// The fog words the draws inherit, from the shadow
    /// (`native_fog_glue::fog_words_with`).
    pub(crate) fn fog_words(mem: &dyn GuestMemory) -> [Option<u32>; 7] {
        crate::native_fog_glue::fog_words_with(&|slot| render_state(mem, slot))
    }
}

/// The host: the current map's models.
pub struct Glue {
    state: Arc<Mutex<Option<MapState>>>,
    gpu: (wgpu::Device, wgpu::Queue),
    /// A live edit's refresh is running ([`refresh_models`]); edits wait
    /// in the queue until it ends, so they apply in order.
    refreshing: Arc<AtomicBool>,
}

impl Glue {
    fn load(&self, mem: &dyn GuestMemory) -> Option<(Arc<Models>, u64)> {
        let generation = native_map_work::generation();
        let mut field = [0; 32];
        let name = crate::health::read_map_name(mem, &mut field).ok()?;
        if name.is_empty() {
            return None;
        }
        let current = |s: &MapState| s.generation == generation && s.name == name;
        {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = state.as_ref().filter(|s| current(s)) {
                return Some((s.resident(timeline::frames())?, generation));
            }
        }
        let _dispatch = timeline::setup::dispatch();
        install_function_tables(mem);
        let palettes = scene_load_palettes(mem);
        let formats = StreamFormats::read(&Ro(mem));
        // A level a game claims (`crate::live_cubes`, by its converter's
        // marker) marks its models' layer-3 cube reflections for the live
        // probe (`Opened::live_cubes`).
        let live_cubes = crate::live_cubes::claimed(mem).is_some();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A map change raced this ask: the next frame's ask starts the
        // new map's load.
        if generation != native_map_work::generation() {
            return None;
        }
        if let Some(s) = state.as_ref().filter(|s| current(s)) {
            return Some((s.resident(timeline::frames())?, generation));
        }
        let name = name.into_owned();
        let job = Arc::new(());
        let palette = Arc::new(palette::Palette::default());
        palette::activate(generation, &palette);
        let retired = state.replace(MapState {
            name: name.clone(),
            generation,
            job: Arc::clone(&job),
            _palette: Arc::clone(&palette),
            published: None,
            covered: None,
        });
        drop(state);
        let state = Arc::clone(&self.state);
        let gpu = self.gpu.clone();
        if let Some(retired) = retired {
            native_map::retire_owned(timeline::setup::Stage::Objects, retired);
        }
        // The game exposes the bare cache name. The launch used the
        // selected slot's filename, which can include the source game.
        let opening_name = crate::telemetry::qualified_map_name(mem, name.clone());
        let launched = background::spawn_load("native-objects load", move || {
            load_objects(&name, &opening_name, generation, &job, &state, &palette, palettes, formats, live_cubes, gpu);
        });
        if let Err(e) = launched {
            panic!("one_frame: native-objects: could not start the map loader ({e})");
        }
        None
    }
}

impl Glue {
    /// Follows the script's model reflection tint ([`Tinted`]): a tint the
    /// variants were not built for starts a worker that builds them
    /// ([`build_tinted`]); a cleared tint takes them out of the draw set.
    /// One build runs at a time; a tint that changed meanwhile starts the
    /// next when it ends. Until a variant is built, its model draws as
    /// authored.
    fn refresh_tint(&self, mem: &dyn GuestMemory, models: &Arc<Models>, generation: u64) {
        let mut tinted = models.tinted.lock().unwrap_or_else(|e| e.into_inner());
        let Some(tint) = crate::cinematic_pass::reflection_tint(mem) else {
            if tinted.built.take().is_some() {
                let keys = std::mem::take(&mut tinted.keys);
                drop(tinted);
                if let Some(lit) = models
                    .lit
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                {
                    for key in keys.into_values() {
                        lit.remove_model(key);
                    }
                }
            }
            return;
        };
        let bits = tint.map(f32::to_bits);
        if tinted.built == Some(bits) || tinted.building.is_some() {
            return;
        }
        let modes: Vec<TagId> = models
            .coverage
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, cover)| cover.reflective)
            .map(|(&mode, _)| mode)
            .collect();
        if modes.is_empty() {
            tinted.built = Some(bits);
            return;
        }
        let name = self.state.lock().ok().and_then(|s| {
            s.as_ref()
                .filter(|s| s.generation == generation)
                .map(|s| s.name.clone())
        });
        let Some(name) = name else { return };
        tinted.building = Some(bits);
        drop(tinted);
        let palettes = scene_load_palettes(mem);
        let formats = StreamFormats::read(&Ro(mem));
        let (models, gpu) = (Arc::clone(models), self.gpu.clone());
        let launched = {
            let models = Arc::clone(&models);
            background::spawn("native-objects reflection tint", move || {
                // A model that fails to build is named and draws as authored;
                // the tint counts as built so it is not tried every frame.
                let built = build_tinted(
                    &name, generation, &models, tint, modes, palettes, formats, gpu,
                );
                let mut tinted = models.tinted.lock().unwrap_or_else(|e| e.into_inner());
                tinted.building = None;
                tinted.keys.extend(built);
                tinted.built = Some(bits);
            })
        };
        if let Err(e) = launched {
            models
                .tinted
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .building = None;
            logging::warn!(
                target: "native_objects", "could not start the reflection tint build ({e}); reflective models draw as authored"
            );
        }
    }

    /// Starts a live edit's refresh of the resident models
    /// (docs/apps/studio/realtime-edits.md, "The native refresh") when edits
    /// are queued and no refresh is running: on a worker
    /// ([`refresh_models`]), with the stage palettes and stream formats
    /// bound now, as a load reads them.
    fn refresh_edits(&self, mem: &dyn GuestMemory, models: &Arc<Models>, generation: u64) {
        use render_bridge::native_edits::{self, Consumer};
        self.refresh_tint(mem, models, generation);
        if !native_edits::pending(Consumer::Objects) || self.refreshing.load(Ordering::Acquire) {
            return;
        }
        let name = self.state.lock().ok().and_then(|s| {
            s.as_ref().filter(|s| s.generation == generation).map(|s| s.name.clone())
        });
        let Some(name) = name else { return };
        let edits = native_edits::drain(Consumer::Objects);
        if edits.is_empty() {
            return;
        }
        let palettes = scene_load_palettes(mem);
        let formats = StreamFormats::read(&Ro(mem));
        self.refreshing.store(true, Ordering::Release);
        let refreshing = Arc::clone(&self.refreshing);
        let (models, gpu) = (Arc::clone(models), self.gpu.clone());
        let launched = background::spawn("native-objects edits", move || {
            refresh_models(&name, generation, &models, &edits, palettes, formats, gpu);
            refreshing.store(false, Ordering::Release);
        });
        if let Err(e) = launched {
            self.refreshing.store(false, Ordering::Release);
            logging::warn!(target: "native_objects", "could not start the live edit refresh ({e}); edited models keep their loaded geometry until the map reloads");
        }
    }
}

/// Builds each of `modes`' variant for the reflection `tint`: the model
/// loaded again with its reflection shaders resolved over the tint
/// ([`load_model_tinted`]), uploaded into a staging set and moved into the
/// draw set under its lock, as a live edit's refresh does
/// ([`refresh_models`]). Returns the draw-set index of each variant that
/// built; one that does not is named and keeps drawing as authored.
#[allow(clippy::too_many_arguments)]
fn build_tinted(
    name: &str,
    generation: u64,
    models: &Models,
    tint: [f32; 4],
    modes: Vec<TagId>,
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
    (device, queue): (wgpu::Device, wgpu::Queue),
) -> HashMap<TagId, u32> {
    let mut built = HashMap::new();
    let mut opened = match open(name, palettes, formats, models.live_cubes) {
        Ok(o) => o,
        Err(e) => {
            logging::warn!(
                target: "native_objects", "{name}: the map does not open for the reflection tint ({e}); reflective models draw as authored"
            );
            return built;
        }
    };
    for mode in modes {
        if native_map_work::generation() != generation {
            return built;
        }
        let staged = (|| -> Result<(LitObjects, u32), String> {
            let known = models
                .tinted
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .keys
                .get(&mode)
                .copied();
            let key = known.unwrap_or_else(|| {
                let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
                variant_key(mode, |k| lit.as_ref().is_some_and(|lit| lit.has(k)))
            });
            let (cpu, _, _) =
                load_model_tinted(&mut opened, mode, Some(tint)).map_err(|e| e.to_string())?;
            let mut staging = models
                .lit
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(LitObjects::empty_with_layout)
                .ok_or("the map has no draw set")?;
            if let Some(texture) = &cpu.normalization {
                staging.set_normalization(&device, &queue, texture);
            }
            if !staging.add_model(&device, &queue, key, cpu.lit) {
                return Err("GPU refused the model's programs or textures".into());
            }
            Ok((staging, key))
        })();
        let moved = staged.and_then(|(mut staging, key)| {
            // The upload's writes land before the first draw of it.
            queue.submit([]);
            let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
            let lit = lit.as_mut().ok_or("the map has no draw set")?;
            lit.remove_model(key);
            if staging.move_model_into(key, lit) {
                Ok(key)
            } else {
                Err("its upload does not fit the draw set".to_owned())
            }
        });
        match moved {
            Ok(key) => {
                built.insert(mode, key);
            }
            Err(why) => logging::info!(
                target: "native_objects", "{name}: model {:#010x} draws as authored under the reflection tint ({why})",
                mode.0
            ),
        }
    }
    built
}

/// The render models and images one drain of live edits names, the
/// models only where `resident` (the load's coverage) has them: another
/// model draws from guest memory already. Tags match by index, as
/// `native_map::tag_of` does.
fn edited_models_and_images(
    edits: &[render_bridge::native_edits::Edit], resident: &dyn Fn(u32) -> Option<TagId>,
) -> (Vec<TagId>, Vec<(TagId, u32)>) {
    use render_bridge::native_edits::Edit;
    let mut modes = Vec::new();
    let mut images = Vec::new();
    for &edit in edits {
        match edit {
            Edit::Model { tag } => {
                if let Some(mode) = resident(tag)
                    && !modes.contains(&mode)
                {
                    modes.push(mode);
                }
            }
            Edit::Image { bitmap, image } => images.push((TagId(bitmap), image)),
            // Sections are the world's. Another tag's field write changes
            // nothing this copy reads from metadata live; a shader's is
            // [`edited_shaders`].
            Edit::Section { .. } | Edit::Tag { .. } | Edit::Shader { .. } => {}
        }
    }
    (modes, images)
}

/// The shader, template, pass and vertex shader tags one drain of live
/// edits names (`Edit::Shader`).
fn edited_shaders(edits: &[render_bridge::native_edits::Edit]) -> Vec<TagId> {
    use render_bridge::native_edits::Edit;
    edits
        .iter()
        .filter_map(|e| match *e {
            Edit::Shader { tag } => Some(TagId(tag)),
            Edit::Section { .. } | Edit::Model { .. } | Edit::Image { .. } | Edit::Tag { .. } => None,
        })
        .collect()
}

/// The resident models (of `model_shaders`, `LitObjects::model_shaders`)
/// with a part whose shader `edited` says is built from an edited tag.
fn shader_models(model_shaders: &[(u32, Vec<u32>)], edited: &mut dyn FnMut(TagId) -> bool) -> Vec<TagId> {
    model_shaders
        .iter()
        .filter(|(_, shaders)| shaders.iter().any(|&s| edited(TagId(s))))
        .map(|&(model, _)| TagId(model))
        .collect()
}

/// Takes `mode` out of the draw set and the coverage: its parts keep
/// their guest draws, from guest memory, which the edit wrote.
fn leave_native(models: &Models, mode: TagId) {
    let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(lit) = lit.as_mut() {
        lit.remove_model(mode.0);
    }
    models.coverage.write().unwrap_or_else(|e| e.into_inner()).remove(&mode);
}

/// Applies one drain of live edits to the resident `models` of map `name`
/// (docs/apps/studio/realtime-edits.md, "The native refresh"). Each edited
/// render model is loaded again from the map file, which the raw overlay
/// serves edited, as the map's load does ([`load_model`]), uploaded into
/// a staging set, then moved into the draw set under its lock with its
/// coverage (the load's residency kept). Each edited image is decoded
/// again at the stages that sample it and its textures rewritten. A model
/// that no longer loads natively leaves the native path, so its parts
/// draw from guest memory rather than as they loaded; an image whose
/// size, levels or format changed keeps its pixels until the map reloads.
/// Both say so. A model with a part whose shader is built from an edited
/// shader, template, pass or vertex shader (`Edit::Shader`) is loaded
/// again the same way: its programs are compiled from the edited tags.
fn refresh_models(
    name: &str,
    generation: u64,
    models: &Models,
    edits: &[render_bridge::native_edits::Edit],
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
    (device, queue): (wgpu::Device, wgpu::Queue),
) {
    let current = || native_map_work::generation() == generation;
    let (mut modes, images) = {
        let coverage = models.coverage.read().unwrap_or_else(|e| e.into_inner());
        edited_models_and_images(edits, &|tag| coverage.keys().find(|k| k.0 & 0xffff == tag & 0xffff).copied())
    };
    let shaders = edited_shaders(edits);
    if modes.is_empty() && images.is_empty() && shaders.is_empty() {
        return;
    }
    let mut opened = match open(name, palettes, formats, models.live_cubes) {
        Ok(o) => o,
        Err(e) => {
            logging::warn!(target: "native_objects", "{name}: a live edit's map does not open ({e}); the edited models leave the native path");
            for &mode in &modes {
                leave_native(models, mode);
            }
            return;
        }
    };
    if !shaders.is_empty() {
        let model_shaders = models.lit.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(LitObjects::model_shaders);
        let mut known = HashMap::new();
        let edited = shader_models(&model_shaders.unwrap_or_default(), &mut |s| {
            crate::native_world_glue::shader_edited(&mut opened.lib, &mut known, &shaders, s)
        });
        for mode in edited {
            if !modes.contains(&mode) {
                modes.push(mode);
            }
        }
    }
    render_bridge::native_edits::applied("objects", "model(s) loaded again", render_bridge::native_edits::Applied::Refresh, modes.len());
    for mode in modes {
        if !current() {
            return;
        }
        type Staged = (LitObjects, ModelCoverage, Vec<h1_render::objects::PartInput>, Vec<h3_render::objects::PartInput>);
        let staged = (|| -> Result<Staged, String> {
            let (cpu, cover, _) = load_model(&mut opened, mode).map_err(|e| e.to_string())?;
            let mut staging = models
                .lit
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(LitObjects::empty_with_layout)
                .ok_or("the map has no draw set")?;
            if let Some(texture) = &cpu.normalization {
                staging.set_normalization(&device, &queue, texture);
            }
            if !staging.add_model(&device, &queue, mode.0, cpu.lit) {
                return Err("GPU refused the model's programs or textures".into());
            }
            Ok((staging, cover, cpu.h1, cpu.h3))
        })();
        let why = match staged {
            Ok((mut staging, mut cover, h1_parts, h3_parts)) => {
                // The model's Halo 1 and Halo 3 parts replace their old upload.
                {
                    let mut h1 = models.h1.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(objects) = h1.as_mut() {
                        objects.remove_model(mode.0);
                    }
                    let _ = upload_h1(&mut opened, &mut h1, &device, &queue, mode, h1_parts);
                }
                {
                    let mut h3 = models.h3.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(objects) = h3.as_mut() {
                        objects.remove_model(mode.0);
                    }
                    let _ = upload_h3(&mut h3, &device, &queue, mode, h3_parts, &SEAMS);
                }
                // The upload's writes land before the first draw of it.
                queue.submit([]);
                let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
                let mut coverage = models.coverage.write().unwrap_or_else(|e| e.into_inner());
                let old = coverage.get(&mode).map(|old| (old.nodes, Arc::clone(&old.assets)));
                match (lit.as_mut(), old) {
                    (Some(_), Some((nodes, _))) if nodes != cover.nodes => Some("its node count changed".to_owned()),
                    (Some(lit), Some((_, assets))) => {
                        cover.assets = assets;
                        if staging.move_model_into(mode.0, lit) {
                            coverage.insert(mode, cover);
                            None
                        } else {
                            Some("its upload does not fit the draw set".to_owned())
                        }
                    }
                    _ => None,
                }
            }
            Err(why) => Some(why),
        };
        if let Some(why) = why {
            logging::info!(target: "native_objects", "{name}: model {:#010x} leaves the native path after a live edit ({why})", mode.0);
            leave_native(models, mode);
        }
    }
    if images.is_empty() || !current() {
        return;
    }
    // Which stages sample each image, read under the lock; the decodes
    // run without it.
    let stages: Vec<((TagId, u32), Vec<usize>)> = {
        let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lit) = lit.as_ref() else { return };
        images.iter().map(|&(bitmap, image)| ((bitmap, image), lit.image_stages(bitmap, image))).collect()
    };
    let palettes = opened.decoder.palettes().clone();
    let decoded: Vec<_> = stages
        .into_iter()
        .map(|((bitmap, image), at)| {
            let pixels = native_render::stage_images::decode_stages(&mut opened.map, &mut opened.raw.0, &palettes, bitmap, image, &at);
            ((bitmap, image), pixels)
        })
        .collect();
    // The lock is released before the submit.
    {
        let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lit) = lit.as_ref() else { return };
        for ((bitmap, image), pixels) in &decoded {
            if let Err(why) = lit.rewrite_image(&queue, *bitmap, *image, pixels) {
                logging::info!(
                    target: "native_objects", "{name}: bitmap {:#010x} image {image} keeps its pixels until the map reloads ({why:?})",
                    bitmap.0
                );
            }
        }
    }
    queue.submit([]);
}

impl Host for Glue {
    fn prepare_markers(&self, mem: &dyn GuestMemory, scene: &frame_scene::SceneBuilder) -> Option<render_bridge::native_objects::MarkerDraw> {
        hologram::prepare(self, mem, scene)
    }

    fn frame_sky(&self, mem: &dyn GuestMemory, model: u32, inputs: frame_scene::LayerInputs, mirror: Option<&[u32; 48]>, scene: &mut frame_scene::SceneBuilder) {
        sky::draw(self, mem, TagId(model), inputs, mirror, scene);
    }

    fn sky_draws_after_fog(&self, mem: &dyn GuestMemory, model: u32) -> bool {
        self.load(mem).is_some_and(|(models, _)| models.unfogged_skies.contains(&TagId(model)))
    }

    fn frame_mirror(&self, words: &[u32; 48], height: f32, scene: &mut frame_scene::SceneBuilder) {
        sky::mirror(words, height, scene);
    }

    fn frame_objects(
        &self, mem: &dyn GuestMemory, handles: &[u32], lod: render_bridge::native_scene_lists::LodDetail,
        records: &frame_scene::ObjectRecords, scene: &mut frame_scene::SceneBuilder,
    ) {
        self.draw_frame_objects(mem, handles, lod, records, scene);
    }

    fn retire_map(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let retired = if state.as_ref().is_some_and(|s| s.generation != native_map_work::generation()) {
            state.take()
        } else {
            None
        };
        drop(state);
        if let Some(retired) = retired {
            native_map::retire_owned(timeline::setup::Stage::Objects, retired);
        }
    }

    fn preload(&self, mem: &dyn GuestMemory) {
        if let Some((models, generation)) = self.load(mem) {
            self.refresh_edits(mem, &models, generation);
        }
    }

    fn draw_walk(
        &self, mem: &mut dyn GuestMemory, view: Option<(&FrameScene, &View)>, slot: ViewSlot, first: usize,
        run: &[Entry], display_lod: Option<render_bridge::native_scene_lists::LodDetail>,
        consume: &mut dyn FnMut(&mut dyn GuestMemory) -> bool,
    ) -> Result<(), ObjectWalk> {
        self.draw_run(mem, view, slot, first, run, display_lod, consume, false)
    }
}

impl Glue {
    /// A run of layer 3's objects, at its first geometry handler
    /// (`before` false), or before the layer draw (`before` true): then the
    /// layer begin's `ZENABLE` is applied first and the shader cache is the
    /// cleared one `0x00016b10` leaves.
    #[allow(clippy::too_many_arguments)]
    fn draw_run(
        &self, mem: &mut dyn GuestMemory, view: Option<(&FrameScene, &View)>, slot: ViewSlot, first: usize,
        run: &[Entry], display_lod: Option<render_bridge::native_scene_lists::LodDetail>,
        consume: &mut dyn FnMut(&mut dyn GuestMemory) -> bool, before: bool,
    ) -> Result<(), ObjectWalk> {
        use timeline::native::{Metric, Stage, Timer};
        // The planning here is extraction: the guest reads and every check
        // that can refuse, which decide the run the guest skips. The
        // packets, pipelines and uploads are made on the render thread.
        let planning = Timer::start(Stage::Objects, Metric::ExtractNs);
        if !before && mem.u8(engine::render_loop::layer::DRAW_FLAG) != Ok(0) {
            // The guest's first shader begin initializes the whole layer's
            // state and clears the cached texture-stage bindings.
            return Err(ObjectWalk::State);
        }
        let (models, generation) = self.load(mem).ok_or(ObjectWalk::Model)?;
        self.refresh_edits(mem, &models, generation);
        if !model_palettes_hold(&*mem, &models) {
            return Err(ObjectWalk::Inputs);
        }
        // The view needs a render camera that reads, as the layer's draws
        // do: the frame step opened it with one (render_bridge::scene_step).
        let (scene, scene_view) = view.ok_or(ObjectWalk::Inputs)?;
        // Before the call the cache is the one the layer setup clears.
        let cached = if before { Some(0) } else { None };
        // The planning reads the objects of the run from the sim's pool
        // (`render_bridge::sim_view`), not the guest's stale arena.
        let (draws, texaccum) = render_bridge::sim_view::with_sim_owned(&*mem, |mem| {
            let draws = plan_walk(&models, mem, scene, scene_view, first, run, cached, before)?;
            let texaccum = sampled_texaccum(mem, draws.iter().any(|(_, draw)| draw.texaccum))
                .map_err(|()| ObjectWalk::Inputs)?;
            // The display's detail substitution, when one plans.
            let draws = display_lod
                .and_then(|lod| display::plan_lod(&models, mem, scene, scene_view, run, &draws, lod))
                .unwrap_or(draws);
            Ok::<_, ObjectWalk>((draws, texaccum))
        })?;
        let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(u32::MAX));
        drop(planning);
        // The load the run was planned against, held to the push.
        let _state = match self.state.lock() {
            Ok(state)
                if state.as_ref().is_some_and(|s| {
                    s.generation == generation
                        && s.published.as_ref().is_some_and(|(_, current)| Arc::ptr_eq(current, &models))
                }) && generation == native_map_work::generation() =>
            {
                state
            }
            _ => return Err(refused(ReservationCause::Stale)),
        };
        if !consume(mem) {
            return Err(refused(ReservationCause::Consumed));
        }
        push_objects(view, ObjectsPass { slot, view: 0, models: Arc::clone(&models), draws, mirror_extra: Vec::new(), mirror_bodies: Vec::new(), texaccum: texaccum.map(|t| t.size), spheres: HashMap::new(), bodies_after: 0, sky: false });
        Ok(())
    }
}

/// A refused reservation of the objects walk: the cause is counted under
/// `native_objects_walk_refused_reservation_<cause>`, and the returned
/// [`ObjectWalk::Reservation`] is counted (the sum) where the walk is
/// handed back to the guest.
fn refused(cause: ReservationCause) -> ObjectWalk {
    NativeStage::Objects.reservation_cause(cause);
    ObjectWalk::Reservation
}

/// The specular bit selects the colour term in its implicit final combiner.
const SPECULAR_ENABLE: u32 = 103;
const STIPPLE_ENABLE: u32 = 83;
const TWO_SIDED_LIGHTING: u32 = 141;
const SCENE_STENCIL_MODE: u32 = 0x0046_7010;

/// Pointers and lists read by the shader begin and its pass-switch code.
const CACHED_PASS_DESCRIPTOR: u32 = engine::render_loop::layer::SETUP_CONTEXT + 0x20;
const CACHED_IMPLEMENTATION: u32 = engine::render_loop::layer::SETUP_CONTEXT + 0x24;
const IMPLEMENTATION_RESTORE: u32 = 0x11c;
const DESCRIPTOR_STATES: u32 = 0x14;
const STATE_SIZE: u32 = 5;

fn object_fog(
    words: [u32; 7], default_final: bool, specular: Option<u32>,
) -> Option<([f32; 4], [f32; 4])> {
    let (fog, color) = crate::native_fog_glue::fog_of(&words);
    let mut uniform = fog.uniform();
    if default_final {
        uniform[3] = f32::from(u8::from(specular? != 0));
    }
    Some((uniform, color))
}

fn set_fog(draw: &mut PlannedDraw, words: [u32; 7], specular: Option<u32>) -> Option<()> {
    let (fog, color) = object_fog(words, draw.default_final, specular)?;
    draw.pixel.fog = fog;
    draw.pixel.fog_color = color;
    Some(())
}

/// Commit only state-preserving runs. A later guest handler inherits the
/// same render states it would inherit if the skipped programs had run.
/// The guest's own shader/binding cache tracks the last real guest call.
///
/// Plans a run of the walk: the state checks against the draw state and
/// the guest's handler, and each part's draw from the frame step's view
/// (`scene`, `view`): its object's frame and its rows as extraction read
/// them. `first` is the run's first slot.
#[allow(clippy::too_many_arguments)]
fn plan_walk(
    models: &Models, mem: &dyn GuestMemory,
    scene: &FrameScene, view: &View, first: usize, run: &[Entry], cached: Option<u32>, before: bool,
) -> Result<Vec<(u32, PlannedDraw)>, ObjectWalk> {
    use gfx::state::RenderStateType as R;
    let mut entry = LayerEntry::read(mem);
    // Before the layer draw, the draws run with the layer begin's
    // `ZENABLE` (`D3DZB_USEW`, which W-buffers).
    if before {
        entry.w_buffered = true;
        entry.states.0.retain(|(r, _)| *r != R::ZEnable);
        entry.states.0.push((R::ZEnable, LAYER_BEGIN_ZENABLE));
    }
    if !entry.w_buffered {
        return Err(ObjectWalk::State);
    }
    let read = crate::native_world_glue::ReadMemory(mem);
    let flags = mem.u32(native_render::skip::STENCIL_OFF_FLAGS).map_err(|_| ObjectWalk::Inputs)?;
    let stencil_during_draw = !native_render::skip::fog_bytes_set(flags);
    let in_mode_1 = || in_stencil_mode_1_with(mem, device_state::stencil(mem));
    if !stencil_during_draw {
        // The handler temporarily applies stencil mode 0 and leaves
        // mode 1. Skipping it is state-neutral only if it already holds 1.
        if !in_mode_1() {
            return Err(ObjectWalk::State);
        }
        entry.states.0.retain(|(r, _)| *r != R::StencilEnable);
        entry.states.0.push((R::StencilEnable, 0));
    }
    // A marked part's handler draws in stencil mode 2 and leaves mode 1
    // (`frame_scene::PartFlags::STENCIL_MARK`). Skipping it is
    // state-neutral, and the parts around it draw over the same stencil,
    // only if the device already holds mode 1. With the stencil off the
    // mark changes nothing.
    let marks = stencil_during_draw
        && run.iter().enumerate().any(|(n, e)| {
            matches!(e, Entry::Object { .. })
                && scene.part_at(view, (first + n) as u32).is_some_and(|(_, p)| p.flags.contains(PartFlags::STENCIL_MARK))
        });
    if marks && !in_mode_1() {
        return Err(ObjectWalk::State);
    }
    // A part toggling the auxiliary state draws with the view's rows and
    // clip on (`frame_scene::AuxDepth`); its epilogue leaves them off.
    // Skipping its handler is state-neutral only if the device already
    // holds them off.
    let aux = run.iter().enumerate().any(|(n, e)| {
        matches!(e, Entry::Object { .. })
            && scene.part_at(view, (first + n) as u32).is_some_and(|(_, p)| p.flags.contains(PartFlags::AUX_DEPTH))
    });
    if aux && !view.aux_depth.is_some() && aux_depth_at_rest(mem) {
        return Err(ObjectWalk::State);
    }
    // A part with a fade byte (`frame_scene::PartFlags::FADE`): it draws
    // with its byte's pattern under the device's stipple ([`draw_stipple`]),
    // and its epilogue leaves the rest pattern and a cached fade of one.
    // Skipping its handler is state-neutral only if the device already
    // holds them.
    let fades = run.iter().enumerate().any(|(n, e)| {
        matches!(e, Entry::Object { .. })
            && scene.part_at(view, (first + n) as u32).is_some_and(|(_, p)| p.flags.contains(PartFlags::FADE))
    });
    if fades && !stipple_at_rest(mem) {
        return Err(ObjectWalk::State);
    }
    // A part whose shader's prologue uploads the structure's parameter
    // block (`frame_scene::PartFlags::STRUCTURE_PARAMETERS`) draws with its
    // view's upload. Skipping its handler is state-neutral only if the
    // device and the engine already hold every word of it.
    let uploads = run.iter().enumerate().any(|(n, e)| {
        matches!(e, Entry::Object { .. })
            && scene.part_at(view, (first + n) as u32).is_some_and(|(_, p)| p.flags.contains(PartFlags::STRUCTURE_PARAMETERS))
    });
    if uploads && !view.structure_parameters.is_some_and(|p| structure_at_rest(mem, &p)) {
        return Err(ObjectWalk::State);
    }
    let fog_words = device_state::fog_words(mem);
    let table = &*STATE_TABLE;
    let device_state = |slot| {
        if before && Some(slot) == table.canonical_to_guest(R::ZEnable.index()) {
            return Some(LAYER_BEGIN_ZENABLE);
        }
        device_state::render_state(mem, slot)
    };
    let raw = |state| table.canonical_to_guest(state).and_then(device_state);
    let specular = raw(SPECULAR_ENABLE);
    if raw(TWO_SIDED_LIGHTING) != Some(0)
        || raw(R::ShadeMode.index()) != Some(gfx::state::ShadeMode::Gouraud.xbox_value())
    {
        return Err(ObjectWalk::State);
    }
    let cached = match cached {
        Some(cached) => cached,
        None => mem.u32(CACHED_IMPLEMENTATION).map_err(|_| ObjectWalk::State)?,
    };
    let mut checked_transition = false;
    // An animated pass samples its constants at the render clock.
    let time = native_render::layer_pass::render_time(&read);
    let mut lit = models.lit.try_lock().map_err(|_| ObjectWalk::Model)?;
    let mut lit = lit.as_mut();
    let coverage = models.coverage.read().map_err(|_| ObjectWalk::Model)?;
    // The stream format table, read once for the first structure-lit
    // item; the bytes of a gathered stream, from guest memory.
    let mut formats = None;
    let read_bytes = |at: u32, len: usize| mem.bytes(at, len).ok();
    let mut draws = Vec::with_capacity(run.len());
    let tint = crate::cinematic_pass::reflection_tint(mem);
    // Hardware `c[20]` through the run: the bank's register 2, then
    // what each drawn pass that declares it leaves.
    let mut row20 = bank_row20(mem);
    for (slot, item) in (first..).zip(run) {
        let (handle, part) = match item {
            Entry::Excluded => continue,
            Entry::Object { handle, part: Some(part) } => (*handle, part),
            _ => return Err(ObjectWalk::Unsupported),
        };
        let instance = scene.instance(view, InstanceKey(handle)).ok_or(ObjectWalk::Inputs)?;
        let model = part.mode;
        if !models.supports_model(instance.definition, model) {
            return Err(ObjectWalk::Model);
        }
        let cover = coverage.get(&TagId(model)).ok_or(ObjectWalk::Model)?;
        if instance.nodes.len() != cover.nodes {
            return Err(ObjectWalk::Model);
        }
        if !cover.ranges.get(&(part.key.section, part.key.part)).is_some_and(|range| range.matches(part)) {
            return Err(ObjectWalk::Unsupported);
        }
        let (_, scene_part) = scene.part_at(view, slot as u32)
            .filter(|(owner, p)| owner.key == instance.key && p.key == part.key)
            .ok_or(ObjectWalk::Inputs)?;
        // The model and part agree with the CPU loader's coverage. Only a
        // failed GPU lookup for that same model is a residency fallback.
        if !cover.assets.uploaded() { return Err(ObjectWalk::Unresident); }
        let lit = lit.as_deref_mut().filter(|assets| assets.has(model)).ok_or(ObjectWalk::Unresident)?;
        // While the cinematic's reflection tint is set, a reflective model
        // draws from the variant built for it.
        let model = Some(models.drawn_model(model, tint))
            .filter(|&m| lit.has(m))
            .unwrap_or(model);
        let structure = view.structure_parameters.as_ref();
        // A record lit by its lightmap placement (its key word's bits
        // 18..28, its implementation not 2 or 3): its draw adds the
        // structure's colour and lighting vector streams
        // (`0x0004d2e4`..`0x0004d362`), gathered here.
        let key_word = mem
            .u32(native_render::skip::RENDER_RECORDS + native_render::skip::RENDER_RECORD_SIZE * u32::from(part.key.record) + native_render::object_nodes::RECORD_KEY)
            .map_err(|_| ObjectWalk::Inputs)?;
        let placement = (key_word >> 18 & 0x7ff) as u16;
        let structure_lit = scene_extract::layout::structure_lit::adds_streams(part.key.implementation, placement);
        let mut draw = lit.plan_part_of(model, scene, instance, scene_part, &entry.states, time, structure, structure_lit, row20).map_err(|why| {
            count_refusal(&why);
            ObjectWalk::Inputs
        })?;
        if structure_lit {
            let gathered = structure_lit_streams(&*lit, model, &mut draw, &read, &mut formats, &read_bytes, placement, part.key.section);
            gathered.map_err(|why| {
                count_refusal(&why);
                ObjectWalk::Inputs
            })?;
        }
        if stencil_during_draw && scene_part.flags.contains(PartFlags::STENCIL_MARK) {
            native_render::object_state::mark(&mut draw.state);
        }
        if scene_part.flags.contains(PartFlags::AUX_DEPTH) {
            draw.aux_depth = Some(view.aux_depth.ok_or(ObjectWalk::Inputs)?);
        }
        let pass = lit.planned_pass(model, &draw).ok_or(ObjectWalk::Model)?;
        if pass.implementation.vertex_shader != Some(TagId(part.vertex_shader))
            || !stable_render_states(&pass.implementation.render_states, device_state)
        {
            return Err(ObjectWalk::State);
        }
        if part.program != cached {
            if !stable_render_states(&pass.implementation.restore_states, device_state)
                || (!checked_transition && stable_cached_restore(mem, cached, device_state) != Some(true))
            {
                return Err(ObjectWalk::State);
            }
            checked_transition = true;
        }
        let fog = native_render::fog_gpu::FogWords::from_states(&pass.implementation.render_states)
            .resolve(&fog_words).ok_or(ObjectWalk::Inputs)?;
        set_fog(&mut draw, fog, specular).ok_or(ObjectWalk::Inputs)?;
        // Under the stipple the draw masks with the pattern its record
        // draws with: a faded record's, from the rest state checked
        // above, else the one bound.
        draw.stipple = draw_stipple(mem, part.key.record, scene_part.flags.contains(PartFlags::FADE))
            .map_err(|()| ObjectWalk::State)?;
        row20 = lit.row20_after(model, row20, &draw);
        draws.push((model, draw));
    }
    let lit = lit.ok_or(ObjectWalk::Model)?;
    let (gpu, color, depth) = crate::native_world_glue::pipeline_target();
    if !lit.prewarm_draws(&gpu, color, depth, &draws) {
        return Err(refused(ReservationCause::Declined));
    }
    Ok(draws)
}

/// Gathers the streams a draw of a record lit by its lightmap placement
/// `placement` adds for section `section`
/// (`scene_extract::layout::structure_lit::streams`) into `draw`
/// (`LitObjects::fill_structure_lit`), the stream format table read once
/// into `formats`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn structure_lit_streams(
    lit: &LitObjects, model: u32, draw: &mut PlannedDraw, read: &dyn scene_extract::GuestRead,
    formats: &mut Option<Option<StreamFormats>>, bytes: &dyn Fn(u32, usize) -> Option<Vec<u8>>, placement: u16, section: u16,
) -> Result<(), String> {
    let streams = scene_extract::layout::structure_lit::streams(read, placement, section)?;
    let formats = formats.get_or_insert_with(|| StreamFormats::read(read)).as_ref().ok_or("the stream format table does not read")?;
    lit.fill_structure_lit(model, draw, streams, formats, bytes)
}

/// Whether the guest holds what the auxiliary state toggle leaves off
/// (`0x00012d50` with BL 0, `aux.rest_*`): the cached byte 0. The program
/// clip range is the pass's own: the host holds the viewport's range as
/// `aux.rest_clip` and changes it only for a part that toggles the state
/// (`object_program_gpu::with_aux_depth`), so no device word is read. The
/// rows go to `c[0..3]` through the push buffer alone, which nothing
/// reads: no device draws after the toggle, so they hold nothing a skip
/// could leave otherwise.
pub(crate) fn aux_depth_at_rest(mem: &dyn GuestMemory) -> bool {
    mem.u8(scene_extract::layout::aux_depth::CACHED) == Ok(0)
}

/// The stipple switch, `D3DRS_STIPPLEENABLE` (a deferred state, which D3D
/// pushes as `SET_STIPPLE_CONTROL` from the shadow).
fn stipple_switch(mem: &dyn GuestMemory) -> Option<u32> {
    STATE_TABLE.canonical_to_guest(STIPPLE_ENABLE).and_then(|slot| device_state::render_state(mem, slot))
}

/// The polygon stipple as an object's draw would take it: `Ok(None)` off
/// (a record's pattern masks nothing), `Ok(Some(rows))` on with the
/// device's pattern; `Err` when its switch or pattern does not read.
pub(crate) fn device_stipple(mem: &dyn GuestMemory) -> Result<Option<[u32; 32]>, ()> {
    match stipple_switch(mem) {
        Some(0) => Ok(None),
        None => Err(()),
        Some(_) => device_state::stipple_pattern(mem).map(Some).ok_or(()),
    }
}

/// The rows record `record`'s draw masks with under `device`
/// ([`device_stipple`]), from the state a record's epilogue leaves
/// ([`stipple_at_rest`], which a faded record's caller checks): a faded
/// record's prologue pattern
/// (`engine::render_loop::opaque_material::faded_rows`), any other's the
/// device's; `Ok(None)` with the stipple off or every row set (it masks
/// nothing). `Err` when the device's stipple or the fade's pattern cannot
/// be known exactly.
pub(crate) fn record_stipple(
    mem: &dyn GuestMemory, device: Result<Option<[u32; 32]>, ()>, record: u16, faded: bool,
) -> Result<Option<[u32; 32]>, ()> {
    use engine::render_loop::opaque_material::{faded_rows, record_fade};
    // The guest's MXCSR: nearest, every exception masked.
    const MXCSR: u32 = 0x1f80;
    let Some(rest) = device? else { return Ok(None) };
    let rows = if faded {
        faded_rows(mem, record_fade(mem, record).ok_or(())?, &rest, MXCSR).ok_or(())?
    } else {
        rest
    };
    Ok((rows != [u32::MAX; 32]).then_some(rows))
}

/// [`record_stipple`] under the stipple now.
pub(crate) fn draw_stipple(mem: &dyn GuestMemory, record: u16, faded: bool) -> Result<Option<[u32; 32]>, ()> {
    record_stipple(mem, device_stipple(mem), record, faded)
}

/// Whether the device and the engine hold what a faded record's epilogue
/// (`0x0004d720`) leaves when its prologue (`0x0004d640`) started from
/// them: the engine's cached fade (`0x004b8494`) is its one
/// (`0x0045dbc0`), bit for bit, and the device's stipple pattern is the
/// table entry for one (`engine::render_loop::opaque_material::rest_stipple_table`).
/// From there the prologue sets the item's pattern and the epilogue
/// puts both back, so skipping the record's draws leaves what drawing
/// them would, however many there are.
pub(crate) fn stipple_at_rest(mem: &dyn GuestMemory) -> bool {
    use engine::render_loop::opaque_material::{CACHED_FADE, rest_stipple_table};
    // The guest's MXCSR: nearest, every exception masked.
    const MXCSR: u32 = 0x1f80;
    let one = mem.u32(engine::light_constants::constant::ONE);
    if one.is_err() || mem.u32(CACHED_FADE).ok() != one.ok() {
        return false;
    }
    let Some(table) = rest_stipple_table(mem, MXCSR) else {
        return false;
    };
    let Some(pattern) = device_state::stipple_pattern(mem) else {
        return false;
    };
    (0..32u32).all(|row| mem.u32(table + 4 * row).ok() == Some(pattern[row as usize]))
}

/// Whether the device and the engine already hold everything a flagged
/// shader's prologue uploads from the active structure's parameter block
/// (`0x0003c650`, `0x0003d000`; `frame_scene::StructureParameters`): the
/// bump matrices of stages 1 to 3 (texture-stage states 22 to 25),
/// `c[21..25]`, the fog colour and the thirteen engine words at
/// `0x004c1b9c`, each bit for bit. From there the upload rewrites the same
/// words, so skipping the draws that would run it leaves what drawing them
/// would, however many there are; anything the host computed otherwise
/// than the guest declines.
pub(crate) fn structure_at_rest(mem: &dyn GuestMemory, p: &frame_scene::StructureParameters) -> bool {
    structure_at_rest_with(mem, p, device_state::fog_words(mem)[6])
}

/// [`structure_at_rest`] with the fog colour `fog_colour` (a run's, as the
/// restore leaves it).
pub(crate) fn structure_at_rest_with(
    mem: &dyn GuestMemory, p: &frame_scene::StructureParameters, fog_colour: Option<u32>,
) -> bool {
    use engine::render_loop::structure_parameters::SCRATCH;
    const BUMPENVMAT00: u32 = 22;
    let stages = (1..4u32).all(|stage| {
        (0..4u32).all(|n| {
            device_state::texture_state(mem, stage, BUMPENVMAT00 + n) == Some(p.bump_env[stage as usize - 1][n as usize])
        })
    });
    let first = frame_scene::StructureParameters::FIRST_CONSTANT;
    let constants = (0..5).all(|n| device_state::constant(mem, first + n).map(|c| c.map(f32::to_bits)) == Some(p.constants[n]));
    let fog = fog_colour == Some(p.fog_colour);
    let scratch = (0..13u32).all(|n| mem.u32(SCRATCH + 4 * n).ok() == Some(p.scratch[n as usize]));
    stages && constants && fog && scratch
}

/// Stencil mode 1, which layer 3's stencil switches leave.
fn scene_stencil() -> gfx::state::StencilState {
    native_render::object_state::structure_stencil(0)
}

fn stable_cached_restore(
    mem: &dyn GuestMemory, implementation: u32, read: impl Fn(u32) -> Option<u32>,
) -> Option<bool> {
    let descriptor = mem.u32(CACHED_PASS_DESCRIPTOR).ok()?;
    if implementation == 0 || descriptor == 0 {
        return Some(true);
    }
    let range = u32::from(mem.u16(implementation.checked_add(IMPLEMENTATION_RESTORE)?).ok()?);
    let table = mem.u32(descriptor.checked_add(DESCRIPTOR_STATES)?).ok()?;
    let start = range & 0x1ff;
    for index in start..start + (range >> 9) {
        let at = table.checked_add(STATE_SIZE * index)?;
        let state = u32::from(mem.u8(at).ok()?);
        if read(state) != Some(mem.u32(at.checked_add(1)?).ok()?) {
            return Some(false);
        }
    }
    Some(true)
}

fn stable_render_states(
    states: &[tags::shader::RenderStateValue], read: impl Fn(u32) -> Option<u32>,
) -> bool {
    states.iter().all(|s| read(u32::from(s.state)) == Some(s.value))
}

/// Items the plan gave back to the guest, and the first of each reason
/// (logged once).
static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static REASONS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn count_refusal(why: &str) {
    REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut seen = REASONS.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_with(HashSet::new);
    if seen.len() < 64 && seen.insert(why.to_owned()) {
        logging::error!(target: "gap", "native objects: an item is left to the guest: {why} (each reason logged once); the guest's draw, not the native one, shows it");
    }
}

static PALETTE_CHANGED: AtomicBool = AtomicBool::new(false);

fn model_palettes_hold(mem: &dyn GuestMemory, models: &Models) -> bool {
    let hold = palettes_hold(&models.palettes, &|s| stage_palette(mem, s));
    if !hold && !PALETTE_CHANGED.swap(true, Ordering::Relaxed) {
        logging::info!(target: "native_objects", "the stage palette changed since a base map was expanded");
    }
    hold
}

/// Guest memory, read only.
struct Ro<'a>(&'a dyn GuestMemory);

impl scene_extract::GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// Installs the host (beside the world's).
pub fn install() {
    let switches = hooks::Switches::from_env().unwrap_or_default();
    palette::clear();
    *LAYER_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if !render_bridge::native_objects::on(&switches) {
        return;
    }
    let gpu = crate::native_world_glue::upload_device();
    let state = Arc::new(Mutex::new(None));
    *LAYER_SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&state));
    let glue = Arc::new(Glue {
        gpu,
        state,
        refreshing: Arc::default(),
    });
    render_bridge::native_objects::set_host(Arc::clone(&glue) as Arc<dyn Host>);
    render_bridge::map_load::register(glue);
}

/// The map's object and sky models are part of the map load
/// (`render_bridge::map_load`): the load starts at the poll ([`Glue::load`])
/// and is in once the worker publishes; the frame clock's tick at the load's
/// end makes it resident for the first game frame.
impl render_bridge::map_load::Set for Glue {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn poll(&self, mem: &dyn GuestMemory) -> render_bridge::map_load::Poll {
        use render_bridge::map_load::Poll;
        let _ = self.load(mem);
        let (published, ended, covered, name) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            // No load of this map: its name does not read.
            let Some(s) = state
                .as_ref()
                .filter(|s| s.generation == native_map_work::generation())
            else {
                return Poll::Idle;
            };
            (
                s.published.is_some(),
                Arc::strong_count(&s.job) == 1,
                s.covered.clone(),
                s.name.clone(),
            )
        };
        let poll = load_poll(
            published,
            ended,
            native_map_work::Stage::Objects.standing_down(),
            &name,
        );
        // The first frame waits for the models of the objects it draws, not
        // for the whole tag index: the objects are read after the state's
        // lock is released (the sim's pool has its own).
        let live = if covered.is_some() && matches!(poll, Poll::Resident) {
            scene_extract::layout::objects::live_definitions(&SimRo(mem))
        } else {
            Vec::new()
        };
        match poll {
            Poll::Resident if !covers(covered.as_ref(), live) => Poll::Loading,
            poll => poll,
        }
    }
}

/// Where the objects' load is: published, or ended with nothing for a map
/// with no object or sky models (the stage stands down), or running. A
/// loader that ended without either never publishes, so it stops by name.
fn load_poll(
    published: bool,
    ended: bool,
    standing_down: bool,
    map: &str,
) -> render_bridge::map_load::Poll {
    use render_bridge::map_load::Poll;
    match (published, ended) {
        (true, _) => Poll::Resident,
        (false, true) if standing_down => Poll::Idle,
        (false, true) => {
            panic!("map load: object loader for {map} finished without resident models")
        }
        (false, false) => Poll::Loading,
    }
}

/// The objects host's map state, which the world layers' object items
/// draw from (`native_layers_glue`): set at install.
static LAYER_SOURCE: Mutex<Option<Arc<Mutex<Option<MapState>>>>> = Mutex::new(None);

/// The current map's resident models:
/// `None` until the load has published them, or while the stage palettes
/// they were expanded through do not hold.
fn layer_source_models(mem: &dyn GuestMemory) -> Option<Arc<Models>> {
    let source = LAYER_SOURCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()?;
    let generation = native_map_work::generation();
    let mut field = [0; 32];
    let name = crate::health::read_map_name(mem, &mut field).ok()?;
    let models = {
        let state = source.lock().unwrap_or_else(|e| e.into_inner());
        let s = state.as_ref().filter(|s| s.generation == generation && s.name == name)?;
        s.resident(timeline::frames())?
    };
    if !model_palettes_hold(mem, &models) {
        return None;
    }
    Some(models)
}

/// Installs the engine's wave and shape tables from the running image
/// (`tags::effects::function::Tables::ENGINE_SLAB`) before a map's
/// materials compile, so a material animation on a wave the tables alone
/// give (3, 5, 7..=11; the hologram's scan noise is wave 9) samples as the
/// game's `0x0017c900` does. Once per process: the tables are static data.
pub(crate) fn install_function_tables(mem: &dyn GuestMemory) {
    use tags::effects::function::Tables;
    if Tables::engine_installed() {
        return;
    }
    let slab = Tables::ENGINE_SLAB;
    match mem.bytes(slab.start, slab.len()) {
        Ok(bytes) => {
            if let Err(e) = Tables::install_engine_slab(&bytes) {
                logging::warn!(target: "native_objects", "the engine's function tables did not install ({e})");
            }
        }
        Err(e) => logging::warn!(target: "native_objects", "the engine's function tables do not read ({e:?})"),
    }
}

/// The render states an object's draw inherits at a layer call
/// ([`EntryStates`]), and whether the draws are W-buffered.
pub(crate) fn entry_states(mem: &dyn GuestMemory) -> (native_render::object_program_gpu::ObjectLayerEntry, bool) {
    entry_states_with(mem, &|slot| device_state::render_state(mem, slot))
}

/// [`entry_states`] with the render states from `states`, by guest slot:
/// the state as a restore list leaves it
/// (`native_render::sorted_entries::after_restore`), for a draw in a
/// layer's sorted entries.
pub(crate) fn entry_states_with(
    mem: &dyn GuestMemory, states: &dyn Fn(u32) -> Option<u32>,
) -> (native_render::object_program_gpu::ObjectLayerEntry, bool) {
    use native_render::object_program_gpu::{MaterialConstant18, ObjectLayerEntry};
    use engine::render_loop::layer::SETUP_CONTEXT;
    let entry = LayerEntry::read_with(states);
    let bank = bank_row18(mem);
    let dirty = mem.u32(SETUP_CONTEXT + 0x1734).ok().map(|mask| mask & 1 != 0);
    // `c[18]` has no shadow: `0x00018e80` uploads it from the bank
    // through `SetVertexShaderConstant1Fast` (`0x003f7230`), which keeps
    // none, and clears the bank's dirty bit. With no device the bank is
    // the register: clean, it is what was uploaded; dirty, the guest
    // uploads it before the next draw.
    let Some(row) = bank else {
        unimplemented!("objects: the material bank's c[18] row at the setup context does not read");
    };
    let c18 = MaterialConstant18::new(row.map(f32::from_bits), bank, dirty).with_row20(bank_row20(mem)).with_structure_rows(device_structure_rows(mem));
    (ObjectLayerEntry { states: entry.states, c18 }, entry.w_buffered)
}

/// Register 0 of the material bank (`SETUP_CONTEXT + 0x1630`), hardware
/// `c[18]`: `0x00018e80` uploads it before a draw that reads it, so it is
/// what the draw sees. `None` when it does not read.
pub(crate) fn bank_row18(mem: &dyn GuestMemory) -> Option<[u32; 4]> {
    use engine::render_loop::layer::SETUP_CONTEXT;
    let mut row = [0; 4];
    for (lane, word) in row.iter_mut().enumerate() {
        *word = mem.u32(SETUP_CONTEXT + 0x1630 + lane as u32 * 4).ok()?;
    }
    Some(row)
}

/// The device's `c[21..25]` (the shadow `SetVertexShaderConstant1` keeps),
/// which a draw that uploads no structure block reads as they stand.
/// `None` when it does not read.
pub(crate) fn device_structure_rows(mem: &dyn GuestMemory) -> Option<[[u32; 4]; 5]> {
    let first = frame_scene::StructureParameters::FIRST_CONSTANT;
    let mut rows = [[0; 4]; 5];
    for (n, row) in rows.iter_mut().enumerate() {
        *row = device_state::constant(mem, first + n)?.map(f32::to_bits);
    }
    Some(rows)
}

/// Register 2 of the material bank (`SETUP_CONTEXT + 0x1650`), hardware
/// `c[20]`: a program that reads it without its material declaring it
/// sees this row. `None` when it does not read.
pub(crate) fn bank_row20(mem: &dyn GuestMemory) -> Option<[u32; 4]> {
    use engine::render_loop::layer::SETUP_CONTEXT;
    let mut row = [0; 4];
    for (lane, word) in row.iter_mut().enumerate() {
        *word = mem.u32(SETUP_CONTEXT + 0x1630 + 0x20 + lane as u32 * 4).ok()?;
    }
    Some(row)
}

/// `D3DZB_USEW`: the `ZENABLE` a layer's first shader begin sets before any
/// of the layer's items draws (`0x0001bbf0`, at `0x0001bc11`: `push 2`,
/// `SetRenderState_ZEnable`).
pub(crate) const LAYER_BEGIN_ZENABLE: u32 = 2;

/// Whether a held `ZENABLE` (`None`: it does not read) is another than
/// the one the layer's draws run with ([`LAYER_BEGIN_ZENABLE`]).
#[cfg(test)]
pub(crate) fn needs_layer_begin_zenable(held: Option<u32>) -> bool {
    held != Some(LAYER_BEGIN_ZENABLE)
}

/// The specular bit, which a draw on the implicit final combiner takes
/// ([`object_fog`]).
pub(crate) fn device_specular(mem: &dyn GuestMemory) -> Option<u32> {
    specular_with(&|slot| device_state::render_state(mem, slot))
}

/// [`device_specular`] from `states`, by guest slot.
pub(crate) fn specular_with(states: &dyn Fn(u32) -> Option<u32>) -> Option<u32> {
    STATE_TABLE.canonical_to_guest(SPECULAR_ENABLE).and_then(states)
}

/// The stencil a draw would take from `states`, by guest slot, decoded
/// as the guest's render-state array holds it: the state as a restore
/// list leaves it (`native_render::sorted_entries::after_restore`).
/// `None` when a slot does not read or holds a value outside its enum.
pub(crate) fn stencil_with(states: &dyn Fn(u32) -> Option<u32>) -> Option<gfx::state::StencilState> {
    use gfx::state::RenderStateType as R;
    let mut rs = gfx::state::RenderState::default();
    for t in [
        R::StencilEnable, R::StencilFunc, R::StencilRef, R::StencilMask, R::StencilWriteMask,
        R::StencilFail, R::StencilZFail, R::StencilPass,
    ] {
        let guest = STATE_TABLE.canonical_to_guest(t.index())?;
        rs.set_raw(t, states(guest)?).ok()?;
    }
    Some(rs.stencil)
}

/// [`device_stipple`] once `restore` is written: its stipple switch, which
/// its setter pushes, stands for the held control.
#[cfg(test)]
pub(crate) fn device_stipple_after(mem: &dyn GuestMemory, restore: &[(u32, u32)]) -> Result<Option<[u32; 32]>, ()> {
    let slot = STATE_TABLE.canonical_to_guest(STIPPLE_ENABLE);
    match restore.iter().rev().find(|&&(s, _)| Some(s) == slot).map(|&(_, v)| v) {
        None => device_stipple(mem),
        Some(0) => Ok(None),
        Some(_) => device_state::stipple_pattern(mem).map(Some).ok_or(()),
    }
}

/// Whether the scene is in stencil mode 1 with the stencil `stencil` (a run's, as
/// the restore leaves it: [`stencil_with`]).
pub(crate) fn in_stencil_mode_1_with(mem: &dyn GuestMemory, stencil: Option<gfx::state::StencilState>) -> bool {
    mem.u16(SCENE_STENCIL_MODE) == Ok(1) && stencil == Some(scene_stencil())
}

/// Puts the fog of `draw`'s pass in, as layer 3's walk does: the
/// implementation's own fog states over the inherited ones (`fog_words`), and
/// the specular bit for the implicit final combiner.
pub(crate) fn layer_draw_fog(
    lit: &LitObjects, model: u32, draw: &mut PlannedDraw, fog_words: &[Option<u32>; 7], specular: Option<u32>,
) -> Option<()> {
    let pass = lit.planned_pass(model, draw)?;
    let fog = native_render::fog_gpu::FogWords::from_states(&pass.implementation.render_states).resolve(fog_words)?;
    set_fog(draw, fog, specular)
}

/// Empties the object pass memo when the load ends, however it ends.
struct MemoGuard;

impl Drop for MemoGuard {
    fn drop(&mut self) {
        native_render::object_program::clear_pass_memo();
    }
}

/// Visit every object definition in the mounted tag index, including
/// definitions whose first instance will spawn after activation.
fn load_objects(
    name: &str,
    opening_name: &str,
    generation: u64,
    job: &Arc<()>,
    state: &Mutex<Option<MapState>>,
    palette: &palette::Palette,
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
    live_cubes: bool,
    (device, queue): (wgpu::Device, wgpu::Queue),
) {
    // An opening worker holds the same object lane while building. Take its
    // result before entering that lane, never while holding the map lock.
    let prepared = take_opening(opening_name);
    let lane_wait = timeline::setup::Stage::ObjectLaneWait.worker();
    let Some(_load) = native_map::begin_load(timeline::setup::Stage::Objects, || {
        generation == native_map_work::generation()
    }) else {
        return;
    };
    drop(lane_wait);
    let _timer = timeline::setup::Stage::Objects.worker();
    let _scope = mem_watch::scope("native.objects.load");
    // The load's compiled passes are shared by its models and dropped with
    // it (`object_program::PassMemo`).
    native_render::object_program::clear_pass_memo();
    let _memo = MemoGuard;
    let retire = match native_map::retire_queue() {
        Ok(queue) => queue,
        Err(error) => {
            logging::warn!(target: "native_objects", "{name}: could not start resource retirement ({error})");
            return;
        }
    };
    let mut opened = match open(name, palettes, formats, live_cubes) {
        Ok(o) => o,
        Err(e) => {
            logging::warn!(target: "native_objects", "{name}: map not opened ({e})");
            return;
        }
    };
    // The model readers and this loader decode each bitmap once between
    // them (`native_render::stage_images::SharedDecodes`).
    let decodes = Arc::new(native_render::stage_images::SharedDecodes::default());
    opened.decoder.share(Arc::clone(&decodes));
    // The scenario's palettes load first, including entries without
    // placements; the rest of the tag index follows.
    let (definitions, palette_len) = definition_order(name, &opened, Some(palette));
    let owns = |s: &MapState| s.owns(job, native_map_work::generation());
    // In one order for the reader and the loader ([`LoadAhead`]).
    let sky_models: Vec<TagId> = sky::model_ids(&opened).into_iter().collect();
    let unfogged_skies = sky::unfogged_model_ids(&opened);
    // This map's skies are the 3D sky's survey and paint, and the last
    // map's are dropped with their pictures: a map with no sky model has
    // none, whatever the last had.
    if state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(owns) {
        native_render::sky_paint::begin_map(generation);
    }
    if definitions.is_empty() && sky_models.is_empty() {
        let current = state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(owns);
        if current {
            native_map_work::map_stage_empty(generation, name, native_map_work::Stage::Objects);
        }
        return;
    }
    let blockout_modes: HashMap<_, _> = opened.map.tags().iter()
        .filter(|tag| tag.group == map::FourCC(*b"mode"))
        .filter_map(|tag| {
            let path = tag.name.as_ref().filter(|path| path.starts_with(r"forge\blockout\"))?;
            Some((path.clone(), tag.id))
        })
        .collect();
    let mut index = HashMap::new();
    let mut dev_models = HashMap::new();
    let prepared = prepared.filter(|p| p.matches(&opened, &definitions));
    if prepared.is_some() {
        timeline::launch::mark("Studio object set reused");
    }
    let (mut loaded, mut ready, used) = match prepared {
        Some(p) => (p.loaded, p.results.into_iter(), p.used),
        None => (Loaded::default(), Vec::new().into_iter(), StagePalettes::default()),
    };
    let mut refused = 0;
    let mut marker_variants = HashMap::new();
    // What the two publications share besides the draw set ([`phase_models`]).
    let mut shared = PhaseShared {
        skies: Arc::default(),
        unfogged_skies,
        tinted: Arc::default(),
        live_cubes: opened.live_cubes,
    };
    // The render models whose assets the palette has been told are drawable.
    let mut finished = HashSet::new();
    // The models are read ahead on a reader thread while this one
    // uploads, and their program sources parsed on the prewarm's workers
    // meanwhile (docs/engine/native-render/objects/native-objects.md,
    // "Shared program resources"). Uploads keep the reader's order: the
    // scenario's palettes, the skies, then the rest of the tag index. The
    // definitions a Studio preparation built (`ready`) are not read again:
    // the reader starts after them.
    let skipped = ready.len();
    let ahead_palette = palette_len.saturating_sub(skipped);
    let mut ahead = LoadAhead::start(
        name, &opened, &definitions[skipped..], ahead_palette, &sky_models, Some(generation), (&device, &queue),
    );
    for (phase, range) in [0..palette_len, palette_len..definitions.len()].into_iter().enumerate() {
        for n in range {
            let definition = definitions[n];
            if !state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(owns) {
                return;
            }
            let made = ready.next().unwrap_or_else(|| {
                let item = LoadAhead::definition_item(n - skipped, ahead_palette, sky_models.len());
                let resolved = ahead.wait_for(item).unwrap_or_else(|| resolve_definition(&opened, definition));
                load_definition(&mut opened, &mut loaded, (&device, &queue), definition, resolved, &mut |mode| ahead.take(mode))
            });
            let result = made.and_then(|made| {
                let Some((mode, regions)) = made else { return Ok(None) };
                marker_variants.insert(definition.0, regions);
                let coverage = loaded.coverage.read().unwrap_or_else(|e| e.into_inner());
                let cover = coverage.get(&mode).ok_or("the render model did not load")?;
                Ok(Some((mode, Arc::clone(&cover.assets), cover.all_parts)))
            });
            match result {
                Ok(None) => {
                    palette.resolve(definition, palette::Definition::NoModel);
                }
                Ok(Some((mode, gpu, all_parts))) => {
                    palette.resolve(definition, palette::Definition::Model { gpu, all_parts });
                    index.insert(definition.0 as u16, mode.0);
                    let twin = opened.map.tag(definition).ok()
                        .and_then(|tag| tag.name.as_deref())
                        .and_then(crate::forge_view::dev_model_path)
                        .and_then(|path| blockout_modes.get(&path).copied())
                        .filter(|twin| *twin != mode);
                    if let Some(twin) = twin
                        && preload_into(&mut opened, &mut loaded, (&device, &queue), twin, || ahead.take(twin)).is_ok()
                    {
                        dev_models.insert(definition.0 as u16, twin.0);
                    }
                }
                Err(why) => {
                    palette.resolve(definition, palette::Definition::Failed);
                    refused += 1;
                    // Each failure is named, once per load: the count below
                    // alone does not say which objects will not draw.
                    logging::warn!(target: "native_objects", "{name}: definition {:#010x} failed to preload ({why})", definition.0);
                }
            }
        }
        if phase != 0 {
            continue;
        }
        // The sky models follow the palette in the reader's order.
        let donors = sky::donor_models(&opened);
        shared.skies = Arc::new(sky_models.iter().copied().enumerate().map(|(n, mode)| {
            let _ = ahead.wait_for(LoadAhead::sky_item(n, ahead_palette));
            let read = ahead.take(mode);
            let sky = {
                let mut lit = loaded.lit.lock().unwrap_or_else(|e| e.into_inner());
                let mut h3 = loaded.h3.lock().unwrap_or_else(|e| e.into_inner());
                sky::load(&mut opened, mode, read, &device, &queue, &mut lit, &mut h3, Some(generation))
            };
            // The sky's whole paint is put in force at once, only while this
            // map load still owns it: a sky that failed, or a load that was
            // replaced meanwhile, leaves none of its parts in force. A sky the
            // preset reads its art from (a donor) is marked with it: its parts
            // are the survey's and the bodies' art after the camera's own.
            match &sky {
                Ok(_) => {
                    native_render::sky_paint::commit_model_in(generation, mode.0, donors.contains(&mode));
                }
                Err(_) => native_render::sky_paint::abort_model_in(generation, mode.0),
            }
            (mode, sky)
        }).collect());
        // The first publication: the scenario's palettes and the skies, which
        // the map load's first frame draws ([`covers`]). The rest of the tag
        // index uploads into the same draw set after it.
        flush(&loaded, &queue);
        // The palettes so far: this loader's decodes and a Studio
        // preparation's.
        let mut first = opened.decoder.used().clone();
        merge_used_palettes(&mut first, used.clone());
        let models = phase_models(
            &loaded, (&index, &dev_models, &marker_variants), &shared, Vec::new(), first, retire.clone(),
        );
        let covered = definitions[..palette_len].iter().map(|d| u32::from(d.0 as u16)).collect();
        if !publish(state, job, generation, palette, models, Some(covered), &mut finished) {
            return;
        }
    }
    // Every source read ahead has been asked for; what a refused model
    // left queued is not needed. The reader's decodes add their palettes.
    let mut palettes = opened.decoder.used().clone();
    merge_used_palettes(&mut palettes, used);
    if let Some(used) = ahead.finish() {
        merge_used_palettes(&mut palettes, used);
    }
    drop(ahead);
    // The far models the 3D sky preset names, read now the sky's parts have
    // been offered (`sky_far::wanted`), their pipelines built with them.
    let far = far::load_wanted(name, &palettes, &opened.formats, &device, &queue, &native_map::open, SEAMS);
    // Every model's textures are uploaded: no decoded copy stays. Released
    // once here, not per definition, so a bitmap several models share is
    // decoded once.
    opened.release_decoded();
    decodes.clear();
    let indexed = index.len();
    flush(&loaded, &queue);
    // The second publication: every definition, which the first's models
    // already show. It keeps the first's frame, so nothing leaves residency.
    let models = phase_models(&loaded, (&index, &dev_models, &marker_variants), &shared, far, palettes, retire);
    if !publish(state, job, generation, palette, models, None, &mut finished) {
        return;
    }
    // WARN only when a definition failed (each failure is named above).
    if refused != 0 {
        logging::warn!(target: "native_objects", "{name}: {indexed} definitions indexed, {refused} failed to preload");
    } else {
        logging::debug!(target: "native_objects", "{name}: {indexed} definitions indexed, {refused} failed to preload");
    }
}

/// Build in exactly the order the activated level will consume: the
/// scenario's palettes (their count is the second value), then the rest of
/// the tag index. Nothing from the speculative pass is registered with the
/// scene or the palette.
fn definition_order(name: &str, opened: &Opened, palette: Option<&palette::Palette>) -> (Vec<TagId>, usize) {
    let manifest = (|| -> Result<Vec<TagId>, load::Error> {
        let root = opened.map.scenario().and_then(|tag| tag.location).ok_or("scenario has no local root")?;
        let bytes = opened.ctx.meta.slice(root.address, u64::from(root.size))?;
        Ok(palette::manifest(&opened.ctx.meta, bytes, |id| opened.map.tag(id).ok().map(|tag| tag.group))?)
    })();
    let mut definitions = match manifest {
        Ok(ids) => {
            if let Some(palette) = palette {
                palette.start(&ids);
            }
            ids
        }
        Err(why) => {
            logging::info!(target: "native_objects", "{name}: scenario palette unavailable ({why})");
            Vec::new()
        }
    };
    let palette_len = definitions.len();
    let prioritized: HashSet<_> = definitions.iter().copied().collect();
    definitions.extend(opened.map.tags().iter()
        .filter(|tag| tags::object::is_object_group(tag.group) && !prioritized.contains(&tag.id))
        .map(|tag| tag.id));
    (definitions, palette_len)
}

type BuiltDefinition = Result<Option<(TagId, Vec<tags::object::RegionChoice>)>, String>;

struct PreparedObjects {
    checksum: u32,
    ctx: tags::object::Context,
    formats: Option<StreamFormats>,
    live_cubes: bool,
    /// The palettes bound at stages 0..2 when the preparation started.
    scene: [Option<Vec<u32>>; 3],
    used: StagePalettes,
    definitions: Vec<TagId>,
    results: Vec<BuiltDefinition>,
    loaded: Loaded,
}

impl PreparedObjects {
    fn matches(&self, opened: &Opened, definitions: &[TagId]) -> bool {
        let header = opened.map.header();
        self.checksum == header.checksum
            && self.formats == opened.formats
            && self.live_cubes == opened.live_cubes
            && self.definitions == definitions
            && self.ctx.meta.base == opened.ctx.meta.base
            && self.ctx.meta.bytes == opened.ctx.meta.bytes
            // A stage the preparation had no palette for refused its
            // palettized bitmaps, which `used` does not record.
            && self.scene[..] == opened.decoder.palettes()[..3]
            && palettes_hold(&self.used, &|stage| opened.decoder.palettes()[stage].clone())
    }
}

struct Opening {
    name: String,
    receive: mpsc::Receiver<PreparedObjects>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Opening {
    fn finish(self, name: &str) -> Option<PreparedObjects> {
        if !self.name.eq_ignore_ascii_case(name) {
            return None;
        }
        self.receive.recv().ok()
    }
}

static OPENING: Mutex<Option<Opening>> = Mutex::new(None);

fn take_opening(name: &str) -> Option<PreparedObjects> {
    let opening = OPENING.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    opening.finish(name)
}

/// The Studio preview is immutable between publication and activation.
/// Start the expensive geometry, material and GPU work when the VFS mounts.
/// The normal map worker still owns sky, palette, caster and frame publication.
pub fn prepare_editor_objects(name: &str, mem: &dyn GuestMemory) {
    if LAYER_SOURCE.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
        return;
    }
    install_function_tables(mem);
    let Some(formats) = StreamFormats::read(&Ro(mem)) else { return };
    let palettes = scene_load_palettes(mem);
    let live_cubes = crate::live_cubes::claimed(mem).is_some();
    let (device, queue) = crate::native_world_glue::upload_device();
    let scene: [Option<Vec<u32>>; 3] = std::array::from_fn(|s| palettes[s].clone());
    let (send, receive) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    *OPENING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Opening {
        name: name.to_owned(), receive, cancel: Arc::clone(&cancel),
    });
    let name = name.to_owned();
    let _ = background::spawn_load("Studio object preparation", move || {
        let active = || !cancel.load(Ordering::Acquire);
        let Some(_lane) = native_map::begin_load(timeline::setup::Stage::Objects, active) else { return };
        let _scope = mem_watch::scope("native.objects.load");
        let Ok(mut opened) = open(&name, palettes, Some(formats), live_cubes) else { return };
        native_render::object_program::clear_pass_memo();
        let _memo = MemoGuard;
        let (definitions, palette_len) = definition_order(&name, &opened, None);
        let mut loaded = Loaded::default();
        let mut ahead = LoadAhead::start(&name, &opened, &definitions, palette_len, &[], None, (&device, &queue));
        let mut results = Vec::with_capacity(definitions.len());
        for (n, &definition) in definitions.iter().enumerate() {
            if !active() {
                return;
            }
            let item = LoadAhead::definition_item(n, palette_len, 0);
            let resolved = ahead.wait_for(item).unwrap_or_else(|| resolve_definition(&opened, definition));
            let result = load_definition(&mut opened, &mut loaded, (&device, &queue), definition, resolved, &mut |mode| ahead.take(mode));
            // Let the activated loader retry with the final scene inputs.
            if result.is_err() {
                return;
            }
            results.push(result);
        }
        let mut used = opened.decoder.used().clone();
        if let Some(read) = ahead.finish() {
            merge_used_palettes(&mut used, read);
        }
        let _ = send.send(PreparedObjects {
            checksum: opened.map.header().checksum, ctx: opened.ctx, formats: opened.formats,
            live_cubes, scene, used, definitions, results, loaded,
        });
    });
}

/// What the load's two publications share besides the draw set and the
/// coverage ([`Loaded`]).
struct PhaseShared {
    skies: Arc<HashMap<TagId, Result<Vec<sky::Section>, String>>>,
    unfogged_skies: HashSet<TagId>,
    tinted: Arc<Mutex<Tinted>>,
    live_cubes: bool,
}

/// The models of one publication: the load's shared sets with the tables
/// and sun casters as they stand. The second's tables hold the first's.
fn phase_models(
    loaded: &Loaded,
    (index, dev_models, marker_variants): (
        &HashMap<u16, u32>,
        &HashMap<u16, u32>,
        &HashMap<u32, Vec<tags::object::RegionChoice>>,
    ),
    shared: &PhaseShared,
    far: Vec<far::FarModel>,
    palettes: StagePalettes,
    retire: native_map::RetireQueue,
) -> Arc<Models> {
    Arc::new(Models {
        marker_variants: marker_variants.clone(),
        skies: Arc::clone(&shared.skies),
        unfogged_skies: shared.unfogged_skies.clone(),
        far,
        retire: Some(retired_to(retire)),
        seams: SEAMS,
        lit: Arc::clone(&loaded.lit),
        h1: Arc::clone(&loaded.h1),
        h3: Arc::clone(&loaded.h3),
        coverage: Arc::clone(&loaded.coverage),
        index: index.clone(),
        dev_models: dev_models.clone(),
        palettes,
        sun_models: Some(Arc::new(loaded.casters.snapshot())),
        tinted: Arc::clone(&shared.tinted),
        live_cubes: shared.live_cubes,
    })
}

/// Flushes the queued texture writes before the models are offered for
/// draws.
fn flush(loaded: &Loaded, queue: &wgpu::Queue) {
    if loaded.lit.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        queue.submit([]);
    }
}

/// Offers `models` for draws, while map load `job` of `generation` still
/// owns the state; `false` when it does not (a replaced load publishes
/// nothing). `covered` is what the map load's gate takes the models to have
/// resolved ([`MapState::covered`]). The second publication keeps the
/// first's frame, so the models stay resident across it. The palette counts
/// a model resident once the walk can draw it: each render model's assets
/// are finished once, by the first publication that holds it.
fn publish(
    state: &Mutex<Option<MapState>>,
    job: &Arc<()>,
    generation: u64,
    palette: &palette::Palette,
    models: Arc<Models>,
    covered: Option<HashSet<u32>>,
    finished: &mut HashSet<TagId>,
) -> bool {
    {
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = state.as_mut().filter(|s| s.owns(job, native_map_work::generation())) else {
            return false;
        };
        native_render::sun_casters::set_models(generation, models.sun_models.as_ref());
        let at = s.published.as_ref().map_or_else(timeline::frames, |(frame, _)| *frame);
        s.published = Some((at, Arc::clone(&models)));
        s.covered = covered;
    }
    for (&mode, cover) in models.coverage.read().unwrap_or_else(|e| e.into_inner()).iter() {
        if finished.insert(mode) {
            cover.assets.finish(true);
        }
    }
    palette.refresh();
    true
}

/// The map `name` as mounted, open for model loads.
fn open(name: &str, palettes: StagePalettes, formats: Option<StreamFormats>, live_cubes: bool) -> Result<Opened, load::Error> {
    let (map, files) = native_map::open(name)?;
    if map.header().cache_type == map::CacheType::MainMenu {
        // Resolved while the menus run, so the first multiplayer load
        // reads it without waiting (`hologram_material::Source::read`).
        native_map::ask(hologram_material::MAP);
    }
    opened(map, files, palettes, formats, live_cubes, SEAMS)
}

/// How many definitions the object load's reader may run ahead of the
/// upload ([`LoadAhead`]): enough queued sources to keep the prewarm's
/// workers busy while the upload waits on the oldest, few enough that the
/// models held (geometry; the images are shared) stay small.
const LOAD_AHEAD: usize = 4;

/// The most model readers a load starts.
const MAX_READERS: usize = 4;

/// How many model readers a load of `definitions` starts on `cpus` cores:
/// half the cores, at most [`MAX_READERS`], one for a load no larger than
/// the queue.
fn reader_count(cpus: usize, definitions: usize) -> usize {
    if definitions <= LOAD_AHEAD {
        return 1;
    }
    (cpus / 2).clamp(1, MAX_READERS)
}

/// The slots reserved at once: [`LOAD_AHEAD`], and two for each reader so
/// every reader has a model to read while the loader waits on the oldest.
fn queue_depth(readers: usize) -> usize {
    LOAD_AHEAD.max(readers * 2)
}

/// A definition keeps its own variant and any refusal, even when its
/// render model was already sent. Sky entries carry only the render model.
#[derive(Default)]
struct Ahead {
    definition: Option<Definition>,
    model: Option<(TagId, ReadModel)>,
}

/// Reserve an upload slot before starting the read. A slow model cannot
/// be overtaken or locked out of a full queue by faster models.
type ReadSlot = mpsc::Receiver<Ahead>;

struct ReadPlan {
    items: std::vec::IntoIter<ReadItem>,
    seen: HashSet<TagId>,
    slots: mpsc::SyncSender<ReadSlot>,
}

impl ReadPlan {
    fn reserve(&mut self) -> Option<(ReadItem, mpsc::Sender<Ahead>)> {
        let item = self.items.next()?;
        let (send, receive) = mpsc::channel();
        self.slots.send(receive).ok()?;
        Some((item, send))
    }
}

/// The object load's read-ahead (docs/engine/native-render/objects/native-objects.md,
/// "Shared program resources"). Each reader opens the map again (the
/// metadata is shared, `tags::object::Context` holds it by `Arc`) and
/// reads each definition's render model in the definitions' order, then
/// the sky models, queueing each model's program sources on a shader
/// prewarm (`native_render::shader_cache::Prewarm`). The loader uploads
/// meanwhile. Readers reserve one slot per
/// definition and the loader takes message `n` before it uploads
/// definition `n` ([`Self::wait_for`]), so it never waits for a model the
/// reader will not send. The uploads keep the definitions' order and make
/// the same uploads as reading each model at its upload would. Without
/// prewarm workers (`H2_SHADER_THREADS=0`, the browser) there is no
/// reader: each model is read at its upload.
struct LoadAhead {
    /// The reader's messages; `None` without a reader or once it ended.
    receive: Option<mpsc::Receiver<ReadSlot>>,
    readers: Vec<background::Job<StagePalettes>>,
    prewarm: Option<Arc<Mutex<native_render::shader_cache::Prewarm>>>,
    /// Messages taken so far.
    received: usize,
    models: HashMap<TagId, ReadModel>,
}

impl LoadAhead {
    /// Starts the reader over `definitions` (the first `palette_len` the
    /// scenario's palettes), the `skies` after them and then the rest of the
    /// definitions ([`Self::items`]), of the map `opened` is open on, under
    /// `name`, for map load `generation`.
    fn start(
        name: &str, opened: &Opened, definitions: &[TagId], palette_len: usize, skies: &[TagId],
        generation: Option<u64>, (device, queue): (&wgpu::Device, &wgpu::Queue),
    ) -> Self {
        let threads = native_render::shader_cache::threads();
        if threads == 0 {
            return Self::without_reader();
        }
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        // While Studio boots there is no simulation competing for cores; in
        // a game the readers take half the cores, at most four. One
        // prewarm pool, one bounded upload queue and one decode table.
        let count = if definitions.len() <= LOAD_AHEAD || threads < 4 {
            1
        } else if generation.is_none() {
            threads.min(LOAD_AHEAD)
        } else {
            reader_count(cpus, definitions.len())
        };
        let (slots, receive) = mpsc::sync_channel(queue_depth(count));
        let items = Self::items(definitions, palette_len, skies);
        let plan = Arc::new(Mutex::new(ReadPlan {
            items: items.into_iter(), seen: HashSet::new(), slots,
        }));
        let prewarm = Arc::new(Mutex::new(native_render::shader_cache::Prewarm::start(
            device, "native object program", threads,
        )));
        let textures = Arc::new(native_render::object_program_gpu::StageTextures::default());
        let mut readers = Vec::new();
        for _ in 0..count {
            let reader = Reader {
                name: name.to_owned(), ctx: opened.ctx.clone(),
                palettes: opened.decoder.palettes().clone(), formats: opened.formats.clone(),
                live_cubes: opened.live_cubes, generation, device: device.clone(), queue: queue.clone(), textures: Arc::clone(&textures),
                plan: Arc::clone(&plan), prewarm: Arc::clone(&prewarm),
                shared: opened.decoder.shared().cloned(),
            };
            match background::spawn_load("native-objects read", move || reader.run()) {
                Ok(job) => readers.push(job),
                Err(e) => logging::info!(target: "native_objects", "{name}: model reader did not start: {e}"),
            }
        }
        Self { receive: Some(receive), readers, prewarm: Some(prewarm), received: 0, models: HashMap::new() }
    }

    /// What the reader reads, in the order the loader uploads: the
    /// scenario's palettes (the first `palette_len` of `definitions`), the
    /// skies, then the rest of the definitions.
    fn items(definitions: &[TagId], palette_len: usize, skies: &[TagId]) -> Vec<ReadItem> {
        let (palette, tail) = definitions.split_at(palette_len.min(definitions.len()));
        palette.iter().copied().map(ReadItem::Definition)
            .chain(skies.iter().copied().map(ReadItem::Model))
            .chain(tail.iter().copied().map(ReadItem::Definition))
            .collect()
    }

    /// The reader's item for definition `n` of the loader's order, with
    /// `skies` skies between the first `palette_len` definitions and the
    /// rest ([`Self::items`]).
    fn definition_item(n: usize, palette_len: usize, skies: usize) -> usize {
        if n < palette_len { n } else { n + skies }
    }

    /// The reader's item for sky `n`, after the first `palette_len`
    /// definitions ([`Self::items`]).
    fn sky_item(n: usize, palette_len: usize) -> usize {
        palette_len + n
    }

    /// No read-ahead: each model is read at its upload.
    fn without_reader() -> Self {
        Self { receive: None, readers: Vec::new(), prewarm: None, received: 0, models: HashMap::new() }
    }

    /// Takes the reader's messages up to item `n` (counting from 0): every
    /// model read ahead for it or before it. Returns at once without a
    /// reader, and once the reader has ended.
    fn wait_for(&mut self, n: usize) -> Option<Definition> {
        let _wait = timeline::setup::Stage::ObjectReadWait.worker();
        while self.received <= n {
            let receive = self.receive.as_ref()?;
            match receive.recv().and_then(|slot| slot.recv()) {
                Ok(item) => {
                    self.received += 1;
                    if let Some((mode, read)) = item.model {
                        self.models.insert(mode, read);
                    }
                    if self.received == n + 1 {
                        return item.definition;
                    }
                }
                // The reader ended early (the map moved on, or its open
                // failed): what is left is read at its upload.
                Err(_) => self.receive = None,
            }
        }
        None
    }

    /// `mode`'s model when it was read ahead and not taken yet.
    fn take(&mut self, mode: TagId) -> Option<ReadModel> {
        self.models.remove(&mode)
    }

    /// Stops the reader and waits for it: the prewarm it started goes
    /// then (`Prewarm`'s drop settles the modules), and the stage palettes
    /// its decodes used are returned.
    fn finish(&mut self) -> Option<StagePalettes> {
        // A reader waiting to send sees the channel close and ends.
        self.receive = None;
        self.models.clear();
        let mut used = None;
        for reader in self.readers.drain(..) {
            match reader.join() {
                Ok(palettes) => merge_used_palettes(used.get_or_insert_with(StagePalettes::default), palettes),
                Err(_) => logging::warn!(target: "native_objects", "object model reader panicked, remaining models read at upload"),
            }
        }
        self.prewarm = None;
        used
    }
}

impl Drop for LoadAhead {
    fn drop(&mut self) {
        self.finish();
    }
}

/// What the reader reads: a definition's render model (once per model, as
/// the upload asks for it) or a model by tag (a sky, read each time).
#[derive(Clone, Copy, Debug, PartialEq)]
enum ReadItem {
    Definition(TagId),
    Model(TagId),
}

/// The read-ahead's thread ([`LoadAhead`]).
struct Reader {
    name: String,
    ctx: tags::object::Context,
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
    live_cubes: bool,
    plan: Arc<Mutex<ReadPlan>>,
    generation: Option<u64>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The stage textures the readers make once between them
    /// ([`native_render::object_program_gpu::StageTextures`]).
    textures: Arc<native_render::object_program_gpu::StageTextures>,
    prewarm: Arc<Mutex<native_render::shader_cache::Prewarm>>,
    shared: Option<Arc<native_render::stage_images::SharedDecodes>>,
}

impl Reader {
    fn run(self) -> StagePalettes {
        let _scope = mem_watch::scope("native.objects.load");
        let opened = native_map::open(&self.name).map(|(map, files)| {
            opened_with(map, files, self.ctx, self.palettes.clone(), self.formats, self.live_cubes, SEAMS)
        });
        let mut opened = match opened {
            Ok(o) => o,
            Err(e) => {
                logging::info!(target: "native_objects", "{}: the model reader did not open the map ({e}); models are read at their upload", self.name);
                return StagePalettes::default();
            }
        };
        if let Some(shared) = self.shared.clone() {
            opened.decoder.share(shared);
        }
        loop {
            let mut plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
            if self.generation.is_some_and(|g| native_map_work::generation() != g) {
                break;
            }
            let Some((item, send)) = plan.reserve() else { break };
            let timer = timeline::setup::Stage::ObjectRead.worker();
            let (mut definition, mode) = match item {
                ReadItem::Definition(id) => {
                    let resolved = resolve_definition(&opened, id);
                    let mode = resolved.as_ref().ok().and_then(Option::as_ref)
                        .map(|r| r.mode).filter(|mode| plan.seen.insert(*mode));
                    (Some(resolved), mode)
                }
                ReadItem::Model(mode) => (None, Some(mode)),
            };
            // Decide who owns a shared model in definition order, then
            // decode its geometry, materials and images independently.
            drop(plan);
            // The map moved on while the plan was taken: stop before the
            // decode, the loader is gone with it.
            if self.generation.is_some_and(|g| native_map_work::generation() != g) {
                break;
            }
            let read = mode.map(|mode| {
                let mut read = load_model(&mut opened, mode).map_err(|error| error.to_string());
                if let Ok((cpu, _, geo)) = &mut read {
                    cpu.lit.prewarm(&self.device, &mut self.prewarm.lock().unwrap_or_else(|e| e.into_inner()));
                    // The stage textures are made here, beside the parsing the
                    // prewarm's workers do, not on the loader thread.
                    cpu.lit.upload_textures(&self.device, &self.queue, &self.textures);
                    if let Some(Ok(Some(resolved))) = &mut definition {
                        resolved.cutouts = Some(caster_cutouts(&mut opened, geo));
                    }
                }
                (mode, read)
            });
            // The loader stopped (its load ended or the map moved on).
            drop(timer);
            if send.send(Ahead { definition, model: read }).is_err() {
                break;
            }
        }
        opened.decoder.used().clone()
    }
}

/// Adds to `into` each stage palette `from` used that `into` did not: the
/// loader's and the reader's decoders start from the same palettes, so the
/// load's models hold while every palette either used still does
/// ([`model_palettes_hold`]).
fn merge_used_palettes(into: &mut StagePalettes, from: StagePalettes) {
    for (mine, theirs) in into.iter_mut().zip(from) {
        if mine.is_none() {
            *mine = theirs;
        }
    }
}

/// The texture accumulation target a pass whose draws sample it binds,
/// read at the hook as layer 3's objects read it: the guest binds one
/// only while `0x0001dcc0` gives it (`world_layers::Texaccum::read`).
/// `Ok(None)` when no draw samples it; `Err` when one does and it cannot
/// be bound.
pub(crate) fn sampled_texaccum(
    mem: &dyn GuestMemory, samples: bool,
) -> Result<Option<native_render::world_layers::Texaccum>, ()> {
    if !samples {
        return Ok(None);
    }
    native_render::world_layers::Texaccum::read(&Ro(mem)).map(Some).ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::object_program_gpu::{LitBuild, LitModelInput};

    /// A read-ahead fed by hand: the reader's channel without its thread.
    fn fed(capacity: usize) -> (LoadAhead, ReadPlan) {
        let (slots, receive) = mpsc::sync_channel(capacity);
        let items = (0..8).map(|i| ReadItem::Definition(TagId(i))).collect::<Vec<_>>().into_iter();
        let mut ahead = LoadAhead::without_reader();
        ahead.receive = Some(receive);
        (ahead, ReadPlan { items, slots, seen: HashSet::new() })
    }

    #[test]
    fn read_slots_preserve_order_when_the_second_model_finishes_first() {
        let (mut ahead, mut plan) = fed(2);
        let (_, first) = plan.reserve().unwrap();
        let (_, second) = plan.reserve().unwrap();
        second.send(Ahead { definition: Some(Err("second".into())), model: None }).unwrap();
        first.send(Ahead { definition: Some(Err("first".into())), model: None }).unwrap();
        assert!(matches!(ahead.wait_for(0), Some(Err(e)) if e == "first"));
        assert!(matches!(ahead.wait_for(1), Some(Err(e)) if e == "second"));
    }

    /// Several readers finish their slots in reverse order, each in its own
    /// thread: the loader still takes them in the definitions' order, and a
    /// reader reserving past a closed channel ends.
    #[test]
    fn many_readers_finishing_out_of_order_are_taken_in_order() {
        let (mut ahead, mut plan) = fed(4);
        let slots: Vec<_> = (0..4).map(|_| plan.reserve().unwrap().1).collect();
        std::thread::scope(|scope| {
            for (n, slot) in slots.into_iter().enumerate().rev() {
                scope.spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(10 * (4 - n) as u64));
                    slot.send(Ahead { definition: Some(Err(format!("d{n}"))), model: None }).unwrap();
                });
            }
            for n in 0..4 {
                assert!(matches!(ahead.wait_for(n), Some(Err(e)) if e == format!("d{n}")));
            }
        });
        ahead.finish();
        assert!(plan.reserve().is_none(), "a reader past the closed channel stops");
    }

    #[test]
    fn readers_scale_with_the_cores_and_the_load() {
        assert_eq!(reader_count(2, 1000), 1);
        assert_eq!(reader_count(4, 1000), 2);
        assert_eq!(reader_count(10, 1000), 4);
        assert_eq!(reader_count(64, 1000), MAX_READERS);
        assert_eq!(reader_count(10, LOAD_AHEAD), 1);
        assert!(queue_depth(4) >= 4 && queue_depth(1) == LOAD_AHEAD);
    }

    #[test]
    fn a_lost_read_slot_does_not_shift_later_definitions() {
        let (mut ahead, mut plan) = fed(2);
        drop(plan.reserve().unwrap());
        let (_, second) = plan.reserve().unwrap();
        second.send(Ahead { definition: Some(Err("second".into())), model: None }).unwrap();
        assert!(ahead.wait_for(0).is_none());
        assert!(ahead.receive.is_none());
        assert!(plan.reserve().is_none());
    }

    fn refused(why: &str) -> ReadModel {
        Err(why.to_owned())
    }

    /// The loader takes the reader's messages up to the definition it
    /// uploads and no further: a model read for a later definition is
    /// not waited for, one read for an earlier one is kept until taken.
    #[test]
    fn the_loader_takes_messages_up_to_the_definition_it_uploads() {
        let (mut ahead, mut plan) = fed(4);
        plan.reserve().unwrap().1.send(Ahead { model: Some((TagId(0xa), refused("a"))), ..Ahead::default() }).unwrap();
        plan.reserve().unwrap().1.send(Ahead { definition: Some(Err("invalid model".into())), model: None }).unwrap();
        plan.reserve().unwrap().1.send(Ahead { model: Some((TagId(0xb), refused("b"))), ..Ahead::default() }).unwrap();
        assert!(matches!(ahead.wait_for(1), Some(Err(why)) if why == "invalid model"));
        assert_eq!(ahead.received, 2);
        assert!(ahead.take(TagId(0xb)).is_none(), "definition 2's model is not taken before definition 2");
        assert_eq!(ahead.take(TagId(0xa)).map(|r| r.err()), Some(Some("a".to_owned())));
        assert!(ahead.take(TagId(0xa)).is_none(), "a model is taken once");
        // Already past: no wait, nothing taken.
        assert!(ahead.wait_for(0).is_none());
        assert_eq!(ahead.received, 2);
        assert!(ahead.wait_for(2).is_none());
        assert!(ahead.take(TagId(0xb)).is_some());
        // The reader's order puts the skies between the scenario's palettes
        // and the rest of the tag index, and the loader's indices follow it.
        let definitions: Vec<TagId> = (0..5u32).map(TagId).collect();
        let skies = [TagId(0x50), TagId(0x51)];
        let items = LoadAhead::items(&definitions, 2, &skies);
        assert_eq!(
            items,
            [
                ReadItem::Definition(TagId(0)),
                ReadItem::Definition(TagId(1)),
                ReadItem::Model(TagId(0x50)),
                ReadItem::Model(TagId(0x51)),
                ReadItem::Definition(TagId(2)),
                ReadItem::Definition(TagId(3)),
                ReadItem::Definition(TagId(4)),
            ]
        );
        for (n, &definition) in definitions.iter().enumerate() {
            assert_eq!(items[LoadAhead::definition_item(n, 2, skies.len())], ReadItem::Definition(definition));
        }
        for (n, &sky) in skies.iter().enumerate() {
            assert_eq!(items[LoadAhead::sky_item(n, 2)], ReadItem::Model(sky));
        }
        assert_eq!(LoadAhead::items(&definitions, 0, &skies)[0], ReadItem::Model(TagId(0x50)), "no palette");
        assert_eq!(LoadAhead::items(&definitions, 5, &skies).last(), Some(&ReadItem::Model(TagId(0x51))), "no tail");
    }

    /// A reader that ends early (the map moved on, its open failed) ends
    /// the wait: the loader reads what is left itself.
    #[test]
    fn a_reader_that_ends_early_ends_the_wait() {
        let (mut ahead, mut plan) = fed(4);
        plan.reserve().unwrap().1.send(Ahead { model: Some((TagId(0xa), refused("a"))), ..Ahead::default() }).unwrap();
        drop(plan);
        assert!(ahead.wait_for(10).is_none());
        assert!(ahead.receive.is_none());
        assert_eq!(ahead.received, 1);
        assert!(ahead.take(TagId(0xa)).is_some());
        assert!(ahead.take(TagId(0xc)).is_none());
        assert!(ahead.finish().is_none(), "no reader thread to join");
    }

    /// Without a reader every model is read at its upload.
    #[test]
    fn without_a_reader_nothing_is_read_ahead() {
        let mut ahead = LoadAhead::without_reader();
        assert!(ahead.wait_for(5).is_none());
        assert!(ahead.take(TagId(1)).is_none());
    }

    /// Finishing drops the channel, so a reader blocked on a full channel
    /// sees it close and ends rather than holding the load.
    #[test]
    fn finishing_closes_the_channel_for_a_blocked_reader() {
        let (mut ahead, mut plan) = fed(1);
        plan.reserve().unwrap().1.send(Ahead::default()).unwrap();
        ahead.finish();
        assert!(plan.reserve().is_none());
    }

    /// The load's models hold while every stage palette either decoder
    /// expanded through still does.
    #[test]
    fn the_readers_used_palettes_join_the_loaders() {
        let mut mine: StagePalettes = [Some(vec![1]), None, None, Some(vec![4])];
        merge_used_palettes(&mut mine, [Some(vec![9]), Some(vec![2]), None, None]);
        assert_eq!(mine, [Some(vec![1]), Some(vec![2]), None, Some(vec![4])]);
    }

    /// Delta Halo's debris models have parts 21 to 24 with layers 1 and 3: a
    /// part index the item key names is lit, not only the first 16.
    #[test]
    fn parts_past_the_sixteenth_are_lit() {
        assert!([0, 15, 16, 24, 255].into_iter().all(has_part_index));
        assert!(!has_part_index(256));
    }

    /// Lockout's masterchief hlmt: its row names the plasma shield and the
    /// overshield shaders for both views; a model without a row names none.
    #[test]
    fn variant_overlay_shaders_come_from_each_hlmt_row() {
        const BASE: u32 = 0x8000_0000;
        let mut bytes = vec![0u8; 0x400];
        let mut put = |at: u32, v: u32| bytes[(at - BASE) as usize..][..4].copy_from_slice(&v.to_le_bytes());
        // The player's hlmt at +0, its row at +0x100; a crate's at +0x80.
        put(BASE + 0x60, 1);
        put(BASE + 0x64, BASE + 0x100);
        for (field, shader) in [(0x80, 0xe1), (0x88, 0xe2), (0xec, 0xe3), (0xf4, u32::MAX)] {
            put(BASE + 0x100 + field, shader);
        }
        put(BASE + 0x80 + 0x64, BASE + 0x100);
        // A row past the metadata reads nothing.
        put(BASE + 0x300 + 0x60, 2);
        put(BASE + 0x300 + 0x64, 0x9000_0000);
        let meta = tags::object::Metadata::new(BASE, bytes);
        let found = variant_overlay_shaders(&meta, [BASE, BASE + 0x80, BASE + 0x300].into_iter());
        assert_eq!(found, HashSet::from([0xe1, 0xe2, 0xe3]));
        assert!(variant_overlay_shaders(&meta, [BASE + 0x80].into_iter()).is_empty(), "no row counted");
    }

    #[test]
    fn sun_model_bytes_counts_a_shared_model_once() {
        let mut model = native_render::model::Model::default();
        model.vertices = Vec::with_capacity(10);
        model.indices = Vec::with_capacity(6);
        let shared = Arc::new(model);
        let other = Arc::new(native_render::model::Model::default());
        let each = (10 * size_of::<native_render::model::ModelVertex>() + 6 * 4) as u64;
        assert_eq!(sun_model_bytes([&shared, &shared, &other].into_iter()), each);
        assert_eq!(sun_model_bytes([&shared, &Arc::clone(&shared)].into_iter()), each);
    }

    /// A draw takes a reflective model's variant only while the script's
    /// tint is the one the variant was built for.
    #[test]
    fn a_draw_takes_the_reflection_variant_only_for_the_tint_it_was_built_for() {
        let tint = [1., 0.5, 0., 0.25];
        let mut tinted = Tinted::default();
        tinted.keys.insert(TagId(7), 99);
        assert_eq!(tinted.drawn(7, Some(tint)), 7, "nothing built yet");
        tinted.built = Some(tint.map(f32::to_bits));
        assert_eq!(tinted.drawn(7, Some(tint)), 99);
        assert_eq!(tinted.drawn(8, Some(tint)), 8, "a model without a variant draws as authored");
        assert_eq!(tinted.drawn(7, Some([0., 0.5, 0., 0.25])), 7, "another tint");
        assert_eq!(tinted.drawn(7, None), 7, "no tint set");
    }

    #[test]
    fn a_variant_key_skips_the_indices_the_draw_set_holds() {
        let first = variant_key(TagId(0xe5da_0465), |_| false);
        assert_ne!(first, 0xe5da_0465);
        assert_eq!(variant_key(TagId(0xe5da_0465), |k| k == first), first.wrapping_add(1));
    }

    /// The map load waits for the object loader to publish; a map with no
    /// object or sky model is not waited for; a loader that ended without
    /// either stops the load by name.
    #[test]
    fn an_opening_for_another_level_cancels_without_waiting_for_the_worker() {
        let (sender, receive) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let opening = Opening { name: "alpha".into(), receive, cancel: Arc::clone(&cancel) };
        assert!(opening.finish("beta").is_none());
        assert!(cancel.load(Ordering::Acquire));
        drop(sender);
    }

    #[test]
    fn an_ended_opening_leaves_the_regular_object_load_in_charge() {
        let (sender, receive) = mpsc::channel();
        drop(sender);
        let opening = Opening { name: "alpha".into(), receive, cancel: Arc::default() };
        assert!(opening.finish("alpha").is_none());
    }

    #[test]
    fn the_map_load_waits_for_the_object_models() {
        use render_bridge::map_load::Poll;
        assert_eq!(load_poll(true, true, false, "zanzibar"), Poll::Resident);
        assert_eq!(load_poll(true, false, false, "zanzibar"), Poll::Resident);
        assert_eq!(load_poll(false, false, false, "zanzibar"), Poll::Loading);
        assert_eq!(load_poll(false, true, true, "zanzibar"), Poll::Idle);
        let ended = std::panic::catch_unwind(|| load_poll(false, true, false, "zanzibar"));
        let why = ended.expect_err("a loader that ended with nothing stops the load");
        assert!(
            why.downcast_ref::<String>()
                .is_some_and(|w| w.contains("object loader for zanzibar"))
        );
    }

    /// The first frame waits for the models of the objects it draws: every
    /// live object's definition among the first publication's resolved ones
    /// is resident; one from the rest of the tag index is loading until the
    /// second publication, after which every definition is covered.
    #[test]
    fn the_first_frame_waits_only_for_the_objects_it_draws() {
        let palette = HashSet::from([1, 2, 3]);
        assert!(covers(Some(&palette), [1, 2, 3, 2]));
        assert!(covers(Some(&palette), []), "no object, nothing to wait for");
        assert!(!covers(Some(&palette), [1, 9]), "a definition of the tail");
        assert!(covers(Some(&palette), [0xe1c0_0001]), "a definition is its index, whatever its salt");
        assert!(covers(None, [1, 9, 0xffff_ffff]), "the second publication covers every definition");
    }

    /// The second publication's tables hold the first's and the two share
    /// the draw set, the coverage and the tint the loader keeps filling.
    #[test]
    fn the_second_publication_holds_the_first_ones_models() {
        let loaded = Loaded::default();
        let shared = PhaseShared {
            skies: Arc::default(), unfogged_skies: HashSet::new(), tinted: Arc::default(), live_cubes: false,
        };
        let (send, _receive) = mpsc::channel();
        let (mut index, mut dev_models, mut variants) = (HashMap::new(), HashMap::new(), HashMap::new());
        index.insert(1u16, 0x10u32);
        dev_models.insert(1u16, 0x11u32);
        variants.insert(1u32, Vec::new());
        let first = phase_models(
            &loaded, (&index, &dev_models, &variants), &shared, Vec::new(), StagePalettes::default(), send.clone(),
        );
        index.insert(2, 0x20);
        variants.insert(2, Vec::new());
        let second = phase_models(&loaded, (&index, &dev_models, &variants), &shared, Vec::new(), StagePalettes::default(), send);
        assert!(first.index.iter().all(|(definition, model)| second.index.get(definition) == Some(model)));
        assert!(first.dev_models.iter().all(|(definition, model)| second.dev_models.get(definition) == Some(model)));
        assert!(first.marker_variants.keys().all(|definition| second.marker_variants.contains_key(definition)));
        assert!(second.supports_model(2, 0x20) && !first.supports_model(2, 0x20));
        assert!(Arc::ptr_eq(&first.lit, &second.lit) && Arc::ptr_eq(&first.lit, &loaded.lit));
        assert!(Arc::ptr_eq(&first.coverage, &second.coverage) && Arc::ptr_eq(&first.coverage, &loaded.coverage));
        assert!(Arc::ptr_eq(&first.h1, &second.h1) && Arc::ptr_eq(&first.h3, &second.h3));
        assert!(Arc::ptr_eq(&first.tinted, &second.tinted));
    }

    /// Both publications go to the load that owns the state, the second in
    /// the first's frame; a load that was replaced publishes neither.
    #[test]
    fn a_replaced_load_publishes_neither_phase() {
        let job = Arc::new(());
        let generation = native_map_work::generation();
        let state = Mutex::new(Some(MapState {
            name: "arena".into(), generation, job: Arc::clone(&job), _palette: Arc::default(), published: None, covered: None,
        }));
        let palette = palette::Palette::default();
        let mut finished = HashSet::new();
        let (first, second) = (Arc::new(Models::default()), Arc::new(Models::default()));
        assert!(publish(&state, &job, generation, &palette, Arc::clone(&first), Some(HashSet::from([1])), &mut finished));
        let frame = {
            let state = state.lock().unwrap();
            let s = state.as_ref().unwrap();
            assert_eq!(s.covered, Some(HashSet::from([1])));
            let (frame, published) = s.published.as_ref().unwrap();
            assert!(Arc::ptr_eq(published, &first));
            *frame
        };
        assert!(publish(&state, &job, generation, &palette, Arc::clone(&second), None, &mut finished));
        let other = Arc::new(());
        assert!(!publish(&state, &other, generation, &palette, Arc::new(Models::default()), Some(HashSet::new()), &mut finished));
        let state = state.lock().unwrap();
        let s = state.as_ref().unwrap();
        assert_eq!(s.covered, None);
        let (at, published) = s.published.as_ref().unwrap();
        assert!(Arc::ptr_eq(published, &second), "the replaced load's models are not published");
        assert_eq!(*at, frame, "the second publication keeps the first's frame");
    }

    /// Every `Swap` ticks the frame clock, so it is never behind the
    /// `Swap` count; a clock left at 0 while frames swap (as when the D3D
    /// device's swap was the only tick) is behind, and published models
    /// held back by it stop the frame by name.
    #[test]
    fn a_frame_clock_behind_the_swaps_is_named() {
        use render_bridge::frame_wait::{clock_behind as frame_clock_behind, swapped, swaps};
        assert!(!frame_clock_behind(0, 0));
        assert!(!frame_clock_behind(902, 902));
        assert!(!frame_clock_behind(903, 902), "tests tick it too");
        assert!(frame_clock_behind(0, 902));
        let (frames_before, swaps_before) = (timeline::frames(), swaps());
        swapped();
        assert!(timeline::frames() > frames_before && swaps() > swaps_before);
        assert!(!frame_clock_behind(timeline::frames(), swaps()));
    }

    /// The draw state's words, as the guest's D3D library lays them out:
    /// the render-state, texture-stage and constant shadows.
    fn draw_state() -> guest_layout::testing::FakeGuest {
        let mut g = guest_layout::testing::FakeGuest::new();
        g.map(device_state::TEXTURE_STATE, 0x4000);
        g
    }

    /// The engine's stipple table (`0x00487288`, 17 patterns whose rows
    /// are `0x100 * entry + row`) and the scales that pick an entry:
    /// `fade * 16` rounds to the entry index. The cached fade is `fade`.
    fn stipple_state(fade: f32) -> guest_layout::testing::FakeGuest {
        use engine::render_loop::opaque_material::CACHED_FADE;
        let mut g = draw_state();
        g.map(0x0048_7288, 17 * 0x80);
        for entry in 0..17u32 {
            for row in 0..32u32 {
                g.put_u32(0x0048_7288 + 0x80 * entry + 4 * row, 0x100 * entry + row);
            }
        }
        g.put_f32(0x0044_541c, 16.0)
            .put_f32(engine::light_constants::constant::ONE, 1.0)
            .put_f32(CACHED_FADE, fade);
        g
    }

    /// Every render state reads from its shadow word, and none past the
    /// 166 slots.
    #[test]
    fn render_states_read_the_shadow_by_guest_slot() {
        use engine::render_loop::states::SHADOW;
        let mut g = draw_state();
        g.put_u32(SHADOW + 4 * 143, 2).put_u32(SHADOW + 4 * 165, 7);
        assert_eq!(device_state::render_state(&g, 143), Some(2));
        assert_eq!(device_state::render_state(&g, 165), Some(7));
        assert_eq!(device_state::render_state(&g, 166), None);
        assert_eq!(SHADOW + 4 * 143, 0x0040_76d4, "SetRenderState_ZEnable's store");
    }

    /// The draws are W-buffered exactly when the shadow's `ZENABLE` is
    /// `D3DZB_USEW`; the layer begin sets it.
    #[test]
    fn the_w_buffer_follows_the_shadow_zenable() {
        use engine::render_loop::states::SHADOW;
        let mut g = draw_state();
        for (zenable, w) in [(0, false), (1, false), (LAYER_BEGIN_ZENABLE, true)] {
            g.put_u32(SHADOW + 4 * 143, zenable);
            assert_eq!(device_state::w_buffered(&g), w, "ZENABLE {zenable}");
            assert_eq!(LayerEntry::read(&g).w_buffered, w);
        }
        assert!(!device_state::w_buffered(&guest_layout::testing::FakeGuest::new()), "an unread shadow");
    }

    /// The menu's `FillMode is inherited and the device's does not read or
    /// decode`: a fill mode word nothing stored (0) is the device's solid
    /// fill; a stored one stands, and an undecodable non-zero one is still
    /// refused.
    #[test]
    fn a_fill_mode_never_stored_is_the_devices_solid_fill() {
        use engine::render_loop::states::SHADOW;
        use gfx::state::{FillMode, RenderStateType as R};
        assert_eq!(SHADOW + 4 * 139, 0x0040_76c4, "SetRenderState_FillMode's store");
        assert_eq!(SHADOW + 4 * 140, 0x0040_76c8, "SetRenderState_BackFillMode's store");
        let mut g = draw_state();
        g.put_u32(SHADOW + 4 * 139, 0).put_u32(SHADOW + 4 * 140, 0);
        let entry = LayerEntry::read(&g);
        assert_eq!(entry.states.get(R::FillMode), Some(FillMode::Solid.xbox_value()));
        assert_eq!(entry.states.get(R::BackFillMode), Some(FillMode::Solid.xbox_value()));
        g.put_u32(SHADOW + 4 * 139, FillMode::Wireframe.xbox_value()).put_u32(SHADOW + 4 * 140, 7);
        let entry = LayerEntry::read(&g);
        assert_eq!(entry.states.get(R::FillMode), Some(FillMode::Wireframe.xbox_value()));
        assert_eq!(entry.states.get(R::BackFillMode), Some(7));
        assert_eq!(device_fill_mode(R::ZEnable, Some(0)), Some(0), "only the fill modes");
        assert_eq!(device_fill_mode(R::FillMode, None), None, "an unread word stays unread");
    }

    /// A model view's pass that sets no fill mode resolves over a shadow
    /// whose fill mode words were never stored.
    #[test]
    fn a_pass_without_a_fill_mode_resolves_over_an_unstored_shadow() {
        use engine::render_loop::states::SHADOW;
        let mut g = draw_state();
        g.put_u32(SHADOW + 4 * 139, 0).put_u32(SHADOW + 4 * 140, 0);
        let mut states = opaque_states();
        let read = LayerEntry::read(&g).states;
        for t in [gfx::state::RenderStateType::FillMode, gfx::state::RenderStateType::BackFillMode] {
            states.0.retain(|(s, _)| *s != t);
            states.0.push((t, read.get(t).expect("read")));
        }
        let sets_nothing: [tags::shader::RenderStateValue; 0] = [];
        assert!(native_render::object_state::resolve_layer(&sets_nothing, &states, None).is_ok());
        states.0.retain(|(s, _)| *s != gfx::state::RenderStateType::FillMode);
        states.0.push((gfx::state::RenderStateType::FillMode, 0));
        let refused = native_render::object_state::resolve_layer(&sets_nothing, &states, None);
        assert!(refused.is_err_and(|why| why.contains("FillMode is inherited")));
    }

    /// Texture-stage states read `D3D__TextureState` as
    /// `SetTextureState_BumpEnv` stores them (`0x003f5e8d`), constants
    /// the shadow `SetVertexShaderConstant1` keeps (`0x003f71fa`).
    #[test]
    fn texture_states_and_constants_read_their_shadows() {
        let mut g = draw_state();
        g.put_u32(0x0040_4dd0 + 4 * (32 + 22), 0x3f80_0000);
        assert_eq!(device_state::texture_state(&g, 1, 22), Some(0x3f80_0000));
        assert_eq!(device_state::texture_state(&g, 4, 0), None);
        assert_eq!(device_state::texture_state(&g, 0, 32), None);
        for (lane, v) in [1.0f32, 2.0, 3.0, 4.0].into_iter().enumerate() {
            g.put_f32(0x0040_7738 + 16 * 21 + 4 * lane as u32, v);
        }
        assert_eq!(device_state::constant(&g, 21), Some([1.0, 2.0, 3.0, 4.0]));
        assert_eq!(device_state::constant(&g, 192), None);
    }

    /// The stipple pattern is the table entry for the fade the game
    /// caches: one at rest (entry 16), a faded record's mid-draw. An
    /// unread cache or table gives none.
    #[test]
    fn the_stipple_is_the_table_entry_of_the_cached_fade() {
        let g = stipple_state(1.0);
        let rest = device_state::stipple_pattern(&g).unwrap();
        assert_eq!((rest[0], rest[31]), (0x1000, 0x101f));
        let half = stipple_state(0.5);
        let pattern = device_state::stipple_pattern(&half).unwrap();
        assert_eq!((pattern[0], pattern[31]), (0x800, 0x81f));
        assert_eq!(device_state::stipple_pattern(&guest_layout::testing::FakeGuest::new()), None);
    }

    /// The stipple switch is the shadow's `STIPPLEENABLE`: off, a record
    /// masks nothing; on, it takes the pattern of the cached fade.
    #[test]
    fn the_stipple_switch_reads_the_shadow() {
        use engine::render_loop::states::SHADOW;
        let mut g = stipple_state(1.0);
        let slot = STATE_TABLE.canonical_to_guest(STIPPLE_ENABLE).unwrap();
        assert_eq!(device_stipple(&g), Ok(None));
        g.put_u32(SHADOW + 4 * slot, 1);
        assert_eq!(device_stipple(&g).map(|p| p.map(|p| p[0])), Ok(Some(0x1000)));
        assert_eq!(device_stipple_after(&g, &[(slot, 0)]), Ok(None), "a restore turning it off");
    }

    /// The stipple is at rest only with the cache at the engine's one;
    /// any other fade is a record's mid-draw state.
    #[test]
    fn the_stipple_is_at_rest_with_the_cache_at_one() {
        assert!(stipple_at_rest(&stipple_state(1.0)));
        assert!(!stipple_at_rest(&stipple_state(0.5)));
    }

    /// The fog words are the shadow's fog states, in `FOG_WORD_SLOTS`
    /// order.
    #[test]
    fn the_fog_words_read_the_shadow() {
        use engine::render_loop::states::SHADOW;
        let mut g = draw_state();
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slots = native_render::fog_gpu::FOG_WORD_SLOTS.map(|s| table.canonical_to_guest(s).unwrap());
        for (n, slot) in slots.iter().enumerate() {
            g.put_u32(SHADOW + 4 * slot, 0x10 + n as u32);
        }
        assert_eq!(device_state::fog_words(&g), std::array::from_fn(|n| Some(0x10 + n as u32)));
    }

    /// The auxiliary toggle is at rest with its cached byte 0; the clip
    /// is the pass's own.
    #[test]
    fn the_aux_toggle_is_at_rest_with_the_cached_byte_off() {
        const CACHED: u32 = scene_extract::layout::aux_depth::CACHED;
        let mut g = draw_state();
        g.map(CACHED, 1);
        assert!(aux_depth_at_rest(&g));
        g.put_u8(CACHED, 1);
        assert!(!aux_depth_at_rest(&g), "the toggle is on");
        assert!(!aux_depth_at_rest(&guest_layout::testing::FakeGuest::new()), "the byte does not read");
    }

    /// A layer's draws run with the `ZENABLE` its first shader begin sets,
    /// `D3DZB_USEW` (`0x0001bbf0`): any other held value, or one that does
    /// not read, needs it.
    #[test]
    fn the_layer_begin_zenable_is_set_over_anything_but_usew() {
        assert_eq!(LAYER_BEGIN_ZENABLE, 2, "D3DZB_USEW");
        assert!(needs_layer_begin_zenable(Some(0)), "the screen passes before layer 1 draw unbuffered");
        assert!(needs_layer_begin_zenable(Some(1)), "Z-buffered");
        assert!(needs_layer_begin_zenable(None), "does not read");
        assert!(!needs_layer_begin_zenable(Some(2)));
    }

    /// A live edit's drain names the native models it edited, each once
    /// and by the load's own tag (matched by index), and every image;
    /// a model the load left out and a structure section are not the
    /// objects' to refresh.
    #[test]
    fn a_drain_names_the_resident_models_once_and_every_image() {
        use render_bridge::native_edits::{Edit, KIND_CLUSTER};
        let resident = |tag: u32| (tag & 0xffff == 0x0042).then_some(TagId(0xe1c0_0042));
        let (modes, images) = edited_models_and_images(&[
            Edit::Model { tag: 0x0000_0042 },
            Edit::Model { tag: 0xe1c0_0042 },
            Edit::Model { tag: 0xe1c0_0099 },
            Edit::Image { bitmap: 0xe000_0007, image: 2 },
            Edit::Section { bsp: 1, kind: KIND_CLUSTER, index: 0, grown: false },
        ], &resident);
        assert_eq!(modes, vec![TagId(0xe1c0_0042)]);
        assert_eq!(images, vec![(TagId(0xe000_0007), 2)]);
    }

    /// A shader edit reloads the models with a part built from it, and
    /// only those.
    #[test]
    fn a_shader_edit_picks_the_models_whose_parts_use_it() {
        use render_bridge::native_edits::Edit;
        assert_eq!(
            edited_shaders(&[Edit::Shader { tag: 0xe000_0300 }, Edit::Model { tag: 1 }]),
            vec![TagId(0xe000_0300)]
        );
        let model_shaders = [
            (0xe1c0_0040, vec![0xe000_0010, 0xe000_0011]),
            (0xe1c0_0041, vec![0xe000_0012]),
            (0xe1c0_0042, vec![0xe000_0011]),
        ];
        let picked = shader_models(&model_shaders, &mut |s| s == TagId(0xe000_0011));
        assert_eq!(picked, vec![TagId(0xe1c0_0040), TagId(0xe1c0_0042)]);
    }

    #[test]
    fn the_last_queued_run_retires_the_models_once() {
        use std::sync::mpsc;
        let (send, receive) = mpsc::channel();
        let mut models = Models::default();
        models.retire = Some(retired_to(send));
        let models = Arc::new(models);
        let queued = Arc::clone(&models);
        drop(models);
        assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
        drop(queued);
        let (stage, models) = receive.try_recv().unwrap();
        assert!(matches!(stage, timeline::setup::Stage::Objects));
        drop(models);
        assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    }

    #[test]
    fn a_completed_upload_is_visible_only_after_a_swap() {
        let mut state = MapState {
            name: "arena".into(), generation: 3, job: Arc::new(()), _palette: Arc::default(), published: None, covered: None,
        };
        assert!(state.resident(10).is_none());
        let models = Arc::new(Models::default());
        state.published = Some((10, Arc::clone(&models)));
        assert!(state.resident(10).is_none());
        assert!(Arc::ptr_eq(&models, &state.resident(11).unwrap()));
    }

    #[test]
    fn a_worker_publishes_only_to_its_own_load() {
        let first = Arc::new(());
        let second = Arc::new(());
        let state = MapState {
            name: "arena".into(), generation: 3, job: Arc::clone(&second), _palette: Arc::default(), published: None, covered: None,
        };
        assert!(!state.owns(&first, 3), "the same name, another load");
        assert!(!state.owns(&second, 4), "a snapshot reset");
        assert!(state.owns(&second, 3));
    }

    #[test]
    fn sorted_walk_only_skips_render_states_that_are_already_live() {
        use tags::shader::RenderStateValue;
        let states = [
            RenderStateValue { state: 11, value: 13 },
            RenderStateValue { state: 19, value: 20 },
        ];
        assert!(stable_render_states(&states, |slot| match slot {
            11 => Some(13), 19 => Some(20), _ => None,
        }));
        assert!(!stable_render_states(&states, |slot| (slot == 11).then_some(13)));
        assert!(!stable_render_states(&states, |slot| (slot == 19).then_some(20)));
        assert!(!stable_render_states(&states, |_| Some(12)));
    }

    #[test]
    fn object_walk_supplies_fog_and_specular_for_the_implicit_combiner() {
        let mut words = [1, 3, 10.0f32.to_bits(), 30.0f32.to_bits(), 0, 0, 0xff12_3456];
        let (fog, color) = object_fog(words, true, Some(1)).unwrap();
        assert_eq!(shaders::psh::fog::factor_from_uniform(fog, 25.0), 0.25);
        assert_eq!(fog[3], 1.0);
        assert_eq!(color, shaders::psh::argb(words[6]));
        words[0] = 0;
        let (fog, _) = object_fog(words, true, Some(0)).unwrap();
        assert_eq!(shaders::psh::fog::factor_from_uniform(fog, 25.0), 1.0);
        assert_eq!(fog[3], 0.0);
        assert!(object_fog(words, true, None).is_none());
        assert!(object_fog(words, false, None).is_some());
    }

    #[test]
    fn transparent_and_non_submitted_parts_need_no_cached_object_pass() {
        let part = |kind| tags::geometry::Part {
            kind, flags: 0, material: 0, first_index: 0, index_count: 3,
            first_subpart: 0, subpart_count: 0, raw: Vec::new(),
        };
        let sorted = [part(load::PART_TRANSPARENT), part(0), part(5)];
        assert!(model_draws(LitBuild::default(), sorted.iter(), vec![]).unwrap().is_empty());

        let mixed = [part(load::PART_TRANSPARENT), part(2)];
        let build = LitBuild {
            layer_refused: vec![(0, 17, "missing vertex stream".into())],
            ..LitBuild::default()
        };
        let error = model_draws(build, mixed.iter(), vec![]).err().expect("missing opaque pass");
        assert!(error.to_string().contains("material 0 layer 17: missing vertex stream"));
    }

    /// Coverage is keyed by what a record names, (section, part), with the
    /// implementations the part carries natively.
    #[test]
    fn a_models_lit_parts_cover_their_implementations_by_section_and_part() {
        use native_render::object_program::IMPLEMENTATIONS;
        use native_render::object_program_gpu::LitPart;
        let part = |section, part, implementations| LitPart {
            section,
            part,
            level: 0,
            decompression: [[0.0; 4]; 3],
            shader_tag: 0xe5da_0465,
            shader: Default::default(),
            indices: 0..3,
            implementations,
            structure_lit: [None; IMPLEMENTATIONS],
            declared: implementations.iter().flatten().count(),
            subparts: None,
            listed: None,
        };
        let mut empty = part(2, 5, [Some((0, 0)), None, None, None, None]);
        empty.indices = 0..0;
        // An implementation only a structure-lit record's items draw
        // (their draw's added streams) counts with its own.
        let mut variant_only = part(2, 7, [None, None, None, None, None]);
        variant_only.structure_lit[1] = Some((3, 0));
        let lit = LitModelInput {
            parts: vec![part(2, 0, [Some((0, 0)), None, Some((1, 0)), None, None]), part(2, 3, [None, Some((2, 0)), None, None, None]), empty, variant_only],
            ..LitModelInput::default()
        };
        let parts = implementation_masks(&lit);
        assert_eq!(parts[&(2, 0)], 0b101);
        assert_eq!(parts[&(2, 3)], 0b010);
        assert_eq!(parts[&(2, 7)], 0b010, "the structure-lit variant's implementation");
        assert!(!parts.contains_key(&(2, 5)), "a part without index data is not resident");
        assert_eq!(parts.len(), 3);
    }

}
