//! The world layers' load (docs/engine/frame-scene/frame-scene.md, slice 4): each
//! world material's passes of every layer `layer_pass` plans (1, 5, 7, 8,
//! 20, the overlay layer 2 and layer 17: `layer_pass::planned_layers`) compiled with their
//! own programs (`fog_gpu::layer_passes_selected` and `FogProgram`, the same
//! translation the fog's layer 16 takes), all or nothing per material and
//! layer, their stage images decoded; the parts that can draw them; and
//! each material resolved once, with its instance's animated properties
//! and input scales, for the plan (`layer_pass`), with the library kept
//! to resolve it again with a draw's engine inputs ([`Resolved`]). Read
//! from the map file alone (`tags_material::ShaderLibrary`), so the
//! game's glue and the editor load the same layers.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use frame_scene::{ItemKey, LayerItem, LayerOwner, LayerPass};
use map::{Map, TagId};
use tags_material::{EngineInputs, Material};

use crate::fog_gpu::{self, FogProgram, FogWords};
use crate::gpu::Image;
use crate::layer_pass::{self, DrawnCache, Instance, LayerRefusal, Materials};
use crate::look::{self, Stage};
use crate::object_lighting::ShaderValues;
use crate::program;
use crate::stage_images::{LayeredImages, StageDecoder, StageImages};
use crate::world::{LightmapKey, Owner, WaterPlane, World, WorldDraw};

/// The cause a per-draw resolution is refused with when the view holds
/// no shader library to resolve it from (a view not made by [`load`]).
pub const PER_DRAW: &str = "per-draw inputs";

pub use crate::layer_items::TRANSPARENT_LAYER;

/// Templates whose animated texture is an unlit image of a daylight
/// surface. They draw with the sky's change in colour and brightness.
static SKY_LAYERS: std::sync::RwLock<Vec<&'static str>> = std::sync::RwLock::new(Vec::new());

/// Called by game renderers at registration. A template must end in
/// straight R0 colour and alpha, with no other final-combiner inputs.
pub fn register_sky_layers(templates: &[&'static str]) {
    let mut names = SKY_LAYERS.write().unwrap_or_else(|e| e.into_inner());
    for &name in templates {
        if !names.contains(&name) {
            names.push(name);
        }
    }
}

/// RGB = R0 * final C0. Leave the texture chain and its alpha intact.
fn modulate_sky(bytes: &mut [u8; shaders::psh::PSDEF_SIZE]) -> bool {
    use shaders::psh::{PixelShaderDef, bits::*};
    let mut def = PixelShaderDef::from_bytes(bytes).expect("fixed-size pixel shader definition");
    if def.final_inputs_abcd != inputs(REG_ZERO, REG_ZERO, REG_ZERO, REG_R0)
        || def.final_inputs_efg != final_efg(REG_ZERO, REG_ZERO, REG_R0 | CHAN_ALPHA, 0)
    {
        return false;
    }
    def.final_inputs_abcd = inputs(REG_R0, REG_C0, REG_ZERO, REG_ZERO);
    *bytes = def.to_bytes();
    true
}

pub type Part = ((Owner, u32), (u32, u32, Option<LightmapKey>, u16));

/// The plan's view of the load's resolved shaders: each material as the
/// load resolved it, with its instance. A per-draw resolution (a pass
/// reading an engine input that changes per draw, with the inputs the
/// structure's draw gives: the view's, no lighting, the instance's own)
/// is the material resolved again from the load's library with them,
/// kept by its input key ([`PerDraw`]). The compiled programs are the
/// load's: such a pass compiles only when the inputs reach its constants
/// alone (`fog_gpu::inputs_reach_constants_only`), and the draw's sample
/// carries them (`fog_gpu::sampled_constants`).
pub struct Resolved<'a>(pub &'a LayersView);

impl Materials for Resolved<'_> {
    fn material(
        &mut self,
        shader: u32,
        inputs: Option<&EngineInputs>,
    ) -> Result<Arc<Material>, String> {
        let own = self
            .0
            .materials
            .get(&shader)
            .ok_or_else(|| "not a world material".to_owned())?;
        match inputs {
            None => Ok(Arc::clone(own)),
            Some(inputs) => self.0.resolve_for_draw(shader, own, inputs),
        }
    }

    fn instance(&mut self, shader: u32) -> Result<Arc<Instance>, String> {
        self.0
            .instances
            .get(&shader)
            .cloned()
            .ok_or_else(|| "not a world material".to_owned())
    }
}

/// A plan refusal's cause as the hosts count it: the plan's name, with a
/// per-draw resolution ([`PER_DRAW`]) apart from a missing material.
pub fn refusal_name(r: &LayerRefusal) -> &'static str {
    match r {
        LayerRefusal::Material(why) if why == PER_DRAW => "per_draw",
        r => r.name(),
    }
}

/// One layer of one loaded world: what compiled and the parts that draw.
#[derive(Default)]
pub struct LayerData {
    /// Parts with a declared layer whose material or streams could not be loaded.
    pub unavailable: Vec<(Owner, u32, u16, &'static str)>,
    /// Each material's compiled passes, in draw order.
    pub programs: HashMap<u16, Vec<FogProgram>>,
    /// Each material's own fog words, resolved over the device's at the ask.
    pub words: HashMap<u16, FogWords>,
    /// The parts the set draws, in the world's draw order.
    pub parts: Vec<Part>,
    /// Each drawn part with its material index and shader datum.
    pub part_set: HashMap<(Owner, u32), (u16, u32)>,
    /// The planned parts the GPU set then refused, with why
    /// ([`fog_gpu::FogSet::refusal`]); they are not in `part_set`.
    pub dropped: HashMap<(Owner, u32), &'static str>,
    /// Whether any pass's state writes depth.
    pub writes_depth: bool,
    /// Why each material that has passes of the layer does not draw, with
    /// how many are refused for each cause.
    pub refused: BTreeMap<String, usize>,
    /// Each refused material's cause, for a host that names it when a
    /// part of it is to be drawn.
    pub material_refused: HashMap<u16, String>,
    /// Each drawn part of the layer (its transparents in layer 15) of a
    /// water template's material ([`crate::world::is_water_template`])
    /// that is one horizontal plane ([`WaterPlane::of`]): the lakes and
    /// pools the frame graph mirrors (`frame_graph::lake`), whose passes
    /// compile with the mirror's fallback (`program::lake_scope`).
    pub water: HashMap<(Owner, u32), WaterPlane>,
    /// Layer 8 only: each drawn part of a material that is not water, has
    /// a pass with a marked cube reflection and is one horizontal plane
    /// ([`WaterPlane::of`]): the reflective floors the frame graph may
    /// give a shared mirror (`frame_graph::lake`, "The floor mirror"),
    /// which the passes compile to read
    /// (`program::floor_scope`).
    pub floors: HashMap<(Owner, u32), WaterPlane>,
}

impl LayerData {
    /// The engine texture ids `material`'s compiled passes sample, which
    /// the draw supplies per view (`fog_gpu::engine_stages`,
    /// `FogSet::supply`): render targets from the frame graph, the view's
    /// own colour (5) as a copy, and 18 and 27 as a target the frame's
    /// words choose (`screen_look::bound`). Ascending, once each.
    pub fn engine_textures(&self, material: u16) -> Vec<u8> {
        let ids: BTreeSet<u8> = self
            .programs
            .get(&material)
            .into_iter()
            .flatten()
            .flat_map(|p| {
                p.program.stages.iter().zip(&p.program.dims).filter_map(|(s, d)| match s {
                    Stage::Engine(id) if d.is_some() => Some(*id),
                    _ => None,
                })
            })
            .collect();
        ids.into_iter().collect()
    }
}

/// The layers of one loaded world and what the plan reads of its shaders.
#[derive(Default)]
pub struct LayersView {
    pub layers: HashMap<u8, LayerData>,
    /// The rasterizer data's default texture, decoded at image 0 for the
    /// engine stages 16, 18 and 27 whose frame words choose it
    /// ([`upload_layers`] gives it to each set).
    pub default_texture: Option<TagId>,
    /// The screen fog strip's ramp for a host with no game (a load with
    /// view constants given, [`load_with`]): [`fog_ramp`]'s bitmap, its
    /// image 0 decoded into the load's images, or why there is none.
    /// `None` when not resolved (the game's own load, or shader tags that
    /// did not read).
    pub fog_ramp: Option<Result<TagId, String>>,
    /// Each world material's shader, resolved with its own inputs.
    pub materials: HashMap<u32, Arc<Material>>,
    pub instances: HashMap<u32, Arc<Instance>>,
    /// Why the world materials that did not resolve did not (the shader
    /// tags not reading at all, or one material's), with how many: they
    /// have no layer passes to compile.
    pub unresolved: BTreeMap<String, usize>,
    /// The stage images that are not 2D (engine texture 1's normalization
    /// cube, a material's own cube or volume), which the layer sets bind
    /// as their shapes (`fog_gpu::FogSet::with_layered`).
    pub layered: LayeredImages,
    /// The library the materials were resolved from and the per-draw
    /// resolutions made from it ([`Resolved`]).
    pub per_draw: Mutex<PerDraw>,
}

/// The load's shader library, kept for the plan's per-draw resolutions,
/// and those resolutions by shader and input key
/// (`layer_pass::input_key` over `layer_pass::material_reads`).
#[derive(Default)]
pub struct PerDraw {
    pub library: Option<tags_material::ShaderLibrary>,
    pub drawn: DrawnCache<Result<Arc<Material>, String>>,
}

impl LayersView {
    /// `shader`'s material (`own`, the load's) resolved with a draw's
    /// `inputs`, once per input key.
    fn resolve_for_draw(&self, shader: u32, own: &Material, inputs: &EngineInputs) -> Result<Arc<Material>, String> {
        let key = (shader, layer_pass::input_key(layer_pass::material_reads(own), inputs));
        let mut per_draw = self.per_draw.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = per_draw.drawn.get(&key) {
            return known;
        }
        let library = per_draw.library.as_mut().ok_or_else(|| PER_DRAW.to_owned())?;
        let resolved = library
            .material(TagId(shader), Some(inputs.clone()))
            .map(Arc::new)
            .map_err(|e| e.to_string());
        per_draw.drawn.insert(key, resolved.clone());
        resolved
    }
}

/// Compiles every world material's passes of the layers the stage takes
/// and picks the parts that can draw them. Called from the world's
/// worker, before its draws are kept.
pub fn load<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    lightmaps: &HashMap<LightmapKey, Image>,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
) -> LayersView {
    load_with(map, files, shaders, world, lightmaps, images, decoder, None)
}

