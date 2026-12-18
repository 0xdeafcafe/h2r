//! Native light draws from the scene's light groups, each pushed into the
//! frame as a stage (`native_render::stage`).
mod host;
mod materials;
pub mod models;
mod residency;
pub mod stage_image;
use stage_image::{StageImage, StageImages};

use crate::native_gels_glue::Binding;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::{LightEntry, Row};
use map::{Map, TagId};
use native_render::gpu::Image;
use native_render::light_gpu::{
    LayeredImage, LightDraw, LightGpu, LightSet, LightTarget, ModelGeometry, StaticLightTexture,
    TextureDim,
};
// The cube and volume assembly moved to native-render, which the world
// layers' load shares (`native_render::stage_images::layered_dimension`).
pub use native_render::light_gpu::layered;
use native_render::light_look::{
    DIFFUSE_LAYER, LightInputs, LightProgram, LightStage, SPECULAR_LAYER,
};
use native_render::lights::LightConstants;
use native_render::look;
use native_render::program::ViewInputs;
use native_render::stage::{FrameOp, Stage, StageWork, frame_builder};
use native_render::shadow_look::{CASTER_LAYER, OPACITY_LAYER, RECEIVER_LAYER};
use native_render::world::{ModelRows, Owner, World, WorldDraw};
use render_bridge::native_lights::Host;
use tags_material::{EngineInputs, Material, ShaderLibrary, TextureSource};

use crate::native_world_glue::{ReadMemory, Ready, StagePalettes, State, light_image};

struct Glue {
    state: State,
    /// The map's model parts for object entries ([`models`]).
    models: models::Loader,
    /// A live edit's image refresh is running ([`Glue::refresh_edits`]);
    /// edits wait in the queue until it ends, so they apply in order.
    refreshing: Arc<std::sync::atomic::AtomicBool>,
}

/// Why a native light plan declined a request.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Keep {
    /// The world (or its lights' part) is not loaded.
    NoWorld,
    /// A part it meets has no material (its shader does not read).
    NoMaterial,
    /// The BSP worker has yet to publish this variant.
    MaterialPending,
    /// A pass it needs is refused (`light_look`, `compile_light`, the
    /// material), with why.
    Refused(Arc<str>),
    /// A texture a pass samples is not in the loaded images, which the
    /// load made whole: it never arrives, so it is a refusal, not a wait.
    Unloaded(&'static str),
    Unsupported(&'static str),
    /// The map's model parts for `what` are still loading.
    Loading(&'static str),
}

impl Keep {
    /// The world, a material variant or the model parts are still
    /// loading: the light waits for them ([`scene_drawn`]).
    fn loading(&self) -> bool {
        matches!(
            self,
            Keep::NoWorld | Keep::MaterialPending | Keep::Loading(_)
        )
    }
}

/// A scene light's or shadow's draw: the drawn value, `None` while what it
/// needs is loading (it draws once it has loaded), and a panic for a
/// refusal the native code does not draw (a logged gap, [`log_gap`]).
fn scene_drawn<T>(result: Result<T, Keep>) -> Option<T> {
    match result {
        Ok(v) => Some(v),
        Err(why) if why.loading() => {
            // What loads is drawn from the frame after it is published: a
            // frame clock that stopped ticking would hold it back for good.
            render_bridge::frame_wait::check_clock(format_args!("lights: {why}"));
            // The model light parts come in with the map load
            // (`render_bridge::map_load`): after it this stops by name. A
            // missing world was named where it was asked for
            // (`native_world_glue::ready_or_pending`).
            if let Keep::Loading(_) = why {
                render_bridge::map_load::not_resident("lights", &why);
            }
            None
        }
        Err(why) => {
            log_gap(format_args!("host: {why}"));
            None
        }
    }
}

/// A light the native stage cannot draw (a refused pass, a state it does
/// not model): named once per distinct reason (warn), and nothing is
/// drawn for it. Render gaps never panic.
fn log_gap(why: std::fmt::Arguments) {
    logging::warn_once!(target: "native_lights", "not drawn, lights: {why}");
}

/// The device state `program` reads at a light's call: its fog resolved
/// over `fog_words` and the bank's `c[18]` row, or what is missing. A
/// program that reads neither gets the default.
fn device_for(
    program: &LightProgram, fog_words: &[Option<u32>; 7], c18: Option<[u32; 4]>,
) -> Result<native_render::light_gpu::LightDevice, &'static str> {
    let fog = if program.reads_fog() {
        Some(program.fog_unit(fog_words).ok_or("a pass reading the fog register has a fog state the device does not hold")?)
    } else {
        None
    };
    let c18 = if program.reads_c18 {
        Some(c18.ok_or("the material bank's c[18] row does not read")?)
    } else {
        None
    };
    Ok(native_render::light_gpu::LightDevice { fog, c18 })
}

/// A part whose pass the native program cannot read ([`Keep::Refused`]):
/// named once, and that part alone is left out of the light or shadow,
/// whose other parts draw.
fn part_refused(why: &Keep) {
    log_gap(format_args!("host: {why}"));
}

/// `result` with a part's refusal ([`Keep::Refused`]) taken as `None`
/// (named once, [`part_refused`]); other errors, which end the light, pass.
fn skip_refused<T>(result: Result<T, Keep>) -> Result<Option<T>, Keep> {
    match result {
        Ok(done) => Ok(Some(done)),
        Err(why @ Keep::Refused(_)) => {
            part_refused(&why);
            Ok(None)
        }
        Err(why) => Err(why),
    }
}

impl std::fmt::Display for Keep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Keep::NoWorld => f.write_str("the world's lights are not loaded"),
            Keep::NoMaterial => f.write_str("meets a part without a material"),
            Keep::MaterialPending => f.write_str("light material preparation pending"),
            Keep::Refused(why) => write!(f, "pass refused: {why}"),
            Keep::Unloaded(what) => write!(f, "samples an unloaded {what}"),
            Keep::Unsupported(why) => f.write_str(why),
            Keep::Loading(what) => write!(f, "{what} loading"),
        }
    }
}

impl Glue {
    fn ready(&self, mem: &dyn GuestMemory) -> Result<Arc<Ready>, Keep> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        crate::native_world_glue::ready_or_pending(&state, mem, "lights").ok_or(Keep::NoWorld)
    }

    /// Give the resolved draws the state they take at this point. The
    /// scissor is `typed_rect`, cut to the view's rect when the pass
    /// records ([`RunPass::draws`]).
    fn prepare_planned(
        &self,
        mem: &dyn GuestMemory,
        ready: Arc<Ready>,
        constants: LightConstants,
        draws: Vec<Planned>,
        binding: Option<Binding>,
        typed_rect: Option<[u32; 4]>,
    ) -> Result<PreparedLight, Keep> {
        if draws.is_empty() {
            return Err(Keep::Unsupported(
                "no supported light draws in the active list",
            ));
        }
        let memory = ReadMemory(mem);
        // A pass the instance animates draws with its constants at the
        // render clock of this call.
        let time = draws
            .iter()
            .any(|p| p.compiled.program.animation.is_some())
            .then(|| native_render::layer_pass::render_time(&memory));
        // A structure part draws with no lighting current, so every object
        // function input reads 0 (`0x0001b230` makes no provider call); a
        // model part with its object's, whose function values it samples
        // by (`with_lighting_inputs`). A model part whose values were not
        // taken costs its draw, not the light.
        let mut sampled = Vec::with_capacity(draws.len());
        for mut p in draws {
            if let (Some(a), Some(time)) = (&p.compiled.program.animation, time) {
                let at = match &p.model {
                    None => a.sample_with_inputs(time, &|_| Some(0.0)),
                    Some(m) => native_render::object_program::with_lighting_inputs(m.lighting.as_ref(), |inputs| match inputs {
                        Some(inputs) => a.sample_with_inputs(time, inputs),
                        None => a.sample_with_frames(time),
                    }),
                };
                match at {
                    Ok((at, _)) => p.sample = Some(at),
                    Err(why) if p.model.is_some() && why.name() == "object_animation" => {
                        part_refused(&Keep::Refused(format!("animated constants: {why:?}").into()));
                        continue;
                    }
                    Err(_) => {
                        return Err(Keep::Unsupported("a light pass's animation does not sample at the render clock"));
                    }
                }
            }
            sampled.push(p);
        }
        let mut draws = sampled;
        let scissor = match typed_rect {
            Some(rect) => rect,
            None => return Err(Keep::Unsupported("a light scissor from the device")),
        };
        // A pass that reads the fog register or an unset `c[18]` takes them
        // from the device at this call; one that cannot have them costs
        // its draw, not the light.
        let fog_words = crate::native_fog_glue::device_fog_words(mem);
        let c18 = crate::native_objects_glue::bank_row18(mem);
        draws.retain(|p| match device_for(&p.compiled.program, &fog_words, c18) {
            Ok(_) => true,
            Err(why) => {
                part_refused(&Keep::Refused(why.into()));
                false
            }
        });
        if draws.is_empty() {
            return Err(Keep::Unsupported(
                "no supported light draws in the active list",
            ));
        }
        inherit_culls(&mut draws);
        Ok(PreparedLight {
            ready,
            constants,
            draws,
            scissor,
            binding,
            projection: None,
            caster_map: None,
            frozen: None,
            local: None,
            fog_words,
            c18,
        })
    }

    fn model_lights(
        &self,
        mem: &dyn GuestMemory,
        ready: &Ready,
    ) -> Result<Arc<models::ModelLights>, Keep> {
        let name = crate::health::loaded_map_name(mem)
            .map_err(|_| Keep::Unsupported("the loaded map's name does not read"))?;
        self.models.get(
            &name,
            &ready.upload_device.as_ref().ok_or(Keep::NoWorld)?.0,
            || native_render::object_streams::StreamFormats::read(&ReadMemory(mem)),
            || crate::native_world_glue::scene_load_palettes(mem),
        ).ok_or(Keep::Loading("the map's model light parts"))
    }
}

/// Pushes `stage` into the frame at `slot` of the open view.
fn push(mem: &dyn GuestMemory, slot: frame_types::Slot, stage: Box<dyn Stage>) {
    let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).unwrap_or(0));
    push_at(view as u8, slot, stage);
}

/// Pushes `stage` into the frame at `slot` of game view `view`, counted
/// as one of the lights' scene stages (`native_lights_scene_stages`).
fn push_at(view: u8, slot: frame_types::Slot, stage: Box<dyn Stage>) {
    timeline::native::Stage::Lights.count(timeline::native::Metric::SceneStages, 1);
    frame_builder().push(FrameOp::Stage { slot: frame_types::SlotAt { slot, view }, stage });
}

