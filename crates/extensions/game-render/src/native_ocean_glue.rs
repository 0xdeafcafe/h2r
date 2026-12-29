//! The host of `render_bridge::water_end`'s ocean draw
//! (docs/engine/render-bridge/display.md, "The water end"): the BSP
//! ocean's layer-3 pass compiled from the map (`native_render::ocean_gpu`)
//! and drawn as a water scene stage on the bound target.
//!
//! | Step | Where |
//! |---|---|
//! | shader, material, `vrtx`, bitmaps | the world's worker, [`load`] |
//! | compile for the grid stream's format | the first draw, on the guest thread (the format table is guest memory) |
//! | grid vertices and quads | the world's worker reads the definition's section from the map ([`native_render::load::ocean_geometry`]); the first draw over a world uploads it |
//! | targets `0x15`, `0x16` | the frame graph's surfaces for their roles (`TargetRef::Game`, [`sampled_targets`]), sampled in place ([`native_render::Stage::samples`]) |
//!
//! What it cannot make is a named cause (`water ocean: <cause>`), never
//! a guest draw.

use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use map::{Map, TagId};
use native_render::gpu::Image;
use native_render::look::{self, Stage};
use native_render::object_streams::StreamFormats;
use native_render::ocean_gpu::{self, OceanDraw, OceanGrid, OceanTarget, OceanProgram, OceanSet, OceanSource};
use render_bridge::water_end::{self, ocean};
use tags_material::Material;
use tags::shader::AnimatedProperty;

use crate::native_world_glue::{
    ReadMemory, Ready, StageDecoder, StageImages, StagePalettes, State,
};
use frame_types::{Slot, TargetRef};

/// The ocean of one loaded BSP: what its pass compiles from.
pub struct OceanData {
    /// The water definition's shader.
    pub shader: TagId,
    pub material: Material,
    pub properties: Vec<AnimatedProperty>,
    pub rasterizer: Option<TagId>,
    /// The pass's `vrtx` rigid classification.
    pub microcode: Vec<u8>,
    pub semantics: Vec<u16>,
    /// The bitmap stages' images, decoded through the load's palettes.
    pub images: Vec<(Stage, Image)>,
    pub palettes: StagePalettes,
    /// The definition's quads and stream, as retail's draw reads them once
    /// `0x0012de70` has loaded the block.
    pub geometry: native_render::load::OceanGeometry,
}

/// The ocean of the BSP `bsp`: whether it has a water definition
/// (`render.stats`' found `oceans`), and `None` when there is nothing to
/// draw (no definition, or the first's shader -1, which the water end
/// skips), else the data or why it cannot be drawn.
pub fn load<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    bsp: TagId,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
) -> (bool, Option<Result<OceanData, String>>) {
    use native_render::load::OceanShader;
    let shader = match native_render::load::ocean_shader(map, bsp) {
        Ok(OceanShader::Shader(shader)) => shader,
        Ok(none) => return (none.found(), None),
        Err(e) => return (true, Some(Err(format!("water definitions: {e}")))),
    };
    let geometry = native_render::load::ocean_geometry(map, bsp, &mut crate::native_decorators_glue::Raw(files))
        .map_err(|e| format!("water geometry: {e}"))
        .and_then(|g| g.ok_or_else(|| "water geometry: no water definition".to_owned()));
    let data = geometry.and_then(|geometry| load_shader(map, files, shader, geometry, images, decoder));
    if let Err(why) = &data {
        logging::error!(target: "native_ocean", "the ocean does not load ({why}); its draw is the gap `water ocean: program`");
    }
    (true, Some(data))
}

fn load_shader<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shader: TagId,
    geometry: native_render::load::OceanGeometry,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
) -> Result<OceanData, String> {
    let mut lib = tags_material::ShaderLibrary::read(map).map_err(|e| format!("shader library: {e}"))?;
    let rasterizer = map
        .tags()
        .iter()
        .find(|tag| tag.group.0 == *b"matg")
        .and_then(|tag| tag.location)
        .and_then(|loc| {
            crate::native_lights_glue::matg_rasterizer_bitmap(lib.metadata(), loc.address, crate::native_lights_glue::RASTERIZER_DATUM_14)
        });
    let material = lib.material(shader, None).map_err(|e| format!("material: {e}"))?;
    let properties = native_render::layer_pass::instance_properties(&lib, shader);
    let (_, imp) = ocean_gpu::implementation(&material)?;
    let vrtx = imp.vertex_shader.ok_or("layer 3 pass 0 has no vertex shader")?;
    let address = map
        .tag(vrtx)
        .ok()
        .and_then(|t| t.location)
        .map(|l| l.address)
        .ok_or("the vertex shader tag has no address")?;
    let microcode = look::vertex_program(lib.metadata(), address, look::RIGID_CLASSIFICATION)
        .ok_or("the vertex shader has no rigid program")?;
    let semantics = look::vertex_semantics(lib.metadata(), address, look::RIGID_CLASSIFICATION)
        .ok_or("the rigid program's inputs do not read")?;
    let (supplied, _) = ocean_gpu::supplied(imp, rasterizer)?;
    // Each stage's image, or every image of a stage an animated bitmap
    // frame reaches: the draw binds the one its frame selects.
    let mut stages = Vec::new();
    for (n, stage) in ocean_gpu::stage_bitmaps(&supplied)? {
        let Stage::Bitmap { bitmap, image } = stage else { continue };
        decoder.decode(map, files, images, bitmap, image, n, false)?;
        let (_, key) = decoder.stage_key((bitmap, image), n);
        let decoded = images.get(&(bitmap, key)).cloned().ok_or_else(|| format!("stage {n} bitmap image {image} did not decode"))?;
        stages.push((stage, decoded));
    }
    Ok(OceanData {
        shader,
        material,
        properties,
        rasterizer,
        microcode,
        semantics,
        images: stages,
        palettes: decoder.used().clone(),
        geometry,
    })
}

