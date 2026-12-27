//! The native fog's host (docs/engine/native-render/world/native-water-fog.md, "Stage 4b"):
//! over the native world's loaded BSP (`native_world_glue`, which loads it
//! at the first layer 3 of a map), it compiles each material's layer-16
//! passes at the load and pushes one stage per view at the layer-16 call
//! (`render_bridge::native_fog`).
//!
//! - **At load** ([`load`], on the world's worker): each material's
//!   layer-16 passes (`native_render::fog_gpu::layer_passes_selected`,
//!   the planar gate's implementation, [`LOADED_IMPLEMENTATION`])
//!   compiled with their own programs ([`FogProgram::compile`]), all or
//!   nothing, their stage images decoded and their fog words kept; then
//!   the parts that can draw. One line says how many and why the rest do
//!   not.
//! - **Per view** ([`Host::draw_view`]): each material's own fog words
//!   resolve over the render-state shadow. A material that leaves a word
//!   unset with no shadow value panics by name.
//! - **The scene** (docs/engine/frame-scene/frame-scene.md, slice 5): the resolved
//!   words and the visible parts go into the view's late layer
//!   (`render_bridge::scene_step::record_late`) and the stage draws the
//!   scene's copy.
//! - **The stage** (`FogViewPass`): `GpuWorld::fog_draws` over the loaded
//!   depth, with the frame's view.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use render_bridge::native_fog::Host;
use map::{Map, TagId};
use native_render::fog_gpu::{self, FogProgram, FogWords, FOG_WORD_SLOTS};
use native_render::gpu::Image;
use native_render::look::{self, Stage};
use native_render::program::{self, ViewInputs};
use native_render::world::{LightmapKey, Owner, World};
use frame_scene::{LateMaterial, LatePart};

use crate::native_world_glue::{ReadMemory, Ready, StageDecoder, StageImages, State};

/// The implementation of its layer-16 passes the load compiles: the one
/// layer 16's build binds for a record with the planar gate open
/// (`native_render::fog::layer_implementation`: 2). A pass with a single
/// implementation draws it for every item; an item whose record binds
/// another is not drawn.
pub const LOADED_IMPLEMENTATION: u8 = 2;

/// The fog of one loaded world, kept for the whole load: what compiled
/// with its fog words, and the parts the native pass draws.
pub struct FogView {
    /// Each material's compiled layer-16 passes, in draw order (cloned
    /// into the GPU set at the upload).
    pub programs: HashMap<u16, Vec<FogProgram>>,
    /// Each material's fog words, to resolve over the device's per view.
    pub words: HashMap<u16, FogWords>,
    /// The parts the pass draws, in the world's draw order: owner and
    /// part, index range, lightmap page and material.
    pub parts: Vec<((Owner, u32), (u32, u32, Option<LightmapKey>, u16))>,
    /// Each drawn part with its material's shader by tag index.
    pub part_set: HashMap<(Owner, u32), u16>,
    /// The materials left on the D3D path, by reason (the render census,
    /// `render_census`).
    pub refused: Vec<(String, Vec<u16>)>,
    /// The materials whose placements stay on the D3D path, by reason.
    pub rigid_refused: Vec<(String, Vec<u16>)>,
}

