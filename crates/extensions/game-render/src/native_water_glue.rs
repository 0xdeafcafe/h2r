//! The native water's host (docs/engine/native-render/world/native-water-fog.md, "Stage 4b:
//! water and the rest"): over the native world's loaded BSP, it compiles
//! the transparent parts' layer-6 passes at the load ([`load`]), and at
//! the layer-6 call puts the view's water in the frame step's scene
//! (`frame_scene::WaterState`) and pushes a stage that draws the scene's
//! copy (`render_bridge::native_water`).
//!
//! A sampled render target is the frame graph's surface for its role
//! (`TargetRef::Game`), which the stage names
//! (`native_render::Stage::samples`) and is handed in place. Engine
//! texture 5 samples a copy of the bound colour for the view's own target.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use render_bridge::native_water::Host;
use map::{Map, TagId};
use native_render::fog_gpu::{FogProgram, FogWords};
use native_render::look::{self, Stage};
use native_render::program::ViewInputs;
use native_render::water_gpu::{self, Supply, WaterSet, WATER_LAYER};
use native_render::{Stage as FrameStage, StageWork};
use frame_types::{Slot, TargetRef};
use native_render::world::{LightmapKey, Owner, World};

use crate::native_world_glue::{Ready, StageDecoder, StageImages, State};

/// The water of one loaded world: what compiled, the parts the native
/// pass draws, and the engine-texture supplies it needs per view.
pub struct WaterData {
    /// Shader datums whose pool surface draws from the sorted layer-15 list.
    pub pools: Arc<BTreeSet<u32>>,
    /// Each material's resolved layer-6 passes (with the engine stages
    /// kept) and their compiled programs, in draw order.
    pub passes: HashMap<u16, Vec<native_render::fog_gpu::FogPass>>,
    pub programs: HashMap<u16, Vec<FogProgram>>,
    /// The fog words each material's passes set themselves (a water pass
    /// that reads the fog register gets the device's fog).
    pub words: HashMap<u16, FogWords>,
    /// The parts the pass draws, in the transparents' order: owner and
    /// part, index range, lightmap page and material.
    pub parts: Vec<((Owner, u32), (u32, u32, Option<LightmapKey>, u16))>,
    /// The skip's table: each part with its material's shader by tag
    /// index.
    pub part_set: HashMap<(Owner, u32), u16>,
    /// The distinct render targets the passes sample (their engine
    /// stages' `Target` supplies), ascending.
    pub targets: Vec<u32>,
    /// Whether any pass samples the view's own target.
    pub samples_view: bool,
}

/// The transparent materials the Halo 2 edge path reads: a material of
/// another game's shaders (`foreign`: the BSP's Halo 1 and Halo 3 looks)
/// has no Halo 2 template to look up; its water draws in that game's
/// renderer (`h3_render::water`), so this path never sees it.
fn edge_candidates(world: &World, foreign: &std::collections::HashSet<u16>) -> Vec<u16> {
    world.transparents.iter().map(|t| t.material).filter(|m| !foreign.contains(m)).collect::<BTreeSet<_>>().into_iter().collect()
}

