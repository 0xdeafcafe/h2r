//! The particle model stage's host (docs/engine/native-render/objects/native-particles.md,
//! "Particle models"): a sorted location's `PRTM` particles, placed by the
//! walk `one_frame::effects` makes in Rust, drawn as the decorator stage's
//! instanced draws in the game view's transparents
//! (`render_bridge::native_particle_models::Host`).
//!
//! - **At first sight** of a model and shader, on the game thread, as the
//!   particle walk's host builds a sprite system (`native_particle_systems`):
//!   the running map opened; the model's mesh from its `PRTM` tag, found by
//!   its data's address (`decorators_load::load_particle_model_geometry`);
//!   the shader's layer-15 pass 0, implementation 1, at detail level 0 with
//!   its classification-1 program (`decorators_load::decorator_look_at`,
//!   `native_render::particle_models`); its stage bitmaps decoded; the
//!   stream's format from guest memory; the program translated with the
//!   rows `v12..v14` and the tint register given
//!   (`decorators_load::compile_particle_model`) and uploaded
//!   (`decorators_gpu::MaterialGpu`). A material that does not build is
//!   kept refused by its reason for the map.
//! - **Per location**: the instances planned
//!   (`native_render::particle_models::plan`) and pushed as a stage at the
//!   view's transparents slot, under the device's stencil and cull at the
//!   sorted dispatch.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gfx::external::{ExternalAttachments, ExternalEncoded};
use guest_layout::memory::GuestMemory;
use map::{FourCC, TagId};
use native_render::decorators::{Material, Plan};
use native_render::decorators_gpu::{DecoratorTarget, DrawKey, MaterialGpu, bind, encode};
use native_render::decorators_load::{
    DECORATOR_CLASSIFICATION, buffers, compile_particle_model, decorator_look_at, load_particle_model_geometry, stage_images,
};
use native_render::look::{self, Stage};
use native_render::object_streams::StreamFormats;
use native_render::particle_models::{self, IMPLEMENTATION, LAYER, LOD, PASS};
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use render_bridge::native_particle_models::{Host, Instance};

use crate::native_map::NativeMap;

const PRTM: FourCC = FourCC(*b"PRTM");

/// One model's material on the device, and the register its tint goes to.
struct Built {
    tint: Option<u8>,
}

/// The running map's particle models: what each material came to.
struct Loaded {
    generation: u64,
    map: NativeMap,
    files: assets::ResourceFiles,
    shaders: Option<tags_material::ShaderLibrary>,
    /// By material: built, or why not.
    materials: HashMap<Material, Result<Built, String>>,
    /// The built materials on the device, shared with the frames' stages.
    gpu: Arc<Mutex<HashMap<Material, MaterialGpu>>>,
}

#[derive(Default)]
pub struct Glue {
    loaded: Mutex<Option<Loaded>>,
}

impl Loaded {
    /// `material` (a `PRTM` at the address `material.set`, drawn with the
    /// shader `material.shader`) built on the device, or why not.
    fn build(&mut self, mem: &dyn GuestMemory, material: &Material) -> Result<Built, String> {
        let model = material.set;
        let tag = self
            .map
            .tags()
            .iter()
            .find(|t| t.group == PRTM && t.location.is_some_and(|l| l.address == model))
            .map(|t| t.id)
            .ok_or_else(|| format!("no PRTM tag of the map holds the model data at {model:#x}"))?;
        let bytes = self.map.read_tag_bytes(tag).map_err(|e| e.to_string())?;
        let view = tags::geometry::TagView::new(&bytes, model);
        let mesh = load_particle_model_geometry(&view, &mut crate::native_decorators_glue::Raw(&mut self.files))
            .map_err(|e| format!("PRTM {:#x}: mesh: {e}", tag.0))?;
        if self.shaders.is_none() {
            self.shaders = Some(tags_material::ShaderLibrary::read(&mut self.map).map_err(|e| format!("the shader tags do not read ({e})"))?);
        }
        let lib = self.shaders.as_mut().expect("read above");
        let shader = TagId(material.shader);
        let resolved = lib.material(shader, None).map_err(|e| format!("shader {:#x}: {e}", shader.0))?;
        let meta = lib.metadata();
        let map = &self.map;
        let mut program = |vrtx: TagId| {
            let address = map.tag(vrtx).ok()?.location?.address;
            Some((
                look::vertex_program(meta, address, DECORATOR_CLASSIFICATION)?,
                look::vertex_semantics(meta, address, DECORATOR_CLASSIFICATION)?,
            ))
        };
        let look = decorator_look_at(&resolved, LOD, LAYER, PASS, IMPLEMENTATION, &mut program)
            .map_err(|e| format!("shader {:#x}: {e}", shader.0))?;
        let tint = particle_models::tint_register(&look.semantics);
        let formats = StreamFormats::read(&crate::native_world_glue::ReadMemory(mem))
            .ok_or("the stream format table does not read")?;
        let stream = formats.elements(mesh.stream_type)?;
        let compiled = compile_particle_model(&look, &stream, tint).map_err(|e| format!("shader {:#x}: {e}", shader.0))?;
        let buffers = buffers(&compiled, &mesh)?;
        let mut decoded: HashMap<(TagId, u32), native_render::gpu::Image> = HashMap::new();
        for stage in look.look.textures {
            let Stage::Bitmap { bitmap, image } = stage else { continue };
            if let std::collections::hash_map::Entry::Vacant(e) = decoded.entry((bitmap, image)) {
                if let Some(i) = crate::native_world_glue::decode_image(&mut self.map, &mut self.files, bitmap, image as usize) {
                    e.insert(i);
                }
            }
        }
        let images = stage_images(&compiled, &|bitmap, image| decoded.get(&(bitmap, image)).cloned(), None)
            .map_err(|e| format!("shader {:#x}: {e}", shader.0))?;
        let (device, queue) = crate::native_world_glue::upload_device();
        let gpu = MaterialGpu::new(&device, &queue, compiled, &buffers, &images).map_err(|e| format!("shader {:#x}: {e}", shader.0))?;
        queue.submit([]);
        self.gpu.lock().unwrap_or_else(|e| e.into_inner()).insert(*material, gpu);
        Ok(Built { tint })
    }
}