/// Compiles every material's layer-16 passes over the world (all of its
/// materials, not only the native world's: a material that stays on the
/// D3D path for layer 3 may still fog natively) and picks the parts that
/// can draw. Called from the world's worker, before its draws are kept.
pub fn load<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    lightmaps: &HashMap<LightmapKey, Image>,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
) -> FogView {
    let mut programs: HashMap<u16, Vec<FogProgram>> = HashMap::new();
    let mut words: HashMap<u16, FogWords> = HashMap::new();
    let mut parts: Vec<((Owner, u32), (u32, u32, Option<LightmapKey>, u16))> = Vec::new();
    let mut refusals: (Vec<(String, Vec<u16>)>, Vec<(String, Vec<u16>)>) = Default::default();
    let materials: Vec<u16> = world.draws.iter().map(|d| d.material).collect::<BTreeSet<_>>().into_iter().collect();
    if !materials.is_empty() {
        match tags_material::ShaderLibrary::read(map) {
            Ok(mut lib) => {
                let mut refused: HashMap<String, Vec<u16>> = HashMap::new();
                let mut rigid_refused: HashMap<String, Vec<u16>> = HashMap::new();
                // Every material resolved first. A pass that leaves the
                // cull unset draws with the one the draw before it left
                // (`fog_gpu::RunningCull`).
                let resolved: Vec<(u16, TagId, Result<tags_material::Material, String>)> = materials
                    .iter()
                    .filter_map(|&m| {
                        let &shader = shaders.get(usize::from(m))?;
                        Some((m, shader, lib.material(shader, None).map_err(|e| format!("material: {e}"))))
                    })
                    .collect();
                let rasterizer = map
                    .tags()
                    .iter()
                    .find(|tag| tag.group.0 == *b"matg")
                    .and_then(|tag| tag.location.as_ref())
                    .and_then(|loc| {
                        crate::native_lights_glue::matg_rasterizer_bitmap(
                            lib.metadata(),
                            loc.address,
                            crate::native_lights_glue::RASTERIZER_DATUM_14,
                        )
                    });
                let selection = fog_gpu::Selection {
                    rasterizer,
                    // The fog set binds 2D stage images only.
                    normalization: None,
                    implementation: Some(usize::from(LOADED_IMPLEMENTATION)),
                    targets: false,
                    ..Default::default()
                };
                for (m, _, mat) in resolved {
                    // A material with no layer-16 pass has nothing for the
                    // fog layer to draw (retail's layer draw skips it): not
                    // a refusal.
                    if mat.as_ref().is_ok_and(|mat| {
                        !mat.layers.iter().any(|l| l.lod == 0 && l.layer == native_render::fog::FOG_LAYER && !l.passes.is_empty())
                    }) {
                        continue;
                    }
                    let compiled = mat
                        .and_then(|mat| {
                            fog_gpu::layer_passes_selected(&mat, native_render::fog::FOG_LAYER, selection).map_err(|r| r.describe())
                        })
                        .and_then(|passes| {
                            passes
                                .iter()
                                .map(|p| {
                                    let code = look::world_program(map, lib.metadata(), p.look.vertex_shader)
                                        .ok_or("no world-space vertex program")?;
                                    let mut program = FogProgram::compile(p, &code)?;
                                    // The rigid classification for the
                                    // material's placements (their rows in
                                    // c[50..52], as 0x0004d830 uploads
                                    // them). A rigid program that does not
                                    // compile leaves the placements on the
                                    // D3D path, not the whole material.
                                    if let Some(rigid) = look::rigid_program(map, lib.metadata(), p.look.vertex_shader) {
                                        match program::compile_pass_rigid(&p.look, p.state.alpha_test, &rigid) {
                                            Ok(r) => program.rigid = Some(r),
                                            Err(e) => rigid_refused.entry(format!("rigid: {e}")).or_default().push(m),
                                        }
                                    }
                                    Ok(program)
                                })
                                .collect::<Result<Vec<_>, String>>()
                        })
                        .and_then(|mut passes| {
                            // Every stage image, or the material stays on
                            // the D3D path.
                            for p in &mut passes {
                                for n in 0..p.program.stages.len() {
                                    if let Stage::Bitmap { bitmap, image } = p.program.stages[n]
                                        && p.program.dims[n].is_some()
                                    {
                                        decoder.decode(map, files, images, bitmap, image, n, false)?;
                                        // The stage binds the expansion through its own palette.
                                        p.program.stages[n] = Stage::Bitmap { bitmap, image: decoder.stage_key((bitmap, image), n).1 };
                                    }
                                }
                            }
                            Ok(passes)
                        });
                    match compiled {
                        Ok(p) => {
                            words.insert(m, p.first().map(|p| p.words).unwrap_or_default());
                            programs.insert(m, p);
                        }
                        Err(why) => refused.entry(why).or_default().push(m),
                    }
                }
                for d in &world.draws {
                    let Some(passes) = programs.get(&d.material) else { continue };
                    // A placement part draws only with the rigid program
                    // for every pass and its rows read
                    // ([`fog_gpu::FogSet::new`] holds the holder; without either,
                    // the part keeps its D3D draws).
                    if !passes.iter().all(|p| match d.owner {
                        Owner::Cluster(_) => p.program.inputs & !d.inputs == 0,
                        Owner::Instance(i) => world.rows(i).is_some()
                            && p.rigid.as_ref().is_some_and(|r| r.inputs & !d.inputs == 0),
                    }) {
                        continue;
                    }
                    let samples_lightmap = passes
                        .iter()
                        .any(|p| p.program.stages.iter().zip(&p.program.dims).any(|(s, dim)| *s == Stage::Lightmap && dim.is_some()));
                    if samples_lightmap && !d.lightmap.is_some_and(|k| lightmaps.contains_key(&k)) {
                        continue;
                    }
                    parts.push(((d.owner, d.part), (d.first_index, d.index_count, d.lightmap, d.material)));
                }
                refusals = (refused.clone().into_iter().collect(), rigid_refused.clone().into_iter().collect());
                let mut why: Vec<(String, usize)> = refused.into_iter().map(|(k, v)| (k, v.len())).collect();
                why.sort();
                let placements = world.draws.iter().filter(|d| matches!(d.owner, Owner::Instance(_))).count();
                let mut rigid_why: Vec<(String, usize)> = rigid_refused.into_iter().map(|(k, v)| (k, v.len())).collect();
                rigid_why.sort();
                logging::debug!(
                    target: "native_fog", "{} of {} world materials' layer-16 passes translate, {} parts native ({placements} placement parts, their rigid programs where they compiled); placements left on D3D: {rigid_why:?}; on the D3D path: {why:?}",
                    programs.len(),
                    materials.len(),
                    parts.len(),
                );
            }
            Err(e) => {
                logging::warn!(target: "native_fog", "the shader tags do not read ({e}); the D3D path draws every fog pass");
            }
        }
    }
    let part_set: HashMap<(Owner, u32), u16> = parts
        .iter()
        .filter_map(|&(k, (_, _, _, m))| Some((k, shaders.get(usize::from(m))?.0 as u16)))
        .collect();
    FogView { programs, words, parts, part_set, refused: refusals.0, rigid_refused: refusals.1 }
}