/// Loads the water edge blend's passes over the world's transparent
/// parts (the water surfaces), called from the world's worker before its
/// draws are kept. One line says how many translated and why the rest
/// stay on the D3D path.
pub fn load<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    lightmaps: &HashMap<LightmapKey, native_render::gpu::Image>,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
    foreign: &std::collections::HashSet<u16>,
) -> WaterData {
    let mut passes: HashMap<u16, Vec<native_render::fog_gpu::FogPass>> = HashMap::new();
    let mut programs: HashMap<u16, Vec<FogProgram>> = HashMap::new();
    let mut words: HashMap<u16, FogWords> = HashMap::new();
    let mut parts: Vec<((Owner, u32), (u32, u32, Option<LightmapKey>, u16))> = Vec::new();
    let materials = edge_candidates(world, foreign);
    let mut pools = BTreeSet::new();
    if !materials.is_empty() {
        if let Ok(mut lib) = tags_material::ShaderLibrary::read(map) {
            let rasterizer = map.tags().iter().find(|tag| tag.group.0 == *b"matg")
                .and_then(|tag| tag.location)
                .and_then(|loc| crate::native_lights_glue::matg_rasterizer_bitmap(
                    lib.metadata(), loc.address, crate::native_lights_glue::RASTERIZER_DATUM_14,
                ));
            let mut refused: HashMap<String, usize> = HashMap::new();
            let mut edge_materials = 0;
            for &m in &materials {
                let Some(&shader) = shaders.get(usize::from(m)) else {
                    *refused.entry("missing BSP material shader".into()).or_default() += 1;
                    continue;
                };
                // The sorted handler reads the stem from the compiled instance.
                // Its live pass supplies animated images and constants at issue.
                let routes = lib.shader(shader).and_then(|instance| {
                    let id = instance.compiled()?.template;
                    let name = map.tag(id).ok().and_then(|t| t.name.as_deref());
                    let template = lib.template(id)?.compiled()?;
                    Ok((water_gpu::sorted_pool(name, template),
                        template.layer_passes(0, WATER_LAYER).is_some_and(|p| !p.is_empty())))
                });
                let edge = match routes {
                    Ok((sorted, edge)) => {
                        if sorted { pools.insert(shader.0); }
                        edge
                    }
                    Err(e) => {
                        *refused.entry(format!("template lookup: {e}")).or_default() += 1;
                        continue;
                    }
                };
                if !edge { continue; }
                edge_materials += 1;
                let compiled = lib.material(shader, None).map_err(|e| format!("material: {e}"))
                    .and_then(|mat| {
                        water_gpu::water_passes(&mat, rasterizer).map_err(|r| r.describe())
                    })
                    .and_then(|ps| {
                        ps.iter()
                            .map(|p| {
                                let code = look::world_program(map, lib.metadata(), p.look.vertex_shader)
                                    .ok_or("no world-space vertex program")?;
                                let mut program = FogProgram::compile(p, &code)?;
                                if let Some(code) = look::rigid_program(map, lib.metadata(), p.look.vertex_shader) {
                                    program.rigid = native_render::program::compile_pass_rigid(&p.look, p.state.alpha_test, &code).ok();
                                }
                                Ok::<_, String>(program)
                            })
                            .collect::<Result<Vec<_>, String>>()
                            .map(|compiled| (ps, compiled))
                    })
                    .and_then(|(ps, mut compiled)| {
                        // Every sampled stage's image, or the material
                        // stays on the D3D path (the compiled program's
                        // dims name what it samples).
                        for (p, c) in ps.iter().zip(&mut compiled) {
                            for (n, s) in p.look.textures.iter().enumerate() {
                                if let Stage::Bitmap { bitmap, image } = *s
                                    && c.program.dims[n].is_some()
                                {
                                    decoder.decode(map, files, images, bitmap, image, n, false)?;
                                    // The stage binds the expansion through its own palette.
                                    c.program.stages[n] = Stage::Bitmap { bitmap, image: decoder.stage_key((bitmap, image), n).1 };
                                }
                            }
                        }
                        Ok((ps, compiled))
                    });
                match compiled {
                    Ok((ps, compiled)) => {
                        words.insert(m, compiled.first().map(|p| p.words).unwrap_or_default());
                        passes.insert(m, ps);
                        programs.insert(m, compiled);
                    }
                    Err(why) => *refused.entry(why).or_default() += 1,
                }
            }
            let mut unlit = 0;
            for t in &world.transparents {
                let Some(compiled) = programs.get(&t.material) else { continue };
                if let Owner::Instance(i) = t.owner {
                    let refusal = if world.rows(i).is_none() {
                        Some("placement_rows")
                    } else if compiled.iter().any(|p| p.rigid.is_none()) {
                        Some("rigid_program")
                    } else if compiled.iter().any(|p| p.rigid.as_ref().is_some_and(|r| r.inputs & !t.inputs != 0)) {
                        Some("placement_streams")
                    } else {
                        None
                    };
                    if let Some(cause) = refusal {
                        *refused.entry(cause.into()).or_default() += 1;
                        render_bridge::native_layers::count(WATER_LATE_LAYER.into(), format!("refused_{cause}_load"), 1);
                        continue;
                    }
                }
                let samples_lightmap = compiled.iter().any(|c| {
                    c.program.stages.iter().zip(&c.program.dims).any(|(s, d)| matches!(s, Stage::Lightmap) && d.is_some())
                });
                if samples_lightmap && !t.lightmap.is_some_and(|k| lightmaps.contains_key(&k)) {
                    unlit += 1;
                    continue;
                }
                parts.push(((t.owner, t.part), (t.first_index, t.index_count, t.lightmap, t.material)));
            }
            // Each refusal and each part left unlit is a water draw not
            // made: named once as a gap and counted (`render.stats`'
            // `water.refused`).
            for (cause, n) in &refused {
                water_gap(&format!("load:{cause}"), *n as u64);
            }
            water_gap("load:lightmap_page", unlit as u64);
            render_bridge::water_stats::set_found("edge_materials", edge_materials as u64);
            render_bridge::water_stats::set_found("pool_shaders", pools.len() as u64);
            let mut why: Vec<_> = refused.into_iter().collect();
            why.sort();
            let summary = format!(
                "{} of {edge_materials} layer-6 edge materials translate, {} edge parts eligible ({unlit} without lightmap); {} sorted pool shaders use live layer 15; refusals: {why:?}",
                programs.len(),
                parts.len(),
                pools.len(),
            );
            if why.is_empty() {
                logging::debug!(target: "native_water", "{summary}");
            } else {
                logging::warn!(target: "native_water", "{summary}");
            }
        } else {
            logging::warn!(target: "native_water", "shader library unreadable for {} transparent materials", materials.len());
        }
    }
    let mut targets: Vec<u32> = passes
        .values()
        .flat_map(|ps| {
            ps.iter()
                .flat_map(|p| p.look.textures.iter().filter_map(|s| water_gpu::supply_of(*s)))
                .filter_map(|s| match s { Supply::Target(t) => Some(t), Supply::View => None })
        })
        .collect();
    targets.sort_unstable();
    targets.dedup();
    let samples_view = passes
        .values()
        .any(|ps| ps.iter().any(|p| p.look.textures.iter().any(|s| water_gpu::supply_of(*s) == Some(Supply::View))));
    let part_set: HashMap<(Owner, u32), u16> = parts
        .iter()
        .filter_map(|&(k, (_, _, _, m))| Some((k, shaders.get(usize::from(m))?.0 as u16)))
        .collect();
    WaterData {
        pools: Arc::new(pools),
        passes,
        programs,
        words,
        parts,
        part_set,
        targets,
        samples_view,
    }
}

