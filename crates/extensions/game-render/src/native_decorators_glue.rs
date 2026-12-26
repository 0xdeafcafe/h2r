//! The native decorators' host (docs/engine/native-render/objects/native-decorators.md, "The
//! glue"): over the native world's load (`native_world_glue`), the
//! decorator passes read from the map's tags; at layer 3, each material
//! the open view draws made ready from guest memory; and one external
//! pass per view (`render_bridge::native_decorators`). Inert when
//! `impl.render.native` is off (nothing is loaded and the hook is not
//! placed).
//!
//! - **At load** ([`load`], on the world's worker): every shader a
//!   decorator set (`DECR`) names, resolved (`tags_material`), and each
//!   of its layer-3 passes at each detail level as the build picks it
//!   (`native_render::decorators_load::decorator_look`), with the stage
//!   bitmaps decoded and uploaded with the signed channels their stages
//!   read (a palettized one expanded through the device
//!   palette its stage holds at load, as the world's are). One line says
//!   how many passes load and why the rest do not. The BSP's decorator
//!   cache blocks are read from the map too (`decorators_load::
//!   load_decorator_records`): each record's instances, which the frame's
//!   placement walk takes ([`Host::records`]), and the decal vertices.
//! - **At first sight** ([`Host::prepare`], at the layer-3 call, once per
//!   load and material): the set's stream format from guest memory
//!   (`object_streams::StreamFormats`); its geometry is the load's, read
//!   from its `DECR` tag (`decorators_load::load_set_geometry`). A utility
//!   worker translates the pass, gathers the set's vertices and uploads
//!   its buffers and images. The first view of each frame takes finished
//!   materials from this load.
//! - **Per view** ([`Host::draw`]): the stage pushed at the opaque slot.
//! - **The pass** (`DecoratorPass`): the view's constants and W clip from
//!   the frame graph, and the pass's pipeline for the attachments' formats
//!   under the view's stencil and cull. `decorators_gpu::bind` and
//!   `encode` record it.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

mod images;

use frame_scene::decorator::DecalDecorator;
use guest_layout::memory::GuestMemory;
use map::{FourCC, Map, TagId};
use native_render::decorators::{DECAL_LAYER, Material, Plan};
use native_render::decorators_gpu::{DecoratorTarget, DrawKey, MaterialGpu, bind, encode};
use native_render::decorators_load::{
    DECORATOR_CLASSIFICATION, DecoratorLook, DecoratorRecord, MountedRecords, SetGeometry, StageSource, buffers, compile,
    decorator_look, compile_decal, load_decorator_records, load_set_geometry, mounted_records,
};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use native_render::stage::StageWork;
use native_render::gpu::{Image, PassViewport};
use native_render::look::{self, Stage};
use native_render::object_streams::{StreamElement, StreamFormats};
use native_render::program::ViewInputs;
use native_render::skip::LIGHTMAP_LAYER;
use render_bridge::native_decorators::Host;

use crate::native_world_glue::{
    ReadMemory, Ready, StageDecoder, StageImages, StagePalettes, State,
};

/// The layer the model decorators draw in (`skip::LIGHTMAP_LAYER`), as
/// the template's layer list numbers it.
const DECORATOR_LAYER: u8 = LIGHTMAP_LAYER as u8;
/// Most shader references one decorator set may hold.
const MAX_SET_SHADERS: u32 = 256;
/// A decorator set's root: `+0` its block of shader references (8 bytes
/// each, the datum at `+4`).
const SET_SHADERS: u32 = 0;
const TAGREF_SIZE: u32 = 8;
const TAGREF_DATUM: u32 = 4;
const DECR: FourCC = FourCC(*b"DECR");
const SHAD: FourCC = FourCC(*b"shad");

/// The decorator passes of one load: by shader tag index, detail level
/// and pass, layer 3's pass as the stage draws it or why it does not.
pub struct DecoratorLooks {
    looks: HashMap<(u16, u8, u8, u8), Result<DecoratorLook, String>>,
    /// Each decorator set's geometry, by its tag's index, read from the
    /// set's tag (`decorators_load::load_set_geometry`) or why it does not.
    sets: HashMap<usize, Result<SetGeometry, String>>,
    /// The BSP's decorator cache blocks, loaded from the map: the decal
    /// decorators' vertices and every record's instances.
    records: Result<Vec<tags::Result<Option<DecoratorRecord>>>, String>,
    /// The records' instances as the frame's placement walk reads them
    /// (`scene_extract::decorators::frame`).
    mounted: Arc<MountedRecords>,
    /// The load's stage images: pixels until a material first samples
    /// them, the shared texture alone after (`images::DecoratorImages`).
    images: images::DecoratorImages,
    /// Images a live edit decoded again, by (bitmap, image): a material
    /// made after the edit takes them over the load's `images`.
    edited: Mutex<StageImages>,
    /// What a lightmap stage samples: the globals' rasterizer bitmap at
    /// `+0x64`, uniform (`native_objects_glue::engine_lightmap`), read
    /// when a pass samples it.
    lightmap: Option<Image>,
    /// The device palettes the load expanded palettized stage bitmaps
    /// through (`StageDecoder::used`): a view draws only while they hold.
    palettes: StagePalettes,
    prepared: Mutex<Prepared>,
    gpu: Mutex<HashMap<Material, MaterialGpu>>,
}