/// Builds the fog resources on the BSP loader's device.
pub fn upload_fog(
    fog: &FogView,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
) -> fog_gpu::FogSet {
    let set = fog_gpu::FogSet::new(device, queue, world, fog.parts.clone(), fog.programs.clone(), stage_image, lightmap);
    if hooks::native_verbose() {
        logging::debug!(target: "native_fog", "{} materials' layer-16 passes uploaded, {} parts", set.len(), fog.parts.len());
    }
    set
}

/// The fog words the draws inherit at the layer-16 call, by
/// [`FOG_WORD_SLOTS`]: the guest's render-state shadow
/// (`native_targets_glue::render_state`). A material's own words win
/// over them ([`resolve_materials`]).
pub fn device_fog_words(mem: &dyn GuestMemory) -> [Option<u32>; 7] {
    fog_words_with(&|slot| crate::native_targets_glue::render_state(mem, slot))
}

/// [`device_fog_words`] from `states`, by guest state slot (a restore
/// list's: `native_render::sorted_entries::after_restore`).
pub fn fog_words_with(states: &dyn Fn(u32) -> Option<u32>) -> [Option<u32>; 7] {
    let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
    FOG_WORD_SLOTS.map(|slot| table.canonical_to_guest(slot).and_then(states))
}

/// The fog unit and colour of resolved words (`native_render::guest_shader::d3d_fog`).
/// Under Lighting Dynamic the colour follows the live sun's sky
/// (`native_render::atmosphere::fog_colour`, docs/engine/native-render/lighting/dynamic-live-gi.md,
/// "Day and night"); elsewhere it is the words' own.
pub fn fog_of(words: &[u32; 7]) -> (shaders::psh::fog::Fog, [f32; 4]) {
    let [r, g, b, a] = shaders::psh::argb(words[6]);
    let [r, g, b] = native_render::atmosphere::fog_colour([r, g, b]);
    native_render::sky_compose::note(|s| s.fog_of = Some([r, g, b, a]));
    (
        native_render::guest_shader::d3d_fog(words[0] != 0, words[1], words[2], words[3], words[4], words[5] != 0).fog,
        [r, g, b, a],
    )
}

struct Glue {
    state: State,
}