/// `n` water edge draws not made for `cause`: a gap named once
/// (`native water edge: <cause>`) and counted as `edge_<cause>` in
/// `render.stats`' `water.refused`.
fn water_gap(cause: &str, n: u64) {
    if n == 0 {
        return;
    }
    render_bridge::water_stats::refused(&format!("edge_{cause}"), n);
    logging::gap!((), "native water edge: {cause}; those parts draw nothing");
}

/// `n` edge parts the upload could not draw (`WaterSet::draws_part`).
pub(crate) fn refuse_parts(cause: &str, n: usize) {
    water_gap(cause, n as u64);
}

/// Builds the water resources on the BSP loader's device.
pub fn upload_water(
    water: &WaterData,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    stage_image: &mut dyn FnMut(Stage) -> Option<native_render::gpu::Image>,
    lightmap_image: &mut dyn FnMut(LightmapKey) -> Option<native_render::gpu::Image>,
) -> WaterSet {
    let mut programs = HashMap::new();
    for (&m, compiled) in &water.programs {
        if let Some(ps) = water.passes.get(&m) {
            programs.insert(m, (ps.clone(), compiled.clone()));
        }
    }
    let set = WaterSet::new(
        device, queue, world, water.parts.clone(), programs, water.targets.clone(), water.samples_view,
        stage_image, lightmap_image,
    );
    if hooks::native_verbose() {
        logging::debug!(
            target: "native_water", "{} materials' layer-6 passes uploaded, {} parts, targets {:?}, samples the view: {}",
            set.len(),
            water.parts.len(),
            water.targets,
            water.samples_view
        );
    }
    set
}

struct Glue {
    state: State,
}

impl Host for Glue {
    fn draw_view(
        &self,
        mem: &dyn GuestMemory,
        key: frame_scene::ViewKey,
        clusters: &[u16],
        placements: &[u16],
    ) {
        let ready = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ready) = crate::native_world_glue::ready_or_pending(&state, mem, "water")
            else {
                return;
            };
            ready
        };
        // A BSP with no water parts or pools publishes no water
        // (`native_world_glue::load_ready`).
        let Some((water, _)) = ready.water.get() else { return };
        let selected = crate::native_fog_glue::scene_parts(&water.parts, clusters, placements);
        if selected.is_empty() { return; }
        let late = crate::native_fog_glue::scene_layer(mem, key, WATER_LATE_LAYER, &selected, &water.words);
        let targets = water.targets.iter().map(|&id| TargetRef::Game(u8::try_from(id)
            .expect("one_frame: water target index"))).collect();
        let samples_view = water.samples_view;
        crate::native_targets_glue::push(mem, Slot::AfterLights, WaterViewPass {
            ready, selected: crate::native_fog_glue::late_selected(&late.parts),
            fogs: crate::native_fog_glue::late_fogs(&late.materials), samples_view, targets,
        });
        render_bridge::scene_step::late_drawn(key, WATER_LATE_LAYER);
        render_bridge::water_stats::drawn("edge_views");
    }
}