impl DecoratorLooks {
    /// The shaders the decorator passes were compiled from, by tag index:
    /// a live edit of one reloads the world (docs/apps/studio/realtime-edits.md,
    /// "The native refresh").
    pub fn shaders(&self) -> std::collections::BTreeSet<u16> {
        self.looks.keys().map(|&(shader, _, _, _)| shader).collect()
    }

    /// The pass `material` draws with (its shader's, at its detail level
    /// and pass), `None` when the load has none for it.
    fn look(&self, material: &Material) -> Option<&Result<DecoratorLook, String>> {
        self.looks.get(&(material.shader as u16, material.layer, material.variant, material.pass))
    }
}

/// The shaders the map's decorator sets name, each once.
fn set_shaders<R: Read + Seek>(map: &Map<R>, lib: &tags_material::ShaderLibrary) -> Vec<TagId> {
    let meta = lib.metadata();
    let word = |a: u32| -> Option<u32> { Some(u32::from_le_bytes(meta.bytes(a, 4).ok()?.try_into().ok()?)) };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tag in map.tags().iter().filter(|t| t.group == DECR) {
        let Some(root) = tag.location.map(|l| l.address) else { continue };
        let (Some(count), Some(at)) = (word(root + SET_SHADERS), word(root + SET_SHADERS + 4)) else { continue };
        for k in 0..count.min(MAX_SET_SHADERS) {
            let Some(datum) = word(at.wrapping_add(k * TAGREF_SIZE + TAGREF_DATUM)) else { break };
            let id = TagId(datum);
            if id != TagId::NULL && lib.group_of(id) == Some(SHAD) && seen.insert(id) {
                out.push(id);
            }
        }
    }
    out
}


pub(crate) struct Raw<'a>(pub(crate) &'a mut assets::ResourceFiles);

impl tags::geometry::RawSource for Raw<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0.read(pointer.file, pointer.offset, size)
            .map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

/// Every decorator set's geometry, from its `DECR` tag, by tag index. A set
/// that does not read is kept with the reason.
fn read_sets<R: Read + Seek>(
    map: &mut Map<R>, files: &mut assets::ResourceFiles,
) -> HashMap<usize, Result<SetGeometry, String>> {
    let sets: Vec<(TagId, Option<u32>)> = map.tags().iter().filter(|t| t.group == DECR)
        .map(|t| (t.id, t.location.map(|l| l.address))).collect();
    let mut out = HashMap::new();
    for (id, address) in sets {
        let set = address.ok_or_else(|| "the set has no tag data".to_owned())
            .and_then(|address| {
                let bytes = map.read_tag_bytes(id).map_err(|e| e.to_string())?;
                let view = tags::geometry::TagView::new(&bytes, address);
                load_set_geometry(&view, &mut Raw(files)).map_err(|e| e.to_string())
            });
        out.insert(id.index(), set);
    }
    out
}

fn read_records<R: Read + Seek>(
    map: &mut Map<R>, files: &mut assets::ResourceFiles, bsp: TagId,
) -> Result<Vec<tags::Result<Option<DecoratorRecord>>>, String> {
    let address = map.tag(bsp).map_err(|e| e.to_string())?
        .location.ok_or("BSP tag has no address")?.address;
    // A level given plants has its cache past the BSP's own bytes.
    let bytes = tags::decorators::read_bsp(map, bsp).map_err(|e| e.to_string())?;
    let view = tags::geometry::TagView::new(&bytes, address);
    load_decorator_records(&view, &mut Raw(files)).map_err(|e| e.to_string())
}