impl Glue {
    /// Applies the queued live edits to what the lights hold
    /// (docs/apps/studio/realtime-edits.md, "The native refresh") once the
    /// world's lights are resident and no refresh is running: an edited
    /// `mode` makes the model parts load again from the map file, which
    /// the raw overlay serves edited; each edited image is decoded again
    /// at the stages the lit passes sample it, on a worker, and the
    /// built passes' textures and the gels are rewritten in place.
    fn refresh_edits(&self, mem: &dyn GuestMemory) {
        use render_bridge::native_edits::{self, Consumer, Edit};
        if !native_edits::pending(Consumer::Lights) || self.refreshing.load(Ordering::Acquire) {
            return;
        }
        let current = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            crate::native_world_glue::current_ready_keyed(&state, mem)
        };
        let Some((ready, key)) = current else { return };
        let Some(lights) = ready.lights.get().cloned() else {
            return;
        };
        let Some((device, queue)) = ready.upload_device.clone() else {
            return;
        };
        let edits = native_edits::drain(Consumer::Lights);
        if edits.iter().any(|e| matches!(e, Edit::Model { .. })) {
            self.models.invalidate();
        }
        let images: Vec<(TagId, u32)> = edits
            .iter()
            .filter_map(|e| match *e {
                Edit::Image { bitmap, image } => Some((TagId(bitmap), image)),
                // Sections and other tag notices are not routed here. A
                // shader the lights draw makes the world glue reload it.
                Edit::Section { .. }
                | Edit::Model { .. }
                | Edit::Tag { .. }
                | Edit::Shader { .. } => None,
            })
            .collect();
        if images.is_empty() {
            return;
        }
        self.refreshing.store(true, Ordering::Release);
        let refreshing = Arc::clone(&self.refreshing);
        let launched = background::spawn("native-lights edits", move || {
            match crate::native_map::open(key.map()) {
                Ok((mut map, mut files)) if key.current() => {
                    lights.refresh_images(&mut map, &mut files, &device, &queue, &images);
                }
                Ok(_) => {}
                Err(e) => logging::warn!(
                    target: "native_lights", "the map does not open for a live edit ({e}); the lights keep their textures"
                ),
            }
            refreshing.store(false, Ordering::Release);
        });
        if let Err(e) = launched {
            self.refreshing.store(false, Ordering::Release);
            logging::warn!(
                target: "native_lights", "could not start the live edit refresh ({e}); the lights keep their textures until the map reloads"
            );
        }
    }

}

impl Host for Glue {
    fn draw_view_lights(
        &self,
        mem: &mut dyn GuestMemory,
        lights: &[frame_scene::Light],
        host_lights: &[frame_scene::Light],
        glow: &[frame_scene::Light],
        clusters: &[u16],
        placements: &[u16],
        fpu: engine::light_constants::Fpu,
    ) {
        self.refresh_edits(&*mem);
        self.frame_light_items(mem, lights, host_lights, glow, clusters, placements, fpu);
    }

    fn retire_map(&self) {
        self.models.invalidate();
        render_bridge::native_lights::outcome::clear();
        // A map load or a checkpoint revert (`native_map_work::reset`): the
        // live sun's override belongs to the level it was set on.
        native_render::sun_live::retire();
        native_render::cloud_cover::retire();
        native_render::sun_world::set_cascades_live(false);
    }
}

type ClusterParts = HashMap<(Owner, u32), (TagId, WorldDraw)>;

/// The `matg` tag block of rasterizer data: its count at `+0x108`, the
/// elements' address at `+0x10c`. `0x00022590` reads the globals tag
/// (`[0x004e034c]`), tests the count (`[eax+0x108]`) and keeps the address
/// (`[eax+0x10c]`, the first element) at `[0x00485a80]`, zero when the
/// block is empty.
pub const RASTERIZER_DATA: u32 = 0x108;
/// The element's bitmap datums the light passes sample: engine texture 1
/// (`+0xc`, the normalization cube) and 9 (`+4`, the attenuation volume),
/// the datum words of the tag references at `+8` and `+0` (`0x00019581`
/// reads `[[0x00485a80]+0xc]`, `0x00019673` `[[0x00485a80]+4]`).
pub const NORMALIZATION_DATUM: u32 = 0xc;
pub const ATTENUATION_DATUM: u32 = 4;
/// The element's bitmap datum engine textures 14 and 15 bind (`+0x14`,
/// the datum word of the tag reference at `+0x10`: `0x000197e6` and
/// `0x00019801` read `[[0x00485a80]+0x14]`); 15 is its image 1.
pub const RASTERIZER_DATUM_14: u32 = 0x14;

/// The light textures' bitmaps named by the `matg` at `matg` (its payload
/// address), read through `read(address, len)`: `(normalization,
/// attenuation)`, each `None` when null or unreadable.
pub fn light_bitmaps(
    read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    matg: u32,
) -> (Option<map::TagId>, Option<map::TagId>) {
    (
        rasterizer_bitmap(read, matg, NORMALIZATION_DATUM),
        rasterizer_bitmap(read, matg, ATTENUATION_DATUM),
    )
}

/// The bitmap datum at `offset` of the `matg`'s first rasterizer data
/// element (`[0x00485a80] + offset`), `None` when null or unreadable.
pub fn rasterizer_bitmap(
    read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    matg: u32,
    offset: u32,
) -> Option<map::TagId> {
    let word = |a: u32| -> Option<u32> { Some(u32::from_le_bytes(read(a, 4)?.try_into().ok()?)) };
    let count = word(matg.wrapping_add(RASTERIZER_DATA))?;
    (count > 0).then_some(())?;
    let e = word(matg.wrapping_add(RASTERIZER_DATA + 4))?;
    word(e.wrapping_add(offset))
        .filter(|&d| d != u32::MAX)
        .map(map::TagId)
}

/// [`light_bitmaps`] over the map's ordinary metadata (`matg` the tag's
/// virtual address, `Tag::location`, which the element's address shares).
pub fn matg_light_bitmaps(
    meta: &tags::shader::Metadata,
    matg: u32,
) -> (Option<map::TagId>, Option<map::TagId>) {
    light_bitmaps(
        &|addr, len| meta.bytes(addr, len).ok().map(<[u8]>::to_vec),
        matg,
    )
}

/// [`rasterizer_bitmap`] over the map's ordinary metadata at `offset`.
pub fn matg_rasterizer_bitmap(
    meta: &tags::shader::Metadata,
    matg: u32,
    offset: u32,
) -> Option<map::TagId> {
    rasterizer_bitmap(
        &|addr, len| meta.bytes(addr, len).ok().map(<[u8]>::to_vec),
        matg,
        offset,
    )
}

/// What a decoded light texture is, for the load's log line.
fn shape(levels: &[assets::bitmap::Level]) -> String {
    let faces = levels.iter().map(|l| l.face).max().map_or(0, |f| f + 1);
    let top: Vec<_> = levels
        .iter()
        .filter(|l| l.level == 0)
        .map(|l| (l.width, l.height, l.depth))
        .collect();
    format!("{faces} faces, level 0 {top:?}")
}

struct DecodedLightTexture {
    desc: gfx::texture::TextureDesc,
    bytes: Vec<u8>,
    texture: Arc<StaticLightTexture>,
}

fn cached_light_texture(
    slot: &mut Option<DecodedLightTexture>,
    desc: gfx::texture::TextureDesc,
    bytes: Vec<u8>,
    decode: impl FnOnce(&gfx::texture::TextureDesc, &[u8]) -> Result<LayeredImage, String>,
) -> Result<Arc<StaticLightTexture>, String> {
    if let Some(cached) = slot.as_ref().filter(|c| c.desc == desc && c.bytes == bytes) {
        return Ok(Arc::clone(&cached.texture));
    }
    let texture = Arc::new(StaticLightTexture::new(decode(&desc, &bytes)?));
    *slot = Some(DecodedLightTexture {
        desc,
        bytes,
        texture: Arc::clone(&texture),
    });
    Ok(texture)
}

/// [`light_bitmaps`] of the map's `matg`, decoded: `(normalization cube,
/// attenuation volume)`. Says on stderr what loaded and, for what does not,
/// why (the light passes that sample it are refused).
pub fn light_textures<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    meta: &tags::shader::Metadata,
    files: &mut assets::ResourceFiles,
) -> (
    Option<Arc<StaticLightTexture>>,
    Option<Arc<StaticLightTexture>>,
) {
    // One entry per engine texture. Match the descriptor and exact bytes so
    // different maps or mods can share unchanged images without aliasing.
    static TEXTURES: Mutex<[Option<DecodedLightTexture>; 2]> = Mutex::new([None, None]);
    let matg = map
        .tags()
        .iter()
        .find(|t| t.group.0 == *b"matg")
        .and_then(|t| t.location.as_ref().map(|l| l.address));
    let Some(matg) = matg else {
        logging::warn!(target: "native_lights", "no matg; the light textures do not load");
        return (None, None);
    };
    let (n, a) = matg_light_bitmaps(meta, matg);
    let mut decode = |slot: usize, id: Option<map::TagId>, dim, what| {
        let image = (|| -> Result<Arc<StaticLightTexture>, String> {
            let id = id.ok_or_else(|| {
                format!("no datum in matg {matg:#x} +{RASTERIZER_DATA:#x}'s element")
            })?;
            let tag = tags::DecodedTag::read(map, id)
                .map_err(|e| format!("{id:?} does not read: {e}"))?;
            let tags::TagData::Bitmap(b) = tag.data else {
                return Err(format!("{id:?} is not a bitmap"));
            };
            let image = b
                .images
                .first()
                .ok_or_else(|| format!("{id:?} has no image"))?;
            let (desc, bytes) = assets::bitmap::image_bytes(image, files)
                .map_err(|e| format!("{id:?} does not read: {e}"))?;
            let mut cache = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
            cached_light_texture(&mut cache[slot], desc, bytes, |desc, bytes| {
                let levels = assets::bitmap::decode_bytes(desc, bytes)
                    .map_err(|e| format!("{id:?} does not decode: {e}"))?;
                let shape = shape(&levels);
                let image = layered(levels, dim)
                    .ok_or_else(|| format!("{id:?} is not a {dim:?} ({shape})"))?;
                if hooks::native_verbose() {
                    logging::info!(
                        target: "native_lights", "the {what} loads ({}x{}, {} layers, {} levels)",
                        image.width,
                        image.height,
                        image.layers,
                        1 + image.mips.len()
                    );
                }
                Ok(image)
            })
        })();
        match image {
            Ok(i) => Some(i),
            Err(why) => {
                logging::warn!(target: "native_lights", "the {what} does not load: {why}");
                None
            }
        }
    };
    (
        decode(0, n, TextureDim::Cube, "normalization cube"),
        decode(1, a, TextureDim::D3, "attenuation volume"),
    )
}

/// Installs the host over the world's state (`native_world_glue::install`).
pub fn install(state: State) {
    let switches = hooks::Switches::from_env().unwrap_or_default();
    if !render_bridge::native_lights::on(&switches) {
        return;
    }
    let glue = Arc::new(Glue {
        state,
        models: models::Loader::default(),
        refreshing: Arc::default(),
    });
    render_bridge::native_lights::set_host(Arc::clone(&glue) as Arc<dyn Host>);
    // The glowing objects' lights (docs/engine/native-render/lighting/glow-lights.md), drawn by this host.
    crate::native_glow_lights::install(Arc::clone(&glue.state));
    render_bridge::map_load::register(glue);
}