/// The ocean set on the device last recorded with.
static GPU: Mutex<Option<(wgpu::Device, OceanSet)>> = Mutex::new(None);

/// The compiled pass and the grid of the last draw, for the world they
/// were made over (its `Ready`'s address) and the stream format.
#[derive(Default)]
struct Cached {
    program: Option<(usize, u8, Arc<OceanProgram>)>,
    grid: Option<Arc<OceanGrid>>,
}

struct Glue {
    state: State,
    cached: Mutex<Cached>,
}

/// What a grid is made of: the world it was loaded with (its `Ready`'s
/// address) and the quads.
fn grid_key(world: usize, quads: &[[u16; 4]]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    world.hash(&mut h);
    quads.hash(&mut h);
    h.finish()
}

impl Glue {
    /// The loaded world and its ocean, which must be the one the guest
    /// draws (its shader `shader`).
    fn world(&self, mem: &dyn GuestMemory, shader: u32) -> Result<Arc<Ready>, ocean::Cause> {
        let ready = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            crate::native_world_glue::ready_or_pending(&state, mem, "ocean").ok_or("world")?
        };
        let data = ready.ocean.get().ok_or("world")?;
        let data = data.as_ref().as_ref().map_err(|_| "program")?;
        if data.shader.0 & 0xffff != shader & 0xffff {
            return Err("program");
        }
        Ok(ready)
    }

    fn program(&self, ready: &Arc<Ready>, data: &OceanData, mem: &dyn GuestMemory) -> Result<Arc<OceanProgram>, ocean::Cause> {
        let world = Arc::as_ptr(ready) as usize;
        let kind = data.geometry.kind;
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((w, k, p)) = &cached.program
            && (*w, *k) == (world, kind)
        {
            return Ok(Arc::clone(p));
        }
        let formats = StreamFormats::read(&ReadMemory(mem)).ok_or("stream")?;
        let stream = formats.elements(kind).map_err(|_| "stream")?;
        let src = OceanSource {
            material: &data.material,
            properties: &data.properties,
            rasterizer: data.rasterizer,
            microcode: &data.microcode,
            semantics: &data.semantics,
        };
        let program = ocean_gpu::compile(&src, &stream).map_err(|why| {
            logging::warn!(target: "native_ocean", "the ocean pass does not compile for stream type {kind} ({why})");
            "program"
        })?;
        let program = Arc::new(program);
        *cached = Cached { program: Some((world, kind, Arc::clone(&program))), grid: None };
        Ok(program)
    }

    /// The grid of the world's geometry, the stream's bytes laid out for
    /// `program`.
    fn grid(&self, world: usize, program: &OceanProgram, geometry: &native_render::load::OceanGeometry, quads: &[[u16; 4]]) -> Result<Arc<OceanGrid>, ocean::Cause> {
        if program.stride != usize::from(geometry.stride) {
            return Err("stream");
        }
        let key = grid_key(world, quads);
        let mut cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(grid) = cached.grid.as_ref().filter(|g| g.key == key) {
            return Ok(Arc::clone(grid));
        }
        let grid = Arc::new(ocean_gpu::grid(program, &geometry.vertices, quads, key).map_err(|_| "stream")?);
        cached.grid = Some(Arc::clone(&grid));
        Ok(grid)
    }
}