/// Reads the layer-3 and decal passes of the map's decorator shaders, and
/// uploads every bitmap stage they sample, so no material's first sight
/// decodes mid-game. Called from the world's worker.
pub fn load<R: Read + Seek>(
    map: &mut Map<R>, files: &mut assets::ResourceFiles, decoder: &mut StageDecoder,
    mut images: StageImages, bsp: TagId, device: &wgpu::Device, queue: &wgpu::Queue,
) -> Arc<DecoratorLooks> {
    let records = read_records(map, files, bsp);
    let mounted = Arc::new(mounted_records(&records));
    let mut looks = HashMap::new();
    let mut lib = match tags_material::ShaderLibrary::read(map) {
        Ok(lib) => lib,
        Err(e) => {
            logging::warn!(target: "native_decorators", "the shader tags do not read ({e}); no decorator draws");
            return Arc::new(DecoratorLooks {
                looks,
                sets: read_sets(map, files),
                records,
                mounted,
                images: images::DecoratorImages::default(),
                edited: Mutex::default(),
                lightmap: None,
                palettes: StagePalettes::default(),
                prepared: Mutex::default(),
                gpu: Mutex::default(),
            });
        }
    };
    let shaders = set_shaders(map, &lib);
    let mut refused: HashMap<String, usize> = HashMap::new();
    for &shader in &shaders {
        let material = match lib.material(shader, None) {
            Ok(m) => m,
            Err(e) => {
                *refused.entry(format!("material: {e}")).or_default() += 1;
                continue;
            }
        };
        let Ok(index) = u16::try_from(shader.index()) else { continue };
        for list in material.layers.iter().filter(|l| {
            l.layer == usize::from(DECORATOR_LAYER) || l.layer == usize::from(DECAL_LAYER)
        }) {
            let layer = list.layer as u8;
            let Ok(lod) = u8::try_from(list.lod) else { continue };
            for pass in 0..list.passes.len() {
                let Ok(pass) = u8::try_from(pass) else { break };
                let meta = lib.metadata();
                let mut program = |vrtx: TagId| {
                    let address = map.tag(vrtx).ok()?.location?.address;
                    Some((
                        look::vertex_program(meta, address, DECORATOR_CLASSIFICATION)?,
                        look::vertex_semantics(meta, address, DECORATOR_CLASSIFICATION)?,
                    ))
                };
                let look = decorator_look(&material, lod, layer, pass, &mut program);
                let look = look.and_then(|mut look| {
                    for n in 0..look.look.textures.len() {
                        let Stage::Bitmap { bitmap, image } = look.look.textures[n] else { continue };
                        decoder.decode(map, files, &mut images, bitmap, image, n, true)?;
                        // The stage binds the expansion through its own palette.
                        look.look.textures[n] = Stage::Bitmap { bitmap, image: decoder.stage_key((bitmap, image), n).1 };
                    }
                    Ok(look)
                });
                if let Err(why) = &look {
                    *refused.entry(why.clone()).or_default() += 1;
                }
                looks.insert((index, layer, lod, pass), look);
            }
        }
    }
    // The lightmap stage's image, once, at the first stage that samples
    // it; the passes sampling it do not draw when it does not load.
    let samples = |l: &DecoratorLook| l.look.textures.iter().position(|s| *s == Stage::Lightmap);
    let mut lightmap = None;
    if let Some(stage) = looks.values().filter_map(|l| l.as_ref().ok().and_then(samples)).next() {
        match crate::native_objects_glue::engine_lightmap(map, &lib, files, decoder, &mut images, stage) {
            Ok(image) => lightmap = Some(image),
            Err(e) => {
                let why = format!("a stage samples the lightmap: {e}");
                for look in looks.values_mut() {
                    if look.as_ref().ok().and_then(samples).is_some() {
                        *refused.entry(why.clone()).or_default() += 1;
                        *look = Err(why.clone());
                    }
                }
            }
        }
    }
    let mut why: Vec<_> = refused.into_iter().collect();
    why.sort();
    let summary = format!(
        "{} decorator shaders, {} of {} passes load; not drawn: {why:?}",
        shaders.len(),
        looks.values().filter(|l| l.is_ok()).count(),
        looks.len(),
    );
    if why.is_empty() {
        logging::debug!(target: "native_decorators", "{summary}");
    } else {
        logging::warn!(target: "native_decorators", "{summary}");
    }
    let used: HashSet<_> = looks.values().filter_map(|look| look.as_ref().ok())
        .flat_map(|look| &look.look.textures)
        .filter_map(|stage| match *stage {
            Stage::Bitmap { bitmap, image } => Some((bitmap, image)),
            _ => None,
        })
        .collect();
    images.retain(|key, _| used.contains(key));
    let held = images::DecoratorImages::new(images);
    // Warm: upload each bitmap stage the loaded looks sample here, behind
    // the load screen, with the signed channels its stage's sampler reads
    // (`compile` derives the program's from the same states). The upload
    // takes the pixels, so after the load no decoded copy is held; a
    // material's first sight then finds its texture and decodes nothing.
    for look in looks.values().filter_map(|look| look.as_ref().ok()) {
        for (n, stage) in look.look.textures.iter().enumerate() {
            let &Stage::Bitmap { bitmap, image } = stage else { continue };
            let signed = look
                .look
                .stage_states
                .get(n)
                .map_or([false; 4], |s| native_render::program::signed_channels(s.color_sign));
            held.view(device, queue, bitmap, image, signed, None);
        }
    }
    Arc::new(DecoratorLooks {
        looks,
        sets: read_sets(map, files),
        records,
        mounted,
        images: held,
        edited: Mutex::default(),
        lightmap,
        palettes: decoder.used().clone(),
        prepared: Mutex::default(),
        gpu: Mutex::default(),
    })
}