/// The map's model light parts are part of the map load
/// (`render_bridge::map_load`): the poll starts their load
/// ([`models::Loader::get`], on the renderer's device), and a load that
/// failed stops by name. The world's lights come in with the world.
impl render_bridge::map_load::Set for Glue {
    fn name(&self) -> &'static str {
        "lights"
    }

    fn poll(&self, mem: &dyn GuestMemory) -> render_bridge::map_load::Poll {
        use render_bridge::map_load::Poll;
        let Some(name) = crate::health::loaded_map_name(mem)
            .ok()
            .filter(|n| !n.is_empty())
        else {
            return Poll::Idle;
        };
        self.models.recheck();
        let loaded = self.models.get(
            &name,
            &crate::native_world_glue::upload_device().0,
            || native_render::object_streams::StreamFormats::read(&ReadMemory(mem)),
            || crate::native_world_glue::scene_load_palettes(mem),
        );
        if loaded.is_some() {
            Poll::Resident
        } else {
            Poll::Loading
        }
    }
}

/// A world material as the light passes resolve it.
#[derive(Clone, Debug)]
pub struct LitMaterial {
    pub shader: TagId,
    /// `EngineInputs::for_shader`: its integer input 4 picks layer 12's
    /// implementation 0 and layer 13's.
    pub instance: EngineInputs,
    /// The layers its template has passes in ([`layer_mask`]): bit `n`
    /// for layer `n`.
    pub layers: u32,
}

/// A translated light pass and the resident shader module and stage textures.
pub struct Compiled {
    pub program: Arc<LightProgram>,
    gpu: Arc<Mutex<LightGpu>>,
    /// The same receiver compiled with the Sharp shadow edge, for a
    /// frame whose Shadows row is High or Ultra
    /// (`ExternalAttachments::sharp_shadows`); `None` for a pass that
    /// compares no depth map.
    sharp: Option<Arc<Compiled>>,
    /// The same receiver compiled for Lighting Dynamic
    /// (`native_render::shadow_look::compile_receiver_local`): the local
    /// lights' lookup where it compares a depth map; `None` for a pass
    /// that compares none, or a launch that is not Dynamic.
    local: Option<Arc<Compiled>>,
}

impl Compiled {
    /// The pass a frame draws: the Sharp edge's when it asks for it and
    /// the pass has one.
    fn edge(self: &Arc<Self>, sharp: bool) -> &Arc<Self> {
        match &self.sharp {
            Some(s) if sharp => s,
            _ => self,
        }
    }
}

/// One material's pass for one light: the program and the ranges.
#[derive(Clone)]
pub struct Planned {
    /// The world material; [`MODEL_MATERIAL`] for a model's part.
    material: u16,
    layer: usize,
    pub compiled: Arc<Compiled>,
    /// Ranges of the world's indices, or of the model section's.
    pub ranges: Vec<Range<u32>>,
    /// The ranges' triangles wind the other way round than the buffer
    /// holds them (a visible subpart at an odd strip start): drawn with
    /// the front face reversed ([`Planned::cull`]).
    flipped: bool,
    /// The program's animation sampled at the light's draw clock
    /// ([`LightProgram::animation`]), set where the light is prepared.
    sample: Option<native_render::fog_gpu::LayerConstants>,
    /// Rows uploaded by the structure handler for a rigid placement.
    placement: Option<ModelRows>,
    /// A model's part: what it draws over.
    model: Option<ModelDraw>,
    /// The cull the device holds when a pass that sets no `CULLMODE` draws:
    /// the layer's running cull ([`native_render::fog_gpu::RunningCull`]),
    /// set where the light is prepared ([`inherit_culls`]).
    inherited: Option<native_render::program::Cull>,
}

/// Each pass's inherited cull, in draw order. A light's layer is a layer
/// draw (`0x00044550`), which sets `[0x004670bc]`, so the first draw after
/// it runs the layer setup (`0x0001bbf0`: `CULLMODE` and `FRONTFACE` clockwise);
/// a pass that sets `CULLMODE` leaves it for the next one, and nothing
/// restores it. Each layer starts over.
fn inherit_culls(draws: &mut [Planned]) {
    let culls = inherited_culls(
        draws.iter().map(|p| (p.layer, p.compiled.program.inherits_cull, &p.compiled.program.state)),
    );
    for (p, cull) in draws.iter_mut().zip(culls) {
        p.inherited = cull;
    }
}

/// [`inherit_culls`] over each pass's layer, whether it inherits the cull
/// and its state.
fn inherited_culls<'a>(
    passes: impl Iterator<Item = (usize, bool, &'a native_render::pass_state::PassState)>,
) -> Vec<Option<native_render::program::Cull>> {
    use native_render::fog_gpu::RunningCull;
    let mut running = RunningCull::layer_start();
    let mut layer = None;
    passes
        .map(|(l, inherits, state)| {
            if layer != Some(l) {
                layer = Some(l);
                running = RunningCull::layer_start();
            }
            running.draw(inherits, state)
        })
        .collect()
}

impl Planned {
    /// The cull this draw takes over the light's inherited one.
    fn cull(&self) -> Option<native_render::program::Cull> {
        let program = &self.compiled.program;
        let cull = self.inherited;
        if self.flipped {
            native_render::program::reversed_winding(Some(&program.state), cull)
        } else {
            cull
        }
    }
}

/// `planned` over `wound`'s ranges: the forward ones, then the reversed
/// ones as a draw of their own with the front face reversed.
fn split_wound(wound: Vec<(Range<u32>, bool)>, planned: Planned) -> Vec<Planned> {
    let (reversed, forward): (Vec<_>, Vec<_>) = wound.into_iter().partition(|&(_, r)| r);
    let backward = Planned {
        ranges: reversed.into_iter().map(|(r, _)| r).collect(),
        flipped: true,
        ..planned.clone()
    };
    let forward = Planned { ranges: forward.into_iter().map(|(r, _)| r).collect(), ..planned };
    [forward, backward].into_iter().filter(|p| !p.ranges.is_empty()).collect()
}

/// [`Planned::material`] of a model's part.
const MODEL_MATERIAL: u16 = u16::MAX;

/// A model part's draw: the section's buffer its pass was compiled for,
/// and the entry's node rows.
#[derive(Clone)]
struct ModelDraw {
    lights: Arc<models::ModelLights>,
    model: u32,
    section: u16,
    buffer: usize,
    scene_rows: Range<u32>,
    rows: Vec<Row>,
    /// What the auxiliary state toggle sets, for an entry toggling it
    /// (`frame_scene::EntryState::aux_depth`).
    aux_depth: Option<frame_scene::AuxDepth>,
    /// The rows this walk draws with in place of `aux_depth`: a display
    /// frame's, re-based onto its blended camera
    /// (`native_render::stage::Stage::set_aux_depth`).
    aux_shown: Option<frame_scene::AuxDepth>,
    /// The object's lighting, whose function values an animated pass
    /// samples by ([`Glue::prepare_planned`]); `None` when the part was
    /// met without one.
    lighting: Option<frame_scene::Lighting>,
}

impl std::fmt::Debug for ModelDraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelDraw")
            .field("model", &self.model)
            .field("section", &self.section)
            .field("buffer", &self.buffer)
            .field("rows", &self.rows.len())
            .finish()
    }
}

impl ModelDraw {
    fn section(&self) -> Option<&native_render::light_models::LightSection> {
        self.lights.models.models.get(&self.model)?.sections.get(&self.section)
    }

    /// Its buffers on `device`, uploaded the first time.
    fn geometry(&self, device: &wgpu::Device) -> Option<ModelGeometry<'_>> {
        let section = self.section()?;
        let buffer = section.buffers.get(self.buffer)?;
        Some(ModelGeometry {
            vertices: buffer.vertices.get(device),
            indices: section.indices.get(device),
            layout: &buffer.layout,
            nodes: &self.rows,
            decompression: section.decompression,
            aux_depth: self.aux_shown.as_ref().or(self.aux_depth.as_ref()),
        })
    }
}

/// The lights' part of a loaded world ([`load`]).
pub struct LightsWorld {
    resolver: materials::Resolver,
    materials: HashMap<u16, LitMaterial>,
    clusters: ClusterParts,
    placements: HashMap<u32, ModelRows>,
    /// Stage images by (stage, bitmap, image) since palettes are per stage.
    images: Arc<StageImages>,
    palettes: StagePalettes,
    /// Gel bitmaps' image 0 by datum.
    gels: HashMap<u32, Image>,
    normalization: Option<Arc<StaticLightTexture>>,
    attenuation: Option<Arc<StaticLightTexture>>,
}

impl LightsWorld {
    fn placement(&self, owner: Owner) -> Result<Option<ModelRows>, Keep> {
        match owner {
            Owner::Cluster(_) => Ok(None),
            Owner::Instance(id) => self.placements.get(&id).copied().map(Some)
                .ok_or(Keep::Unsupported("light placement rows unavailable")),
        }
    }

    /// Whether the lights draw world material `material`'s passes: a
    /// live shader edit of it reloads the world (docs/apps/studio/realtime-edits.md,
    /// "The native refresh").
    pub fn draws_material(&self, material: u16) -> bool {
        self.materials.contains_key(&material)
    }

    /// Whether the world's light set holds a gel made from `datum`'s
    /// bitmap.
    pub fn has_gel(&self, datum: u32) -> bool {
        self.gels.contains_key(&datum)
    }

    /// Decodes again each of `edited` (bitmap, image) at the stages the
    /// lit passes sample it, as the load decoded it, and rewrites the
    /// built passes' textures with it ([`materials::Resolver`]); the
    /// passes built later take it too. A stage whose image no longer
    /// decodes keeps its pixels. The gels are rewritten by the world's
    /// refresh, which holds the light set.
    pub fn refresh_images<R: std::io::Read + std::io::Seek>(
        &self,
        map: &mut Map<R>,
        files: &mut assets::ResourceFiles,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        edited: &[(TagId, u32)],
    ) {
        let mut decoded = HashMap::new();
        for &(stage, bitmap, image) in self
            .images
            .keys()
            .filter(|(_, b, i)| edited.contains(&(*b, *i)))
        {
            match light_image(
                map,
                files,
                bitmap,
                image as usize,
                stage,
                &self.palettes[stage],
            ) {
                Some((pixels, _)) => {
                    decoded.insert((stage, bitmap, image), pixels);
                }
                None => logging::warn!(
                    target: "native_lights", "bitmap {:#010x} image {image} no longer decodes at stage {stage}; the lights keep its pixels",
                    bitmap.0
                ),
            }
        }
        if !decoded.is_empty() {
            self.resolver.refresh_images(device, queue, &decoded);
        }
    }

