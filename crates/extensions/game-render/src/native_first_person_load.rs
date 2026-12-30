//! Map-local models for the native first-person pass. This deliberately
//! owns a separate cache: the objects lane's cache and loader are read-only
//! to this lane, while `model_load`, `object_program` and `object_program_gpu`
//! provide the model, material and stream implementation, and
//! `native_objects_glue` the objects' supplies: their engine stages
//! (`object_engine_stages`), lightmap stage and vertex programs.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use engine::render::light_gather::first_person_items::{ModelPart, SectionParts};
use render_bridge::native_objects::{NativeSet, SetPart};
use map::TagId;
use native_render::gpu::Image;
use native_render::light_gpu::StaticLightTexture;
use native_render::load;
use native_render::model_load;
use native_render::object_lighting::ShaderValues;
use native_render::object_nodes::{Compression, decompression_rows};
use native_render::object_program_gpu::{
    LitBuild, LitMaterial, LitModelInput, LitObjects, LitSection, OVERRIDE_MATERIAL, lit_model, lit_overrides, override_sections,
};
use native_render::object_streams::{StreamData, StreamFormats};
use tags::model::RenderModelGeometry;

use crate::native_map::{self, NativeMap};
use crate::native_world_glue::{Raw, StageDecoder, StageImages, StagePalettes};
use native_render::stage_images::{LayeredImages, MapStageSource};

struct CpuModel {
    nodes: usize,
    arm_sides: Vec<Option<native_render::hand_pose::Side>>,
    body_rig: Option<Arc<native_render::hand_pose::body::BodyRig>>,
    arm_fingers: Vec<Option<native_render::hand_pose::FingerBone>>,
    node_maps: Vec<Vec<u8>>,
    section_parts: Vec<SectionParts>,
    lit: LitModelInput,
    normalization: Option<Arc<StaticLightTexture>>,
    /// The parts whose material is a stored Halo 3 shader, for the
    /// family's object pass (docs/games/h3/materials.md, "Object materials").
    h3: Vec<h3_render::objects::PartInput>,
}

#[derive(Default)]
pub struct Models {
    retire: OnceLock<native_map::RetireQueue>,
    pub lit: Mutex<Option<LitObjects>>,
    /// The Halo 3 family's object pass, its parts keyed by definition
    /// (`h3_render::objects`): the first person's native parts
    /// draw through it.
    pub h3: h3_render::objects::Shared,
    /// Upload-side sharing tables, separate from the render-side lock.
    uploads: Mutex<Option<LitObjects>>,
    pub palettes: Mutex<StagePalettes>,
    pub failed: Mutex<HashMap<u32, String>>,
    /// What the worker is doing (`vr.body`'s `load.phase`): empty while
    /// it sleeps, else `lane` (waiting for the models' load lane),
    /// `opening`, `loading 0x...`, or `stopped: ...`.
    pub phase: Mutex<String>,
    /// The tag each datum the worker left out resolved to
    /// (`native_map::tag_of`), as `group datum name`, or why none did.
    pub resolved: Mutex<HashMap<u32, String>>,
    /// How many asks for each datum the worker has answered (loaded or
    /// left out): [`send_again`] sends nothing while an ask is unanswered.
    pub answered: Mutex<HashMap<u32, u32>>,
}

impl Models {
    pub fn set_phase(&self, phase: impl Into<String>) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = phase.into();
    }
}

impl Drop for Models {
    fn drop(&mut self) {
        if let Some(send) = self.retire.take() {
            native_map::retire(send, timeline::setup::Stage::Objects, self);
        }
    }
}

pub struct MapState {
    pub name: String,
    pub generation: u64,
    pub map_generation: u64,
    pub models: Arc<Models>,
    pub set: Arc<NativeSet>,
    pub next: Option<(u64, Arc<NativeSet>)>,
    pub tried: HashSet<u16>,
    /// The definition each requested model was asked for by, by index: a
    /// live edit of its `mode` asks the worker for it again under the
    /// same key.
    pub requested: HashMap<u16, u32>,
    /// How often each model was sent to the worker, by index
    /// ([`send_again`]).
    pub sent: HashMap<u16, u32>,
    pub worker: Option<ModelWorker>,
}

/// The most times one model is sent to the worker in a load.
pub const MOST_SENDS: u32 = 2;

/// Whether `Host::want` sends a model it has sent `sends` times again: only
/// once the worker has answered every send (`answered`), the model is
/// neither in the live set (`loaded`) nor built and waiting (`pending`),
/// the map load is over (`map_loaded`), and it has gone fewer than
/// [`MOST_SENDS`] times. A model asked every frame while the worker is
/// busy, or during a map load, is sent once, never again and again.
pub fn send_again(sends: u32, answered: u32, loaded: bool, pending: bool, map_loaded: bool) -> bool {
    sends > 0 && answered >= sends && !loaded && !pending && map_loaded && sends < MOST_SENDS
}

pub struct ModelWorker {
    sender: mpsc::Sender<u32>,
    lifetime: Weak<()>,
}

impl ModelWorker {
    pub fn send(&self, model: u32) -> Result<(), mpsc::SendError<u32>> {
        self.sender.send(model)
    }

    pub fn running(&self) -> bool {
        self.lifetime.strong_count() != 0
    }
}

impl MapState {
    pub fn retire(mut self) {
        // Wake the idle worker before queueing the model payload.
        drop(self.worker.take());
        native_map::retire_owned(timeline::setup::Stage::Objects, self);
    }

    pub fn activate(&mut self, frame: u64) {
        if self.next.as_ref().is_some_and(|(finished, _)| frame > *finished)
            && let Some((_, set)) = self.next.take()
        {
            self.set = set;
        }
    }
}

/// The loader's last line, when it ends.
struct Summary {
    name: String,
    loaded: u32,
    refused: u32,
}