type MaterialResult = Result<MaterialGpu, String>;

/// One outstanding job per load. The result channel belongs only to that
/// load, so a late upload cannot publish into a different BSP.
#[derive(Default)]
struct Prepared {
    pending: Option<(Material, mpsc::Receiver<MaterialResult>)>,
    /// None for a refused material, otherwise whether its pass writes depth.
    depth: HashMap<Material, Option<bool>>,
    frame: Option<u64>,
    /// A live edit of a model or a section made the prepared materials'
    /// geometry stale ([`Prepared::settle`]).
    stale: bool,
}

impl Prepared {
    /// Forgets every prepared material once a live edit has made their
    /// geometry stale: the next view prepares each again, and the guest's
    /// own draws stand meanwhile. Waits (returns, with `stale` kept) while the previous
    /// frame is still binding a batch.
    fn settle(&mut self, materials: &Mutex<HashMap<Material, MaterialGpu>>) {
        if !self.stale {
            return;
        }
        let Ok(mut materials) = materials.try_lock() else { return };
        materials.clear();
        self.depth.clear();
        self.pending = None;
        self.stale = false;
    }

    /// All views of a guest frame see the same set of uploaded materials.
    fn begin_frame(&mut self, frame: u64, materials: &Mutex<HashMap<Material, MaterialGpu>>) {
        if self.frame == Some(frame) {
            return;
        }
        self.frame = Some(frame);
        if let Some((material, receiver)) = &self.pending {
            // The previous frame may still be binding a batch. Keep the
            // completed upload in its mailbox for another frame in that case.
            let Ok(mut materials) = materials.try_lock() else { return };
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("material worker stopped".into()),
            };
            let depth = match result {
                Ok(gpu) => {
                    let depth = gpu.writes_depth();
                    materials.insert(*material, gpu);
                    Some(depth)
                }
                Err(why) => {
                    drop(materials);
                    log_once(&why);
                    None
                }
            };
            self.depth.insert(*material, depth);
            self.pending = None;
        }
    }
}

/// The only input that comes from live guest memory is an owned copy of
/// the resident geometry and its stream declaration.
struct MaterialJob {
    material: Material,
    set: SetGeometry,
    stream: Vec<StreamElement>,
    looks: Arc<DecoratorLooks>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    generation: u64,
    reply: mpsc::Sender<MaterialResult>,
}

impl MaterialJob {
    fn upload(&self) -> MaterialResult {
        let _scope = mem_watch::scope("native.decorators.upload");
        let Some(Ok(look)) = self.looks.look(&self.material) else {
            return Err("the load has no supported decorator pass for the shader".into());
        };
        let program = compile(look, &self.stream)?;
        let buffers = buffers(&program, &self.set)?;
        self.looks.upload(&self.device, &self.queue, program, &buffers, self.material.layer)
    }
}

impl DecoratorLooks {
    fn upload(
        &self, device: &wgpu::Device, queue: &wgpu::Queue,
        program: native_render::decorators_load::DecoratorProgram,
        buffers: &native_render::decorators_load::DecoratorBuffers, layer: u8,
    ) -> MaterialResult {
        let edited = self.edited.lock().unwrap_or_else(|e| e.into_inner());
        let sources = native_render::decorators_load::stage_sources(
            &program,
            &|bitmap, image| edited.contains_key(&(bitmap, image)) || self.images.has(bitmap, image),
            self.lightmap.as_ref(),
        )?;
        // A bitmap stage's texture is the shared one, made from the
        // edited image when a live edit decoded it again, else from the
        // load's pixels, which the upload takes.
        let mut stage = |n: usize, _: &Stage, signed: [bool; 4]| match sources[n].as_ref()? {
            StageSource::Bitmap(bitmap, image) => {
                self.images.view(device, queue, *bitmap, *image, signed, edited.get(&(*bitmap, *image)))
            }
            StageSource::Lightmap(image) => {
                let mut image = image.clone();
                native_render::program::bias_signed(&mut image, signed);
                Some(native_render::gpu::texture(device, queue, &image, "native decorator stage"))
            }
        };
        let gpu = MaterialGpu::new_staged(device, program, buffers, &mut stage, layer == DECAL_LAYER)
            .map_err(str::to_owned)?;
        drop(edited);
        queue.submit([]);
        Ok(gpu)
    }
}