    /// Upload map textures and start a resolver tied to this device and BSP.
    pub fn upload_engine_textures(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> LightSet {
        let mut set = LightSet::new(
            device,
            queue,
            self.normalization.as_deref(),
            self.attenuation.as_deref(),
        );
        for (&datum, image) in &self.gels {
            set.upload_gel(device, queue, datum, image);
        }
        self.resolver.start(
            device,
            queue,
            set.uniforms_layout(),
            Arc::clone(&self.images),
        );
        set
    }

    fn resolve_parts(
        &self,
        c: &native_render::lights::LightConstants,
        parts: impl IntoIterator<Item = (usize, usize, WorldDraw)>,
        produced_gel: bool,
    ) -> Result<Vec<Planned>, Keep> {
        let parts = parts.into_iter().map(|(layer, imp, draw)| (layer, imp, draw, None, false));
        self.resolve_world_parts(c, parts, produced_gel)
    }

    fn resolve_world_parts(
        &self,
        c: &LightConstants,
        parts: impl IntoIterator<Item = (usize, usize, WorldDraw, Option<(u8, u8)>, bool)>,
        produced_gel: bool,
    ) -> Result<Vec<Planned>, Keep> {
        // Resolved without the colours, which each light's uniforms take
        // (`colour_uniforms`): a light whose colour animates keeps its key.
        let inputs = LightInputs::from_constants(c).without_colours();
        let mut out: Vec<Planned> = Vec::new();
        let mut pending = false;
        for (layer, imp, draw, selection, flipped) in parts {
            let m = draw.material;
            let end = draw
                .first_index
                .checked_add(draw.index_count)
                .ok_or(Keep::Unsupported("invalid cluster index range"))?;
            let range = draw.first_index..end;
            let lit = self.materials.get(&m).ok_or(Keep::NoMaterial)?;
            let class = u32::from(residency::classification(draw.owner));
            let placement = self.placement(draw.owner)?;
            let resolved = match self.resolver.world(lit, inputs, layer, imp, class, selection) {
                Err(Keep::MaterialPending) => {
                    // Request the remaining variants for this layer on the same frame.
                    pending = true;
                    continue;
                }
                Err(why @ Keep::Refused(_)) => {
                    part_refused(&why);
                    continue;
                }
                other => other?,
            };
            let compiled = resolved.compiled;
            if compiled.program.inputs & !draw.inputs != 0 {
                return Err(Keep::Unsupported(
                    "cluster lacks a vertex stream read by its light program",
                ));
            }
            self.binds(&compiled.program, c.gel, produced_gel, &self.images)?;
            if let Some(previous) = out.last_mut()
                && placement.is_none()
                && previous.placement.is_none()
                && previous.material == m
                && previous.layer == layer
                && previous.flipped == flipped
                && Arc::ptr_eq(&previous.compiled, &compiled)
            {
                previous.ranges.push(range);
                continue;
            }
            out.push(Planned {
                compiled,
                material: m,
                layer,
                ranges: vec![range],
                flipped,
                sample: None,
                placement,
                model: None,
                inherited: None,
            });
        }
        if pending {
            Err(Keep::MaterialPending)
        } else {
            Ok(out)
        }
    }

    /// A model part's draws for one light ([`models`]): `entry`'s part,
    /// its material resolved with the light's inputs, compiled for the
    /// section's buffer of the program the pass names at the entry's
    /// classification, with the entry's node rows. The visible subparts
    /// at an odd strip start are a draw of their own, with the front
    /// face reversed. `lighting` is the object's, whose function values
    /// an animated pass samples by.
    #[allow(clippy::too_many_arguments)]
    fn resolve_model(
        &self,
        c: &LightConstants,
        lights: &Arc<models::ModelLights>,
        layer: usize,
        entry: &LightEntry,
        rows: &Range<u32>,
        selection: Option<(u8, u8)>,
        produced_gel: bool,
        aux_depth: Option<frame_scene::AuxDepth>,
        lighting: Option<&frame_scene::Lighting>,
    ) -> Result<Vec<Planned>, Keep> {
        let (section, wound) = lights.models.part_wound(entry).ok_or(Keep::Unsupported(
            "scene group entry has no native light stream",
        ))?;
        let (reversed, indices): (Vec<_>, Vec<_>) = wound.into_iter().partition(|&(_, reversed)| reversed);
        let indices: Vec<Range<u32>> = indices.into_iter().map(|(r, _)| r).collect();
        let reversed: Vec<Range<u32>> = reversed.into_iter().map(|(r, _)| r).collect();
        let (shader, instance) = lights
            .instances
            .get(&entry.binding.shader)
            .ok_or(Keep::NoMaterial)?;
        let inputs = LightInputs::from_constants(c).without_colours();
        let imp = usize::from(entry.binding.implementation);
        let resolved = self
            .resolver
            .model(*shader, instance, inputs, layer, imp, lights, entry, selection)?;
        let buffer = resolved
            .buffer
            .ok_or(Keep::Unsupported("model light buffer unavailable"))?;
        let b = section
            .buffers
            .get(buffer)
            .ok_or(Keep::Unsupported("model light buffer unavailable"))?;
        let compiled = resolved.compiled;
        if compiled.program.inputs & !b.provided() != 0 {
            return Err(Keep::Unsupported(
                "model section lacks a vertex stream read by its light program",
            ));
        }
        if rows.is_empty() || rows.len() > 3 * native_render::object_program::MAX_PALETTE {
            return Err(Keep::Unsupported(
                "object entry's node rows do not fit the palette",
            ));
        }
        self.binds(&compiled.program, c.gel, produced_gel, &lights.images)?;
        let forward = Planned {
            material: MODEL_MATERIAL,
            layer,
            compiled,
            ranges: indices,
            flipped: false,
            sample: None,
            placement: None,
            model: Some(ModelDraw {
                lights: Arc::clone(lights),
                model: entry.model,
                section: entry.stream.section,
                buffer,
                scene_rows: rows.clone(),
                rows: Vec::new(),
                aux_depth,
                aux_shown: None,
                lighting: lighting.copied(),
            }),
            inherited: None,
        };
        if reversed.is_empty() {
            return Ok(vec![forward]);
        }
        let backward = Planned { ranges: reversed, flipped: true, ..forward.clone() };
        Ok(if forward.ranges.is_empty() { vec![backward] } else { vec![forward, backward] })
    }

    /// Structure parts of a shadow layer (10, 11 or 14), as `(implementation,
    /// part)`, resolved with their instance inputs alone: a caster's pass
    /// by `world_shadow`, a receiver's by `world_receiver`. `gel` is the
    /// light's, which a receiver samples as engine texture 10. Adjacent
    /// ranges of one material and program join.
    fn resolve_shadow_parts(
        &self,
        c: &LightConstants,
        layer: usize,
        parts: Vec<(usize, WorldDraw)>,
        gel: Option<u32>,
    ) -> Result<Vec<Planned>, Keep> {
        // The light's inputs, as its lit passes take them: a caster or
        // receiver program reads the same engine inputs (`engine_inputs`).
        let inputs = LightInputs::from_constants(c).without_colours();
        let mut out: Vec<Planned> = Vec::new();
        let mut pending = false;
        for (imp, draw) in parts {
            let m = draw.material;
            let end = draw
                .first_index
                .checked_add(draw.index_count)
                .ok_or(Keep::Unsupported("invalid shadow index range"))?;
            let range = draw.first_index..end;
            let lit = self.materials.get(&m).ok_or(Keep::NoMaterial)?;
            let placement = self.placement(draw.owner)?;
            let class = u32::from(residency::classification(draw.owner));
            let resolved = if layer == CASTER_LAYER {
                self.resolver.world_shadow(lit, inputs, imp, class, None)
            } else {
                self.resolver.world_receiver(lit, inputs, layer, imp, class, None)
            };
            let resolved = match resolved {
                Err(Keep::MaterialPending) => {
                    pending = true;
                    continue;
                }
                Err(why @ Keep::Refused(_)) => {
                    part_refused(&why);
                    continue;
                }
                other => other?,
            };
            let compiled = resolved.compiled;
            if compiled.program.inputs & !draw.inputs != 0 {
                return Err(Keep::Unsupported(
                    "cluster lacks a vertex stream read by its shadow program",
                ));
            }
            self.binds(&compiled.program, gel, false, &self.images)?;
            if let Some(previous) = out.last_mut()
                && previous.placement.is_none()
                && placement.is_none()
                && previous.material == m
                && Arc::ptr_eq(&previous.compiled, &compiled)
            {
                previous.ranges.push(range);
                continue;
            }
            out.push(Planned {
                compiled,
                material: m,
                layer,
                ranges: vec![range],
                flipped: false,
                sample: None,
                placement,
                model: None,
                inherited: None,
            });
        }
        if pending {
            Err(Keep::MaterialPending)
        } else {
            Ok(out)
        }
    }

    /// A model part of a shadow layer over its resident section's vertex
    /// buffer, `entry` naming its implementation: one draw, and one more
    /// with the front face reversed for the visible subparts at an odd
    /// strip start ([`split_wound`]).
    fn resolve_shadow_model(
        &self,
        c: &LightConstants,
        layer: usize,
        lights: &Arc<models::ModelLights>,
        entry: &LightEntry,
        rows: &Range<u32>,
        gel: Option<u32>,
    ) -> Result<Vec<Planned>, Keep> {
        let (section, wound) = lights
            .models
            .part_wound(entry)
            .ok_or(Keep::Unsupported("object shadow part has no native stream"))?;
        let (shader, instance) = lights
            .instances
            .get(&entry.binding.shader)
            .ok_or(Keep::NoMaterial)?;
        let inputs = LightInputs::from_constants(c).without_colours();
        let resolved = if layer == CASTER_LAYER {
            self.resolver.model_shadow(*shader, instance, inputs, lights, entry)?
        } else {
            self.resolver
                .model_receiver(*shader, instance, inputs, lights, entry, layer)?
        };
        let buffer = resolved
            .buffer
            .ok_or(Keep::Unsupported("model shadow buffer unavailable"))?;
        let b = section
            .buffers
            .get(buffer)
            .ok_or(Keep::Unsupported("model shadow buffer unavailable"))?;
        let compiled = resolved.compiled;
        if compiled.program.inputs & !b.provided() != 0 {
            return Err(Keep::Unsupported(
                "model section lacks a vertex stream read by its shadow program",
            ));
        }
        if rows.is_empty() || rows.len() > 3 * native_render::object_program::MAX_PALETTE {
            return Err(Keep::Unsupported(
                "object shadow part's node rows do not fit the palette",
            ));
        }
        self.binds(&compiled.program, gel, false, &lights.images)?;
        Ok(split_wound(
            wound,
            Planned {
                material: MODEL_MATERIAL,
                layer,
                compiled,
                ranges: Vec::new(),
                flipped: false,
                sample: None,
                placement: None,
                model: Some(ModelDraw {
                    lights: Arc::clone(lights),
                    model: entry.model,
                    section: entry.stream.section,
                    buffer,
                    scene_rows: rows.clone(),
                    rows: Vec::new(),
                    aux_depth: None,
                    aux_shown: None,
                    lighting: None,
                }),
                inherited: None,
            },
        ))
    }

    /// Whether every texture `program` samples is loaded (its stage
    /// bitmaps in `images`), with `gel` the light's; the first that is
    /// not, when one is not.
    fn binds(
        &self,
        program: &LightProgram,
        gel: Option<u32>,
        produced_gel: bool,
        images: &StageImages,
    ) -> Result<(), Keep> {
        for (stage, (s, d)) in program.stages.iter().zip(&program.dims).enumerate() {
            if d.is_none() {
                continue;
            }
            let (loaded, what) = match *s {
                LightStage::Empty => (false, "empty stage"),
                LightStage::Bitmap { bitmap, image } => {
                    (images.contains_key(&(stage, bitmap, image)), "stage bitmap")
                }
                LightStage::Normalization => (self.normalization.is_some(), "normalization cube"),
                LightStage::Attenuation => (self.attenuation.is_some(), "attenuation volume"),
                LightStage::Gel => (
                    produced_gel || gel.is_some_and(|g| self.gels.contains_key(&g)),
                    "gel",
                ),
                LightStage::DepthShadow => (true, "depth shadow"),
                LightStage::ColourMask => (true, "colour mask"),
                LightStage::Target1 => (true, "render target 1"),
            };
            if !loaded {
                return Err(Keep::Unloaded(what));
            }
        }
        Ok(())
    }
}

/// Diffuse and specular dispatch select their pass from the sorted entry.
/// The shadow pass resolvers use the first level of detail.
fn light_layer(lod: usize, layer: usize) -> bool {
    matches!(layer, DIFFUSE_LAYER | SPECULAR_LAYER)
        || lod == 0 && matches!(layer, CASTER_LAYER | RECEIVER_LAYER | OPACITY_LAYER)
}

/// The light passes' layers `material`'s template has passes in, at the
/// levels of detail [`light_layer`] takes: bit `n` for layer `n`. A layer
/// without passes builds no entry (`0x00015d70`'s pass count gives -1).
fn layer_mask(material: &Material) -> u32 {
    material
        .layers
        .iter()
        .filter(|l| l.layer < 32 && light_layer(l.lod, l.layer) && !l.passes.is_empty())
        .fold(0, |mask, l| mask | 1 << l.layer)
}

fn lit_layers(material: &Material) -> bool {
    material.layers.iter().any(|l| light_layer(l.lod, l.layer) && !l.passes.is_empty())
}

/// Load light programs and their geometry from the complete BSP.
/// `shaders` gives the full shader datum of each material. `None` when the shader tags do not
/// read. Says on stderr what loaded. The structure's stage images are
/// decoded and uploaded here, while the load screen is up, with every
/// signed-channel bias their materials' stages read; an image only a
/// later bind reaches decodes then, and logs that it did.
pub fn load<R: std::io::Read + std::io::Seek>(
    name: &str,
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    palettes: &StagePalettes,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Option<LightsWorld> {
    // A stage image the load did not warm decodes again at its bind, from
    // this file.
    let reader = stage_image::Reader::new(name);
    let mut lib = match ShaderLibrary::read(map) {
        Ok(l) => l,
        Err(e) => {
            logging::warn!(
                target: "native_lights", "the shader tags do not read ({e}); no light is drawn natively"
            );
            return None;
        }
    };
    let mut materials = HashMap::new();
    let mut microcode = HashMap::new();
    let mut images = HashMap::new();
    // The signed-channel biases a bind will ask each stage image with, as
    // its implementations' sampler states read them under the default
    // inputs: what the load warms. A light whose resolved inputs sign
    // other channels finds them decoded at the bind, and logged.
    let mut biases: HashMap<(usize, map::TagId, u32), Vec<[bool; 4]>> = HashMap::new();
    // Each material once, with default inputs: what any light's pass may
    // need that does not depend on the light (programs, bitmaps).
    let mut lit_shaders = HashMap::new();
    let mut ids: Vec<u16> = world.materials();
    ids.extend(world.transparent_materials());
    ids.sort_unstable();
    ids.dedup();
    for m in ids {
        let Some(&shader) = shaders.get(usize::from(m)) else {
            continue;
        };
        let Ok(instance) = lib.shader(shader).map(|s| EngineInputs::for_shader(&s)) else {
            continue;
        };
        let Ok(material) = lib.material(shader, None) else {
            continue;
        };
        let lit = lit_layers(&material);
        let layers = layer_mask(&material);
        materials.insert(m, LitMaterial { shader, instance, layers });
        if !lit {
            continue;
        }
        lit_shaders.insert(m, shader);
        for imp in material
            .layers
            .iter()
            .filter(|l| light_layer(l.lod, l.layer))
            .flat_map(|l| &l.passes)
            .flat_map(|p| &p.implementations)
        {
            if let Some(vs) = imp.vertex_shader
                && let Some(address) = map.tag(vs).ok().and_then(|t| t.location).map(|l| l.address)
            {
                for class in [look::WORLD_CLASSIFICATION, look::RIGID_CLASSIFICATION] {
                    if !microcode.contains_key(&(vs, class))
                        && let Some(code) = look::vertex_program(lib.metadata(), address, class)
                    {
                        microcode.insert((vs, class), code);
                    }
                }
            }
            for (stage, t) in imp.textures.iter().enumerate().take(4) {
                let Some(TextureSource::Bitmap { bitmap, image, .. }) = t.map(|t| t.source) else {
                    continue;
                };
                let key = (stage, bitmap, image);
                let states = match native_render::engine_states::apply_static(imp, &material.inputs) {
                    Ok(applied) => applied.stage_states,
                    // States the engine drives per draw keep the pass on
                    // the guest; the pass's own states still give the bias.
                    Err(_) => imp.stage_states.clone(),
                };
                let signed = states.get(stage).map_or([false; 4], |s| {
                    native_render::program::signed_channels(s.color_sign)
                });
                let biases = biases.entry(key).or_default();
                if !biases.contains(&signed) {
                    biases.push(signed);
                }
            }
        }
    }
    // Decode each image the structure's lit materials name and upload it
    // with its biases now, behind the load screen: a first bind then takes
    // its texture, with no decode and no pixels held on the CPU.
    let mut warmed = Vec::with_capacity(biases.len());
    warmed.extend(biases.keys().copied());
    warmed.sort_unstable_by_key(|&(_, bitmap, image)| (bitmap.0, image));
    for key in warmed {
        let (stage, bitmap, image) = key;
        if let Some((decoded, _)) = light_image(map, files, bitmap, image as usize, stage, &palettes[stage]) {
            let name = format!("stage {stage} bitmap {:#010x} image {image}", bitmap.0);
            let source = reader.decode(bitmap, image, stage, palettes[stage].clone());
            let stage_image = StageImage::held(name, decoded, source);
            stage_image.warm(device, queue, &biases[&key]);
            images.insert(key, stage_image);
        }
    }
    let (clusters, unread) = residency::structure_parts(world, &lit_shaders, &materials);
    let (normalization, attenuation) = light_textures(map, lib.metadata(), files);
    let gels = gels(map, &lib, files);
    logging::debug!(
        target: "native_lights", "{} resident lit structure parts, {unread} structure parts with unread materials, {} vertex programs, {} stage images, {} gels",
        clusters.len(),
        microcode.len(),
        images.len(),
        gels.len()
    );
    Some(LightsWorld {
        resolver: materials::Resolver::new(lib, microcode),
        materials,
        clusters,
        placements: world.placements.iter().copied().collect(),
        images: Arc::new(images),
        palettes: palettes.clone(),
        gels,
        normalization,
        attenuation,
    })
}

/// The gels of the map's light definitions (`ligh +0x7c`), image 0 each,
/// and the headlights' soft disc (`native_render::headlights::GEL`).
fn gels<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    lib: &ShaderLibrary,
    files: &mut assets::ResourceFiles,
) -> HashMap<u32, Image> {
    let datums: Vec<u32> = map
        .tags()
        .iter()
        .filter(|t| t.group.0 == *b"ligh")
        .filter_map(|t| t.location.as_ref().map(|l| l.address))
        .filter_map(|a| {
            let b = lib
                .metadata()
                .bytes(a.wrapping_add(engine::light_passes::DEFINITION_GEL), 4)
                .ok()?;
            Some(u32::from_le_bytes(b.try_into().ok()?))
        })
        .filter(|&d| d != u32::MAX)
        .collect();
    let mut out = HashMap::new();
    for d in datums {
        if !out.contains_key(&d)
            && let Some((i, _)) = light_image(map, files, TagId(d), 0, 0, &None)
        {
            out.insert(d, i);
        }
    }
    // The soft disc a gel-less headlight's beam projects under Dynamic
    // (docs/engine/native-render/lighting/headlights.md): the renderer's
    // own, under a datum no tag has, never another tag's bitmap.
    out.insert(native_render::headlights::GEL, native_render::headlights::gel_image());
    out
}

/// Owned when the light is prepared, including the world whose index
/// buffer the ranges address. Issuing or replaying a run never reads the list or resolves a
/// material a second time.
#[derive(Clone)]
struct PreparedLight {
    ready: Arc<Ready>,
    constants: native_render::lights::LightConstants,
    draws: Vec<Planned>,
    scissor: [u32; 4],
    binding: Option<Binding>,
    /// The shadow block for `c[40..48]` of a shadowed light's casters and
    /// receivers (`0x00048ee0`); lit draws and layer 14 leave it out.
    projection: Option<[u32; native_render::shadow_look::PROJECTION_DWORDS]>,
    /// A caster run's shadow map size in target 9's guest texels: the run
    /// draws in that viewport of target 9 ([`host::shadow`]).
    caster_map: Option<(u32, u32)>,
    /// A receiver run's map, frozen by its light's caster run before it.
    frozen: Option<host::shadow::Frozen>,
    /// The datum of the light whose receivers these are, in Lighting
    /// Dynamic: they look the light up in the frame's local shadows
    /// ([`native_render::local_shadows::published`]) instead of a map.
    local: Option<u32>,
    /// The device's fog words at the light's call
    /// ([`crate::native_fog_glue::device_fog_words`]), which a pass that
    /// reads the fog register resolves over its own
    /// ([`LightProgram::fog_unit`]).
    fog_words: [Option<u32>; 7],
    /// Hardware `c[18]` at the light's call, the material bank's row
    /// ([`crate::native_objects_glue::bank_row18`]), for a caster that
    /// reads it ([`LightProgram::reads_c18`]).
    c18: Option<[u32; 4]>,
}

impl PreparedLight {
    /// What `program` reads of the device at this light's call
    /// ([`device_for`]).
    fn device(&self, program: &LightProgram) -> native_render::light_gpu::LightDevice {
        device_for(program, &self.fog_words, self.c18).unwrap_or_default()
    }