impl Drop for Summary {
    fn drop(&mut self) {
        let Self { name, loaded, refused } = self;
        if *refused == 0 {
            logging::info!(target: "native_first_person", "{name}: {loaded} models native");
        } else {
            logging::warn!(target: "native_first_person", "{name}: {loaded} models native, {refused} left out");
        }
    }
}

/// Starts this map generation's loader. The shared state owns the request
/// sender, so the worker holds only a weak reference to it.
pub fn spawn_worker(
    mut set: Arc<NativeSet>,
    models: Weak<Models>,
    state: Weak<Mutex<Option<MapState>>>,
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
    (device, queue): (wgpu::Device, wgpu::Queue),
    map_generation: u64,
) -> Option<ModelWorker> {
    let (tx, rx) = mpsc::channel::<u32>();
    let lifetime = Arc::new(());
    let worker = ModelWorker { sender: tx, lifetime: Arc::downgrade(&lifetime) };
    let name = set.map.clone();
    let worker_generation = set.generation;
    let watched = state.clone();
    let current = move || {
        map_generation == render_bridge::native_map_work::generation()
            && watched.upgrade().is_some_and(|state| {
                state.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                    .is_some_and(|state| state.generation == worker_generation)
            })
    };
    let mut summary = Summary { name: name.clone(), loaded: 0, refused: 0 };
    // Each batch is the first model asked for and every other already
    // waiting; a `Stop` ends the loader (and its summary line).
    let mut read_grips = false;
    let phase = {
        let models = models.clone();
        move |phase: String| {
            if let Some(models) = models.upgrade() {
                models.set_phase(phase);
            }
        }
    };
    background::serve("native-first-person load", rx, move |batch| {
        let _lifetime = &lifetime;
        let Summary { loaded, refused, .. } = &mut summary;
        {
            phase("lane".into());
            let Some(_load) = native_map::begin_load(timeline::setup::Stage::Objects, &current) else {
                phase("stopped: the map moved on while waiting for the load lane".into());
                return background::Flow::Stop;
            };
            let Some(models) = models.upgrade() else { return background::Flow::Stop };
            models.set_phase("opening");
            let _timer = timeline::setup::Stage::Objects.worker();
            let _scope = mem_watch::scope("native.first_person.load");
            if models.retire.get().is_none() {
                let Ok(retire) = native_map::retire_queue() else { return background::Flow::Stop };
                let _ = models.retire.set(retire);
            }
            // Use one map and decoded image cache for queued models. Both
            // belong to this batch and are released before the worker sleeps.
            let mut opened = match open(&name, palettes.clone(), formats.clone()) {
                Ok(opened) => opened,
                Err(e) => {
                    logging::warn!(target: "native_first_person", "{name}: map not opened ({e}); first person not drawn");
                    models.set_phase(format!("stopped: map not opened ({e})"));
                    return background::Flow::Stop;
                }
            };
            if !read_grips {
                // The stock is the package's grips, else the measured ones.
                let shipped = game_core::native_map::checkout_path(crate::vr_grip_package::DIR);
                let own = game_core::native_map::data_root().map(|root| content::own_vr::dir(&root));
                crate::vr_grip_package::install(&shipped, own.as_deref());
                crate::vr_tuning_package::install(&shipped, own.as_deref());
                Arc::make_mut(&mut set).weapon_grips = opened.map.tags().iter()
                    .filter(|t| t.group.0 == *b"weap")
                    .filter_map(|t| Some((t.id.0 as u16, native_render::hand_pose::stock_or_typical(t.name.as_deref()?))))
                    .collect();
                // The weapons this load names, for the live grip edit
                // (`vr.grip.set`): the path resolves to the datum here.
                native_render::hand_pose::publish_weapons(
                    &name,
                    worker_generation,
                    opened.map.tags().iter()
                        .filter(|t| t.group.0 == *b"weap")
                        .filter_map(|t| Some((t.name.as_deref()?.to_owned(), t.id.0 as u16))),
                );
                read_grips = true;
            }
            let mut uploads = models.uploads.lock().unwrap_or_else(|e| e.into_inner());
            let uploads = uploads.get_or_insert_with(|| LitObjects::new(&device));
            models.lit.lock().unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(|| uploads.empty_with_layout());
            let mut asked = HashSet::new();
            for definition in batch {
                if !current() {
                    models.set_phase("stopped: the map moved on");
                    return background::Flow::Stop;
                }
                models.set_phase(format!("loading {definition:#010x}"));
                // A model asked for again is a live edit's reload
                // (docs/apps/studio/realtime-edits.md, "The native refresh"): the
                // map is opened again, so the geometry is read as the raw
                // overlay serves it now.
                if !asked.insert(definition) {
                    match open(&name, palettes.clone(), formats.clone()) {
                        Ok(reopened) => opened = reopened,
                        Err(e) => {
                            logging::warn!(target: "native_first_person", "{name}: a live edit's map does not open ({e}); the model keeps its loaded geometry");
                            continue;
                        }
                    }
                }
                let result = load_model(&mut opened, definition).and_then(|cpu| {
                    let parts = set_parts(&cpu.lit);
                    if let Some(texture) = cpu.normalization {
                        uploads.set_normalization(&device, &queue, &texture);
                    }
                    if !uploads.add_model(&device, &queue, definition, cpu.lit) {
                        return Err("GPU refused the model's programs or textures".into());
                    }
                    // Its Halo 3 parts, in the family's pass; a reload's
                    // replace its last.
                    let mut h3 = models.h3.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(objects) = h3.as_mut() {
                        objects.remove_model(definition);
                    }
                    if !cpu.h3.is_empty() {
                        let objects = h3.get_or_insert_with(|| h3_render::objects::H3Objects::new(&device, &queue, crate::native_map::data_root()));
                        for why in objects.add_model(&queue, definition, cpu.h3) {
                            logging::warn!(target: "native_first_person", "{name}: mode {definition:#010x}: halo 3 part not drawn: {why}");
                        }
                    }
                    Ok((cpu.nodes, (cpu.arm_sides, cpu.body_rig, cpu.arm_fingers), cpu.node_maps, cpu.section_parts, parts))
                });
                // Flush writes even if a later program in the upload failed.
                queue.submit([]);
                match result {
                    Ok((nodes, (arm_sides, body_rig, arm_fingers), node_maps, section_parts, parts)) => {
                        let part_count = parts.len();
                        let next = Arc::make_mut(&mut set);
                        next.definitions.insert(definition as u16, nodes);
                        next.arm_sides.insert(definition, arm_sides);
                        match body_rig {
                            Some(rig) => next.body_rigs.insert(definition, rig),
                            None => next.body_rigs.remove(&definition),
                        };
                        next.arm_fingers.insert(definition, arm_fingers);
                        next.node_maps.insert(definition, node_maps);
                        next.section_parts.insert(definition, section_parts);
                        next.parts.retain(|&(model, _, _), _| model != definition as u16);
                        next.parts.extend(parts.into_iter().map(|((section, part), native)| {
                            ((definition as u16, section, part), native)
                        }));
                        {
                            let mut used = models.palettes.lock().unwrap_or_else(|e| e.into_inner());
                            for (saved, decoded) in used.iter_mut().zip(opened.decoder.used()) {
                                if decoded.is_some() {
                                    saved.clone_from(decoded);
                                }
                            }
                        }
                        {
                            let mut lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
                            let Some(lit) = lit.as_mut() else {
                                models.set_phase("stopped: no lit table");
                                return background::Flow::Stop;
                            };
                            if !uploads.move_model_into(definition, lit) {
                                logging::warn!(target: "native_first_person", "{name}: mode {definition:#010x} did not move into the lit table; the loader stops");
                                models.set_phase(format!("stopped: {definition:#010x} did not move into the lit table"));
                                return background::Flow::Stop;
                            }
                        }
                        {
                            let Some(state) = state.upgrade() else { return background::Flow::Stop };
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            let Some(current) = st.as_mut().filter(|s| {
                                s.generation == set.generation && s.map_generation == render_bridge::native_map_work::generation()
                            }) else {
                                models.set_phase("stopped: the map moved on");
                                return background::Flow::Stop;
                            };
                            models.failed.lock().unwrap_or_else(|e| e.into_inner()).remove(&definition);
                            current.next = Some((timeline::frames(), Arc::clone(&set)));
                        }
                        *models.answered.lock().unwrap_or_else(|e| e.into_inner()).entry(definition).or_default() += 1;
                        *loaded += 1;
                        if hooks::native_verbose() {
                            logging::warn!(
                                target: "native_first_person", "{name}: mode {definition:#010x}: {part_count} lit parts, {nodes} nodes ({loaded} models native, {refused} left out)"
                            );
                        }
                    }
                    Err(why) => {
                        let resolved = match native_map::tag_of(&opened.map, definition).map(|id| opened.map.tag(id)) {
                            Some(Ok(tag)) => format!(
                                "{} {:#010x} {}",
                                String::from_utf8_lossy(&tag.group.0),
                                tag.id.0,
                                tag.name.as_deref().unwrap_or("?")
                            ),
                            Some(Err(e)) => format!("unreadable ({e})"),
                            None => "no tag with its index".into(),
                        };
                        models.resolved.lock().unwrap_or_else(|e| e.into_inner()).insert(definition, resolved);
                        models.failed.lock().unwrap_or_else(|e| e.into_inner()).insert(definition, why.to_string());
                        *models.answered.lock().unwrap_or_else(|e| e.into_inner()).entry(definition).or_default() += 1;
                        *refused += 1;
                        // Always said: a model left out is never drawn,
                        // and `Host::want` faults on it.
                        logging::warn_once!(
                            target: "native_first_person",
                            key: u64::from(definition),
                            "{name}: definition {definition:#010x} left out ({why})"
                        );
                    }
                }
            }
            models.set_phase(String::new());
            background::Flow::Continue
        }
    }).ok()?;
    Some(worker)
}