/// The material upload worker. One that cannot start would leave every
/// decorator material pending for good, so that stops by name.
fn material_worker() -> mpsc::SyncSender<MaterialJob> {
    let (tx, rx) = mpsc::sync_channel::<MaterialJob>(1);
    let worker = background::serve("native-decorators load", rx, |jobs| {
        for job in jobs {
            if job.generation == render_bridge::native_map_work::bsp_generation() {
                let _timer = timeline::setup::Stage::Decorators.worker();
                let _ = job.reply.send(job.upload());
            }
        }
        background::Flow::Continue
    });
    if let Err(e) = worker {
        panic!("one_frame: native-decorators: could not start the material worker ({e})");
    }
    tx
}

/// Each refusal reason, logged once.
static LOGGED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn log_once(why: &str) {
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if logged.get_or_insert_with(HashSet::new).insert(why.to_owned()) {
        logging::warn!(target: "native_decorators", "a material does not draw: {why}");
    }
}

struct Glue {
    state: State,
    worker: OnceLock<mpsc::SyncSender<MaterialJob>>,
    /// A live edit's image refresh is running ([`Glue::refresh_edits`]);
    /// edits wait in the queue until it ends, so they apply in order.
    refreshing: Arc<AtomicBool>,
}

impl Glue {
    fn ready(&self, mem: &dyn GuestMemory) -> Option<Arc<Ready>> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        crate::native_world_glue::ready_or_pending(&state, mem, "decorators")
    }

    /// Applies the queued live edits to the decorators
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"): an edited
    /// model or section makes every prepared material stale, so each is
    /// prepared again ([`Prepared::settle`]; a set's geometry is the
    /// load's, so an edit of it applies at the next map load);
    /// each edited image is decoded again at the stages the passes sample
    /// it, on a worker, and the prepared materials' textures are rewritten
    /// in place ([`refresh_images`]).
    fn refresh_edits(&self, mem: &dyn GuestMemory, looks: &Arc<DecoratorLooks>, p: &mut Prepared) {
        use render_bridge::native_edits::{self, Consumer, Edit};
        p.settle(&looks.gpu);
        if !native_edits::pending(Consumer::Decorators) || self.refreshing.load(Ordering::Acquire) {
            return;
        }
        let current = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            crate::native_world_glue::current_ready_keyed(&state, mem)
        };
        let Some((ready, key)) = current else { return };
        let Some((_, queue)) = ready.upload_device.clone() else { return };
        let mut images = Vec::new();
        for edit in native_edits::drain(Consumer::Decorators) {
            match edit {
                Edit::Model { .. } | Edit::Section { .. } => p.stale = true,
                Edit::Image { bitmap, image } => images.push((TagId(bitmap), image)),
                Edit::Tag { .. } | Edit::Shader { .. } => {}
            }
        }
        p.settle(&looks.gpu);
        if images.is_empty() {
            return;
        }
        self.refreshing.store(true, Ordering::Release);
        let refreshing = Arc::clone(&self.refreshing);
        let looks = Arc::clone(looks);
        let launched = background::spawn("native-decorators edits", move || {
            refresh_images(&looks, &key, &queue, &images);
            refreshing.store(false, Ordering::Release);
        });
        if let Err(e) = launched {
            self.refreshing.store(false, Ordering::Release);
            logging::warn!(target: "native_decorators", "could not start the live edit refresh ({e}); the decorators keep their pixels until the map reloads");
        }
    }
}

/// The stages whose pass samples image `image` of `bitmap`, ascending, each
/// once.
fn stages_of(looks: &DecoratorLooks, bitmap: TagId, image: u32) -> Vec<usize> {
    let want = Stage::Bitmap { bitmap, image };
    let mut stages: Vec<usize> = looks
        .looks
        .values()
        .filter_map(|look| look.as_ref().ok())
        .flat_map(|look| look.look.textures.iter().enumerate().filter(|(_, s)| **s == want).map(|(n, _)| n))
        .collect();
    stages.sort_unstable();
    stages.dedup();
    stages
}