/// [`load`], with the view constants the caller gives. With `given`, a
/// pass whose vertex program reads a constant (or a component of one)
/// the mask leaves out is refused, named with the register
/// (`program::ungiven_view_read`), so no pass draws with a register the
/// view leaves at zero. The game gives every constant (`None`); the
/// editor gives a game view's (`program::GAME_VIEW_GIVEN`).
pub fn load_with<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    lightmaps: &HashMap<LightmapKey, Image>,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
    given: Option<&[u8; program::VIEW_CONSTANTS]>,
) -> LayersView {
    let mut out = LayersView::default();
    let materials: Vec<u16> = world
        .draws
        .iter()
        .map(|d| d.material)
        .chain(world.transparents.iter().map(|d| d.material))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if materials.is_empty() {
        return out;
    }
    let mut lib = match tags_material::ShaderLibrary::read(map) {
        Ok(lib) => lib,
        Err(e) => {
            eprintln!(
                "native-layers: the shader tags do not read ({e}); the D3D path draws layers 1, 5, 7, 8 and 20"
            );
            out.unresolved.insert(
                format!("the shader tags do not read ({e})"),
                materials.len(),
            );
            return out;
        }
    };
    // Engine texture 1, the globals' vector normalization cube, and 14 and
    // 15, the rasterizer data's bitmap, as the D3D path binds them
    // (`0x00019581`, `0x000197e6`).
    let normalization = lib.rasterizer_datum(tags_material::RASTERIZER_NORMALIZATION);
    let rasterizer = lib.rasterizer_datum(tags_material::RASTERIZER_BITMAP_14);
    // Engine textures 9, 10 and 12 (outside a light's passes), 18 and 27:
    // the attenuation volume and the default texture
    // (`screen_look::bound`).
    let attenuation = lib.rasterizer_datum(tags_material::RASTERIZER_ATTENUATION);
    let default_texture = lib.rasterizer_datum(tags_material::RASTERIZER_DEFAULT);
    out.default_texture = default_texture;
    if given.is_some() {
        out.fog_ramp = Some(fog_ramp(map, files, images, decoder, rasterizer, default_texture));
    }
    let mut resolved: HashMap<u16, Arc<Material>> = HashMap::new();
    // The materials of water templates, whose flat parts are mirrored.
    let mut water: HashSet<u16> = HashSet::new();
    for &m in &materials {
        let Some(&shader) = shaders.get(usize::from(m)) else {
            *out.unresolved.entry("no shader".to_owned()).or_default() += 1;
            continue;
        };
        let material = match lib.material(shader, None) {
            Ok(material) => Arc::new(material),
            Err(e) => {
                *out.unresolved.entry(e.to_string()).or_default() += 1;
                continue;
            }
        };
        if let Ok(instance) = lib.shader(shader) {
            out.instances.insert(
                shader.0,
                Arc::new(Instance {
                    properties: instance
                        .postprocess
                        .first()
                        .map(|p| p.properties.clone())
                        .unwrap_or_default(),
                    values: ShaderValues {
                        scalar_21: instance.scalar_input.to_bits(),
                        vector_24: instance.vector_input.to_bits(),
                    },
                }),
            );
        }
        let template = map.tags().iter().find(|t| t.id == material.template).and_then(|t| t.name.as_deref());
        if template.is_some_and(crate::world::is_water_template) {
            water.insert(m);
        }
        out.materials.insert(shader.0, Arc::clone(&material));
        resolved.insert(m, material);
    }
    for layer in layer_pass::planned_layers().chain(std::iter::once(TRANSPARENT_LAYER)) {
        let mut data = LayerData::default();
        let mut refused: BTreeMap<String, usize> = BTreeMap::new();
        // A pass that leaves `CULLMODE` unset draws with the cull the draw
        // before it left, the layer's start for its first
        // ([`fog_gpu::RunningCull`]).
        let selection = fog_gpu::Selection {
            implementation: None,
            rasterizer,
            normalization,
            attenuation,
            default_texture,
            // The structure's draw supplies the render-target textures
            // from the frame graph (`FogSet::supply`).
            targets: true,
            // ...and the structure's parameter block upload, whose bump
            // matrices a pass with bump stages takes
            // (`fog_gpu::LayerConstants::with_bump`).
            structure: true,
        };
        for (&m, material) in &resolved {
            if !material
                .layers
                .iter()
                .any(|l| l.lod == 0 && l.layer == usize::from(layer))
            {
                continue; // the layer draws nothing of it
            }
            let properties = out.instances.get(&material.shader.0).map_or(&[][..], |i| i.properties.as_slice());
            // A water template's reflections fall back to the view's lake
            // mirror where the march misses, in any layer.
            let _lake = program::lake_scope(water.contains(&m));
            // Any other surface's reflections fall back to the view's floor
            // mirror where its fragment lies on the plane, then the probe.
            let _floor = program::floor_scope(!water.contains(&m));
            match compile(map, files, &lib, images, &mut out.layered, decoder, material, layer, selection, given, properties) {
                Ok(p) => {
                    data.words
                        .insert(m, p.first().map(|p| p.words).unwrap_or_default());
                    data.writes_depth |= p.iter().any(|p| p.state.writes_depth_stencil());
                    data.programs.insert(m, p);
                }
                Err(why) => {
                    *refused.entry(why.clone()).or_default() += 1;
                    data.material_refused.insert(m, why);
                }
            }
        }
        let parts = world.draws.iter().map(|d| (d.owner, d.part, d.material, d.inputs, d.lightmap, d.first_index, d.index_count))
            .chain(world.transparents.iter().filter(|_| layer == TRANSPARENT_LAYER)
                .map(|d| (d.owner, d.part, d.material, d.inputs, d.lightmap, d.first_index, d.index_count)));
        for (owner, part, material, inputs, lightmap, first, count) in parts {
            let Some(passes) = data.programs.get(&material) else {
                if resolved.get(&material).is_some_and(|m| m.layers.iter().any(|l| l.lod == 0 && l.layer == usize::from(layer) && !l.passes.is_empty())) {
                    data.unavailable.push((owner, part, material, "material program"));
                }
                continue;
            };
            if !passes.iter().all(|p| match owner {
                Owner::Cluster(_) => p.program.inputs & !inputs == 0,
                Owner::Instance(i) => {
                    world.rows(i).is_some()
                        && p.rigid.as_ref().is_some_and(|r| r.inputs & !inputs == 0)
                }
            }) {
                data.unavailable.push((owner, part, material, "vertex inputs"));
                continue;
            }
            let samples_lightmap = passes.iter().any(|p| {
                p.program
                    .stages
                    .iter()
                    .zip(&p.program.dims)
                    .any(|(s, dim)| *s == Stage::Lightmap && dim.is_some())
            });
            if samples_lightmap && !lightmap.is_some_and(|k| lightmaps.contains_key(&k)) {
                data.unavailable.push((owner, part, material, "lightmap page"));
                continue;
            }
            data.parts.push((
                (owner, part),
                (first, count, lightmap, material),
            ));
        }
        data.part_set = data
            .parts
            .iter()
            .filter_map(|&(k, (_, _, _, m))| Some((k, (m, shaders.get(usize::from(m))?.0))))
            .collect();
        data.water = water_planes(world, &data.part_set, &water);
        if layer == crate::frame_graph::reflections::LAYER {
            let reflective: HashSet<u16> = data
                .programs
                .iter()
                .filter(|(m, passes)| {
                    !water.contains(*m)
                        && passes.iter().any(|p| p.program.pixel_options.ssr != 0 && p.program.pixel_options.ssr_planar == 0)
                })
                .map(|(&m, _)| m)
                .collect();
            data.floors = water_planes(world, &data.part_set, &reflective);
        }
        if !data.programs.is_empty() || !refused.is_empty() {
            logging::debug!(
                target: "native_layers",
                "layer {layer}: {} materials translate, {} parts native; on the D3D path: {refused:?}",
                data.programs.len(),
                data.parts.len()
            );
        }
        data.refused = refused;
        out.layers.insert(layer, data);
    }
    out.per_draw.get_mut().unwrap_or_else(|e| e.into_inner()).library = Some(lib);
    out
}