    /// Whether a draw's program samples render target 1.
    fn samples_target1(&self) -> bool {
        self.draws.iter().any(|p| {
            let program = &p.compiled.program;
            program.stages.iter().zip(program.dims).any(|(s, d)| *s == LightStage::Target1 && d.is_some())
        })
    }

    /// `p`'s draw with `compiled`, one of its program's variants
    /// ([`Compiled::edge`], `Compiled::local`), and the light's record in
    /// the frame of local shadows when `compiled` looks one up.
    fn draw<'a>(
        &'a self,
        p: &'a Planned,
        compiled: &'a Compiled,
        local: Option<native_render::light_gpu::LocalDraw<'a>>,
        target_view: Option<&'a wgpu::TextureView>,
    ) -> LightDraw<'a> {
        let c = &self.constants;
        let inputs = LightInputs::from_constants(c);
        LightDraw {
            program: &compiled.program,
            gpu: &compiled.gpu,
            device: self.device(&compiled.program),
            cull: p.cull(),
            sample: p.sample.as_ref(),
            colours: [inputs.colour_a, inputs.colour_b],
            frame: &c.frame,
            projection: self.projection.as_ref(),
            gel: c.gel,
            gel_view: None,
            target_view,
            gel_scale: self.binding.map(Binding::tex_scale),
            shadow_map: None,
            local,
            ranges: &p.ranges,
            placement: p.placement.as_ref(),
            model: None,
        }
    }
}