impl Host for Glue {
    fn draw(&self, mem: &dyn GuestMemory, view: u8, instances: &[Instance]) -> Result<(), String> {
        let generation = render_bridge::native_map_work::generation();
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if loaded.as_ref().is_none_or(|l| l.generation != generation) {
            let name = crate::native_particle_systems::map_name(mem).map_err(str::to_owned)?;
            let (map, files) = crate::native_map::open(&name).map_err(|e| format!("the map does not open: {e}"))?;
            *loaded = Some(Loaded {
                generation,
                map,
                files,
                shaders: None,
                materials: HashMap::new(),
                gpu: Arc::default(),
            });
        }
        let l = loaded.as_mut().expect("opened above");
        for i in instances {
            let material = particle_models::material(i.model, i.shader);
            if !l.materials.contains_key(&material) {
                let built = l.build(mem, &material);
                if let Err(why) = &built {
                    logging::warn!(target: "native_particles", "particle model {:#x} shader {:#x} does not draw: {why}", i.model, i.shader);
                }
                l.materials.insert(material, built);
            }
        }
        let plan = particle_models::plan(
            instances,
            |m| l.materials.get(m).is_some_and(Result::is_ok),
            |m| l.materials.get(m).and_then(|b| b.as_ref().ok()).and_then(|b| b.tint),
        );
        if plan.batches.is_empty() {
            let why = instances
                .iter()
                .find_map(|i| l.materials.get(&particle_models::material(i.model, i.shader)).and_then(|b| b.as_ref().err()))
                .cloned()
                .unwrap_or_else(|| "no material built".into());
            return Err(why);
        }
        // The draw sets neither: its particles test and write the stencil
        // and cull as the device holds them at the sorted dispatch.
        let stencil = crate::native_targets_glue::stencil_state(mem).ok_or("the device's stencil does not read")?;
        let cull = crate::native_targets_glue::cull_state(mem).map(crate::native_world_glue::inherited_cull);
        let draw = DrawKey { stencil, cull };
        let gpu = Arc::clone(&l.gpu);
        drop(loaded);
        native_render::stage::frame_builder().push(native_render::stage::FrameOp::Stage {
            slot: frame_types::SlotAt { slot: frame_types::Slot::Transparents, view },
            stage: Box::new(ModelPass { plan, gpu, draw }),
        });
        Ok(())
    }
}

/// One sorted location's particle models.
struct ModelPass {
    plan: Plan,
    gpu: Arc<Mutex<HashMap<Material, MaterialGpu>>>,
    draw: DrawKey,
}

impl ModelPass {
    fn encoded(&self, t: &ExternalAttachments, view: &ViewInputs) -> Result<ExternalEncoded, &'static str> {
        let mut gpu = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        for batch in &self.plan.batches {
            let material = gpu.get_mut(&batch.material).ok_or("particle model material unavailable")?;
            if !material.pipeline_ready(&t.device, t.color_format, t.depth_format, self.draw) {
                return Err("particle model pipeline pending");
            }
        }
        let bound = bind(&t.device, &t.queue, &t.uploads, &mut gpu, &self.plan, view, t.color_format, t.depth_format, self.draw)?;
        drop(gpu);
        let viewport = [0.0, 0.0, t.size.0 as f32, t.size.1 as f32];
        let (device, queue, uploads) = (t.device.clone(), t.queue.clone(), t.uploads.clone());
        let (color, depth) = (t.color.clone(), t.depth.clone());
        let stencil = t.depth_format.has_stencil_aspect();
        let stencil_reference = u32::from(self.draw.stencil.reference);
        let size = t.size;
        let plan = self.plan.clone();
        Ok(ExternalEncoded {
            ranges: plan.slots.len(),
            draws: plan.batches.len(),
            passes: 1,
            commands: Box::new(move |encoder| {
                let target = DecoratorTarget { color: &color, depth: &depth, stencil, stencil_reference, size, viewport };
                if let Err(why) = encode(&device, &queue, &uploads, encoder, &target, &plan, &bound, None) {
                    logging::error_once!(target: "native_particles", "particle models: encode: {why}; nothing drawn");
                }
            }),
        })
    }
}

impl native_render::stage::Stage for ModelPass {
    fn name(&self) -> &'static str {
        "particle models"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Particles)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        match self.encoded(t, view) {
            Ok(encoded) => StageWork::Encoded(encoded),
            Err(why) => {
                logging::error_once!(target: "native_particles", "particle models: {why}; the location draws nothing this frame");
                StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
            }
        }
    }
}

static GLUE: OnceLock<Arc<Glue>> = OnceLock::new();

/// Installs the host (with the particle walk's, `native_particles_glue::install`).
pub fn install() {
    let glue = Arc::clone(GLUE.get_or_init(Arc::default));
    render_bridge::native_particle_models::set_host(glue);
}