/// The drawn parts of `parts` whose material is in `water` and whose
/// vertices are one horizontal plane ([`WaterPlane::of`]), by part.
pub fn water_planes(
    world: &World,
    parts: &HashMap<(Owner, u32), (u16, u32)>,
    water: &HashSet<u16>,
) -> HashMap<(Owner, u32), WaterPlane> {
    if water.is_empty() {
        return HashMap::new();
    }
    let opaque = world.draws.iter().map(|d| (d.owner, d.part, d.material, d.bounds));
    let transparent = world.transparents.iter().map(|d| (d.owner, d.part, d.material, d.bounds));
    opaque
        .chain(transparent)
        .filter(|(owner, part, material, _)| water.contains(material) && parts.contains_key(&(*owner, *part)))
        .filter_map(|(owner, part, _, bounds)| Some(((owner, part), WaterPlane::of(&bounds)?)))
        .collect()
}

/// One material's passes of `layer`, compiled (with the rigid
/// classification for its placements where it compiles) and their stage
/// images decoded, or why it stays on the D3D path. Each stage compiles
/// with its image's shape: a cube or volume (engine texture 1's
/// normalization map) is decoded whole into `layered`
/// (`stage_images::layered_dimension`), a 2D image by the stage decoder;
/// every image of a stage an animated frame reaches is decoded
/// (`FogProgram::frames`). With `given`, a vertex program reading a view
/// constant outside it refuses the material.
#[allow(clippy::too_many_arguments)]
fn compile<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    lib: &tags_material::ShaderLibrary,
    images: &mut StageImages,
    layered: &mut LayeredImages,
    decoder: &mut StageDecoder,
    material: &Material,
    layer: u8,
    selection: fog_gpu::Selection,
    given: Option<&[u8; program::VIEW_CONSTANTS]>,
    properties: &[tags::shader::AnimatedProperty],
) -> Result<Vec<FogProgram>, String> {
    let mut passes = fog_gpu::sampled_layer_passes(material, usize::from(layer), selection, properties).map_err(|r| r.describe())?;
    let sky_layer = layer == TRANSPARENT_LAYER && map.tags().get(material.template.index())
        .filter(|t| t.id == material.template)
        .and_then(|t| t.name.as_deref())
        .is_some_and(|name| SKY_LAYERS.read().unwrap_or_else(|e| e.into_inner()).contains(&name));
    let mut out = Vec::with_capacity(passes.len());
    for p in &mut passes {
        let modulated = sky_layer && modulate_sky(&mut p.look.pixel_shader);
        let code = look::world_program(map, lib.metadata(), p.look.vertex_shader)
            .ok_or("no world-space vertex program")?;
        if let Some(why) = given.and_then(|g| program::ungiven_view_read(&code, g)) {
            return Err(why);
        }
        let mut dims = [None; 4];
        for (n, (dim, stage)) in dims.iter_mut().zip(p.look.textures).enumerate() {
            *dim = match stage {
                Stage::Bitmap { bitmap, image } => Some(
                    crate::stage_images::layered_dimension(map, files, bitmap, image, layered)
                        .map_err(|why| format!("stage {n}: {why}"))?,
                ),
                Stage::Empty => None,
                _ => Some(shaders::psh::TextureDim::D2),
            };
        }
        if fog_gpu::frame_choices(p.frames).is_none() {
            return Err(format!(
                "animated frames over {:?} images wrap a slot with no image or make more than {} texture groups",
                p.frames, fog_gpu::MAX_FRAME_GROUPS,
            ));
        }
        // The marched layer's cube reflections are marked for the march.
        let _march = program::march_scope(layer);
        // The structure's passes may draw both eyes in one multiview pass
        // (docs/engine/native-render/stereo-single-pass.md), their rigid
        // programs too.
        let _stereo = program::stereo_scope();
        // A flagged shader's draw uploads the structure's parameter block:
        // its `c[21..26]` rows a program reads are the upload's
        // (`FogProgram::structure_reads`). The fog layer's own glue does not
        // make the upload, so its programs still refuse them.
        let structure = selection.structure && usize::from(layer) != crate::fog::FOG_LAYER;
        let mut program = FogProgram::compile_structure(p, &code, None, dims, structure)?;
        program.program.sky_modulated = modulated;
        if let Some(rigid) = look::rigid_program(map, lib.metadata(), p.look.vertex_shader)
            && given.is_none_or(|g| program::ungiven_view_read(&rigid, g).is_none())
            && let Ok(r) = program::compile_section_rigid(&p.look, p.state.alpha_test, &rigid, dims)
        {
            program.rigid = Some(r);
        }
        for (n, s) in program.program.stages.iter().enumerate() {
            // An engine stage 16, 18 or 27 binds the default texture when the
            // frame's words choose it: decode it as a 2D image for the
            // set to hold ([`upload_layers`]).
            if let Stage::Engine(16 | 18 | 27) = *s
                && program.program.dims[n].is_some()
            {
                let default = selection.default_texture.ok_or_else(|| format!("stage {n}: the rasterizer default texture is absent"))?;
                let dim = crate::stage_images::layered_dimension(map, files, default, 0, layered)
                    .map_err(|why| format!("stage {n}: default texture: {why}"))?;
                if dim != crate::light_gpu::TextureDim::D2 {
                    return Err(format!("stage {n}: the default texture is not 2D"));
                }
                decoder.decode(map, files, images, default, 0, n, false)?;
                continue;
            }
            let Stage::Bitmap { bitmap, image } = *s else { continue };
            if program.program.dims[n].is_none() {
                continue;
            }
            if layered.contains_key(&(bitmap, image)) {
                if program.frames[n].is_some() {
                    return Err(format!("stage {n}'s animated frame reaches a bitmap that is not 2D"));
                }
                continue;
            }
            decoder.decode(map, files, images, bitmap, image, n, false)?;
            // Every image the frame can select ([`FogProgram::frames`]).
            for i in (0..program.frames[n].unwrap_or(0)).filter(|&i| i != image) {
                decoder.decode(map, files, images, bitmap, i, n, false)?;
            }
        }
        out.push(program);
    }
    Ok(out)
}