/// Applies the images of one drain of live edits to `models`, the first-person
/// models of map `name` loaded at map generation `map_generation`
/// (docs/apps/studio/realtime-edits.md, "The native refresh"): each image is
/// decoded again, from the map file the raw overlay serves edited, at the
/// stages that sample it (through the palettes the load expanded
/// through), and its textures are rewritten in place. An image whose size,
/// levels or format changed keeps its pixels until the map reloads, and
/// says so.
pub fn refresh_images(
    name: &str, map_generation: u64, models: &Models, images: &[(TagId, u32)], queue: &wgpu::Queue,
) {
    let current = || map_generation == render_bridge::native_map_work::generation();
    if images.is_empty() || !current() {
        return;
    }
    let (mut map, files) = match native_map::open(name) {
        Ok(opened) => opened,
        Err(e) => {
            logging::warn!(target: "native_first_person", "{name}: a live edit's map does not open ({e}); the models keep their pixels");
            return;
        }
    };
    let mut raw = Raw(files);
    let palettes = models.palettes.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // Which stages sample each image, read under the lock; the decodes
    // run without it.
    let stages: Vec<((TagId, u32), Vec<usize>)> = {
        let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lit) = lit.as_ref() else { return };
        images.iter().map(|&(bitmap, image)| ((bitmap, image), lit.image_stages(bitmap, image))).collect()
    };
    let decoded: Vec<_> = stages
        .into_iter()
        .filter(|(_, at)| !at.is_empty())
        .map(|((bitmap, image), at)| {
            let pixels = native_render::stage_images::decode_stages(&mut map, &mut raw.0, &palettes, bitmap, image, &at);
            ((bitmap, image), pixels)
        })
        .collect();
    if decoded.is_empty() || !current() {
        return;
    }
    {
        let lit = models.lit.lock().unwrap_or_else(|e| e.into_inner());
        let Some(lit) = lit.as_ref() else { return };
        for ((bitmap, image), pixels) in &decoded {
            if let Err(why) = lit.rewrite_image(queue, *bitmap, *image, pixels) {
                logging::info!(
                    target: "native_first_person", "{name}: bitmap {:#010x} image {image} keeps its pixels until the map reloads ({why:?})",
                    bitmap.0
                );
            }
        }
    }
    queue.submit([]);
}