/// The water's layer, as the scene names it.
const WATER_LATE_LAYER: u8 = WATER_LAYER as u8;

/// Installs the host over the world's state (`native_world_glue::install`).
pub fn install(state: State) {
    render_bridge::native_water::set_host(Arc::new(Glue { state }));
}

/// One view's water.
struct WaterViewPass {
    ready: Arc<Ready>,
    /// The parts the masks surrendered, in the layer's item order.
    selected: Vec<(Owner, u32)>,
    /// Each material's fog unit and colour, resolved at the ask.
    fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    samples_view: bool,
    /// The render targets the passes sample, in `WaterData::targets`'
    /// order.
    targets: Vec<TargetRef>,
}

impl WaterViewPass {
    /// What the bound colour must be when a material samples the view: one
    /// that can be copied and filtered; in a stereo run the two-layer colour,
    /// whose copy is a two-layer one.
    fn preflight(&self, t: &gfx::external::ExternalAttachments) -> Result<(), &'static str> {
        if self.samples_view {
            if !gfx::program::filterable(t.color_format, t.device.features()) {
                return Err("the bound colour is not filterable for the scene stages");
            }
            if t.color.texture().format() != t.color_format || !WaterSet::can_copy(&t.color, t.size, native_render::program::drawing_multiview()) {
                return Err("the bound colour cannot be copied for the scene stages");
            }
        }
        Ok(())
    }
}

impl FrameStage for WaterViewPass {
    fn name(&self) -> &'static str {
        "water"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Water)
    }

    fn samples(&self) -> Vec<TargetRef> {
        self.targets.clone()
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md):
    /// the water's own are layered peeks, its render targets
    /// ([`WaterViewPass::targets`]; the frame graph copies both eyes' into two
    /// layers, [`native_render::fog_gpu::peeked_stages`]) and the view (a
    /// copy of the colour: the run's two-layer colour copied whole,
    /// `WaterSet::make_copy`, one layer per eye's). Its passes read their
    /// view registers from the eye block (`FogProgram::compile`), and draw
    /// once their multiview pipelines are made; until then the eyes are
    /// walked apart.
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        _lighting: native_render::lighting::Lighting, _sharp_shadows: bool,
    ) -> bool {
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { return false };
        let _multiview = native_render::program::multiview_scope();
        gpu.prewarm_water(device, color, depth)
    }

    /// [`Self::record`] for both eyes: the same packets, drawn by the
    /// multiview pipelines in the pass the frame graph opens on the
    /// two-layer targets.
    fn record_stereo(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        let _multiview = native_render::program::multiview_scope();
        self.record(t, view)
    }

    /// The water's draws join the render pass open on the attachments; a
    /// set that samples the view's own target copies it first, so it
    /// records encoded commands (their pass multiview in a stereo run).
    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> StageWork {
        if view.w_clip.is_none() {
            unimplemented!("water: the view's W-buffer clip");
        }
        if let Err(why) = self.preflight(t) {
            unimplemented!("water: {why}");
        }
        let viewport = crate::native_fog_glue::late_viewport(view);
        let sampled: Vec<Option<wgpu::TextureView>> = t.sampled.iter().map(|l| l.as_ref().map(|l| l.layers.clone())).collect();
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { unimplemented!("water: world geometry unavailable") };
        let work = if self.samples_view {
            gpu.water_encoded(
                &t.device, &t.queue, &t.uploads, &t.color, t.color_format, &t.depth, t.depth_format,
                t.size, viewport, gfx::external::TargetCopy::Display, &self.selected, &sampled, view, &self.fogs,
            )
            .map(StageWork::Encoded)
        } else {
            gpu.water_draws(&t.device, t.color_format, t.depth_format, t.size, viewport, &self.selected, &sampled, view, &self.fogs)
                .map(StageWork::Draws)
        };
        work.unwrap_or_else(|why| unimplemented!("water: {why}"))
    }
}