/// The engine textures a host with no game supplies: 16, 18 and 27 bind
/// the rasterizer data's default texture when no view is given
/// (`FogSet::supply`), which is what the layer's words
/// (`screen_look::EngineWords::LAYER`) choose for 18 and 27. Every other
/// id is a frame-graph target or the view's own colour.
pub const GAME_FREE_ENGINE_TEXTURES: [u8; 3] = [16, 18, 27];

/// What a host with no game (the editor) draws of one loaded layer
/// ([`plan_without_game`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StaticLayer {
    /// The materials whose passes of the layer compiled.
    pub compiled: usize,
    /// The materials the plan accepts with fog off.
    pub drawn: BTreeSet<u16>,
    /// Sampled uniforms for the drawn materials with animated constants.
    pub constants: fog_gpu::LayerSamples,
    /// The parts of the drawn materials, in the world's draw order.
    pub parts: Vec<Part>,
    /// Why each other material with passes of the layer does not draw,
    /// as `cause: detail`, with how many materials: the load's refusals
    /// as `program`, the plan's by [`refusal_name`], and `fog`.
    pub refused: BTreeMap<String, usize>,
    /// Layer 3's parts of a drawn material that do not take its pass
    /// ([`plan_layer3`]), by cause, with how many parts: the host draws
    /// them with its base look.
    pub parts_refused: BTreeMap<String, usize>,
}

/// Plans `layer` of `view` with no game: each material whose passes
/// compiled, as a structure item (its plan does not depend on the part:
/// a cluster's and a placement's items draw with no lighting), through
/// [`layer_pass::plan_item`] with the game-free layer inputs
/// (`scene_extract::layout::layer_inputs::without_game` at `time`). A
/// material draws when the plan accepts its inputs and its own fog words
/// leave fog off. Animated pass constants enter the plan at `time`.
/// Every other material is named with its cause; nothing is drawn with
/// an input, a constant or a fog the host does not give.
pub fn plan_without_game(
    view: &LayersView,
    shaders: &[TagId],
    layer: u8,
    time: f64,
) -> StaticLayer {
    let Some(data) = view.layers.get(&layer) else {
        return StaticLayer::default();
    };
    let mut out = StaticLayer {
        compiled: data.programs.len(),
        ..Default::default()
    };
    for (why, &n) in &data.refused {
        *out.refused.entry(format!("program: {why}")).or_default() += n;
    }
    let pass = LayerPass {
        layer,
        // The main BSP view has target 1 and neither stencil-off flag.
        stencil_off: false,
        texaccum: true,
        items: 0..0,
        remainder: 0,
        inputs: scene_extract::layout::layer_inputs::without_game(time),
    };
    let compiled: BTreeSet<u16> = data.programs.keys().copied().collect();
    for m in compiled {
        let Some(&shader) = shaders.get(usize::from(m)) else {
            *out.refused
                .entry("material: no shader".to_owned())
                .or_default() += 1;
            continue;
        };
        let item = LayerItem {
            slot: 0,
            key: ItemKey {
                record: 0,
                shader: shader.0,
                section: 0,
                part: 0,
                implementation: 0,
            },
            level: 0, pass: 0, owner: LayerOwner::Cluster(0),
            model: u32::MAX,
            rows: 0..0,
            lighting: None,
            flags: frame_scene::PartFlags::NONE,
            subparts: None,
            refusal: None,
            prt: None,
        };
        let fogged = data
            .words
            .get(&m)
            .is_some_and(|w| w.enable.is_some_and(|e| e != 0));
        // The ids the default texture answers with no frame graph
        // (`FogSet::supply`) draw; the frame graph's targets do not.
        let engine: Vec<u8> = data
            .engine_textures(m)
            .into_iter()
            .filter(|id| view.default_texture.is_none() || !GAME_FREE_ENGINE_TEXTURES.contains(id))
            .collect();
        let why = match layer_pass::plan_item(&pass, &item, &mut Resolved(view)) {
            Err(r) => format!("{}: {r:?}", refusal_name(&r)),
            Ok(_) if !engine.is_empty() => {
                format!("engine textures {engine:?}: the frame graph's targets, which the game-free run does not have")
            }
            Ok(_) if data.programs.get(&m).is_some_and(|p| p.iter().any(|p| fog_gpu::has_bump(&p.program.def))) => {
                "bump matrices: the structure's parameter block, which the game-free run does not have".to_owned()
            }
            Ok(_) if fogged => {
                "fog: the material enables fog, which the game-free run state does not give"
                    .to_owned()
            }
            Ok(draw) => {
                if let Some(constants) = fog_gpu::sampled_constants(&draw) {
                    out.constants.insert(m, constants);
                }
                out.drawn.insert(m);
                continue;
            }
        };
        *out.refused.entry(why).or_default() += 1;
    }
    out.parts = data
        .parts
        .iter()
        .filter(|&&(_, (_, _, _, m))| out.drawn.contains(&m))
        .copied()
        .collect();
    out
}

/// The world layer a host's base look stands for: the game's layer 3
/// (base map, detail and lightmap).
pub const LAYER_3: u8 = 3;

/// Layer 3 batches by the program the render record selects. BSP material
/// indices stay valid for the other passes and for live shader edits. Only
/// a material drawn with both lighting modes needs an extra program slot.
#[derive(Default)]
pub struct Layer3Materials {
    pub shaders: Vec<TagId>,
    pub implementations: Vec<usize>,
}

impl Layer3Materials {
    pub fn group(world: &mut World, shaders: &[TagId], has_group: bool, per_vertex: &[bool]) -> Self {
        let slots = Self::group_draws(&mut world.draws, shaders, has_group, per_vertex);
        if has_group { world.regroup_draws(); }
        slots
    }