/// The native set's entries by the section and geometry part a record names.
fn set_parts(lit: &LitModelInput) -> Vec<((u16, u8), SetPart)> {
    lit.parts
        .iter()
        .map(|part| {
            let mut native = SetPart {
                shader: part.shader_tag as u16,
                ..SetPart::default()
            };
            for (implementation, slot) in part.implementations.iter().enumerate() {
                let Some((program, _)) = slot else {
                    continue;
                };
                native.implementations |= 1 << implementation;
                if lit
                    .programs
                    .get(*program)
                    .is_some_and(|program| program.pass.texaccum.contains(&true))
                {
                    native.texaccum |= 1 << implementation;
                }
            }
            ((part.section, part.part), native)
        })
        .collect()
}

struct Opened {
    map: NativeMap,
    raw: Raw,
    decoder: StageDecoder,
    images: StageImages,
    /// Cube and volume stage bitmaps, decoded whole (`MapStageSource`).
    layered: LayeredImages,
    metadata: tags::object::Metadata,
    lib: tags_material::ShaderLibrary,
    normalization: Option<Option<Arc<StaticLightTexture>>>,
    formats: Option<StreamFormats>,
    lightmap: Option<Result<Image, String>>,
    /// The shield overlay shaders' layer-15 passes, read at the first
    /// model ([`overlay_materials`]).
    overlays: Option<Vec<HashMap<u16, LitMaterial>>>,
}

fn open(
    name: &str,
    palettes: StagePalettes,
    formats: Option<StreamFormats>,
) -> Result<Opened, load::Error> {
    let (mut map, files) = native_map::open(name)?;
    let metadata = tags::object::Metadata::read(&mut map)?;
    let lib = tags_material::ShaderLibrary::with_metadata(&map, metadata.shader_view());
    Ok(Opened {
        map,
        raw: Raw(files),
        decoder: StageDecoder::new(palettes),
        images: StageImages::new(),
        layered: LayeredImages::new(),
        metadata,
        lib,
        normalization: None,
        formats,
        lightmap: None,
        overlays: None,
    })
}

/// The shaders the object visit draws the first person's arms again with
/// (the shield impact and overshield, `native_objects_glue::variant_overlay_shaders`;
/// docs/engine/native-render/objects/native-objects-first-person.md,
/// "Shield overlays"), each as the materials map `{OVERRIDE_MATERIAL:
/// shader}` with its layer-15 passes alone: a record names one in place
/// of its parts' materials, so each model compiles them over every part.
/// Read once per map.
fn overlay_materials(opened: &mut Opened) -> Vec<HashMap<u16, LitMaterial>> {
    if let Some(found) = opened.overlays.take() {
        return found;
    }
    let models: Vec<u32> = opened
        .map
        .tags()
        .iter()
        .filter(|t| t.group == map::FourCC(*b"hlmt"))
        .filter_map(|t| t.location.map(|l| l.address))
        .collect();
    let mut shaders: Vec<u32> =
        crate::native_objects_glue::variant_overlay_shaders(&opened.metadata, models.into_iter()).into_iter().collect();
    shaders.sort_unstable();
    let mut found = Vec::new();
    for shader in shaders {
        let mut lit = match lit_material(opened, TagId(shader)) {
            Ok(lit) => lit,
            Err(why) => {
                logging::warn!(target: "native_first_person", "shield overlay shader {shader:#010x} does not load: {why}");
                continue;
            }
        };
        lit.material.layers.retain(|l| !l.passes.is_empty() && l.layer == usize::from(OVERLAY_LAYER));
        if lit.material.layers.is_empty() {
            logging::warn!(target: "native_first_person", "shield overlay shader {shader:#010x} has no layer-{OVERLAY_LAYER} pass");
            continue;
        }
        found.push(HashMap::from([(OVERRIDE_MATERIAL, lit)]));
    }
    found
}

/// The layer a shield overlay draws in: the transparents', in the first
/// person's sorted pass `0x00040870`.
const OVERLAY_LAYER: u8 = 15;

fn material(opened: &mut Opened, shader: TagId) -> Option<tags_material::Material> {
    opened.lib.material(shader, None).ok()
}

fn lit_material(opened: &mut Opened, shader: TagId) -> Result<LitMaterial, String> {
    let material = material(opened, shader).ok_or("the material does not resolve")?;
    if opened.formats.is_none() {
        return Err("the game's stream formats do not read".into());
    }
    let lib = &opened.lib;
    let address = opened
        .map
        .tag(shader)
        .ok()
        .and_then(|tag| tag.location)
        .map(|location| location.address)
        .ok_or("its shader tag has no address")?;
    let values = lib
        .metadata()
        .bytes(address + SHADER_VALUES, 8)
        .map_err(|_| "its shader values do not read")?;
    let word = |offset: usize| {
        u32::from_le_bytes([
            values[offset],
            values[offset + 1],
            values[offset + 2],
            values[offset + 3],
        ])
    };
    Ok(LitMaterial {
        shader: ShaderValues {
            scalar_21: word(0),
            vector_24: word(4),
        },
        material,
        properties: native_render::layer_pass::instance_properties(lib, shader),
    })
}

const SHADER_VALUES: u32 = 0x44;