/// Intersect in guest pixels, after the guest projected and rounded its
/// light rectangle. Use half-open edges, including offset viewports.
fn intersect_scissor([x, y, w, h]: [u32; 4], (vx, vy, vw, vh): (u32, u32, u32, u32)) -> [u32; 4] {
    let (left, top) = (x.max(vx), y.max(vy));
    [
        left,
        top,
        x.saturating_add(w)
            .min(vx.saturating_add(vw))
            .saturating_sub(left),
        y.saturating_add(h)
            .min(vy.saturating_add(vh))
            .saturating_sub(top),
    ]
}

fn scale_scissor(rect: [u32; 4], guest: (u32, u32), target: (u32, u32)) -> Option<[u32; 4]> {
    let scale = gfx::raster::RenderScale::between(guest, target)?;
    let [x, y, w, h] = rect;
    if w == 0 || h == 0 {
        return Some([0; 4]);
    }
    if x.checked_add(w)? > guest.0 || y.checked_add(h)? > guest.1 {
        return None;
    }
    Some(scale.rect(x, y, w, h))
}

/// A light pass's GPU work is still being made, not refused: a pipeline
/// compiling or a texture group whose gel or bitmap has yet to upload
/// (`LightSet::draws`: "incomplete GPU resources"), or
/// a pass whose material its upload worker holds ("light pass busy").
/// The light draws nothing this frame and draws once they are made.
fn gpu_pending(why: &str) -> bool {
    matches!(why, "incomplete GPU resources" | "light pass busy")
}

/// One light's draws, appended as packets to the pass open on its
/// attachments with the light passes' cached pipelines and texture groups
/// and resident uniforms.
struct RunPass {
    light: PreparedLight,
    /// Which Lighting values draw the pass ([`Draws`]).
    draws: Draws,
    /// The light datum whose outcome takes this stage's GPU record
    /// (`render_bridge::native_lights::outcome::record_gpu`), for a light
    /// of the game's the host traced.
    trace: Option<u32>,
}

/// The Lighting values a light pass draws under, by a `RunPass`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Draws {
    /// Every value.
    Every,
    /// A glow light's (docs/engine/native-render/lighting/glow-lights.md)
    /// or a renderer-made light's (plasma, shield flash): frames whose
    /// Lighting emits glow alone (`Stage::glow_light`,
    /// `native_render::glow_lights`, Dynamic).
    Glow,
    /// A beam's gel program, the flashlight's spot
    /// (docs/engine/native-render/lighting/flashlight-spot.md) or a
    /// headlight's (docs/engine/native-render/lighting/headlights.md):
    /// Dynamic alone, as a glow light's.
    Spot,
    /// A light the host makes (the Forge monitors' bodies,
    /// `scene_step::set_host_lights`): the game made none of them, so
    /// frames whose Lighting emits glow alone draw it.
    Host,
    /// The retail program a beam (spot or headlight) replaces: every frame but Dynamic's
    /// (`Stage::campaign_evolved_replaced`).
    Replaced,
}

impl Draws {
    /// Whether the game made no such light: drawn only in frames whose
    /// Lighting emits glow (`native_render::glow_lights::skips`).
    fn beyond_the_game(self) -> bool {
        matches!(self, Draws::Glow | Draws::Spot | Draws::Host)
    }

    /// Its name in `sim.lights`' `host` stages.
    fn name(self) -> &'static str {
        match self {
            Draws::Every => "every",
            Draws::Glow => "glow",
            Draws::Spot => "spot",
            Draws::Host => "host",
            Draws::Replaced => "replaced",
        }
    }
}

impl RunPass {
    fn new(light: PreparedLight) -> Self {
        Self { light, draws: Draws::Every, trace: None }
    }

    /// A glow light's pass (docs/engine/native-render/lighting/glow-lights.md).
    fn glow(light: PreparedLight) -> Self {
        Self { light, draws: Draws::Glow, trace: None }
    }
}

impl Stage for RunPass {
    fn set_model_rows(&mut self, rows: &[frame_scene::Row]) {
        for model in self.light.draws.iter_mut().filter_map(|draw| draw.model.as_mut()) {
            let range = model.scene_rows.start as usize..model.scene_rows.end as usize;
            model.rows.clear();
            model.rows.extend_from_slice(&rows[range]);
        }
    }

    fn set_aux_depth(&mut self, swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {
        for model in self.light.draws.iter_mut().filter_map(|draw| draw.model.as_mut()) {
            model.aux_shown = model.aux_depth.and_then(|a| swaps.iter().find(|(sealed, _)| *sealed == a).map(|(_, drawn)| *drawn));
        }
    }

    fn name(&self) -> &'static str {
        "lights"
    }

    fn glow_light(&self) -> bool {
        self.draws.beyond_the_game()
    }

    fn campaign_evolved_replaced(&self) -> bool {
        self.draws == Draws::Replaced
    }

    /// Render target 1, sampled in place, for a pass with a stage on
    /// engine texture 2 or 3 (`LightStage::Target1`).
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        self.light.samples_target1().then_some(frame_types::TargetRef::Game(1)).into_iter().collect()
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md)
    /// when every pass of the light reads its eye through the eye block and
    /// its multiview pipelines are made: until then the eyes are walked
    /// apart. A local receiver under Dynamic lighting also reads the sun's
    /// block, which the run's world stage writes for both eyes
    /// ([`native_render::stereo::single_pass::sun_block_stereo`]). Render
    /// target 1 sampled in place is a layered peek: the frame graph copies
    /// both eyes' target 1 into its two layers and the pass reads the eye's
    /// layer (`PixelOptions::layered`). Stays per
    /// eye: a shader gel's target, a
    /// shadow sequence (its caster run draws on target 9, its receivers
    /// compare the map it froze), the light probe, and a first-person part
    /// (its auxiliary depth puts its own `c[0..3]` in the uniforms).
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        lighting: native_render::lighting::Lighting, sharp_shadows: bool,
    ) -> bool {
        let light = &self.light;
        if light.draws.is_empty()
            || light.binding.is_some()
            || light.caster_map.is_some()
            || light.frozen.is_some()
            || native_render::light_probe::armed()
            || light.draws.iter().any(|p| p.model.as_ref().is_some_and(|m| m.aux_depth.is_some()))
        {
            return false;
        }
        let receiving = light.local.is_some();
        let sun = lighting == native_render::lighting::Lighting::Dynamic && native_render::stereo::single_pass::sun_block_stereo();
        let _multiview = native_render::program::multiview_scope();
        light.draws.iter().all(|p| {
            let compiled = match p.compiled.local.as_ref().filter(|_| receiving) {
                Some(local) if sun => &**local,
                Some(_) => return false,
                None => &**p.compiled.edge(sharp_shadows),
            };
            let layout = match &p.model {
                Some(m) => match m.geometry(device) {
                    Some(geometry) => Some(geometry.layout),
                    None => return false,
                },
                None => None,
            };
            let Ok(mut gpu) = compiled.gpu.try_lock() else { return false };
            gpu.stereo_ready(device, color, depth, p.cull(), layout)
        })
    }

    /// [`Self::record`] for both eyes: the same packets, drawn by the
    /// multiview pipelines in the pass the frame graph opens on the
    /// two-layer targets.
    fn record_stereo(&mut self, t: &gfx::external::ExternalAttachments, view: &native_render::program::ViewInputs) -> StageWork {
        let _multiview = native_render::program::multiview_scope();
        self.record(t, view)
    }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &native_render::program::ViewInputs) -> StageWork {
        let result = self.draws(t, view);
        // `sim.lights`' `host` stage record (render_bridge::native_lights::outcome).
        if let Some(handle) = self.trace {
            let text = match &result {
                Ok(d) => format!("drawn {}", d.packets.len()),
                Err(why) if gpu_pending(why) => format!("pending: {why}"),
                Err(why) => format!("gap: {why}"),
            };
            render_bridge::native_lights::outcome::record_gpu(handle, self.draws.name(), text);
        }
        match result {
            Ok(draws) => self.probed(t, view, draws),
            Err(why) if gpu_pending(why) => StageWork::Draws(gfx::external::ExternalDraws {
                ranges: 0,
                packets: Vec::new(),
                discards: false,
                writes: Vec::new(),
            }),
            Err(why) => {
                log_gap(format_args!("{why}"));
                StageWork::Draws(gfx::external::ExternalDraws {
                    ranges: 0,
                    packets: Vec::new(),
                    discards: false,
                    writes: Vec::new(),
                })
            }
        }
    }
}

impl RunPass {
    /// The scissor cut to the view's rect and scaled to the target's
    /// texels. A caster run draws in its map's viewport of target 9
    /// instead ([`host::shadow::caster_view`]); a receiver run samples the
    /// map its light's caster run froze.
    fn draws(
        &self,
        t: &gfx::external::ExternalAttachments,
        request: &native_render::program::ViewInputs,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        self.draws_for(t, request, None).map(|(draws, _)| draws)
    }