    fn group_draws(draws: &mut [WorldDraw], shaders: &[TagId], has_group: bool, per_vertex: &[bool]) -> Self {
        let mut slots = Self {
            shaders: shaders.to_vec(),
            implementations: vec![if has_group { 0 } else { look::UNLIT_BSP_IMPLEMENTATION }; shaders.len()],
        };
        if !has_group { return slots; }
        let vertex_lit = |d: &WorldDraw| matches!(d.owner, Owner::Instance(i) if per_vertex.get(i as usize) == Some(&true));
        let per_pixel: HashSet<_> = draws.iter().filter(|d| !vertex_lit(d)).map(|d| d.material).collect();
        let mut mixed = HashMap::new();
        for draw in draws {
            let m = usize::from(draw.material);
            // Keep a malformed section index from aliasing an appended slot.
            if m >= shaders.len() || draw.material == u16::MAX {
                draw.material = u16::MAX;
                continue;
            }
            if !vertex_lit(draw) { continue; }
            if per_pixel.contains(&draw.material) {
                draw.material = *mixed.entry(draw.material).or_insert_with(|| {
                    // Leave only this variant to the sorted handler if all
                    // representable material slots are occupied.
                    let Ok(next) = u16::try_from(slots.shaders.len()) else { return u16::MAX };
                    if next != u16::MAX {
                        slots.shaders.push(shaders[m]);
                        slots.implementations.push(1);
                    }
                    next
                });
            } else {
                slots.implementations[m] = 1;
            }
        }
        slots
    }
}

/// One world's layer 3 for a host with no game ([`load_layer3`]).
#[derive(Default)]
pub struct Layer3 {
    /// What compiled, the parts that take it and why the rest do not.
    pub data: LayerData,
    /// The parts of compiled materials that do not take the pass, by
    /// cause (`program::part_fit`), with how many.
    pub parts_refused: BTreeMap<String, usize>,
    /// The compiled materials whose pass animates its constants, sampled
    /// at the host's clock by [`plan_layer3`].
    pub animations: HashMap<u16, layer_pass::PassAnimation>,
}

/// Every world material's layer-3 pass, compiled for a host with no game
/// with its render record's lighting implementation ([`Layer3Materials`],
/// `0x0002d000`). A matching group selects 0 for lightmapped geometry
/// and 1 for a placement with a nonzero lighting mode. A BSP without a
/// matching group selects 3. Engine texture 1 is the rasterizer data's
/// vector normalization cube (`+0xc`, `0x00019581`), 3 the view's layer-1
/// accumulation target (`0x000195b2`) and 18 the default texture.
/// The host supplies target 1's array view and guest dimensions before
/// the draw. The loader compiles an animated pass at
/// clock 0 with its animation kept ([`Layer3::animations`]), the world's pixel parity
/// (`program::world_parity`) and constants, and the rigid classification
/// for its placements. It draws through a `fog_gpu::FogSet` with fog off
/// (`FogProgram`, fog words unset: layer 3 has none), a cube or volume
/// stage from `layered` (`FogSet::with_layered`). With `given`, a
/// pass reading a view constant outside it is refused, named with the
/// register; a stage bitmap that is linear (addressed in texels on the
/// D3D path) or palettized (no stage palettes) is refused, named. A part
/// draws when it supplies what the pass reads (`program::part_fit`) and
/// its page decoded.
pub fn load_layer3<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    shaders: &[TagId],
    world: &World,
    lightmaps: &HashMap<LightmapKey, Image>,
    images: &mut StageImages,
    layered: &mut LayeredImages,
    decoder: &mut StageDecoder,
    unlit_bsp: bool,
    per_vertex_placements: &[bool],
    given: Option<&[u8; program::VIEW_CONSTANTS]>,
) -> Layer3 {
    let mut out = Layer3::default();
    // Remap only the layer-3 draws. The base look and other layers still
    // use each section's original BSP material index.
    let mut draws = world.draws.clone();
    let slots = Layer3Materials::group_draws(&mut draws, shaders, !unlit_bsp, per_vertex_placements);
    let materials: BTreeSet<u16> = draws.iter().map(|d| d.material).collect();
    if materials.is_empty() {
        return out;
    }
    let mut lib = match tags_material::ShaderLibrary::read(map) {
        Ok(lib) => lib,
        Err(e) => {
            out.data.refused.insert(
                format!("the shader tags do not read ({e})"),
                materials.len(),
            );
            return out;
        }
    };
    // Engine textures 1 and 18 as the world glue binds them
    // (`native_world_glue::material_programs`).
    let engine = Layer3Engine {
        normalization: lib.rasterizer_datum(tags_material::RASTERIZER_NORMALIZATION),
        default_texture: lib.rasterizer_datum(tags_material::RASTERIZER_DEFAULT),
    };
    for &m in &materials {
        let compiled = match slots.shaders.get(usize::from(m)).filter(|_| m != u16::MAX) {
            None => Err("no shader".to_owned()),
            Some(&shader) => compile_layer3(
                map, files, &mut lib, images, layered, decoder, shader, slots.implementations[usize::from(m)], engine, given,
            ),
        };
        match compiled {
            Ok((p, animation)) => {
                out.data.writes_depth |= p.state.writes_depth_stencil();
                out.data.words.insert(m, p.words);
                out.data.programs.insert(m, vec![p]);
                if let Some(animation) = animation {
                    out.animations.insert(m, animation);
                }
            }
            Err(why) => {
                *out.data.refused.entry(why.clone()).or_default() += 1;
                out.data.material_refused.insert(m, why);
            }
        }
    }
    let page = |k: LightmapKey| {
        if lightmaps.contains_key(&k) {
            Ok(())
        } else {
            Err("a part's lightmap page does not decode".to_owned())
        }
    };
    for d in &draws {
        let Some([p]) = out.data.programs.get(&d.material).map(Vec::as_slice) else {
            continue;
        };
        let inputs = match d.owner {
            Owner::Cluster(_) => Ok(p.program.inputs),
            Owner::Instance(i) if world.rows(i).is_none() => {
                Err("placement rows unavailable".to_owned())
            }
            Owner::Instance(_) => p
                .rigid
                .as_ref()
                .map(|r| r.inputs)
                .ok_or_else(|| "rigid vertex program unavailable".to_owned()),
        };
        match inputs.and_then(|inputs| program::part_fit(d, inputs, &p.program, &page)) {
            Ok(()) => out.data.parts.push((
                (d.owner, d.part),
                (d.first_index, d.index_count, d.lightmap, d.material),
            )),
            Err(why) => *out.parts_refused.entry(why).or_default() += 1,
        }
    }
    out.data.part_set = out
        .data
        .parts
        .iter()
        .filter_map(|&(k, (_, _, _, m))| Some((k, (m, slots.shaders.get(usize::from(m))?.0))))
        .collect();
    out
}

/// The rasterizer data's bitmaps a layer-3 pass's engine stages bind:
/// 1, the vector normalization cube, and 18, the default texture.
#[derive(Clone, Copy, Debug, Default)]
struct Layer3Engine {
    normalization: Option<TagId>,
    default_texture: Option<TagId>,
}