/// Select the loaded layer geometry in map order for the visible sections.
pub(super) fn scene_parts(parts: &[((Owner, u32), (u32, u32, Option<LightmapKey>, u16))],
    clusters: &[u16], placements: &[u16]) -> Vec<(LatePart, u16)> {
    let owners: BTreeSet<_> = clusters.iter().map(|&c| Owner::Cluster(c.into()))
        .chain(placements.iter().map(|&p| Owner::Instance(p.into()))).collect();
    parts.iter().filter_map(|&((owner, part), (_, _, _, mat))| {
        owners.contains(&owner).then_some((LatePart { owner, part }, mat))
    }).collect()
}

pub(super) fn scene_layer(mem: &dyn GuestMemory, key: frame_scene::ViewKey, layer: u8,
    selected: &[(LatePart, u16)], words: &HashMap<u16, FogWords>) -> render_bridge::scene_step::LateStage {
    let shadow = device_fog_words(mem);
    let materials = selected.iter().map(|&(_, mat)| mat).collect::<BTreeSet<_>>().into_iter()
        .map(|material| LateMaterial {
            material,
            words: words.get(&material).and_then(|w| w.resolve(&shadow))
                .unwrap_or_else(|| panic!("one_frame: layer {layer} material {material} fog state")),
        }).collect::<Vec<_>>();
    let parts: Vec<_> = selected.iter().map(|&(p, _)| p).collect();
    render_bridge::scene_step::record_late(key, layer, true, shadow, Some(parts.len() as u32), &materials, &parts)
        .expect("one_frame: late geometry without view")
}

impl Host for Glue {
    fn draw_view(
        &self,
        mem: &dyn GuestMemory,
        key: frame_scene::ViewKey,
        clusters: &[u16],
        placements: &[u16],
    ) {
        crate::native_fog_quad_glue::place_air(mem);
        let ready = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(ready) = crate::native_world_glue::ready_or_pending(&state, mem, "fog") else {
                return;
            };
            ready
        };
        // A BSP with no fog parts publishes no fog (`native_world_glue::load_ready`).
        let Some((fog, _)) = ready.fog.get() else { return };
        let selected = scene_parts(&fog.parts, clusters, placements);
        if selected.is_empty() { return; }
        let late = scene_layer(mem, key, FOG_LATE_LAYER, &selected, &fog.words);
        let mut samples = fog_gpu::LayerSamples::new();
        let inputs = fog_gpu::PlanarInputs::read(&ReadMemory(mem));
        for m in &late.materials {
            let passes = &fog.programs[&m.material];
            if passes.iter().any(|p| p.planar.is_some()) {
                let inputs = inputs.as_ref().expect("one_frame: planar fog inputs");
                samples.insert(m.material, passes.iter().map(|p| {
                    p.planar.as_ref().map(|b| b.sample(&p.program.pixel, inputs))
                }).collect());
            }
        }
        crate::native_targets_glue::push(mem, frame_types::Slot::AfterLights, FogViewPass {
            ready, selected: late_selected(&late.parts), samples: Arc::new(samples), fogs: late_fogs(&late.materials),
        });
        render_bridge::scene_step::late_drawn(key, FOG_LATE_LAYER);
    }
}

/// The fog's layer, as the scene names it.
const FOG_LATE_LAYER: u8 = native_render::fog::FOG_LAYER as u8;

/// The scene's resolved materials as the fog unit and colour the passes
/// draw with.
pub fn late_fogs(materials: &[LateMaterial]) -> HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])> {
    materials.iter().map(|m| (m.material, fog_of(&m.words))).collect()
}

/// The scene's parts as the GPU world names them.
pub fn late_selected(parts: &[LatePart]) -> Vec<(Owner, u32)> {
    parts.iter().map(|p| (p.owner, p.part)).collect()
}

/// Installs the host over the world's state (`native_world_glue::install`).
pub fn install(state: State) {
    render_bridge::native_fog::set_host(Arc::new(Glue { state }));
}

/// The graph encodes the guest viewport half extent and centre in c10/c11,
/// the centre with the view setup's half pixel (`program::PIXEL_CENTRE`).
pub(super) fn late_viewport(view: &ViewInputs) -> [f32; 4] {
    let half = view.constants[10];
    let centre = view.constants[11].map(|c| c - program::PIXEL_CENTRE);
    let scale = (view.size.0 as f32 / view.guest_size.0 as f32, view.size.1 as f32 / view.guest_size.1 as f32);
    [(centre[0] - half[0]) * scale.0, (centre[1] + half[1]) * scale.1,
        2.0 * half[0] * scale.0, -2.0 * half[1] * scale.1]
}