/// Loads one complete record model. Every section is built: the record key,
/// not the owner definition's default variant, selects the first-person
/// permutation and LOD. Each part publishes only the passes it compiles.
fn load_model(opened: &mut Opened, definition: u32) -> Result<CpuModel, load::Error> {
    let mode = native_map::tag_of(&opened.map, definition).ok_or("no such mode tag")?;
    let geometry = RenderModelGeometry::read_in(
        &mut opened.map, mode, &mut opened.raw, Some(&opened.metadata),
    )?;
    let nodes = geometry.nodes.len();
    if geometry.nodes.iter().any(|node| model_load::inverse_bind(&node.wire.unknown_028[..]).is_none()) {
        return Err("a node's inverse rest frame is not finite".into());
    }
    // The materials whose shader is a stored Halo 3 one, drawn by the
    // family's object pass; a model of them alone has no object programs.
    let mut h3_looks = HashMap::new();
    for (index, m) in geometry.materials.iter().enumerate() {
        match h3_render::world::H3Look::read(&opened.lib, m.shader.id) {
            Some(Ok(look)) => {
                h3_looks.insert(index as u16, look);
            }
            Some(Err(why)) => logging::warn!(target: "native_first_person", "mode {definition:#010x}: material {index}: {why}"),
            None => {}
        }
    }
    let h3 = crate::native_objects_glue::h3_parts(opened.formats.as_ref(), &geometry, &h3_looks);
    let mut rig = body_rig(&geometry);
    let drops = rig.as_ref().map(|rig| BodyDrops::new(rig, &geometry));
    if let (Some(rig), Some(drops)) = (rig.as_mut(), drops.as_ref()) {
        drops.set_cells(rig, &geometry);
    }
    let input = match compiled_parts(lit_parts(opened, &geometry, drops.as_ref())) {
        Ok(input) => input,
        Err(_) if !h3.is_empty() => LitModelInput::default(),
        Err(why) => return Err(why),
    };
    let normalization = opened.normalization.clone().flatten();
    Ok(CpuModel {
        nodes,
        arm_sides: geometry.nodes.iter().map(|n| n.name.as_deref().and_then(native_render::hand_pose::Side::from_node_name)).collect(),
        body_rig: rig.map(Arc::new),
        arm_fingers: geometry.nodes.iter().map(|n| n.name.as_deref().and_then(native_render::hand_pose::FingerBone::from_node_name)).collect(),
        node_maps: geometry.sections.iter().map(|section| section.node_map.clone()).collect(),
        section_parts: geometry.sections.iter().map(|s| SectionParts {
            has_subparts: !s.geometry.subparts.is_empty(),
            subparts: s.geometry.subparts.iter().map(|p| (p.first_index, p.index_count)).collect(),
            parts: s.geometry.parts.iter().map(|p| ModelPart {
                kind: p.kind,
                flags: p.flags,
                material: p.material,
                first_subpart: p.first_subpart as i16,
                subpart_count: p.subpart_count as i16,
                size: u32::from_le_bytes(p.raw[0x2c..0x30].try_into().expect("mode part is 0x48 bytes")),
                // A native family's shader (Halo 1's or Halo 3's) is never
                // read as a `shad` by the walk.
                native: geometry.materials.get(usize::from(p.material))
                    .is_some_and(|m| crate::native_objects_glue::is_family(&opened.lib, m.shader.id)),
            }).collect(),
        }).collect(),
        lit: input,
        normalization,
        h3,
    })
}

/// The model as the VR own body (`native_render::hand_pose::body::BodyRig`):
/// its nodes' names and parents, and its skin, every section's vertices
/// with their section node indices taken through the section's node map
/// to model nodes, as the palette's remap rows take them
/// (`render_bridge::native_scene_lists::setup::palette::fill`); a section
/// with no vertex nodes is rigid on its `rigid_node`, as the palette draws
/// it. Each drawn part keeps the vertices its indices name, for its fold
/// and its bounds (`vr.body`). `None` for a model with no head or neck
/// node (the arms, a weapon), which is never a body.
pub(crate) fn body_rig(geometry: &RenderModelGeometry) -> Option<native_render::hand_pose::body::BodyRig> {
    use native_render::hand_pose::body::{BodyPart, BodyRig};
    let names: Vec<Option<&str>> = geometry.nodes.iter().map(|n| n.name.as_deref()).collect();
    if !names.iter().flatten().any(|n| matches!(BodyPart::from_node_name(n), BodyPart::Head | BodyPart::Neck)) {
        return None;
    }
    let parents: Vec<i16> = geometry.nodes.iter().map(|n| n.wire.parent_index).collect();
    let inverse_rest: Vec<frame_scene::NodeMatrix> = geometry
        .nodes
        .iter()
        .map(|n| model_load::inverse_bind(&n.wire.unknown_028[..]))
        .collect::<Option<_>>()?;
    let vertices = geometry.sections.iter().flat_map(section_skin);
    let mut rig = BodyRig::new(&names, &parents, &inverse_rest, vertices);
    for section in &geometry.sections {
        rig.add_section_skin(&inverse_rest, section_skin(section));
    }
    for (index, section) in geometry.sections.iter().enumerate() {
        let (Ok(index), skin) = (u16::try_from(index), section_skin(section).collect::<Vec<_>>()) else { continue };
        for (p, part) in section.geometry.parts.iter().enumerate() {
            let Ok(p) = u8::try_from(p) else { break };
            if !part.is_drawn() {
                continue;
            }
            let mut used: Vec<usize> = section.geometry.indices.get(part.index_range()).unwrap_or(&[]).iter().map(|&i| usize::from(i)).collect();
            used.sort_unstable();
            used.dedup();
            rig.add_part(&inverse_rest, index, p, used.into_iter().filter_map(|i| skin.get(i).copied()));
        }
    }
    // The collar by the mesh: the torso-side vertices of every triangle
    // that joins a head or neck vertex to one that is neither.
    let mut seam = BTreeSet::new();
    for (index, section) in geometry.sections.iter().enumerate() {
        let skin: Vec<_> = section_skin(section).collect();
        let head = |i: usize| skin.get(i).is_some_and(|&(_, n, w)| rig.on_head(n, w));
        for part in section.geometry.parts.iter().filter(|p| p.is_drawn()) {
            let indices = section.geometry.indices.get(part.index_range()).unwrap_or(&[]);
            let triangles: Vec<[usize; 3]> = if part.is_triangle_list() {
                indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]].map(usize::from)).collect()
            } else {
                indices.windows(3).map(|t| [t[0], t[1], t[2]].map(usize::from)).collect()
            };
            for t in triangles {
                if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || t.iter().any(|&i| i >= skin.len()) {
                    continue;
                }
                if t.iter().any(|&i| head(i)) {
                    seam.extend(t.iter().filter(|&&i| !head(i)).map(|&i| (index, i)));
                }
            }
        }
    }
    let seam: Vec<_> = seam
        .into_iter()
        .filter_map(|(section, i)| section_skin(&geometry.sections[section]).nth(i))
        .collect();
    rig.seam_collar(&inverse_rest, seam);
    // Each section's region, permutation and level, for `vr.body`.
    rig.sections = vec![String::new(); geometry.sections.len()];
    for region in &geometry.regions {
        for permutation in &region.permutations {
            for (lod, section) in permutation.lod_sections.iter().enumerate() {
                let Some(label) = section.and_then(|s| rig.sections.get_mut(s)) else { continue };
                if !label.is_empty() {
                    label.push(';');
                }
                label.push_str(&format!("{}/{}/{lod}", region.name.as_deref().unwrap_or("-"), permutation.name.as_deref().unwrap_or("-")));
            }
        }
    }
    Some(rig)
}