/// Decodes each of `images` (bitmap, image) again, from the map file the
/// raw overlay serves edited, at the stages the decorator passes sample it
/// (through the palettes the load expanded through), and rewrites the
/// prepared materials' stage textures in place. Materials made later take
/// the new pixels from `looks.edited`. A texture whose size, levels or
/// format changed keeps its pixels until the map reloads, and says so.
fn refresh_images(looks: &DecoratorLooks, key: &crate::native_world_glue::BspKey, queue: &wgpu::Queue, images: &[(TagId, u32)]) {
    let wanted: Vec<_> = images
        .iter()
        .map(|&(bitmap, image)| ((bitmap, image), stages_of(looks, bitmap, image)))
        .filter(|(_, stages)| !stages.is_empty())
        .collect();
    if wanted.is_empty() || !key.current() {
        return;
    }
    let (mut map, mut files) = match crate::native_map::open(key.map()) {
        Ok(opened) => opened,
        Err(e) => {
            logging::warn!(target: "native_decorators", "a live edit's map does not open ({e}); the decorators keep their pixels");
            return;
        }
    };
    let decoded: Vec<_> = wanted
        .into_iter()
        .map(|((bitmap, image), stages)| {
            let pixels = native_render::stage_images::decode_stages(&mut map, &mut files, &looks.palettes, bitmap, image, &stages);
            ((bitmap, image), pixels)
        })
        .collect();
    if !key.current() {
        return;
    }
    {
        let mut edited = looks.edited.lock().unwrap_or_else(|e| e.into_inner());
        for ((bitmap, image), pixels) in &decoded {
            // One image per (bitmap, image): the lowest stage's decode, as
            // the load's.
            if let Some(first) = pixels.keys().min().and_then(|n| pixels.get(n)) {
                edited.insert((*bitmap, *image), first.clone());
                looks.images.replace(*bitmap, *image);
            }
        }
    }
    {
        let materials = looks.gpu.lock().unwrap_or_else(|e| e.into_inner());
        for ((bitmap, image), pixels) in &decoded {
            let held: Vec<_> = materials.values().flat_map(|m| m.held(*bitmap, *image)).collect();
            if held.is_empty() {
                continue;
            }
            if let Err(why) = native_render::gpu::rewrite_held(queue, &held, pixels) {
                logging::info!(
                    target: "native_decorators", "bitmap {:#010x} image {image} keeps its pixels until the map reloads ({why:?})",
                    bitmap.0
                );
            }
        }
    }
    queue.submit([]);
}

impl Host for Glue {
    fn records(&self, mem: &dyn GuestMemory) -> Option<Arc<MountedRecords>> {
        let ready = self.ready(mem)?;
        Some(Arc::clone(
            &ready.stage(&ready.decorators, "decorators")?.mounted,
        ))
    }

    fn prepare(&self, mem: &dyn GuestMemory, materials: &[Material]) -> HashSet<Material> {
        let mut out = HashSet::new();
        let Some(ready) = self.ready(mem) else {
            return out;
        };
        let Some(looks) = ready.stage(&ready.decorators, "decorators") else {
            return out;
        };
        let mut p = looks.prepared.lock().unwrap_or_else(|e| e.into_inner());
        self.refresh_edits(mem, looks, &mut p);
        p.begin_frame(timeline::frames(), &looks.gpu);
        let read = ReadMemory(mem);
        let mut queue_full = false;
        for m in materials {
            if let Some(depth) = p.depth.get(m) {
                if depth.is_some() {
                    out.insert(*m);
                }
                continue;
            }
            if queue_full || p.pending.is_some() {
                continue;
            }
            if !matches!(looks.look(m), Some(Ok(_))) {
                p.depth.insert(*m, None);
                continue;
            }
            let Some((device, queue)) = ready.upload_device.as_ref() else { continue };
            let _handoff = timeline::setup::dispatch();
            let worker = self.worker.get_or_init(material_worker);
            let _capture = timeline::native::Timer::start(timeline::native::Stage::World, timeline::native::Metric::ExtractNs);
            let set = match looks.sets.get(&TagId(m.set).index()) {
                Some(Ok(set)) => set.clone(),
                Some(Err(why)) => {
                    log_once(&format!("set geometry: {why}"));
                    p.depth.insert(*m, None);
                    continue;
                }
                None => {
                    log_once(&format!("set geometry: datum {:#x} is not a decorator set of this map", m.set));
                    p.depth.insert(*m, None);
                    continue;
                }
            };
            let stream = StreamFormats::read(&read)
                .ok_or_else(|| "the stream format table does not read".to_owned())
                .and_then(|f| f.elements(set.stream_type));
            let stream = match stream {
                Ok(stream) => stream,
                Err(why) => {
                    log_once(&why);
                    p.depth.insert(*m, None);
                    continue;
                }
            };
            let (reply, result) = mpsc::channel();
            let job = MaterialJob {
                material: *m, set, stream, looks: Arc::clone(looks),
                device: device.clone(), queue: queue.clone(),
                generation: render_bridge::native_map_work::bsp_generation(), reply,
            };
            match worker.try_send(job) {
                Ok(()) => p.pending = Some((*m, result)),
                Err(mpsc::TrySendError::Full(_)) => queue_full = true,
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    p.depth.insert(*m, None);
                }
            }
        }
        out
    }

    fn draw(&self, mem: &dyn GuestMemory, plan: Plan) {
        let ready = self.ready(mem).expect("one_frame: decorator resources");
        let view = render_bridge::one_frame::scene_view(mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX).expect("one_frame: decorator view index"));
        let token = crate::native_world_glue::view_token(crate::presents::presents() + 1, view);
        let draw = DrawKey { stencil: Default::default(), cull: Some((None, wgpu::FrontFace::Ccw)) };
        native_render::frame_builder().push(native_render::stage::FrameOp::Stage {
            slot: frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: view as u8 },
            stage: Box::new(DecoratorPass { plan, ready, draw, token }),
        });
    }
}