/// One view's fog.
struct FogViewPass {
    ready: Arc<Ready>,
    /// Parts in layer order.
    selected: Vec<(Owner, u32)>,
    samples: Arc<fog_gpu::LayerSamples>,
    /// Each material's fog unit and colour, resolved per view.
    fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
}

impl native_render::Stage for FogViewPass {
    fn name(&self) -> &'static str {
        "fog"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> { Some(native_render::passes::Pass::Fog) }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md):
    /// the fog's passes read their view registers from the eye block
    /// (compiled in a stereo scope, `FogProgram::compile`) and sample
    /// nothing of the eye's own, so each draws once for both eyes once its
    /// multiview pipelines are made; until then the eyes are walked apart.
    fn stereo(
        &mut self, device: &wgpu::Device, (color, depth): (wgpu::TextureFormat, wgpu::TextureFormat),
        _lighting: native_render::lighting::Lighting, _sharp_shadows: bool,
    ) -> bool {
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { return false };
        let _multiview = native_render::program::multiview_scope();
        gpu.prewarm_fog(device, color, depth)
    }

    /// [`Self::record`] for both eyes: the same packets, drawn by the
    /// multiview pipelines in the pass the frame graph opens on the
    /// two-layer targets.
    fn record_stereo(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> native_render::StageWork {
        let _multiview = native_render::program::multiview_scope();
        self.record(t, view)
    }

    /// The fog's draws join the render pass open on the attachments,
    /// their uniforms written ahead of them (`ExternalDraws::writes`).
    fn record(&mut self, t: &gfx::external::ExternalAttachments, view: &ViewInputs) -> native_render::StageWork {
        if view.w_clip.is_none() {
            unimplemented!("fog: the view's W-buffer clip");
        }
        if crate::level_mist::stands_in(t.lighting) {
            return crate::native_world_glue::skipped();
        }
        let mut guard = self.ready.gpu();
        let Some(gpu) = guard.as_mut() else { unimplemented!("fog: world geometry unavailable") };
        let viewport = late_viewport(view);
        match gpu.fog_draws(&t.device, t.color_format, t.depth_format, t.size, viewport, &self.selected, view, &self.fogs, &self.samples) {
            Ok(draws) => native_render::StageWork::Draws(draws),
            Err(why) => unimplemented!("fog: {why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_words_overlay_the_device() {
        let own = FogWords { enable: Some(1), ..Default::default() };
        let device = [Some(0), Some(3), Some(1.0f32.to_bits()), Some(9.0f32.to_bits()), Some(0), Some(0), Some(0x00ff_ff80)];
        let w = own.resolve(&device).unwrap();
        assert_eq!(w[0], 1, "the pass's own FOGENABLE wins");
        assert_eq!(
            w[1..].to_vec(),
            device[1..].iter().map(|w| w.unwrap()).collect::<Vec<_>>(),
            "the rest is the device's"
        );
        let none = [None; 7];
        assert_eq!(own.resolve(&none), None, "a slot nothing sets does not resolve");
        assert_eq!(FogWords::default().resolve(&device), Some(device.map(|w| w.unwrap())));
    }

    #[test]
    fn the_fog_unit_is_d3d_s() {
        // `native_render::guest_shader::d3d_fog` is the authority; a smoke check that the words reach
        // it as it expects: fog off, and linear with start/end.
        let off = fog_of(&[0, 3, 0, 0, 0, 0, 0]);
        assert_eq!(off.0, shaders::psh::fog::Fog::OFF);
        let linear = fog_of(&[1, 3, 2.0f32.to_bits(), 10.0f32.to_bits(), 0, 0, 0xff00_0080]);
        let f = linear.0;
        assert!(f.enable);
        // `(end·k + 1, −k)` for `k = 1/(end−start)`; 4e-6 relative is
        // `d3d_fog`'s own tolerance.
        assert!((f.bias - 10.0 / 8.0 - 1.0).abs() < 1e-6);
        assert!((f.scale + 1.0 / 8.0).abs() < 1e-6);
        assert_eq!(linear.1, shaders::psh::argb(0xff00_0080));
    }
}