/// One material's layer-3 pass compiled for [`load_layer3`], its stage
/// images decoded (a cube or volume into `layered`), or why it is not
/// drawn.
#[allow(clippy::too_many_arguments)]
fn compile_layer3<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    lib: &mut tags_material::ShaderLibrary,
    images: &mut StageImages,
    layered: &mut LayeredImages,
    decoder: &mut StageDecoder,
    shader: TagId,
    implementation: usize,
    engine: Layer3Engine,
    given: Option<&[u8; program::VIEW_CONSTANTS]>,
) -> Result<(FogProgram, Option<layer_pass::PassAnimation>), String> {
    let selection = tags_material::PassSelection { lod: 0, layer: look::LIGHTMAP_LAYER, pass: 0, implementation };
    let (pass, animation) = look::record_bsp_pass(lib, shader, selection, engine.normalization, engine.default_texture, false)?;
    let code = look::world_program(map, lib.metadata(), pass.look.vertex_shader)
        .ok_or("no world-space vertex program")?;
    if let Some(why) = given.and_then(|g| program::ungiven_view_read(&code, g)) {
        return Err(why);
    }
    program::world_parity(&pass.look)?;
    // Each stage's shape: a cube (engine texture 1's normalization map)
    // or a volume decoded whole into `layered`, as the layers' passes
    // take them ([`compile`]).
    let mut dims = [None; 4];
    for (n, (dim, stage)) in dims.iter_mut().zip(pass.look.textures).enumerate() {
        *dim = match stage {
            Stage::Bitmap { bitmap, image } => Some(
                crate::stage_images::layered_dimension(map, files, bitmap, image, layered)
                    .map_err(|why| format!("stage {n}: {why}"))?,
            ),
            Stage::Empty => None,
            Stage::Lightmap => Some(shaders::psh::TextureDim::D2),
            // Engine texture 3 selects the linear target 1 (0x000195b2 ->
            // 0x00014f60). The translator omits an unsampled stage.
            Stage::Engine(crate::object_program::TEXACCUM_TEXTURE) => Some(shaders::psh::TextureDim::D2),
            Stage::Engine(id) => return Err(format!("stage {n} is engine texture {id}")),
            Stage::Host(h) => return Err(format!("stage {n} is a host stage ({h:?})")),
        };
    }
    let rigid = look::rigid_program(map, lib.metadata(), pass.look.vertex_shader)
        .filter(|code| given.is_none_or(|g| program::ungiven_view_read(code, g).is_none()));
    let vertex_shader = pass.look.vertex_shader;
    let mut p = layer3_program(pass, &code, rigid.as_deref(), dims)?;
    if implementation == 1 {
        let address = map.tag(vertex_shader).ok().and_then(|t| t.location)
            .ok_or("vertex shader tag unavailable")?.address;
        let streams = |inputs, class| {
            look::bsp_inputs(implementation, inputs, lib.metadata(), address, class)
        };
        p.program.inputs = streams(p.program.inputs, look::WORLD_CLASSIFICATION)?;
        if let Some(rigid) = &mut p.rigid {
            rigid.inputs = streams(rigid.inputs, look::RIGID_CLASSIFICATION)?;
        }
    }
    for (n, s) in p.program.stages.iter().enumerate() {
        if let Stage::Bitmap { bitmap, image } = *s
            && p.program.dims[n].is_some()
            && !layered.contains_key(&(bitmap, image))
        {
            decoder.decode(map, files, images, bitmap, image, n, true)?;
        }
    }
    Ok((p, animation))
}

fn layer3_program(
    pass: look::WorldPass,
    code: &[u8],
    rigid: Option<&[u8]>,
    dims: [Option<shaders::psh::TextureDim>; 4],
) -> Result<FogProgram, String> {
    let mut state = pass.state;
    if pass.inherits_cull {
        // The first shader draw of each retail layer sets CW/CW (0x0001bbf0).
        // A combined pass must rasterize the faces that wrote layer-1 depth.
        (state.primitive.cull_mode, state.primitive.front_face) = fog_gpu::layer_cull_primitive();
    }
    let fog_pass = fog_gpu::FogPass {
        look: pass.look,
        state,
        fog: FogWords::default(),
        planar: None,
        frames: [None; 4],
        // The Studio base-look set also contains synthetic fallback passes.
        // Its draw order must not override the layer-3 entry state.
        inherits_cull: false,
    };
    // The fog's rigid program too reads the eye block with the main one
    // ([`FogProgram::compile`] holds the scope for its own).
    let _stereo = program::stereo_scope();
    // The rigid variant shares the world program's texture group, including
    // the D2Array view of target 1. Compile both with the same layout.
    let _layered = program::layered_scope(fog_gpu::peeked_stages(&fog_pass.look.textures));
    let mut p = FogProgram::compile_with_dims(&fog_pass, code, None, dims)?;
    p.program.texaccum_dimensions = pass.texaccum_dimensions;
    p.rigid = rigid.and_then(|code| {
        program::compile_section_rigid(&fog_pass.look, fog_pass.state.alpha_test, code, dims).ok()
    });
    Ok(p)
}

/// The screen fog strip's ramp from the map (`fog_quad::ramp_bitmap` with
/// no game): the rasterizer data's bitmap `+0x14` (`bitmap_14`), or its
/// default texture `+0x64` when that is null or has no image; image 0
/// decoded at stage 2 into `images`. `Err` is `ramp_unbound` (neither has
/// an image) or `ramp_image: <why>` (it does not decode).
pub fn fog_ramp<R: std::io::Read + std::io::Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    images: &mut StageImages,
    decoder: &mut StageDecoder,
    bitmap_14: Option<TagId>,
    default: Option<TagId>,
) -> Result<TagId, String> {
    let has_image = |map: &mut Map<R>, id: TagId| {
        matches!(tags::DecodedTag::read(map, id).map(|t| t.data), Ok(tags::TagData::Bitmap(b)) if !b.images.is_empty())
    };
    let bitmap = match bitmap_14 {
        Some(b) if has_image(map, b) => b,
        _ => default.filter(|&d| has_image(map, d)).ok_or("ramp_unbound")?,
    };
    decoder.decode(map, files, images, bitmap, 0, 2, false).map_err(|why| format!("ramp_image: {why}"))?;
    Ok(bitmap)
}

/// [`load_layer3`] as a host with no game draws it: every compiled
/// material, its parts that take the pass, the load's refusals as
/// `program: cause`, and the parts left to the base look by cause. Layer
/// 3's passes are compiled with the instance's constants and nothing per
/// draw, as the game's are; an animated one's constants are sampled at
/// `time` (the host's clock, [`Layer3::animations`]), and one the sampler
/// refuses is named `animation: cause` with its parts left out.
pub fn plan_layer3(layer: &Layer3, time: f64) -> StaticLayer {
    let data = &layer.data;
    let mut drawn: BTreeSet<u16> = data.programs.keys().copied().collect();
    let mut constants = fog_gpu::LayerSamples::new();
    let mut refused: BTreeMap<String, usize> =
        data.refused.iter().map(|(why, &n)| (format!("program: {why}"), n)).collect();
    for (&m, animation) in &layer.animations {
        match animation.sample(Some(time)) {
            Ok(c) => {
                constants.insert(m, vec![Some(c)]);
            }
            Err(r) => {
                drawn.remove(&m);
                *refused.entry(format!("animation: {}", r.name())).or_default() += 1;
            }
        }
    }
    StaticLayer {
        compiled: data.programs.len(),
        parts: data.parts.iter().filter(|(_, (_, _, _, m))| drawn.contains(m)).copied().collect(),
        drawn,
        constants,
        refused,
        parts_refused: layer.parts_refused.clone(),
    }
}

/// Each material's fog unit and colour, as a layer set's uniforms take
/// them ([`fog_gpu::FogSet::prepare`]).
pub type Fogs = HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>;

/// A game-free layer on the GPU ([`upload_static`]).
pub struct StaticSet {
    pub set: fog_gpu::FogSet,
    /// The parts the set draws, in the world's draw order.
    pub selected: Vec<(Owner, u32)>,
    /// Fog off for every drawn material: the game-free run state has no
    /// fog, and [`plan_without_game`] refused the materials whose own
    /// words enable it.
    pub fogs: Fogs,
}

/// Uploads the materials [`plan_without_game`] draws of `layer` and
/// selects the parts the set binds (a part whose images did not upload is
/// left out; `FogSet::draw` would skip it). The set holds the rasterizer
/// default texture, which the engine stages 16, 18 and 27 bind
/// ([`GAME_FREE_ENGINE_TEXTURES`]). `None` when none binds.
pub fn upload_static(
    view: &LayersView,
    layer: u8,
    plan: &StaticLayer,
    images: &StageImages,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
) -> Option<StaticSet> {
    let data = view.layers.get(&layer)?;
    upload_static_data(data, view, plan, images, device, queue, world, lightmap)
}