impl water_end::OceanHost for Glue {
    fn is_replaced(&self, mem: &dyn GuestMemory) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        crate::native_world_glue::current_ready(&state, mem).is_some_and(|ready| ready.sea_replaced)
    }

    fn quads(&self, mem: &dyn GuestMemory, draw: &ocean::Draw) -> Result<frame_scene::late::WaterComposite, ocean::Cause> {
        let ready = self.world(mem, draw.ocean.shader)?;
        let data = ready.ocean.get().and_then(|d| d.as_ref().as_ref().ok()).ok_or("program")?;
        Ok(frame_scene::late::WaterComposite { quads: data.geometry.quads.clone() })
    }

    fn draw(&self, mem: &mut dyn GuestMemory, draw: &ocean::Draw, quads: &frame_scene::late::WaterComposite) -> Result<(), ocean::Cause> {
        let ready = self.world(&*mem, draw.ocean.shader)?;
        let data = ready.ocean.get().and_then(|d| d.as_ref().as_ref().ok()).ok_or("program")?;
        let program = self.program(&ready, data, &*mem)?;
        let grid = self.grid(Arc::as_ptr(&ready) as usize, &program, &data.geometry, &quads.quads)?;
        // The reflection and refraction targets (0x15, 0x16): the frame
        // graph's surfaces for their roles, which the copy and the
        // reflection drew into before this draw.
        let (targets, target_sizes) = sampled_targets(&*mem, &program.sampled())?;
        // The palettes the load expanded its stages through must still be
        // the ones bound (`native_targets_glue::stage_palette`).
        if !crate::native_world_glue::palettes_hold(&data.palettes, &|n| crate::native_world_glue::stage_palette(&*mem, n)) {
            return Err("palette");
        }
        let pass = OceanPass {
            data: Arc::clone(&ready),
            program,
            grid,
            rows: draw.ocean.rows.map(|r| r.map(f32::from_bits)),
            structure: draw.ocean.structure,
            time: native_render::layer_pass::render_time(&ReadMemory(&*mem)),
            targets,
            target_sizes,
        };
        crate::native_targets_glue::push(&*mem, Slot::AfterLights, pass);
        Ok(())
    }
}

/// The frame targets of the game targets `targets` (in order) and their
/// guest sizes: each a live table entry's first surface
/// (`native_shadows_glue::target_header`) named by its role, else
/// `target`.
pub(crate) fn sampled_targets(mem: &dyn GuestMemory, targets: &[u8]) -> Result<(Vec<TargetRef>, Vec<(u32, u32)>), ocean::Cause> {
    targets
        .iter()
        .map(|&t| {
            let header = crate::native_shadows_glue::target_header(mem, u32::from(t)).ok_or("target")?;
            match crate::native_targets_glue::target_ref(mem, header, true) {
                r @ TargetRef::Game(_) => {
                    let shape = native_render::frame_graph::targets::guest_target(r).ok_or("target")?;
                    Ok((r, shape.size))
                }
                _ => Err("target"),
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|v| v.into_iter().unzip())
}

/// One ocean draw as the render thread records it.
struct OceanPass {
    /// Keeps the world (and so its ocean data) alive while queued.
    data: Arc<Ready>,
    program: Arc<OceanProgram>,
    grid: Arc<OceanGrid>,
    rows: [[f32; 4]; 3],
    structure: frame_scene::StructureParameters,
    time: Option<f64>,
    /// The targets the pass samples, in `OceanProgram::sampled`'s order,
    /// and their guest sizes.
    targets: Vec<TargetRef>,
    target_sizes: Vec<(u32, u32)>,
}

impl native_render::Stage for OceanPass {
    fn name(&self) -> &'static str {
        "ocean"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Water)
    }

    fn samples(&self) -> Vec<TargetRef> {
        self.targets.clone()
    }

    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &native_render::program::ViewInputs) -> native_render::StageWork {
        let Some(w_clip) = view.w_clip else { unimplemented!("ocean: the view's W-buffer clip") };
        let (data, program, grid) = (Arc::clone(&self.data), Arc::clone(&self.program), Arc::clone(&self.grid));
        let (rows, structure, time) = (self.rows, self.structure, self.time);
        let (device, queue, uploads) = (t.device.clone(), t.queue.clone(), t.uploads.clone());
        let (color, depth, formats) = (t.color.clone(), t.depth.clone(), (t.color_format, t.depth_format));
        let (guest_size, size, z_scale, constants) = (view.guest_size, view.size, view.z_scale, view.constants);
        let (sampled, target_sizes) = (t.sampled.clone(), self.target_sizes.clone());
        // Reflections Planar and Full read the view's own mirror, under
        // the retail combiner weights.
        let mirror = t.full_reflections || native_render::options::reflections() == native_render::options::Reflections::Planar;
        crate::native_targets_glue::encoded(move |encoder| {
            let mut gpu = GPU.lock().unwrap_or_else(|e| e.into_inner());
            if gpu.as_ref().is_none_or(|(d, set)| *d != device || !set.holds(&program)) {
                let images: &[(Stage, Image)] = data.ocean.get().and_then(|d| d.as_ref().as_ref().ok()).map_or(&[], |d| &d.images);
                let mut stage_image = |s: Stage| images.iter().find(|(k, _)| *k == s).map(|(_, i)| i.clone());
                match OceanSet::new(&device, &queue, Arc::clone(&program), &mut stage_image) {
                    Ok(set) => *gpu = Some((device.clone(), set)),
                    Err(why) => {
                        logging::warn!(target: "native_ocean", "the ocean set does not upload ({why})");
                        render_bridge::gap::once("water ocean: program");
                        render_bridge::water_stats::refused("ocean_gap:program", 1);
                        return;
                    }
                }
            }
            let Some((_, set)) = gpu.as_mut() else { return };
            let draw = OceanDraw {
                view: constants,
                w_clip: Some(w_clip),
                rows,
                structure: &structure,
                time,
                grid: &grid,
                target_sizes: &target_sizes,
                mirror,
            };
            let mut target = OceanTarget {
                device: &device,
                queue: &queue,
                uploads: &uploads,
                encoder,
                color: &color,
                color_format: formats.0,
                depth: &depth,
                depth_format: formats.1,
                viewport: [0.0, 0.0, size.0 as f32, size.1 as f32],
                guest_size,
                size,
                z_scale,
                sampled: &sampled,
            };
            // `drawn.oceans` counts the frames the pass records, and
            // `drawn.oceans_mirror` (or `oceans_retail`,
            // `oceans_mirror_no_stage`) the program it drew with; a refusal
            // is counted by its cause's first word and logged once in full.
            match set.record(&mut target, &draw) {
                Ok(choice) => {
                    render_bridge::water_stats::drawn("oceans");
                    render_bridge::water_stats::drawn(choice.drawn_key());
                }
                Err(cause) => {
                    render_bridge::gap::once(format_args!("water ocean: {cause}"));
                    let name = cause.split(':').next().unwrap_or(&cause);
                    render_bridge::water_stats::refused(&format!("ocean_gap:{name}"), 1);
                }
            }
        })
    }
}