/// `section`'s vertices as the rig takes them: model-space position, the
/// model node of each influence (through the section's node map; past the
/// map, `u16::MAX`, no node) and its weight. A section with no vertex
/// nodes is wholly its rigid node's; with none of those either, its
/// vertices name no node and the rig drops them.
fn section_skin(section: &tags::model::Section) -> impl Iterator<Item = ([f32; 3], [u16; 4], [f32; 4])> + '_ {
    let v = &section.vertices;
    let rigid = u16::try_from(section.wire.rigid_node).ok().filter(|_| v.node_indices.is_empty());
    let map = move |local: u8| -> u16 {
        if section.node_map.is_empty() {
            u16::from(local)
        } else {
            section.node_map.get(usize::from(local)).map_or(u16::MAX, |&node| u16::from(node))
        }
    };
    v.positions.iter().enumerate().map(move |(i, &position)| match (v.node_indices.get(i), v.node_weights.get(i), rigid) {
        (Some(indices), Some(&weights), _) => (position, indices.map(map), weights),
        (_, _, Some(node)) => (position, [node, u16::MAX, u16::MAX, u16::MAX], [1.0, 0.0, 0.0, 0.0]),
        _ => (position, [u16::MAX; 4], [0.0; 4]),
    })
}

/// The triangles a body model (one with a [`body_rig`]) does not draw:
/// each with a vertex [`BodyRig::drops`](native_render::hand_pose::body::BodyRig::drops)
/// names, mostly on the head and neck (and, outside the arms' parts, the
/// arms), which the own body folds to points with no axes, or, outside
/// the arms' parts, standing above the head node in the rest pose
/// ([`BodyRig::rises`](native_render::hand_pose::body::BodyRig::rises)):
/// an Elite's armour beside its head, above the eye. The first
/// person set loads a body model only as the VR own body, so its head
/// draws in no other view.
pub(crate) struct BodyDrops {
    /// Per section, per vertex: dropped in an arm part, dropped elsewhere.
    sections: Vec<Vec<(bool, bool)>>,
    arm_parts: BTreeSet<(u16, u8)>,
}

impl BodyDrops {
    pub(crate) fn new(rig: &native_render::hand_pose::body::BodyRig, geometry: &RenderModelGeometry) -> Self {
        let sections = geometry
            .sections
            .iter()
            .map(|section| section_skin(section).map(|(at, n, w)| (rig.drops(n, w, true), rig.rises(at) || rig.drops(n, w, false))).collect())
            .collect();
        let arm_parts = rig.parts.iter().filter(|p| rig.arm_part(p.section, p.part)).map(|p| (p.section, p.part)).collect();
        BodyDrops { sections, arm_parts }
    }

    /// Whether part `part` of section `section` draws triangle `t`.
    pub(crate) fn keeps(&self, section: usize, part: u8, t: &[u16; 3]) -> bool {
        let arm = u16::try_from(section).is_ok_and(|s| self.arm_parts.contains(&(s, part)));
        let Some(vertices) = self.sections.get(section) else { return true };
        !t.iter().any(|&i| vertices.get(usize::from(i)).is_some_and(|&(in_arm, elsewhere)| if arm { in_arm } else { elsewhere }))
    }

    /// Gives `rig` the near clip's cells: each drawn part's triangles it
    /// keeps, in the order `lit_parts` makes them subparts.
    pub(crate) fn set_cells(&self, rig: &mut native_render::hand_pose::body::BodyRig, geometry: &RenderModelGeometry) {
        for (s, section) in geometry.sections.iter().enumerate() {
            for (p, part) in section.geometry.parts.iter().enumerate().filter(|(_, p)| p.is_drawn()) {
                let cells = Self::filter(Some(self), s, p as u8, section.geometry.part_triangles(part));
                rig.set_cells(s as u16, p as u8, cells);
            }
        }
    }

    /// `triangles` of part `part` of section `section` without those it
    /// drops.
    fn filter(drops: Option<&Self>, section: usize, part: u8, triangles: Vec<[u16; 3]>) -> Vec<[u16; 3]> {
        match drops {
            Some(d) => triangles.into_iter().filter(|t| d.keeps(section, part, t)).collect(),
            None => triangles,
        }
    }
}