/// [`upload_static`] of a layer's compiled `data` held beside `view`
/// rather than in it: layer 3's own passes ([`load_layer3`]'s
/// `Layer3::data`, planned by [`plan_layer3`]), for a host with no game
/// world (the Shader tab's preview).
#[allow(clippy::too_many_arguments)]
pub fn upload_static_data(
    data: &LayerData,
    view: &LayersView,
    plan: &StaticLayer,
    images: &StageImages,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
) -> Option<StaticSet> {
    if plan.parts.is_empty() {
        return None;
    }
    let programs = data
        .programs
        .iter()
        .filter(|(m, _)| plan.drawn.contains(m))
        .map(|(&m, p)| (m, p.clone()))
        .collect();
    let set = fog_gpu::FogSet::with_layered(
        device,
        queue,
        world,
        plan.parts.clone(),
        programs,
        &mut |s| match s {
            Stage::Bitmap { bitmap, image } => images.get(&(bitmap, image)).cloned(),
            _ => None,
        },
        lightmap,
        &view.layered,
    );
    let mut set = set;
    if let Some(image) = view.default_texture.and_then(|b| images.get(&(b, 0))) {
        set.set_default_texture(crate::gpu::texture(device, queue, image, "native layers default texture"));
    }
    let selected: Vec<(Owner, u32)> = plan
        .parts
        .iter()
        .map(|&(k, _)| k)
        .filter(|&(owner, part)| set.draws_part(owner, part))
        .collect();
    if selected.is_empty() {
        return None;
    }
    let fogs = plan
        .drawn
        .iter()
        .map(|&m| (m, (shaders::psh::fog::Fog::OFF, [0.0; 4])))
        .collect();
    Some(StaticSet {
        set,
        selected,
        fogs,
    })
}