impl render_bridge::native_decal_decorators::Host for Glue {
    fn draw(&self, mem: &dyn GuestMemory, item: &DecalDecorator) -> Result<(), String> {
        let ready = self.ready(mem).ok_or("BSP unavailable")?;
        let looks = ready.decorators.get().ok_or("decorator load unavailable")?;
        let material = Material::decal(item);
        let look = looks.look(&material).ok_or("shader pass unavailable")?
            .as_ref().map_err(Clone::clone)?;
        let draw = layer_draw(mem, look.inherits_cull).ok_or("stencil unavailable")?;
        let mut gpu = looks.gpu.lock().unwrap_or_else(|e| e.into_inner());
        let gpu_material = match gpu.entry(material) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let records = looks.records.as_ref().map_err(Clone::clone)?;
                let record = records.get(usize::from(item.geometry)).ok_or("decal block index")?
                    .as_ref().map_err(|err| err.to_string())?;
                let Some(stream) = record.as_ref().and_then(|r| r.decal.as_ref()) else { return Ok(()) };
                let set = stream.placement(item)?;
                if set.indices.is_empty() {
                    return Ok(());
                }
                let formats = StreamFormats::read(&ReadMemory(mem)).ok_or("stream formats unavailable")?;
                let declaration = formats.elements(set.stream_type)?;
                let mut look = look.clone();
                let slope = mem.f32(render_bridge::device_state::ZBIAS_FLOATS[1])
                    .map_err(|_| "decal depth slope")?;
                look.state.depth_offset = Some(native_render::pass_state::DepthOffset { units: -1.0, slope: -slope });
                let program = compile_decal(&look, &declaration)?;
                let buffers = buffers(&program, &set)?;
                let (device, queue) = ready.upload_device.as_ref().ok_or("upload device unavailable")?;
                entry.insert(looks.upload(device, queue, program, &buffers, DECAL_LAYER)?)
            }
        };
        let plan = Plan::decal(item, gpu_material.index_count());
        drop(gpu);
        let view = mem.u32(engine::render_loop::occlusion::guest::VIEW_INDEX)
            .map(render_bridge::one_frame::scene_view)
            .map_err(|_| "view index unavailable")?;
        let token = crate::native_world_glue::view_token(crate::presents::presents() + 1, view);
        native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
            slot: frame_types::SlotAt { slot: frame_types::Slot::Transparents, view: view as u8 },
            stage: Box::new(DecoratorPass { plan, ready, draw, token }),
        });
        Ok(())
    }
}

/// The stencil and cull the placements draw under at the layer-3 call
/// (`0x0004e260` sets neither), from the guest's render-state shadow
/// (`native_targets_glue::stencil_state`, `cull_state`); the cull only
/// when a pass inherits it. `None` when the stencil does not read.
fn layer_draw(mem: &dyn GuestMemory, inherits_cull: bool) -> Option<DrawKey> {
    let stencil = crate::native_targets_glue::stencil_state(mem)?;
    let cull = inherits_cull
        .then(|| crate::native_targets_glue::cull_state(mem).map(crate::native_world_glue::inherited_cull))
        .flatten();
    Some(DrawKey { stencil, cull })
}

/// The display's projection factor, the lens the GPU culls by.
fn display_factor() -> f32 {
    crate::native_world_glue::projection_factor()
}

/// Installs the host over the world's state (`native_world_glue::install`).
pub fn install(state: State) {
    let host = Arc::new(Glue {
        state,
        worker: OnceLock::new(),
        refreshing: Arc::default(),
    });
    render_bridge::native_decorators::set_host(host.clone());
    render_bridge::native_decal_decorators::set_host(host);
}