/// A layer-3 refusal names one material. Other layers of that material
/// and compiled siblings have independent entries in the GPU input.
fn compiled_parts(build: LitBuild) -> Result<LitModelInput, load::Error> {
    if !build.input.is_empty() {
        return Ok(build.input);
    }
    let why = build.refused.into_iter().next()
        .map(|(local, why)| format!("material {local}: {why}"))
        .unwrap_or_else(|| "no first-person part has a native pass".into());
    Err(why.into())
}

fn lit_parts(
    opened: &mut Opened,
    geo: &RenderModelGeometry,
    drops: Option<&BodyDrops>,
) -> LitBuild {
    let mut sections = Vec::new();
    let mut used = BTreeSet::new();
    for (section_index, section) in geo.sections.iter().enumerate() {
        let flags = section.wire.compression_flags.0;
        let bounds = geo.compression.as_ref();
        let compression = Compression {
            position: bounds.filter(|_| flags & 1 != 0).map(|c| c.position_bounds),
            texcoord: bounds.filter(|_| flags & 2 != 0).map(|c| c.texcoord_bounds),
        };
        let geometry = &section.geometry;
        let slots = geometry
            .vertex_buffers
            .iter()
            .map(|b| b.slot + 1)
            .max()
            .unwrap_or(0);
        let mut streams = vec![None; slots];
        for buffer in &geometry.vertex_buffers {
            streams[buffer.slot] = Some((
                buffer.type_id,
                StreamData {
                    bytes: geometry.data(buffer),
                    stride: usize::from(buffer.stride),
                },
            ));
        }
        // Every drawn part, a transparent one too: its layer-15 items (the
        // sorted pass `0x00040870`) name it as the scene's objects' do.
        let parts: Vec<_> = geometry.parts.iter().enumerate()
            .filter(|(_, part)| part.is_drawn())
            .map(|(index, part)| (index as u8, part.material, BodyDrops::filter(drops, section_index, index as u8, geometry.part_triangles(part))))
            .collect();
        let vertex_count = section.vertices.positions.len();
        used.extend(parts.iter().filter_map(|(_, material, triangles)| {
            triangles.iter().any(|[a, b, c]| {
                a != b && b != c && a != c
                    && [a, b, c].into_iter().all(|index| usize::from(*index) < vertex_count)
            }).then_some(*material)
        }));
        sections.push(LitSection {
            index: section_index as u16,
            geometry: section.wire.geometry_classification.0,
            influences: section.wire.unknown_014,
            decompression: decompression_rows(&compression),
            streams,
            vertex_count: geometry.vertex_count(),
            parts,
            // A record with bit 6 may draw a choice of them
            // (`frame_scene::Subparts`).
            subparts: geometry
                .parts
                .iter()
                .enumerate()
                .filter(|(_, part)| part.is_drawn())
                .filter_map(|(index, part)| {
                    // A body model's part draws its triangles one subpart
                    // each, the own body's near clip's cells
                    // (`BodyRig::near_clip`), in place of its own subparts.
                    if drops.is_some() {
                        let cells = BodyDrops::filter(drops, section_index, index as u8, geometry.part_triangles(part));
                        if u16::try_from(cells.len()).is_ok() {
                            let triangles = cells.into_iter().map(|t| vec![t]).collect();
                            return Some((index as u8, native_render::object_program_gpu::LitSubparts { first: 0, triangles, listed: None }));
                        }
                    }
                    let mut subparts = native_render::object_program_gpu::lit_subparts(&geometry.indices, &geometry.subparts, part)?;
                    for triangles in &mut subparts.triangles {
                        *triangles = BodyDrops::filter(drops, section_index, index as u8, std::mem::take(triangles));
                    }
                    Some((index as u8, subparts))
                })
                .collect(),
            // A record without bit 9 draws a strip part as a list.
            listed: geometry
                .parts
                .iter()
                .enumerate()
                .filter(|(_, part)| part.is_drawn())
                // A body model's parts draw their triangles as decoded:
                // the own body's records choose its cells.
                .filter(|_| drops.is_none())
                .filter_map(|(index, part)| {
                    let listed = native_render::object_program_gpu::lit_listed(&geometry.indices, part)?;
                    Some((index as u8, BodyDrops::filter(drops, section_index, index as u8, listed)))
                })
                .collect(),
        });
    }

    let materials: HashMap<_, _> = used.into_iter().filter_map(|local| {
        let shader = geo.materials.get(usize::from(local))?.shader.id;
        lit_material(opened, shader).ok().map(|material| (local, material))
    }).collect();

    let overlays = overlay_materials(opened);
    let mut programs: HashMap<(TagId, u16, u8), Result<(Vec<u8>, Vec<u16>), String>> =
        HashMap::new();
    for lit in materials.values().chain(overlays.iter().flat_map(|m| m.values())) {
        for shader in native_render::object_program_gpu::object_vertex_shaders(&lit.material) {
            for section in &sections {
                let key = (shader, section.geometry, section.influences);
                programs.entry(key).or_insert_with(|| {
                    crate::native_objects_glue::vertex_program(
                        &opened.map,
                        &opened.lib,
                        shader,
                        section.geometry,
                        section.influences,
                    )
                });
            }
        }
    }
    if opened.normalization.is_none() {
        let cube = crate::native_lights_glue::light_textures(
            &mut opened.map, opened.lib.metadata(), &mut opened.raw.0,
        ).0;
        opened.normalization = Some(cube);
    }
    if opened.lightmap.is_none() {
        // The objects' lightmap stage: the globals' rasterizer bitmap,
        // taken only when uniform.
        opened.lightmap = Some(crate::native_objects_glue::engine_lightmap(
            &mut opened.map,
            &opened.lib,
            &mut opened.raw.0,
            &mut opened.decoder,
            &mut opened.images,
            3,
        ));
    }
    let Some(formats) = opened.formats.clone() else {
        opened.overlays = Some(overlays);
        return LitBuild {
            refused: materials
                .keys()
                .map(|&local| (local, "the game's stream formats do not read".to_string()))
                .collect(),
            ..LitBuild::default()
        };
    };
    let mut vertex = |shader: TagId, geometry: u16, influences: u8| {
        programs
            .get(&(shader, geometry, influences))
            .cloned()
            .unwrap_or_else(|| Err("its vertex program was not read".into()))
    };
    let mut image = MapStageSource {
        map: &mut opened.map,
        files: &mut opened.raw.0,
        decoder: &mut opened.decoder,
        images: &mut opened.images,
        layered: &mut opened.layered,
    };
    // The objects' supplies: the accumulation target as layer 3 binds it
    // for every record, and no view copy, since the first person draws
    // under no sorted handler. The first person draws with the fog byte
    // set, so its engine texture 27 is the weapon screen copy, target
    // `0x10` (`native_render::object_program::WEAPON_SCREEN_TEXTURE`).
    let mut engine = crate::native_objects_glue::object_engine_stages(
        opened.normalization.as_ref().is_some_and(Option::is_some),
        opened.lightmap.clone().and_then(Result::ok),
        crate::native_objects_glue::SortedHandlers::None,
    );
    engine.weapon_screen = true;
    let mut build = lit_model(
        &sections,
        &materials,
        &formats,
        &engine,
        &mut vertex,
        &mut image,
    );
    // A shield overlay's record names its shader for every part of the
    // arms' model, whatever their own materials.
    if !overlays.is_empty() && sections.iter().any(|s| !s.parts.is_empty()) {
        let every_part = override_sections(&sections);
        let materials = overlays.iter().map(|m| &m[&OVERRIDE_MATERIAL]);
        let theirs = lit_overrides(&every_part, materials, &formats, &engine, &mut vertex, &mut image);
        for (&(layer, shader), why) in &theirs.layer_refused {
            logging::warn_once!(
                target: "native_first_person",
                key: (u64::from(shader) << 8) | u64::from(layer),
                "shield overlay shader {shader:#010x} layer {layer} does not compile: {why}"
            );
        }
        build.input.append(theirs);
    }
    // The build holds the images it uploads; the cache keeps no copy.
    native_render::stage_images::release_decoded(&mut opened.images, &mut opened.layered);
    opened.overlays = Some(overlays);
    build
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn a_layer_three_refusal_keeps_the_other_compiled_layers() {
        use native_render::object_program_gpu::{LitLayerPart, LitLayerPass};
        let mut build = LitBuild::default();
        build.refused.push((4, "no layer-3 pass".into()));
        build.input.layers.push(LitLayerPart {
            layer: 8,
            level: 0,
            section: 2,
            part: 3,
            decompression: [[0.0; 4]; 3],
            shader_tag: 7,
            shader: ShaderValues::default(),
            indices: 0..3,
            subparts: None,
            listed: None,
            passes: vec![LitLayerPass { count: 1, empty: 1, ..Default::default() }],
        });
        let parts = compiled_parts(build).unwrap();
        assert!(parts.parts.is_empty());
        assert_eq!((parts.layers[0].layer, parts.layers[0].part), (8, 3));
        assert!(compiled_parts(LitBuild::default()).is_err());
    }

    /// Lockout's `fp_arms` layer 3 samples engine texture 3 at stage 0 in
    /// the implementations its records pick (2 and 3): the first person
    /// takes the objects' accumulation binding, and no view copy.
    #[test]
    fn the_first_person_takes_the_objects_accumulation_target_without_a_view_copy() {
        use crate::native_objects_glue::{SortedHandlers, object_engine_stages};
        let first = object_engine_stages(true, None, SortedHandlers::None);
        let world = object_engine_stages(true, None, SortedHandlers::Drawn);
        assert!(first.texaccum && world.texaccum);
        assert!(!first.view && !first.scene_copy);
        assert!(world.view && world.scene_copy);
        assert!(first.normalization && first.lightmap.is_none());
    }

    /// A model asked every frame is sent once while the worker has not
    /// answered, and never during a map load; once answered and still not
    /// in the set it goes once more, and no more after that.
    #[test]
    fn a_model_asked_again_is_sent_at_most_once_until_the_worker_answers() {
        // Unanswered: never again, map loaded or not.
        assert!(!send_again(1, 0, false, false, true));
        assert!(!send_again(1, 0, false, false, false));
        // Answered but the map is still loading: not now.
        assert!(!send_again(1, 1, false, false, false));
        // Answered, loaded or waiting to swap in: nothing to send.
        assert!(!send_again(1, 1, true, false, true));
        assert!(!send_again(1, 1, false, true, true));
        // Answered, after the load, and missing: once more.
        assert!(send_again(1, 1, false, false, true));
        // The second send is the last.
        assert!(!send_again(MOST_SENDS, MOST_SENDS, false, false, true));
        // Never sent: `want`'s first send, not this.
        assert!(!send_again(0, 0, false, false, true));
    }

    #[test]
    fn the_previous_model_set_draws_until_the_next_swap() {
        let mut state = MapState {
            name: "arena".into(),
            generation: 2,
            map_generation: 1,
            models: Arc::new(Models::default()),
            set: Arc::new(NativeSet::default()),
            next: None,
            tried: HashSet::new(),
            requested: HashMap::new(),
            sent: HashMap::new(),
            worker: None,
        };
        Arc::make_mut(&mut state.set).definitions.insert(4, 2);
        let mut next = (*state.set).clone();
        next.definitions.insert(7, 3);
        state.next = Some((8, Arc::new(next)));
        state.activate(8);
        assert_eq!(state.set.node_count(4), Some(2));
        assert_eq!(state.set.node_count(7), None);
        state.activate(9);
        assert_eq!(state.set.node_count(4), Some(2));
        assert_eq!(state.set.node_count(7), Some(3));
    }
}

#[cfg(test)]
mod body_tests;