/// Builds the layers resources on the BSP loader's device.
pub fn upload_layers(
    view: &mut LayersView,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
) -> Vec<(u8, fog_gpu::FogSet)> {
    let mut sets = Vec::new();
    let LayersView { layers, layered, default_texture, .. } = view;
    for (&layer, data) in layers {
        if data.programs.is_empty() {
            continue;
        }
        let mut set = fog_gpu::FogSet::with_layered(
            device,
            queue,
            world,
            data.parts.clone(),
            data.programs.clone(),
            stage_image,
            lightmap,
            layered,
        );
        data.part_set.retain(|&(owner, part), _| {
            let drawn = set.draws_part(owner, part);
            if !drawn {
                data.dropped.insert((owner, part), set.refusal(owner, part).unwrap_or("the set does not hold it"));
            }
            drawn
        });
        if let Some(image) = default_texture.and_then(|b| stage_image(Stage::Bitmap { bitmap: b, image: 0 })) {
            set.set_default_texture(crate::gpu::texture(device, queue, &image, "native layers default texture"));
        }
        sets.push((layer, set));
    }
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_modulation_keeps_flow_opacity_and_the_authored_colour_at_unity() {
        use shaders::psh::{PixelShaderDef, bits::*, interp};
        let mut def = PixelShaderDef {
            combiner_count: 1,
            final_inputs_abcd: inputs(REG_ZERO, REG_ZERO, REG_ZERO, REG_R0),
            final_inputs_efg: final_efg(REG_ZERO, REG_ZERO, REG_R0 | CHAN_ALPHA, 0),
            ..Default::default()
        };
        def.rgb_inputs[0] = inputs(REG_V0, REG_V1, REG_ZERO, REG_ZERO);
        def.alpha_inputs[0] = inputs(REG_V0 | CHAN_ALPHA, REG_V1 | CHAN_ALPHA, REG_ZERO, REG_ZERO);
        def.rgb_outputs[0] = outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_IDENTITY);
        def.alpha_outputs[0] = def.rgb_outputs[0];
        let mut bytes = def.to_bytes();
        assert!(modulate_sky(&mut bytes));
        assert!(!modulate_sky(&mut bytes), "leave a material with its own final multiply alone");
        let lit = PixelShaderDef::from_bytes(&bytes).unwrap();
        let input = interp::Inputs { d0: [0.5; 4], d1: [1.0, 0.5, 0.25, 0.5], ..Default::default() };
        let draw = |shader, scale| {
            let mut u = interp::Uniforms::default();
            u.c0[8] = scale;
            interp::run(shader, &Default::default(), &input, &u, &interp::NoTextures).unwrap()
        };
        assert_eq!(draw(&lit, [1.0; 4]), draw(&def, [0.0; 4]));
        assert_eq!(draw(&lit, [0.125, 0.25, 0.5, 0.0]), [0.0625, 0.0625, 0.0625, 0.25]);
    }

    #[test]
    fn the_plan_reads_only_what_the_load_resolved() {
        let view = LayersView::default();
        let mut resolved = Resolved(&view);
        assert_eq!(
            resolved.material(7, None).unwrap_err(),
            "not a world material"
        );
        assert_eq!(
            resolved
                .material(7, Some(&EngineInputs::default()))
                .unwrap_err(),
            "not a world material"
        );
        assert!(resolved.instance(7).is_err());
    }

    /// A per-draw resolution is the load's library's, kept by the draw's
    /// input key over what the material reads: a draw with the same
    /// values takes the kept one, another resolves again (a view with no
    /// library refuses it, [`PER_DRAW`]).
    #[test]
    fn a_per_draw_resolution_is_kept_by_the_draws_input_key() {
        use crate::layer_pass::tests::{implementation, material};
        use tags_material::InputReads;
        let reads = InputReads { scalars: 1 << 40, ..Default::default() };
        let own = material(2, vec![vec![implementation(0, reads, Vec::new())]], EngineInputs::default());
        let shader = own.shader.0;
        let mut view = LayersView::default();
        view.materials.insert(shader, Arc::new(own.clone()));
        let mut inputs = EngineInputs::default();
        inputs.scalars[40] = 0.5;
        let mut drawn = own.clone();
        drawn.inputs = inputs.clone();
        let key = (shader, layer_pass::input_key(reads, &inputs));
        view.per_draw.get_mut().unwrap().drawn.insert(key, Ok(Arc::new(drawn)));
        let mut resolved = Resolved(&view);
        assert_eq!(resolved.material(shader, None).unwrap().inputs, own.inputs, "the load's");
        assert_eq!(resolved.material(shader, Some(&inputs)).unwrap().inputs, inputs, "the kept resolution");
        let mut other = inputs.clone();
        other.scalars[3] = 2.0;
        assert_eq!(resolved.material(shader, Some(&other)).unwrap().inputs, inputs, "an input it does not read");
        other.scalars[40] = 0.25;
        assert_eq!(resolved.material(shader, Some(&other)).unwrap_err(), PER_DRAW, "no library to resolve from");
    }

    #[test]
    fn a_per_draw_refusal_counts_apart_from_a_missing_material() {
        assert_eq!(
            refusal_name(&LayerRefusal::Material(PER_DRAW.to_owned())),
            "per_draw"
        );
        assert_eq!(
            refusal_name(&LayerRefusal::Material("not a world material".to_owned())),
            "material"
        );
        assert_eq!(refusal_name(&LayerRefusal::NoPass), "no_pass");
    }

    /// The load's refusals carry into the game-free plan as `program`,
    /// and a layer the load did not keep plans nothing.
    #[test]
    fn a_game_free_plan_names_what_the_load_refused() {
        let mut view = LayersView::default();
        let mut data = LayerData::default();
        data.refused.insert(
            "vertex program reads c[6].x, which the view does not give".to_owned(),
            2,
        );
        view.layers.insert(5, data);
        let plan = plan_without_game(&view, &[], 5, 0.0);
        assert_eq!(plan.compiled, 0);
        assert!(plan.drawn.is_empty() && plan.parts.is_empty());
        assert_eq!(
            plan.refused,
            BTreeMap::from([(
                "program: vertex program reads c[6].x, which the view does not give".to_owned(),
                2
            )])
        );
        assert_eq!(
            plan_without_game(&view, &[], 8, 0.0),
            StaticLayer::default()
        );
    }

    /// A converted Halo 1 `swat` is a lake
    /// (docs/engine/native-render/h1-live-reflections.md, slice 1): a
    /// transparent part of a material on the `water_pool` stem, flat
    /// within `WATER_FLAT`, is a water plane; its pass takes the cube on
    /// stage 1 as the pool's reflection; the frame plans it a mirror at
    /// Planar and Full and none at Retail. A sloped part of the same
    /// material, and a flat part of another template, are no plane.
    #[test]
    fn a_flat_water_pool_part_is_planned_a_mirror_at_planar_and_none_at_retail() {
        use crate::frame_graph::lake::{self, tests as lk};
        use crate::options::{Reflections, RenderOptions};
        use crate::world::{Aabb, TransparentDraw};
        assert!(crate::world::is_water_template("shaders\\shader_templates\\water\\water_pool"));
        let (pool, glass) = (4u16, 5u16);
        let water: HashSet<u16> = [pool].into();
        let flat = Aabb { min: [0.0, -40.0, 0.0], max: [60.0, 40.0, 0.004] };
        let part = |part: u32, material: u16, bounds: Aabb| TransparentDraw {
            owner: Owner::Cluster(0),
            part,
            material,
            lightmap: None,
            first_index: 0,
            index_count: 6,
            bounds,
            inputs: 0,
        };
        let world = World {
            transparents: vec![
                part(2, pool, flat),
                part(3, pool, Aabb { min: [0.0, 0.0, 0.0], max: [5.0, 5.0, 2.0] }),
                part(4, glass, flat),
            ],
            ..World::default()
        };
        let parts: HashMap<(Owner, u32), (u16, u32)> =
            [2, 3, 4].map(|p| ((Owner::Cluster(0), p), (if p == 4 { glass } else { pool }, 0xe000_0000 | u32::from(p)))).into();
        let planes = water_planes(&world, &parts, &water);
        assert_eq!(planes.len(), 1, "only the flat water_pool part: {planes:?}");
        let plane = planes[&(Owner::Cluster(0), 2)];
        assert!((plane.height - 0.002).abs() < 1e-6);

        // The pool's stages: the ripple as the bump (0), the cube (1), the
        // scene behind (2), the fresnel ramp (3). The cube may be the
        // reflection read through the bump; the bump may not.
        let bitmap = |id: u32| Stage::Bitmap { bitmap: TagId(id), image: 0 };
        let stages = program::pool_stages(&[bitmap(1), bitmap(2), Stage::Empty, bitmap(3)]);
        assert!(stages & 0b10 != 0 && stages & 1 == 0, "{stages:#b}");

        let ops = vec![lk::stage(0, Some(7), Vec::new()), lk::stage(0, Some(TRANSPARENT_LAYER), vec![plane])];
        for reflections in [Reflections::Planar, Reflections::Full] {
            let planned = lake::plan(&ops, &lk::cameras(), RenderOptions { reflections, ..Default::default() });
            assert_eq!(planned, [lake::LakeMirror { at: 0, view: 0, slot: 0, height: plane.height, filtered: false, floor: false }], "{reflections:?}");
        }
        assert!(lake::plan(&ops, &lk::cameras(), RenderOptions::default()).is_empty(), "Retail");
    }

    #[test]
    fn layer_3_uses_the_world_layer_cull_unless_the_material_sets_it() {
        let explicit = (Some(wgpu::Face::Back), wgpu::FrontFace::Ccw);
        let layer_start = (Some(wgpu::Face::Front), wgpu::FrontFace::Cw);
        for (inherits_cull, expected) in [(true, layer_start), (false, explicit)] {
            let mut state = fog_gpu::tests::state();
            (state.primitive.cull_mode, state.primitive.front_face) = explicit;
            let pass = look::WorldPass {
                look: fog_gpu::tests::look(Stage::Empty),
                state,
                inherits_cull,
                texaccum_dimensions: Vec::new(),
            };
            let compiled = layer3_program(pass, &fog_gpu::tests::cluster_code(), None, [None; 4]).unwrap();
            let primitive = compiled.state.primitive;
            assert_eq!((primitive.cull_mode, primitive.front_face), expected);
        }
    }

    #[test]
    fn layer_3_uses_the_accumulation_target_for_a_sample_or_a_size_binding() {
        let binding = (
            tags_material::EngineVertexConstant { bank: 1, reg: 1, mode: 9, stage: 1, source: 0 },
            0b0010,
        );
        let dims = [Some(shaders::psh::TextureDim::D2), None, None, None];
        for samples in [false, true] {
            let mut look = fog_gpu::tests::look(Stage::Engine(3));
            look.pixel_shader = shaders::PixelShaderDef {
                texture_modes: u32::from(samples),
                ..Default::default()
            }.to_bytes();
            let pass = look::WorldPass {
                look,
                state: fog_gpu::tests::state(),
                inherits_cull: false,
                texaccum_dimensions: vec![binding],
            };
            let p = layer3_program(pass, &fog_gpu::tests::cluster_code(), Some(&fog_gpu::tests::rigid_code()), dims).unwrap();
            assert_eq!(p.program.texaccum_stages(), [samples, false, false, false]);
            assert_eq!(p.program.texaccum_dimensions, [binding]);
            assert_eq!(p.program.wgsl.contains("texture_2d_array"), samples);
            assert_eq!(p.rigid.unwrap().wgsl.contains("texture_2d_array"), samples);
        }
    }

    /// Layer 3's plan draws every compiled material with the parts that
    /// take its pass, and names the load's refusals and the parts left
    /// to the base look.
    #[test]
    fn layer_3s_plan_names_what_does_not_draw() {
        let mut layer = Layer3::default();
        layer.data.refused.insert("layer 3: Blended".to_owned(), 2);
        layer
            .parts_refused
            .insert("a part has no lightmap page".to_owned(), 3);
        let part = ((Owner::Cluster(0), 0), (0, 6, None, 4));
        layer.data.parts.push(part);
        layer.data.programs.insert(4, Vec::new());
        let plan = plan_layer3(&layer, 0.0);
        assert_eq!(plan.compiled, 1);
        assert_eq!(plan.drawn, BTreeSet::from([4]));
        assert_eq!(plan.parts, [part]);
        assert_eq!(
            plan.refused,
            BTreeMap::from([("program: layer 3: Blended".to_owned(), 2)])
        );
        assert_eq!(
            plan.parts_refused,
            BTreeMap::from([("a part has no lightmap page".to_owned(), 3)])
        );
    }

    /// An animated layer-3 material's constants are sampled at the host's
    /// clock; one the sampler refuses is named and its parts left out.
    #[test]
    fn layer_3s_plan_samples_its_animated_materials() {
        use crate::layer_pass::tests::{animated_z, implementation};
        let (target, props) = animated_z();
        let imp = implementation(0, tags_material::InputReads::default(), vec![target]);
        let (_, animation) = layer_pass::PassAnimation::baseline(&imp, &props, false, 0).unwrap();
        let mut layer = Layer3::default();
        let part = ((Owner::Cluster(0), 0), (0, 6, None, 4));
        let still = ((Owner::Cluster(1), 0), (6, 6, None, 5));
        layer.data.parts.extend([part, still]);
        layer.data.programs.insert(4, Vec::new());
        layer.data.programs.insert(5, Vec::new());
        layer.animations.insert(4, animation.unwrap());
        let plan = plan_layer3(&layer, 11.0);
        assert_eq!(plan.drawn, BTreeSet::from([4, 5]));
        let [Some(c)] = plan.constants[&4].as_slice() else { panic!("one sampled pass") };
        assert_eq!(c.vertex(&shaders::vsh::VertexUniforms::default()).constants[18][2], 1.5);
        assert!(!plan.constants.contains_key(&5), "nothing animates");
        let refused = plan_layer3(&layer, f64::NAN);
        assert_eq!(refused.drawn, BTreeSet::from([5]));
        assert_eq!(refused.parts, [still]);
        assert_eq!(refused.refused, BTreeMap::from([("animation: property".to_owned(), 1)]));
    }
}