/// One view's decorators.
struct DecoratorPass {
    plan: Plan,
    /// Pin the BSP until the last queued packet releases its GPU materials.
    ready: Arc<Ready>,
    /// The stencil and cull at the layer-3 call.
    draw: DrawKey,
    /// This view in this frame (`native_world_glue::view_token`).
    token: u64,
}

impl DecoratorPass {
    /// Binds the plan's batches on `t`'s device, and the commands that
    /// draw them over the whole bound attachments.
    fn encoded(&self, t: &ExternalAttachments, view: &ViewInputs) -> Result<ExternalEncoded, &'static str> {
        let looks = self.ready.decorators.get().ok_or("decorator load unavailable")?;
        let mut gpu = looks.gpu.lock().unwrap_or_else(|e| e.into_inner());
        for batch in self.plan.batches.iter().filter(|batch| batch.material.layer != DECAL_LAYER) {
            let material = gpu.get_mut(&batch.material).ok_or("decorator material unavailable")?;
            if !material.pipeline_ready(&t.device, t.color_format, t.depth_format, self.draw) {
                return Err("decorator pipeline pending");
            }
        }
        let bound = bind(&t.device, &t.queue, &t.uploads, &mut gpu, &self.plan, view, t.color_format, t.depth_format, self.draw)?;
        drop(gpu);
        let viewport = [0.0, 0.0, t.size.0 as f32, t.size.1 as f32];
        // Each instance by its group's sphere, on the GPU; with no camera
        // or no GPU world every one draws.
        // While an eye walks the frustum is both drawn eyes' cover and the
        // occlusion lens that eye's camera, whose depth the pyramid holds
        // (docs/extensions/game/vr-head-look.md, "Culling").
        let culled = self.plan.camera.and_then(|planned| {
            let camera = native_render::immersive::cull_camera_or(planned);
            let mut world = self.ready.gpu();
            let world = world.as_mut()?;
            let [x, y, width, height] = viewport;
            let lens = native_render::immersive::walking_camera()
                .unwrap_or_else(|| native_render::camera::display_camera(planned, display_factor()));
            let occlusion = Some((t.depth.texture(), &lens, PassViewport { x, y, width, height }, self.token));
            let occludable: Vec<bool> = bound.iter().map(|b| b.occludable).collect();
            Some(world.culled_decorators(
                &t.device, &t.queue, &t.uploads, &self.plan, &occludable, &camera, view, t.size, occlusion,
            ))
        });
        let (device, queue, uploads) = (t.device.clone(), t.queue.clone(), t.uploads.clone());
        let (color, depth) = (t.color.clone(), t.depth.clone());
        let stencil = t.depth_format.has_stencil_aspect();
        let stencil_reference = u32::from(self.draw.stencil.reference);
        let size = t.size;
        let plan = self.plan.clone();
        let ranges = plan.slots.len();
        let draws = plan.batches.len();
        Ok(ExternalEncoded {
            ranges,
            draws,
            passes: 1,
            commands: Box::new(move |encoder| {
                let target = DecoratorTarget { color: &color, depth: &depth, stencil, stencil_reference, size, viewport };
                if let Err(why) = encode(&device, &queue, &uploads, encoder, &target, &plan, &bound, culled.as_ref()) {
                    logging::error_once!(target: "native_decorators", "decorators: encode: {why}; nothing drawn");
                }
            }),
        })
    }
}

impl native_render::stage::Stage for DecoratorPass {
    fn name(&self) -> &'static str {
        "decorators"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Decorators)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        match self.encoded(t, view) {
            Ok(encoded) => StageWork::Encoded(encoded),
            Err(why) => {
                logging::error_once!(target: "native_decorators", "decorators: {why}; the pass draws nothing this frame");
                StageWork::Encoded(gfx::external::ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_views_of_a_frame_see_the_same_material_completion() {
        let material = Material { set: 1, shader: 2, variant: 0, pass: 0, layer: DECORATOR_LAYER };
        let (send, receive) = mpsc::channel();
        let mut load = Prepared { pending: Some((material, receive)), ..Prepared::default() };
        let gpu = Mutex::default();
        load.begin_frame(4, &gpu);
        assert!(send.send(Err("synthetic refusal".into())).is_ok());
        load.begin_frame(4, &gpu);
        assert!(load.pending.is_some());
        assert!(!load.depth.contains_key(&material));
        let previous_frame = gpu.lock().unwrap();
        load.begin_frame(5, &gpu);
        drop(previous_frame);
        assert!(load.pending.is_some());
        load.begin_frame(6, &gpu);
        assert!(load.pending.is_none());
        assert_eq!(load.depth.get(&material), Some(&None));
    }
}