/// Installs the ocean host over the world's state
/// (`native_world_glue::install`).
pub fn install(state: State) {
    water_end::set_ocean_host(Arc::new(Glue { state, cached: Mutex::new(Cached::default()) }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    /// Target `n` live, its first surface linear A8R8G8B8 of `w` x `h`.
    fn live_target(m: &mut FlatMemory, n: u32, (w, h): (u32, u32)) {
        use render_bridge::native_targets::{TARGET_STRIDE, TARGET_SURFACE, TARGETS};
        let d = TARGETS + n * TARGET_STRIDE;
        m.set_u32(d + 0x88, 0x1000).unwrap();
        m.set_u32(d + 0x78, 1).unwrap();
        let header = d + TARGET_SURFACE;
        m.set_u32(header + 0x0c, (0x12 << 8) | (2 << 4)).unwrap();
        m.set_u32(header + 0x10, (w - 1) | ((h - 1) << 12) | ((w * 4 / 64 - 1) << 24)).unwrap();
    }

    #[test]
    fn the_reflection_and_refraction_are_their_roles_frame_targets() {
        use render_bridge::native_targets::{TARGET_STRIDE, TARGETS};
        let mut m = FlatMemory::new(TARGETS, (0x20 * TARGET_STRIDE) as usize);
        live_target(&mut m, 0x16, (640, 480));
        live_target(&mut m, 0x15, (512, 256));
        let (refs, sizes) = sampled_targets(&m, &[0x16, 0x15]).unwrap();
        assert_eq!(refs, [TargetRef::Game(0x16), TargetRef::Game(0x15)]);
        assert_eq!(sizes, [(512, 256), (512, 256)]);
        assert_eq!(sampled_targets(&m, &[]).unwrap(), (Vec::new(), Vec::new()));
    }

    #[test]
    fn a_target_not_made_is_the_target_cause() {
        use render_bridge::native_targets::{TARGET_STRIDE, TARGETS};
        let mut m = FlatMemory::new(TARGETS, (0x20 * TARGET_STRIDE) as usize);
        live_target(&mut m, 0x16, (640, 480));
        assert_eq!(sampled_targets(&m, &[0x16, 0x15]).unwrap_err(), "target");
        m.set_u8(TARGETS + 0x16 * TARGET_STRIDE + 0x95, 1).unwrap();
        assert_eq!(sampled_targets(&m, &[0x16]).unwrap_err(), "target", "disabled");
    }

    #[test]
    fn a_grid_key_follows_the_world_and_the_quads() {
        let quads = [[0, 1, 2, 3]];
        assert_eq!(grid_key(0x1000, &quads), grid_key(0x1000, &quads));
        assert_ne!(grid_key(0x1000, &quads), grid_key(0x2000, &quads));
        assert_ne!(grid_key(0x1000, &quads), grid_key(0x1000, &[[0, 1, 3, 2]]));
    }
}