    /// [`Self::draws`], or for the light probe's copy
    /// (`native_render::light_probe`): `probe` is the scratch target the
    /// pipelines are prepared for in place of the view's colour and the
    /// layer to draw (`None`: every layer). A probe leaves out the draws
    /// that write depth or stencil and counts them (the second answer).
    fn draws_for(
        &self,
        t: &gfx::external::ExternalAttachments,
        request: &native_render::program::ViewInputs,
        probe: Option<(&wgpu::TextureView, Option<usize>)>,
    ) -> Result<(gfx::external::ExternalDraws, u32), &'static str> {
        let (request, clip) = match self.light.caster_map {
            Some(map) => {
                let view = host::shadow::caster_view(request, map);
                let (w, h) = map;
                (view, gfx::external::PixelRect { x: 0, y: 0, width: w, height: h })
            }
            None => {
                let rect = crate::native_world_glue::view_rect(request);
                let [x, y, width, height] = intersect_scissor(self.light.scissor, rect);
                let clip = gfx::external::PixelRect { x, y, width, height }
                    .projected_x(rect, crate::native_world_glue::projection_factor());
                (*request, clip)
            }
        };
        let scissor = scale_scissor(
            [clip.x, clip.y, clip.width, clip.height],
            request.guest_size,
            t.size,
        )
        .ok_or("unsupported scissor scale")?;
        let view = ViewInputs { size: t.size, ..request };
        // A shader gel's layers sample target 13, which only a scene
        // light's sequence draws into.
        if self.light.binding.is_some() {
            return Err("a shader gel's layers outside its light's sequence");
        }
        let frozen = match &self.light.frozen {
            Some(frozen) => Some(frozen.get().ok_or("no caster map frozen before the receivers")?),
            None => None,
        };
        // A local receiver (Lighting Dynamic) draws where its light has a
        // record in the frame the view's world stage published; a light
        // that found no layer, or a view with no frame, is lit: its
        // receivers draw nothing.
        let published = match (self.light.local, t.lighting) {
            (Some(handle), gfx::external::Lighting::Dynamic) => native_render::local_shadows::published(&t.device)
                .and_then(|frame| frame.slot(handle).map(|slot| (frame, slot))),
            _ => None,
        };
        let receiving = self.light.local.is_some();
        // Render target 1 as the frame graph sampled it for this stage
        // (`Stage::samples`); it is never one of the stage's attachments.
        let target_one = if self.light.samples_target1() {
            let level = t.sampled.first().and_then(Option::as_ref).ok_or("light render target 1 unavailable")?;
            if level.view.texture() == t.color.texture() || level.view.texture() == t.depth.texture() {
                return Err("light render target 1 is an attachment");
            }
            // As the layered stage its program reads (`PixelOptions::layered`):
            // the target's one layer, or both eyes' in a stereo run.
            Some(&level.layers)
        } else {
            None
        };
        // The live light switches (`render.toggle` `light.*`,
        // native_render::light_toggles): one light, or a layer of them.
        let origin = [self.light.constants.frame[0], self.light.constants.frame[1], self.light.constants.frame[2]];
        let (number, new) = native_render::light_toggles::ordinal(origin);
        // A glow light's number: `render.pick` names it with source `glow`.
        if self.draws == Draws::Glow {
            native_render::glow_lights::mark(number);
        }
        // One line a light is a log of the whole level (a moving light adds
        // one a frame, to 4096): `render.lights` lists the numbers; this
        // line is for `H2_NATIVE_VERBOSE` alone.
        if new && hooks::native_verbose() {
            logging::info!(
                target: "native_lights",
                "light {number} at ({}, {}, {}): render.toggle light.skip{number}",
                f32::from_bits(origin[0]),
                f32::from_bits(origin[1]),
                f32::from_bits(origin[2]),
            );
        }
        let light_on = native_render::light_toggles::light_drawn(number);
        let draws: Vec<_> = self
            .light
            .draws
            .iter()
            .filter(|p| light_on && native_render::light_toggles::layer_drawn(p.layer))
            .filter(|p| probe.is_none_or(|(_, layer)| layer.is_none_or(|l| l == p.layer)))
            .filter_map(|p| {
                let (compiled, local) = match (receiving, p.compiled.local.as_ref()) {
                    (true, Some(program)) => match &published {
                        Some((frame, slot)) => {
                            (&**program, Some(native_render::light_gpu::LocalDraw { frame, slot: *slot }))
                        }
                        None => return None,
                    },
                    _ => (&**p.compiled.edge(t.sharp_shadows), None),
                };
                let mut draw = self.light.draw(p, compiled, local, target_one);
                draw.shadow_map = frozen.as_ref();
                if let Some(m) = &p.model {
                    match m.geometry(&t.device) {
                        Some(geometry) => draw.model = Some(geometry),
                        None => return Some(Err("model light part unavailable")),
                    }
                }
                Some(Ok(draw))
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        let mut draws = draws;
        let mut skipped = 0;
        if probe.is_some() {
            let before = draws.len();
            draws.retain(|d| !d.program.state.depth_write && d.program.state.stencil.is_none());
            skipped = (before - draws.len()) as u32;
        }
        if draws.is_empty() && receiving {
            return Ok((
                gfx::external::ExternalDraws {
                    ranges: 0,
                    packets: Vec::new(),
                    discards: false,
                    writes: Vec::new(),
                },
                skipped,
            ));
        }
        let target = LightTarget {
            device: &t.device,
            queue: &t.queue,
            uploads: &t.uploads,
            color: probe.map_or(&t.color, |(scratch, _)| scratch),
            color_format: t.color_format,
            depth: &t.depth,
            depth_format: t.depth_format,
            size: t.size,
        };
        let mut gpu = self.light.ready.gpu();
        let drawn = gpu.as_mut().ok_or("world upload failed")?.prepare_lights(&target, scissor, &view, &draws)?;
        Ok((drawn, skipped))
    }

    /// This light's number, as `render.toggle light.skip<N>` and the light
    /// probe name it.
    fn number(&self) -> u32 {
        let f = &self.light.constants.frame;
        native_render::light_toggles::ordinal([f[0], f[1], f[2]]).0
    }

    /// `draws` as the stage's work: as it is, or while the light probe
    /// (`render.pick` with `lights`, `render.lights.mask`) is armed for
    /// this frame, the stage's own pass followed by the probe's copies of
    /// this light's draws into a scratch target (native_render::light_probe).
    fn probed(
        &self,
        t: &gfx::external::ExternalAttachments,
        view: &native_render::program::ViewInputs,
        draws: gfx::external::ExternalDraws,
    ) -> StageWork {
        use native_render::light_probe::{self, Request};
        if !light_probe::armed() || self.light.caster_map.is_some() || !draws.writes.is_empty() {
            return StageWork::Draws(draws);
        }
        let Some(begun) = light_probe::begin(&t.device, t.size, t.color_format) else {
            return StageWork::Draws(draws);
        };
        let number = self.number();
        if matches!(begun.request, Request::Mask { light } if light != number) {
            return StageWork::Draws(draws);
        }
        let layers: &[Option<usize>] = match begun.request {
            Request::Point { .. } => &[Some(native_render::light_toggles::LAYER_DIFFUSE), Some(native_render::light_toggles::LAYER_SPECULAR)],
            Request::Mask { .. } => &[None],
        };
        let mut groups = Vec::new();
        let mut skipped = 0;
        for &layer in layers {
            // A layer with no draws, or one the probe cannot prepare yet
            // (a pipeline for the scratch is the view's own), is left out.
            if let Ok((copy, n)) = self.draws_for(t, view, Some((&begun.scratch, layer))) {
                skipped += n;
                groups.push((layer.map_or(0, |l| l as u8), copy.packets));
            }
        }
        light_probe::skipped(skipped);
        let Some(probe) = light_probe::pass(number, &t.depth, groups) else {
            return StageWork::Draws(draws);
        };
        let (color, depth) = (t.color.clone(), t.depth.clone());
        let stencil = t.depth_format.has_stencil_aspect();
        let (ranges, mut own, passes, issued) = (draws.ranges, draws.packets, 1 + probe.passes(), probe.draws());
        // A split view's own draws stay in its window.
        if let Some(w) = t.window {
            own.iter_mut().for_each(|p| p.intersect_scissor(w));
        }
        let count = own.len() + issued;
        StageWork::Encoded(gfx::external::ExternalEncoded {
            ranges,
            draws: count,
            passes,
            commands: Box::new(move |encoder| {
                if !own.is_empty() {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("lights"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &color,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &depth,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                            stencil_ops: stencil.then_some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    if let Err(e) = gfx::renderer::encode_in_pass(&mut pass, &own) {
                        logging::error_once!(target: "native_lights", "light pass packets: {e}; the pass is dropped");
                    }
                }
                probe.commands(encoder);
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_light_the_game_did_not_make_is_skipped_under_retail() {
        use native_render::lighting::Lighting;
        for d in [Draws::Glow, Draws::Spot, Draws::Host] {
            assert!(native_render::glow_lights::skips(d.beyond_the_game(), Lighting::Retail), "{d:?}");
            assert!(!native_render::glow_lights::skips(d.beyond_the_game(), Lighting::Dynamic), "{d:?}");
            assert!(!native_render::glow_lights::skips(d.beyond_the_game(), Lighting::Dynamic), "{d:?}");
        }
        assert!(!Draws::Every.beyond_the_game() && !Draws::Replaced.beyond_the_game());
    }

    use super::*;

    /// A light pass that sets no `CULLMODE` draws with the layer setup's
    /// (`0x0001bbf0`: clockwise, so a front-face cull), then with what the
    /// last pass that sets it left; each layer starts over, and a pass that
    /// sets its own cull has none inherited.
    #[test]
    fn a_light_pass_inherits_the_layer_setup_s_cull_then_the_last_one_set() {
        let state = native_render::base_look::state();
        let mut back = state;
        back.primitive.cull_mode = Some(wgpu::Face::Back);
        back.primitive.front_face = wgpu::FrontFace::Ccw;
        let start = native_render::fog_gpu::RunningCull::layer_start().current();
        assert_eq!(start.0, Some(wgpu::Face::Front));
        let passes = [
            (11, true, &state),
            (11, false, &back),
            (11, true, &state),
            (12, true, &state),
        ];
        let culls = inherited_culls(passes.into_iter());
        assert_eq!(culls, vec![Some(start), None, Some((Some(wgpu::Face::Back), wgpu::FrontFace::Ccw)), Some(start)]);
    }

    /// A part whose pass cannot be read costs that part: its light's other
    /// parts draw. Loading, missing or unsupported state still ends the
    /// light, as before.
    #[test]
    fn a_refused_part_is_skipped_and_other_errors_end_the_light() {
        assert_eq!(skip_refused(Ok(3)).unwrap(), Some(3));
        let refused = Keep::Refused("shadow vertex program reads unsupplied c[18]".into());
        assert_eq!(skip_refused::<u8>(Err(refused)).unwrap(), None);
        for why in [Keep::MaterialPending, Keep::NoMaterial, Keep::Unsupported("a light scissor from the device")] {
            assert!(skip_refused::<u8>(Err(why)).is_err());
        }
    }

    #[test]
    fn a_pass_whose_gpu_work_is_still_being_made_waits_and_other_refusals_do_not() {
        assert!(gpu_pending("incomplete GPU resources"));
        assert!(gpu_pending("light pass busy"));
        for why in ["no light ranges", "light index range unavailable", "tiled draw lights differ"] {
            assert!(!gpu_pending(why), "{why}");
        }
        // A material its upload worker holds is loading, drawn a frame later.
        assert!(Keep::Loading("a light material its upload holds").loading());
        assert!(
            scene_drawn::<()>(Err(Keep::Loading("a light material its upload holds"))).is_none()
        );
        // An image the load did not make never arrives: a refusal by name.
        assert!(!Keep::Unloaded("stage bitmap").loading());
        // A refusal (a stage that addresses the border, say) is a logged
        // gap that draws nothing, never a panic.
        for why in [
            Keep::Unloaded("stage bitmap"),
            Keep::Refused("stage 3 addresses the border".into()),
            Keep::Unsupported("a light scissor from the device"),
        ] {
            assert!(scene_drawn::<()>(Err(why)).is_none());
        }
    }

    fn level(face: u32, level: u32, depth: u32) -> assets::bitmap::Level {
        assets::bitmap::Level {
            face,
            level,
            width: 2,
            height: 2,
            depth,
            rgba: vec![face as u8; (16 * depth) as usize],
        }
    }

    /// A synthetic metadata region at virtual `base`, zeroes but `words`.
    fn metadata(base: u32, len: usize, words: &[(u32, u32)]) -> tags::shader::Metadata {
        let mut b = vec![0u8; len];
        for &(a, v) in words {
            let o = (a - base) as usize;
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        tags::shader::Metadata::new(base, b)
    }

    #[test]
    fn static_light_textures_reuse_the_decode_until_the_source_changes() {
        use gfx::{
            D3DFormat,
            texture::{TextureDesc, TextureKind},
        };
        let desc = TextureDesc::new(D3DFormat::Al8, TextureKind::Volume, 2, 2, 2, 1);
        let image = |_: &TextureDesc, bytes: &[u8]| {
            LayeredImage::volume(2, 2, 2, vec![bytes[0]; 32])
                .ok_or_else(|| "wrong volume shape".into())
        };
        let mut slot = None;
        let a = cached_light_texture(&mut slot, desc.clone(), vec![42], image).unwrap();
        let b = cached_light_texture(&mut slot, desc.clone(), vec![42], |_, _| {
            panic!("decoded twice")
        })
        .unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let c = cached_light_texture(&mut slot, desc, vec![43], image).unwrap();
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!((a.image().rgba[0], c.image().rgba[0]), (42, 43));
    }

    #[test]
    fn the_light_bitmaps_come_from_matgs_rasterizer_block_through_the_metadata() {
        // `0x00022590`: count at matg +0x108, the first element's address
        // at +0x10c; `0x00019530` reads datums at the element's +0xc
        // (texture 1) and +4 (texture 9), each a tag reference's datum.
        assert_eq!(
            (RASTERIZER_DATA, NORMALIZATION_DATUM, ATTENUATION_DATUM),
            (0x108, 0xc, 4)
        );
        let base = 0x8000_0000;
        let matg = base + 0x200;
        let element = base + 0x800;
        let bitm = map::FourCC(*b"bitm").as_u32();
        let mut words = vec![
            (matg + 0x108, 1),
            (matg + 0x10c, element),
            // The next field: reading the block one word late took this
            // for the elements' address (and the address for the count).
            (matg + 0x110, 0x40),
            (element, bitm),
            (element + 4, 0xe000_0009),
            (element + 8, bitm),
            (element + 0xc, 0xe000_0001),
        ];
        let meta = metadata(base, 0x1000, &words);
        assert_eq!(
            matg_light_bitmaps(&meta, matg),
            (Some(TagId(0xe000_0001)), Some(TagId(0xe000_0009)))
        );
        // An object's lightmap stage: the element's +0x64 (0x00018d1f).
        let read = |a: u32, n: usize| meta.bytes(a, n).ok().map(<[u8]>::to_vec);
        assert_eq!(
            rasterizer_bitmap(&read, matg, 0x64),
            Some(TagId(0)),
            "an unwritten word reads as datum 0, as the game reads it"
        );
        // A null reference: datum -1.
        words.push((element + 0x60, bitm));
        words.push((element + 0x64, u32::MAX));
        let meta = metadata(base, 0x1000, &words);
        let read = |a: u32, n: usize| meta.bytes(a, n).ok().map(<[u8]>::to_vec);
        assert_eq!(rasterizer_bitmap(&read, matg, 0x64), None, "a null datum");
        words.pop();
        words.push((element + 0x64, 0xe000_0064));
        let meta = metadata(base, 0x1000, &words);
        let read = |a: u32, n: usize| meta.bytes(a, n).ok().map(<[u8]>::to_vec);
        assert_eq!(
            rasterizer_bitmap(&read, matg, 0x64),
            Some(TagId(0xe000_0064))
        );
        // The tag's file offset is not a metadata address.
        assert_eq!(matg_light_bitmaps(&meta, 0x200), (None, None));
        // A null reference is no bitmap.
        words[6].1 = u32::MAX;
        assert_eq!(
            matg_light_bitmaps(&metadata(base, 0x1000, &words), matg),
            (None, Some(TagId(0xe000_0009)))
        );
        // An empty block names nothing, whatever its address says.
        words[0].1 = 0;
        assert_eq!(
            matg_light_bitmaps(&metadata(base, 0x1000, &words), matg),
            (None, None)
        );
        // An element outside the metadata does not read.
        words[0].1 = 1;
        words[1].1 = base + 0x2000;
        assert_eq!(
            matg_light_bitmaps(&metadata(base, 0x1000, &words), matg),
            (None, None)
        );
    }

    #[test]
    fn the_light_textures_take_the_shapes_the_bitmap_decode_gives() {
        use gfx::D3DFormat;
        use gfx::texture::{TextureDesc, TextureKind};
        // A swizzled X8R8G8B8 cube (an Xrgb8888 cube bitmap's descriptor),
        // 4x4 with three levels, each face's level 0 filled with its number.
        let desc = TextureDesc::new(D3DFormat::X8R8G8B8, TextureKind::Cube, 4, 4, 1, 3);
        let layout = desc.layout().unwrap();
        let mut data = vec![0u8; layout.total_size];
        for f in 0..6 {
            let at = f * layout.face_stride;
            data[at..at + layout.levels[0].size].fill(f as u8 + 1);
        }
        let levels = assets::bitmap::decode_bytes(&desc, &data).unwrap();
        assert_eq!(levels.len(), 18, "six faces of three levels, face-major");
        assert!(levels.iter().all(|l| l.depth == 1));
        let cube_levels = levels.clone();
        let c = layered(levels, TextureDim::Cube).expect("a cube");
        assert_eq!(
            (c.dim, c.width, c.height, c.layers, c.rgba.len()),
            (TextureDim::Cube, 4, 4, 6, 6 * 64)
        );
        for f in 0..6 {
            assert_eq!(c.rgba[f * 64], f as u8 + 1, "face {f} in its layer");
        }
        assert!(
            layered(cube_levels, TextureDim::D3).is_none(),
            "a cube is not a volume"
        );

        // A swizzled AL8 volume (an Ay8 volume bitmap's), 4x4x4, three levels.
        let desc = TextureDesc::new(D3DFormat::Al8, TextureKind::Volume, 4, 4, 4, 3);
        let data = vec![0x80u8; desc.layout().unwrap().total_size];
        let levels = assets::bitmap::decode_bytes(&desc, &data).unwrap();
        let shape: Vec<_> = levels
            .iter()
            .map(|l| (l.face, l.level, l.width, l.depth))
            .collect();
        assert_eq!(
            shape,
            vec![(0, 0, 4, 4), (0, 1, 2, 2), (0, 2, 1, 1)],
            "face 0 only, each level all its slices"
        );
        let volume_levels = levels.clone();
        let v = layered(levels, TextureDim::D3).expect("a volume");
        assert_eq!(
            (v.dim, v.width, v.height, v.layers, v.rgba.len()),
            (TextureDim::D3, 4, 4, 4, 4 * 64)
        );
        assert!(
            v.rgba.iter().all(|&b| b == 0x80),
            "AL8 decodes to (v, v, v, v)"
        );
        assert!(
            layered(volume_levels, TextureDim::Cube).is_none(),
            "a volume is not a cube"
        );
    }

    /// A decoded texel as the sampler returns it (R, G, B, A), whichever
    /// host format the decode chose.
    fn sampled(host: gfx::HostFormat, px: &[u8]) -> [u8; 4] {
        match host {
            gfx::HostFormat::Bgra8Unorm => [px[2], px[1], px[0], px[3]],
            gfx::HostFormat::Rgba8Unorm => [px[0], px[1], px[2], px[3]],
            h => panic!("{h:?}"),
        }
    }

    #[test]
    fn the_native_light_textures_hold_the_decoded_texels() {
        use gfx::D3DFormat;
        use gfx::texture::{TextureDesc, TextureKind};
        // The engine stages sample without D3DTSS_COLORSIGN (the combiner
        // expands with _bx2), so the decode takes no sign bits.
        let cases = [
            (
                TextureDesc::new(D3DFormat::X8R8G8B8, TextureKind::Cube, 4, 4, 1, 3),
                TextureDim::Cube,
            ),
            (
                TextureDesc::new(D3DFormat::Al8, TextureKind::Volume, 4, 4, 4, 3),
                TextureDim::D3,
            ),
        ];
        for (desc, dim) in cases {
            let len = desc.layout().unwrap().total_size;
            // Synthetic texels, all different nearby.
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let decoded = gfx::decode_texture(
                &desc,
                &data,
                None,
                gfx::DecodeOptions::default().with_color_sign(0),
            )
            .unwrap();
            let native = layered(assets::bitmap::decode_bytes(&desc, &data).unwrap(), dim)
                .expect("the shape");
            assert_eq!(
                1 + native.mips.len() as u32,
                desc.levels,
                "{dim:?}: the whole chain"
            );
            for l in &decoded.levels {
                let bytes = if l.level == 0 {
                    &native.rgba
                } else {
                    &native.mips[l.level as usize - 1]
                };
                assert_eq!(
                    native.level_size(l.level),
                    (
                        l.width,
                        l.height,
                        if dim == TextureDim::Cube { 6 } else { l.depth }
                    )
                );
                let layer = (l.width * l.height * l.depth * 4) as usize;
                let at = l.face as usize * layer;
                for (i, px) in l.data.chunks_exact(4).enumerate() {
                    let ours = &bytes[at + 4 * i..at + 4 * i + 4];
                    assert_eq!(
                        sampled(decoded.host, px),
                        [ours[0], ours[1], ours[2], ours[3]],
                        "{dim:?} face {} level {} texel {i}",
                        l.face,
                        l.level
                    );
                }
            }
        }
    }

    #[test]
    fn light_clip_intersects_guest_viewport_before_scaling() {
        let clip = intersect_scissor([7, 4, 8, 10], (9, 2, 8, 9));
        assert_eq!(clip, [9, 4, 6, 7]);
        assert_eq!(
            scale_scissor(clip, (20, 15), (60, 45)),
            Some([27, 12, 18, 21])
        );
        assert_eq!(
            scale_scissor(clip, (20, 15), (60, 40)),
            Some([27, 11, 18, 18])
        );
        let empty = intersect_scissor([17, 0, 2, 9], (9, 2, 8, 9));
        assert_eq!(scale_scissor(empty, (20, 15), (40, 30)), Some([0; 4]));
    }

    #[test]
    fn cube_and_volume_shapes_from_decoded_levels() {
        let faces: Vec<_> = (0..6)
            .flat_map(|f| [level(f, 0, 1), level(f, 1, 1)])
            .collect();
        let c = layered(faces, TextureDim::Cube).expect("six faces at level 0");
        assert_eq!((c.layers, c.rgba.len()), (6, 96));
        assert!(layered(vec![level(0, 0, 4)], TextureDim::Cube).is_none());
        let v = layered(vec![level(0, 0, 4), level(0, 1, 2)], TextureDim::D3)
            .expect("level 0's slices");
        assert_eq!((v.layers, v.rgba.len()), (4, 64));
        assert!(
            layered(vec![level(0, 1, 4)], TextureDim::D3).is_none(),
            "no level 0"
        );
    }
}
