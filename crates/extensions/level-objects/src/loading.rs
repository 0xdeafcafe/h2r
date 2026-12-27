//! Reading object definitions and their render models from a map, and
//! uploading them.

use super::*;

/// What a load of object definitions has made so far: each render
/// model's coverage, the programs and textures its parts draw with, the
/// Halo 1 and Halo 3 families' parts, and the sun's caster models
/// ([`CasterSet`]). The coverage and the sets are the published models'
/// own (`native_objects_glue::phase_models`), so the loader keeps uploading into what the
/// first publication offered.
#[derive(Default)]
pub struct Loaded {
    pub coverage: Arc<RwLock<HashMap<TagId, ModelCoverage>>>,
    /// Each render model the load has tried, and why it was refused.
    pub tried: HashMap<TagId, Result<(), String>>,
    pub lit: Arc<Mutex<Option<LitObjects>>>,
    pub h1: h1_render::objects::Shared,
    pub h3: h3_render::objects::Shared,
    pub casters: CasterSet,
}

/// One definition's render model, variant, absence or refusal.
pub type Definition = Result<Option<Box<ResolvedDefinition>>, String>;

pub struct ResolvedDefinition {
    pub mode: TagId,
    pub model: tags::object::ResolvedModel,
    /// Prepared alongside the first read of this mode, using the same
    /// decoded bitmaps as its material passes.
    pub cutouts: Option<ModelCutouts>,
    /// The model's geometry, when only its casters are to be built from it.
    pub geometry: Option<RenderModelGeometry>,
}

pub fn resolve_definition(o: &Opened, definition: TagId) -> Definition {
    let Some(model) = o.ctx.resolve_object(definition).map_err(|e| e.to_string())?.model else {
        return Ok(None);
    };
    of_model(model)
}

/// [`resolve_definition`] of a tag a host shows by itself: an object, or a
/// model in its first variant, which no object need have.
pub fn resolve_shown(o: &Opened, tag: TagId) -> Definition {
    if o.map.tag(tag).is_ok_and(|t| t.group == HLMT) {
        return of_model(o.ctx.resolve_model(tag, tags::StringId(0)).map_err(|e| e.to_string())?);
    }
    resolve_definition(o, tag)
}

fn of_model(model: tags::object::ResolvedModel) -> Definition {
    if model.tag.layers.first().and_then(|r| r.tag_ref("render_model"))
        .is_some_and(|reference| reference.id == TagId::NULL) {
        return Ok(None);
    }
    let mode = model.render_model.as_ref().ok_or("the model has no valid render model")?.id;
    Ok(Some(Box::new(ResolvedDefinition { mode, model, cutouts: None, geometry: None })))
}

/// Loads object definition `definition`'s render model into `loaded`, as
/// the game's map load does for each definition (`native_objects_glue::load_objects`) and a
/// host with no game does for its placements ([`host::HostObjects`]):
/// the render model once for all its definitions ([`preload_model`],
/// `read` when it was read ahead), then the definition's caster model.
/// Its render model and the regions its variant picks; `None` for a
/// definition with no model to draw.
pub fn load_definition(
    o: &mut Opened,
    loaded: &mut Loaded,
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    definition: TagId,
    resolved: Definition,
    read: &mut dyn FnMut(TagId) -> Option<ReadModel>,
) -> Result<Option<(TagId, Vec<tags::object::RegionChoice>)>, String> {
    let Some(resolved) = resolved? else { return Ok(None) };
    let ResolvedDefinition { mode, model, cutouts, geometry } = *resolved;
    // The geometry read for the first definition of a render model.
    let fresh = preload_into(o, loaded, (device, queue), mode, || read(mode))?;
    let nodes = loaded.coverage.read().unwrap_or_else(|e| e.into_inner()).get(&mode).map(|c| c.nodes);
    let nodes = nodes.ok_or("the render model did not load")?;
    if model.node_count as usize != nodes {
        return Err("model and render model disagree on the node count".into());
    }
    let casters = &mut loaded.casters;
    if let Some(cutouts) = cutouts {
        casters.cutouts.entry(mode).or_insert_with(|| Arc::new(cutouts));
    }
    casters.add(definition, mode, &model, fresh.or(geometry), o);
    Ok(Some((mode, model.regions)))
}

/// Loads render model `mode` by itself, under its own id, each region in its
/// first permutation: one a host shows that no definition need have (a
/// weapon in the hand of who holds it).
pub fn load_bare(
    o: &mut Opened, loaded: &mut Loaded, (device, queue): (&wgpu::Device, &wgpu::Queue), mode: TagId,
) -> Result<(), String> {
    let geometry = match preload_into(o, loaded, (device, queue), mode, || None)? {
        Some(geometry) => geometry,
        None => RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)).map_err(|e| e.to_string())?,
    };
    loaded.casters.add_bare(mode, &geometry, o)
}

/// Uploads render model `mode` into `loaded` once ([`preload_model`],
/// `read` when it was read ahead): the geometry it read for the first
/// definition of the model, `None` for a model already tried and loaded.
/// A model that was refused is refused again with its reason.
pub fn preload_into(
    o: &mut Opened,
    loaded: &mut Loaded,
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    mode: TagId,
    read: impl FnOnce() -> Option<ReadModel>,
) -> Result<Option<RenderModelGeometry>, String> {
    match loaded.tried.get(&mode) {
        Some(Ok(())) => return Ok(None),
        Some(Err(why)) => return Err(why.clone()),
        None => {}
    }
    match preload_model(o, (&loaded.lit, &loaded.h1, &loaded.h3), device, queue, mode, read()) {
        Ok((cover, geometry)) => {
            loaded.coverage.write().unwrap_or_else(|e| e.into_inner()).insert(mode, cover);
            loaded.tried.insert(mode, Ok(()));
            Ok(Some(geometry))
        }
        Err(why) => {
            loaded.tried.insert(mode, Err(why.clone()));
            Err(why)
        }
    }
}

/// Raw resource reads over the map and its shared maps
/// (`game_core::world_read::Raw`).
pub struct Raw(pub assets::ResourceFiles);

impl tags::geometry::RawSource for Raw {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0
            .read(pointer.file, pointer.offset, size)
            .map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

/// The map open for model loads.
pub struct Opened {
    pub map: NativeMap,
    pub ctx: tags::object::Context,
    pub raw: Raw,
    /// Base maps as their stages sample them (palettized ones expanded
    /// through the stage's palette), shared by every model of the map.
    pub decoder: StageDecoder,
    pub images: StageImages,
    /// Cube and volume stage bitmaps, decoded whole
    /// (`native_render::stage_images::MapStageSource`).
    pub layered: LayeredImages,
    /// Resolves shader tags against the same metadata as `ctx`.
    pub lib: tags_material::ShaderLibrary,
    /// The vector normalization cube, loaded as the lights load it at the
    /// first lit model (`Some(None)`: it does not load).
    pub normalization: Option<Option<Arc<StaticLightTexture>>>,
    /// The game's stream formats (`None`: lit materials are left out).
    pub formats: Option<StreamFormats>,
    /// What an object's draw samples for the lightmap (the globals'
    /// rasterizer bitmap at `+0x64`, `object_program::OBJECT_LIGHTMAP`),
    /// read at the first lit model: the image when uniform, else why not.
    pub lightmap: Option<Result<Image, String>>,
    /// The map's shaders with passes in the sorted handlers' layers
    /// ([`override_materials`]), each as the materials map of its own
    /// build, read at the first lit model.
    pub overrides: Option<Vec<HashMap<u16, LitMaterial>>>,
    /// The mounted projection material when this multiplayer cache lacks one.
    pub hologram_material: Option<hologram_material::Source>,
    /// The process's answers for the load ([`Seams`]).
    pub seams: Seams,
    /// A game claimed the level (`live_cubes::claimed`, read when
    /// its load began): its models' layer-3 cube reflections read the live
    /// probe (`EngineStages::live_cubes`,
    /// docs/engine/native-render/h1-live-reflections.md, slice 4).
    pub live_cubes: bool,
}

impl Opened {
    /// Lets go of the decoded stage images of the loads so far; what they
    /// built is uploaded, and an image a later model shares is decoded
    /// again (`native_render::stage_images::release_decoded`).
    pub fn release_decoded(&mut self) {
        native_render::stage_images::release_decoded(&mut self.images, &mut self.layered);
    }
}

/// Reads the metadata of a map the caller opened: the game's mounted one,
/// or a host's with no game ([`host::HostSky`]). `seams` is what the
/// process answers for the load.
pub fn opened(
    mut map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>, live_cubes: bool,
    seams: Seams,
) -> Result<Opened, load::Error> {
    let ctx = tags::object::Context::read(&mut map)?;
    Ok(opened_with(map, files, ctx, palettes, formats, live_cubes, seams))
}

/// [`opened`] with the map's metadata already read (`ctx`, shared by
/// `Arc` with the opener's): the game's read-ahead's own handle.
pub fn opened_with(
    map: NativeMap, files: assets::ResourceFiles, ctx: tags::object::Context, palettes: StagePalettes,
    formats: Option<StreamFormats>, live_cubes: bool, seams: Seams,
) -> Opened {
    let lib = tags_material::ShaderLibrary::with_metadata(&map, ctx.meta.shader_view());
    Opened {
        map,
        ctx,
        raw: Raw(files),
        decoder: StageDecoder::new(palettes),
        images: StageImages::new(),
        layered: LayeredImages::new(),
        lib,
        normalization: None,
        lightmap: None,
        overrides: None,
        hologram_material: None,
        seams,
        formats,
        live_cubes,
    }
}

pub const SHAD: map::FourCC = map::FourCC(*b"shad");

pub const HLMT: map::FourCC = map::FourCC(*b"hlmt");

pub(crate) const MODE: map::FourCC = map::FourCC(*b"mode");

/// The fields of an `hlmt`'s first variant overlay row (`[hlmt+0x64]`,
/// when `hlmt+0x60` counts any) holding the shaders the object visit
/// draws its model again with (`0x0004bf8f`..`0x0004c032`,
/// `render_bridge::native_scene_lists` `sections::effects`): the shield
/// impact (first person `+0x80`, third `+0x88`) and the overshield
/// (`+0xec`, `+0xf4`).
pub const VARIANT_OVERLAY_FIELDS: [u32; 4] = [0x80, 0x88, 0xec, 0xf4];

/// Every shader a model's variant overlay row names, for the `hlmt` tags
/// at `models` (metadata addresses) in `meta`: their layer-15 passes are
/// compiled over every part as overrides ([`override_materials`]). A tag
/// whose row does not read names none.
pub fn variant_overlay_shaders(meta: &tags::object::Metadata, models: impl Iterator<Item = u32>) -> HashSet<u32> {
    let word = |address: u32| {
        meta.slice(address, 4).ok().map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut out = HashSet::new();
    for hlmt in models {
        if word(hlmt + 0x60).is_none_or(|count| count as i32 <= 0) {
            continue;
        }
        let Some(row) = word(hlmt + 0x64) else { continue };
        out.extend(
            VARIANT_OVERLAY_FIELDS.iter().filter_map(|&field| word(row.wrapping_add(field))).filter(|&shader| shader != u32::MAX),
        );
    }
    out
}

/// The shaders the game may put on an object's record in place of its
/// part's material: every shader of the map with passes (at every level:
/// an item names its own) in the sorted handlers' layers
/// (`OVERRIDE_LAYERS`), the
/// camouflage's. The record producer takes the shader from the object's
/// render state at run time (`object_program_gpu::override_sections`), so
/// each model compiles their passes over all of its parts; a record names
/// the one it draws. Read once per map, each as the materials map
/// `{OVERRIDE_MATERIAL: shader}` of its own build, taken out of `o`
/// (put back by [`lit_parts`]).
pub fn override_materials(o: &mut Opened) -> Vec<HashMap<u16, LitMaterial>> {
    if let Some(found) = o.overrides.take() {
        return found;
    }
    let ids: Vec<TagId> = o.map.tags().iter().filter(|t| t.group == SHAD).map(|t| t.id).collect();
    let models = o.ctx.catalog.tags.values().filter(|t| t.group == HLMT).filter_map(|t| t.location.map(|l| l.0));
    let variants = variant_overlay_shaders(&o.ctx.meta, models);
    let mut found = Vec::new();
    for id in ids {
        let Ok(mut m) = o.lib.material(id, None) else { continue };
        // The shader is substituted only by these sorted handlers, and
        // a variant overlay's (the shield's) by the transparents' layer
        // 15. Its other layers can still compile when it is a part's own
        // material.
        let variant = variants.contains(&id.0);
        m.layers.retain(|l| !l.passes.is_empty()
            && (OVERRIDE_LAYERS.iter().any(|&x| usize::from(x) == l.layer)
                || (variant && l.layer == usize::from(SORTED_LAYER))));
        if m.layers.is_empty() { continue; }
        match lit_material(o, m) {
            Ok(lit) => found.push(HashMap::from([(OVERRIDE_MATERIAL, lit)])),
            Err(why) => logging::warn!(target: "native_objects", "shader {:#010x}'s camouflage passes failed to preload: {why}", id.0),
        }
    }
    // A converted Halo 3 level's objects are Halo 3 shaders, drawn by
    // their family; Halo 2's Forge projection is not theirs to borrow.
    let halo3 = o.map.tags().iter().any(|t| H3Look::is_group(t.group));
    if !halo3 && o.map.header().cache_type == map::CacheType::Multiplayer && o.formats.is_some()
        && !found.iter().flat_map(|materials| materials.values()).any(|m| m.material.layers.iter()
            .any(|l| l.layer == usize::from(native_render::object_program_gpu::HOLOGRAM_LAYER)))
    {
        match hologram_material::Source::read(o.decoder.palettes().clone(), &o.seams) {
            Ok(source) => o.hologram_material = Some(source),
            Err(why) => logging::info!(target: "native_objects", "Forge hologram material from {} is unavailable: {why}", hologram_material::MAP),
        }
    }
    if native_verbose() {
        logging::info!(target: "native_objects", "{} shaders with camouflage passes compile over every model's parts", found.len());
    }
    found
}

/// Logs, once per implementation and reason, a taken material's
/// implementation that did not build. A material index is local to its
/// model, so the same refusal came once per model of a map (a map load's
/// log repeated the `c[29]` lines by the hundred).
pub fn log_implementation_refusal(material: u16, implementation: usize, why: &str) {
    // Retail's model records never draw implementations 0 and 4, and never
    // supply lightmap-coordinate streams: those refusals are expected.
    if matches!(implementation, 0 | 4) || why.contains("lightmap") {
        if native_verbose() {
            logging::info!(target: "native_objects", "material {material} implementation {implementation} not built (retail never draws it): {why}");
        }
        return;
    }
    static SEEN: Mutex<Option<HashSet<(usize, String)>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.get_or_insert_with(HashSet::new).insert((implementation, why.to_owned())) {
        logging::warn!(target: "native_objects", "material {material} implementation {implementation} not built: {why} (each reason logged once)");
    }
}

/// Logs, once per shader and layer, why an override shader's passes
/// ([`override_materials`]) could not be preloaded. The indexed emitter
/// can submit the bound range when its handler runs.
pub fn log_override_refusal(shader: u32, layer: u8, why: &str) {
    static SEEN: Mutex<Option<HashSet<(u32, u8)>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.get_or_insert_with(HashSet::new).insert((shader, layer)) {
        logging::warn!(target: "native_objects", "shader {shader:#010x}'s layer {layer} failed to preload: {why} (each shader and layer logged once)");
    }
}

/// The part indices an item key names (`ItemKey::part` is a byte). Retail's
/// record walk gives a section any number of parts (Delta Halo's debris
/// piles have parts 21 to 24 with layers 1 and 3), so the lit build takes
/// every one the key can name, not the first 16.
pub const PART_INDICES: usize = 1 << u8::BITS;

/// Whether part `index` of a section is one an item key can name
/// ([`PART_INDICES`]).
pub fn has_part_index(index: usize) -> bool {
    index < PART_INDICES
}

/// A render model may have no scene-layer upload: kind 4's sorted draw
/// uses the live indexed range, and the game never submits kinds 0 or 5.
pub fn needs_object_program(part: &tags::geometry::Part) -> bool {
    part.is_drawn() && part.kind != load::PART_TRANSPARENT
}

/// A model read by [`load_model`], or why not.
pub type ReadModel = Result<(CpuModel, ModelCoverage, RenderModelGeometry), String>;

/// Uploads `mode`'s model: `read` when it was read ahead (`native_objects_glue::LoadAhead`),
/// else read here.
pub fn preload_model(
    opened: &mut Opened,
    (lit, h1, h3): (&Mutex<Option<LitObjects>>, &h1_render::objects::Shared, &h3_render::objects::Shared),
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mode: TagId,
    read: Option<ReadModel>,
) -> Result<(ModelCoverage, RenderModelGeometry), String> {
    let (cpu, cover, geometry) = match read {
        Some(read) => read?,
        None => load_model(opened, mode).map_err(|error| error.to_string())?,
    };
    let _upload = timeline::setup::Stage::ObjectUpload.worker();
    // Each set is held for its own upload alone, and never two at once: the
    // frame draws from the sets the first publication offered while this
    // goes on.
    // A model of Halo 1 or Halo 3 parts alone has no object programs to add.
    let programs = (cpu.h1.is_empty() && cpu.h3.is_empty()) || !cpu.lit.is_empty();
    {
        let mut lit = lit.lock().unwrap_or_else(|e| e.into_inner());
        let lit = lit.get_or_insert_with(|| LitObjects::new(device));
        if let Some(texture) = &cpu.normalization {
            lit.set_normalization(device, queue, texture);
        }
        if programs && (!lit.add_model(device, queue, mode.0, cpu.lit) || !lit.has(mode.0)) {
            return Err("GPU refused the model's programs or textures".into());
        }
    }
    // Each part that did not upload is named; a model with nothing else
    // to draw is refused.
    let (had_h1, had_h3) = (!cpu.h1.is_empty(), !cpu.h3.is_empty());
    let h1_uploaded = upload_h1(opened, &mut h1.lock().unwrap_or_else(|e| e.into_inner()), device, queue, mode, cpu.h1);
    let h3_uploaded = upload_h3(&mut h3.lock().unwrap_or_else(|e| e.into_inner()), device, queue, mode, cpu.h3, &opened.seams);
    if !programs && !((had_h1 && h1_uploaded.is_ok()) || (had_h3 && h3_uploaded.is_ok())) {
        let whys: Vec<String> = [h1_uploaded.err(), h3_uploaded.err()].into_iter().flatten().collect();
        return Err(whys.join("; "));
    }
    Ok((cover, geometry))
}

/// Uploads model `mode`'s Halo 3 parts to the family's object pass
/// (`h3_render::objects`); their maps are the level's texture
/// pack's, bound at their first draw. A part that does not upload is named
/// in the log and draws nothing; a model none of whose Halo 3 parts
/// upload, and which has no other part, is refused.
pub fn upload_h3(
    h3: &mut Option<h3_render::objects::H3Objects>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mode: TagId,
    parts: Vec<h3_render::objects::PartInput>,
    seams: &Seams,
) -> Result<(), String> {
    if parts.is_empty() {
        return Ok(());
    }
    let objects = h3.get_or_insert_with(|| h3_render::objects::H3Objects::new(device, queue, (seams.data_root)()));
    objects.remove_model(mode.0);
    let count = parts.len();
    let refused = objects.add_model(queue, mode.0, parts);
    for why in &refused {
        logging::warn!(target: "native_objects", "halo 3 part not drawn: {why}");
    }
    if refused.len() == count {
        return Err(format!("none of its {count} halo 3 parts uploaded"));
    }
    Ok(())
}

/// Uploads model `mode`'s Halo 1 parts to the family's object pass
/// (`h1_render::objects`), their bitmaps through the map's stage
/// source. A part that does not upload is named in the log and draws
/// nothing; a model none of whose Halo 1 parts upload, and which has no
/// other part, is refused.
pub fn upload_h1(
    opened: &mut Opened,
    h1: &mut Option<H1Objects>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mode: TagId,
    parts: Vec<h1_render::objects::PartInput>,
) -> Result<(), String> {
    if parts.is_empty() {
        return Ok(());
    }
    let objects = h1.get_or_insert_with(|| H1Objects::new(device, queue));
    objects.remove_model(mode.0);
    let mut images = MapStageSource {
        map: &mut opened.map,
        files: &mut opened.raw.0,
        decoder: &mut opened.decoder,
        images: &mut opened.images,
        layered: &mut opened.layered,
    };
    let count = parts.len();
    let refused = objects.add_model(queue, mode.0, parts, &mut images);
    opened.release_decoded();
    for why in &refused {
        logging::warn!(target: "native_objects", "halo 1 part not drawn: {why}");
    }
    if refused.len() == count {
        return Err(format!("none of its {count} halo 1 parts uploaded"));
    }
    Ok(())
}

/// Gives shader tag `shader` the gains of the material look that takes its
/// path, when one does (docs/engine/native-render/material-look.md).
pub fn material_look(map: &NativeMap, shader: TagId) {
    let name = map.tag(shader).ok()
        .or_else(|| map.tags().iter().find(|t| t.id.0 & 0xffff == shader.0 & 0xffff))
        .and_then(|t| t.name.as_deref());
    if let Some(name) = name {
        level_light::material_look_package::register(shader, name);
    }
}

/// Compile all sections, including runtime-selected damage variants,
/// permutations and LODs. The live render record selects the section.
pub fn load_model(
    o: &mut Opened,
    mode: TagId,
) -> Result<(CpuModel, ModelCoverage, RenderModelGeometry), load::Error> {
    load_model_tinted(o, mode, None)
}

/// [`load_model`] with the Halo 1 cinematic's model reflection tint
/// (`cinematic_pass::reflection_tint`) put on the model's reflection
/// shaders when `tint` is set: their materials resolve over the tinted
/// colours and vectors (`ShaderLibrary::material_with`).
pub fn load_model_tinted(
    o: &mut Opened,
    mode: TagId,
    tint: Option<[f32; 4]>,
) -> Result<(CpuModel, ModelCoverage, RenderModelGeometry), load::Error> {
    let geo = RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta))?;
    let mut materials = HashMap::new();
    let mut material_errors = Vec::new();
    // The materials whose shader is a Halo 1 group, with their looks, and
    // those whose shader is a stored Halo 3 one.
    let mut h1_looks = HashMap::new();
    let mut h3_looks = HashMap::new();
    let mut reflective = false;
    let seams = o.seams;
    let default_texture = o.lib.rasterizer_datum(tags_material::RASTERIZER_DEFAULT);
    for (index, m) in geo.materials.iter().enumerate() {
        // A shader a material look names (`material-look` item) takes its
        // gains before its passes compile.
        material_look(&o.map, m.shader.id);
        // A Halo 1 shader tag by its group alone: the family's look, drawn
        // by its object pass (`h1_render::objects`), never a
        // translated material and never read as a `shad`.
        if let Some(look) = h1_render::look::object_look(&o.lib, m.shader.id, false) {
            h1_looks.insert(index as u16, look);
            continue;
        }
        // A stored Halo 3 shader by its group alone (docs/games/h3/materials.md,
        // "Object materials"): drawn by its family's object pass, never
        // read as a `shad`.
        if let Some(look) = H3Look::read(&o.lib, m.shader.id) {
            match look {
                Ok(look) => {
                    h3_looks.insert(index as u16, look);
                }
                Err(why) => material_errors.push(format!("material {index}: {why}")),
            }
            continue;
        }
        let result = o
            .lib
            .material_with(m.shader.id, None, |sp| {
                reflective |= (seams.is_model_reflection)(sp);
                if let Some(tint) = tint {
                    (seams.tint_model_reflection)(sp, tint);
                }
            })
            .map_err(|e| e.to_string())
            .and_then(|mut material| {
                // Engine textures 18 and 27 bind the default texture while
                // no view is given for them (a `texture_camera` screen), and
                // so does a stage whose bitmap parameter names none.
                if let Some(default) = default_texture {
                    native_render::object_program::bind_default_engine_textures(&mut material, default);
                }
                lit_material(o, material)
            });
        match result {
            Ok(lit) => { materials.insert(index as u16, lit); }
            Err(why) => material_errors.push(format!("material {index}: {why}")),
        }
    }
    let build = lit_parts(o, &geo, &materials);
    let h1 = h1_parts(o, &geo, &h1_looks);
    let h3 = h3_parts(o.formats.as_ref(), &geo, &h3_looks);
    // A material a native family draws (Halo 1's or Halo 3's).
    let family = |m: u16| h1_looks.contains_key(&m) || h3_looks.contains_key(&m);
    // A family's part needs no object program: the family draws it.
    let parts = geo.sections.iter().flat_map(|s| &s.geometry.parts)
        .filter(|p| !family(p.material));
    let material_refused = material_errors.clone();
    let lit = match model_draws(build, parts, material_errors) {
        Ok(lit) => lit,
        // A model whose Halo 1 or Halo 3 parts read keeps them; its other
        // parts' refusal is said by name.
        Err(why) if !h1.is_empty() || !h3.is_empty() => {
            logging::warn!(target: "native_objects", "model {:#010x}: its halo 2 parts do not draw ({why}); its family parts do", mode.0);
            LitModelInput::default()
        }
        Err(why) => return Err(why),
    };
    // A part without index data is not resident.
    let built = implementation_masks(&lit);
    let ranges = built.keys().filter_map(|&(section, part)| {
        let section_data = geo.sections.get(section as usize)?;
        let p = section_data.geometry.parts.get(part as usize)?;
        Some(((section, part), PartRange {
            geometry_class: section_data.wire.geometry_classification.0,
            node_influences: section_data.wire.unknown_014,
            first: p.first_index,
            count: p.index_count,
            triangle_list: p.is_triangle_list(),
            first_subpart: p.first_subpart,
            subpart_count: p.subpart_count,
        }))
    }).collect();
    // A model with even one carried part is only partially covered. Check
    // every drawable part against the implementation indices actually
    // declared by its material, including sections the current view omits.
    let required_masks: HashMap<_, _> = materials.iter().filter_map(|(&index, material)| {
        let material = &material.material;
        let base = native_render::object_program::object_layer3(material).ok()?;
        // The native uploader compiles every level's layer 3
        // (`LitPart::level`); the implementations an item at level 0 draws
        // are the ones that must all be present.
        // A model record draws implementation 1, 2 or 3, or a pass's only one.
        let declared = base.implementations.len();
        let drawn = base.implementations.iter().map(|imp| imp.index)
            .filter(|&n| native_render::object_program_gpu::model_draws_implementation(n, declared));
        Some((index, implementation_mask(drawn)?))
    }).collect();
    let all_parts = geo.sections.iter().enumerate().all(|(section, s)| {
        s.geometry.parts.iter().enumerate().filter(|(_, p)| p.is_drawn()).all(|(index, p)| {
            let have = u16::try_from(section).ok().zip(u8::try_from(index).ok())
                .and_then(|key| built.get(&key));
            family(p.material)
                || have.zip(required_masks.get(&p.material)).is_some_and(|(&have, &want)| have & want == want)
        })
    });
    let assets = Arc::new(GpuAssets::default());
    // A display-only record has a selected section but no sorted item list.
    // Require coverage of every drawn part before admitting that section.
    let mut display_parts = HashMap::new();
    for (i, s) in geo.sections.iter().enumerate() {
        let Ok(section) = u16::try_from(i) else { continue };
        let keys = lit.parts.iter().filter(|p| p.section == section)
            .map(|p| (p.part, p.shader_tag)).collect::<Vec<_>>();
        if !keys.is_empty() && s.geometry.parts.iter().all(|p| p.kind != load::PART_TRANSPARENT)
            && s.geometry.parts.iter().filter(|p| p.is_drawn()).count() == keys.len() {
            display_parts.insert(section, keys);
        }
    }
    let mut view_sections = HashMap::new();
    let mut unlayered = HashMap::new();
    let mut part_shaders = HashMap::new();
    for (i, s) in geo.sections.iter().enumerate() {
        let Ok(section) = u16::try_from(i) else { continue };
        let parts: Vec<ViewPart> = s.geometry.parts.iter().enumerate()
            .filter(|(_, p)| p.is_drawn())
            .map(|(k, p)| ViewPart {
                part: k,
                layer3: lit.parts.iter().find(|l| l.section == section && usize::from(l.part) == k).map(|l| l.shader_tag),
                sorted: materials.get(&p.material).and_then(|lit| {
                    let sorted = lit.material.layers.iter().find(|l| l.lod == 0 && l.layer == 15)?;
                    Some((lit.material.shader.0, u8::try_from(sorted.passes.len()).ok().filter(|&n| n > 0)?))
                }),
            })
            .collect();
        let shaders: Vec<(u8, u32)> = parts
            .iter()
            .filter_map(|v| {
                let part = u8::try_from(v.part).ok()?;
                let material = s.geometry.parts.get(v.part).and_then(|p| materials.get(&p.material)).map(|m| m.material.shader.0);
                Some((part, v.layer3.or(material)?))
            })
            .collect();
        if !shaders.is_empty() {
            part_shaders.insert(section, shaders);
        }
        for v in parts.iter().filter(|v| v.layer3.is_none() && v.sorted.is_none()) {
            let Some(p) = s.geometry.parts.get(v.part) else { continue };
            unlayered.insert((section, v.part), unlayered_part(p.material, p.kind, materials.get(&p.material), &material_refused));
        }
        if !parts.is_empty() {
            view_sections.insert(section, ViewSection::of(&parts));
        }
    }
    let triangle_lists = geo.sections.iter().enumerate().flat_map(|(section, s)| {
        s.geometry.parts.iter().enumerate().filter(|(_, p)| p.is_drawn()).filter_map(move |(part, p)| {
            Some(((u16::try_from(section).ok()?, u8::try_from(part).ok()?), p.is_triangle_list()))
        })
    }).collect();
    let node_maps = geo.sections.iter().map(|section| section.node_map.clone()).collect();
    let section_parts = (seams.section_parts)(&geo, &family);
    let cover = ModelCoverage {
        hologram: hologram::Geometry::from_model(&geo, &lit),
        display_parts, view_sections, unlayered, part_shaders, triangle_lists, node_maps, section_parts, nodes: geo.nodes.len(), assets, all_parts, ranges, reflective,
        prt: geo.prt.clone().map(|prt| prt.map(Arc::new)),
    };
    let cpu = CpuModel { lit, normalization: o.normalization.clone().flatten(), h1, h3 };
    Ok((cpu, cover, geo))
}

/// Whether `shader` is a native family's tag: a Halo 1 group's
/// (`tags_material::Drawn::Halo1`) or a stored Halo 3 shader
/// ([`H3Look::is_group`]). Its parts are the family's, and the item walk never
/// reads the shader.
pub fn is_family(lib: &tags_material::ShaderLibrary, shader: TagId) -> bool {
    matches!(lib.drawn(shader), Ok(tags_material::Drawn::Halo1 { .. }))
        || lib.group_of(shader).is_some_and(H3Look::is_group)
}

/// The parts of `geo` whose material has a Halo 1 look (`looks`, by
/// material), as the family's object pass takes them
/// (`h1::object::ObjectVertex`es, [`family_parts`]).
pub fn h1_parts(
    o: &Opened,
    geo: &RenderModelGeometry,
    looks: &HashMap<u16, h1_render::look::H1Look>,
) -> Vec<h1_render::objects::PartInput> {
    family_parts(o.formats.as_ref(), geo, looks, "halo 1", h1_render::object::vertices, |section, part, look, vertices, indices| {
        h1_render::objects::PartInput { section, part, look, vertices, indices }
    })
}

/// The parts of `geo` whose material is a stored Halo 3 shader (`looks`,
/// by material), as the family's object pass takes them
/// (`h3::objects::ObjectVertex`es: up to four nodes and the tangent frame,
/// [`family_parts`]).
pub fn h3_parts(
    formats: Option<&native_render::object_streams::StreamFormats>,
    geo: &RenderModelGeometry,
    looks: &HashMap<u16, H3Look>,
) -> Vec<h3_render::objects::PartInput> {
    family_parts(formats, geo, looks, "halo 3", h3_render::objects::vertices, |section, part, look, vertices, indices| {
        h3_render::objects::PartInput { section, part, look, vertices, indices, solar_layer: h3_render::sky_sun::Layer::Static }
    })
}

/// The section streams of a model's vertex reader: the streams, their
/// elements, the vertex count and the decompression rows.
pub type ReadVertices<V> = fn(&[Option<StreamData<'_>>], &[Vec<native_render::object_streams::StreamElement>], usize, &[[f32; 4]; 3]) -> Result<Vec<V>, String>;

/// The parts of `geo` whose material is in `looks` (by material), as a
/// native family's object pass takes them: each section's streams read
/// through the game's stream formats by `read` under the section's
/// decompression, and the part's triangles, made a part by `make`. A part
/// that does not read is named in the log (as `family`'s) and left out
/// (it draws nothing).
pub fn family_parts<L: Clone, V: Clone, P>(
    formats: Option<&native_render::object_streams::StreamFormats>,
    geo: &RenderModelGeometry,
    looks: &HashMap<u16, L>,
    family: &str,
    read: ReadVertices<V>,
    make: impl Fn(u16, u8, L, Vec<V>, Vec<u32>) -> P,
) -> Vec<P> {
    if looks.is_empty() {
        return Vec::new();
    }
    let refuse = |why: String| logging::warn!(target: "native_objects", "{family} part not drawn: {why}");
    let Some(formats) = formats else {
        refuse(format!("{} materials: the game's stream formats do not read", looks.len()));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (si, s) in geo.sections.iter().enumerate() {
        let g = &s.geometry;
        let mine: Vec<_> = g.parts.iter().enumerate()
            .filter(|(k, p)| has_part_index(*k) && p.is_drawn() && looks.contains_key(&p.material))
            .collect();
        if mine.is_empty() {
            continue;
        }
        let flags = s.wire.compression_flags.0;
        let bounds = geo.compression.as_ref();
        let compression = Compression {
            position: bounds.filter(|_| flags & 1 != 0).map(|c| c.position_bounds),
            texcoord: bounds.filter(|_| flags & 2 != 0).map(|c| c.texcoord_bounds),
        };
        let slots = g.vertex_buffers.iter().map(|b| b.slot + 1).max().unwrap_or(0);
        let mut streams = vec![None; slots];
        let mut elements = vec![Vec::new(); slots];
        let mut bad = None;
        for b in &g.vertex_buffers {
            streams[b.slot] = Some(StreamData { bytes: g.data(b), stride: usize::from(b.stride) });
            match formats.elements(b.type_id) {
                Ok(e) => elements[b.slot] = e,
                Err(why) => bad = Some(why),
            }
        }
        let vertices = match bad {
            Some(why) => Err(why),
            None => read(&streams, &elements, g.vertex_count(), &decompression_rows(&compression)),
        };
        let vertices = match vertices {
            Ok(v) => v,
            Err(why) => {
                refuse(format!("section {si}: its streams do not read: {why}"));
                continue;
            }
        };
        for (k, p) in mine {
            let indices: Vec<u32> = g.part_triangles(p).into_iter().flatten().map(u32::from).collect();
            out.push(make(si as u16, k as u8, looks[&p.material].clone(), vertices.clone(), indices));
        }
    }
    out
}

/// Keep a model with any compiled layer, including a sorted override.
/// A transparent-only model reaches the indexed emitter through its
/// sorted handler without needing any of these cached scene programs.
pub fn model_draws<'a>(
    build: LitBuild, mut parts: impl Iterator<Item = &'a tags::geometry::Part>, mut errors: Vec<String>,
) -> Result<LitModelInput, load::Error> {
    if build.input.is_empty() && parts.any(needs_object_program) {
        errors.extend(build.refused.into_iter().map(|(m, why)| format!("material {m} layer 3: {why}")));
        errors.extend(build.layer_refused.into_iter().map(|(m, l, why)| format!("material {m} layer {l}: {why}")));
        if errors.is_empty() {
            errors.push("no indexed object part matches a material in the model".into());
        }
        return Err(errors.join("; ").into());
    }
    Ok(build.input)
}

/// Each part with index data and the native implementations it carries:
/// its own, and those only a structure-lit record draws, over the streams
/// its draw adds (`LitPart::structure_lit`). The first level's parts: the
/// later levels' make no part for a record that drew nothing at level 0.
pub fn implementation_masks(lit: &LitModelInput) -> HashMap<(u16, u8), u8> {
    lit.parts
        .iter()
        .filter(|p| p.level == 0 && !p.indices.is_empty())
        .map(|p| {
            let mut mask = 0u8;
            for slots in [&p.implementations, &p.structure_lit] {
                for (n, slot) in slots.iter().enumerate() {
                    if slot.is_some() {
                        mask |= 1 << n;
                    }
                }
            }
            ((p.section, p.part), mask)
        })
        .collect()
}

/// What an opaque material's programs draw with: the material and its
/// shader's values (`shad +0x44`, `+0x48`), or why they do not read.
pub fn lit_material(o: &Opened, material: tags_material::Material) -> Result<LitMaterial, String> {
    if o.formats.is_none() {
        return Err("the game's stream formats do not read".into());
    }
    shader_material(&o.map, &o.lib, material)
}

pub fn shader_material(
    map: &NativeMap,
    lib: &tags_material::ShaderLibrary,
    material: tags_material::Material,
) -> Result<LitMaterial, String> {
    let shader = material.shader;
    let address = map.tag(shader).ok().and_then(|t| t.location).map(|l| l.address).ok_or("its shader tag has no address")?;
    let values = lib.metadata().bytes(address + SHADER_VALUES, 8).map_err(|_| "its shader values do not read")?;
    let word = |k: usize| u32::from_le_bytes([values[k], values[k + 1], values[k + 2], values[k + 3]]);
    Ok(LitMaterial {
        shader: ShaderValues { scalar_21: word(0), vector_24: word(4) },
        properties: native_render::layer_pass::instance_properties(lib, shader),
        material,
    })
}

/// The shader instance's values the object inputs scale by (`shad +0x44`
/// scalar 21, `+0x48`).
pub const SHADER_VALUES: u32 = 0x44;

/// Whether `layer` is a world layer besides 3 whose passes the lit build
/// compiles (`object_program_gpu::OBJECT_LAYERS`): their vertex programs
/// are read with layer 3's.
pub fn drawn_layer(layer: usize) -> bool {
    native_render::object_program_gpu::OBJECT_LAYERS.iter().any(|&l| usize::from(l) == layer)
}

/// Reads what every lit model of the map draws with besides its own
/// materials, which the first model read otherwise does.
pub fn read_shared(o: &mut Opened) {
    let overrides = override_materials(o);
    o.overrides = Some(overrides);
    engine_textures(o);
}

/// The normalization cube and the objects' lightmap, once per map.
fn engine_textures(o: &mut Opened) {
    // The normalization cube, as the lights load it (once per map).
    if o.normalization.is_none() {
        let cube = rasterizer_textures::light_textures(&mut o.map, o.lib.metadata(), &mut o.raw.0).0;
        o.normalization = Some(cube);
    }
    if o.lightmap.is_none() {
        let l = object_lightmap(o);
        match &l {
            Ok(i) => {
                if native_verbose() {
                    logging::info!(target: "native_objects", "the objects' lightmap stage loads ({}x{}, uniform)", i.width, i.height);
                }
            }
            Err(why) => logging::warn!(target: "native_objects", "the objects' lightmap stage is left out: {why}"),
        }
        o.lightmap = Some(l);
    }
}

/// The lit parts of `loaded`'s drawn sections for `materials`
/// ([`lit_model`]): its vertex programs per section classification read
/// from the shader tags, its stage bitmaps through the stage decoder.
pub fn lit_parts(o: &mut Opened, geo: &RenderModelGeometry, materials: &HashMap<u16, LitMaterial>) -> LitBuild {
    let overrides = override_materials(o);
    let mut sections = Vec::new();
    // Every detail level: a distant object's records draw a lower one.
    for (si, s) in geo.sections.iter().enumerate() {
        let flags = s.wire.compression_flags.0;
        let bounds = geo.compression.as_ref();
        let compression = Compression {
            position: bounds.filter(|_| flags & 1 != 0).map(|c| c.position_bounds),
            texcoord: bounds.filter(|_| flags & 2 != 0).map(|c| c.texcoord_bounds),
        };
        let g = &s.geometry;
        let slots = g.vertex_buffers.iter().map(|b| b.slot + 1).max().unwrap_or(0);
        let mut streams = vec![None; slots];
        for b in &g.vertex_buffers {
            streams[b.slot] = Some((b.type_id, StreamData { bytes: g.data(b), stride: usize::from(b.stride) }));
        }
        sections.push(LitSection {
            index: si as u16,
            geometry: s.wire.geometry_classification.0,
            influences: s.wire.unknown_014,
            decompression: decompression_rows(&compression),
            streams,
            vertex_count: g.vertex_count(),
            parts: g
                .parts
                .iter()
                .enumerate()
                .filter(|(i, p)| has_part_index(*i) && p.is_drawn())
                .map(|(k, p)| (k as u8, p.material, g.part_triangles(p)))
                .collect(),
            // A record with bit 6 may draw a choice of them
            // (`frame_scene::Subparts`).
            subparts: g
                .parts
                .iter()
                .enumerate()
                .filter(|(i, p)| has_part_index(*i) && p.is_drawn())
                .filter_map(|(k, p)| Some((k as u8, lit_subparts(&g.indices, &g.subparts, p)?)))
                .collect(),
            // A record without bit 9 draws a strip part as a list.
            listed: g
                .parts
                .iter()
                .enumerate()
                .filter(|(i, p)| has_part_index(*i) && p.is_drawn())
                .filter_map(|(k, p)| Some((k as u8, lit_listed(&g.indices, p)?)))
                .collect(),
        });
    }
    // The programs each section's classification takes, read first (the
    // stage decoder borrows the map after).
    let mut programs: HashMap<(TagId, u16, u8), Result<(Vec<u8>, Vec<u16>), String>> = HashMap::new();
    for lit in materials.values().chain(overrides.iter().flat_map(|m| m.values())) {
        for vs in native_render::object_program_gpu::object_vertex_shaders(&lit.material) {
            for s in &sections {
                let key = (vs, s.geometry, s.influences);
                programs
                    .entry(key)
                    .or_insert_with(|| object_vertex_program(o, vs, s.geometry, s.influences));
            }
        }
    }
    engine_textures(o);
    let Some(formats) = o.formats.clone() else {
        o.overrides = Some(overrides);
        return LitBuild {
            refused: materials.keys().map(|&m| (m, "the game's stream formats do not read".to_string())).collect(),
            ..LitBuild::default()
        };
    };
    let mut vertex = |vs: TagId, geometry: u16, influences: u8| {
        programs.get(&(vs, geometry, influences)).cloned().unwrap_or_else(|| Err("its vertex program was not read".into()))
    };
    let engine = EngineStages {
        live_cubes: o.live_cubes,
        ..object_engine_stages(
            o.normalization.as_ref().is_some_and(Option::is_some),
            o.lightmap.clone().and_then(Result::ok),
            SortedHandlers::Drawn,
        )
    };
    let mut image = MapStageSource {
        map: &mut o.map,
        files: &mut o.raw.0,
        decoder: &mut o.decoder,
        images: &mut o.images,
        layered: &mut o.layered,
    };
    let mut build = lit_model(&sections, materials, &formats, &engine, &mut vertex, &mut image);
    // A taken material that lost an implementation: a record picking it
    // is a logged gap (`frame.rs`), so the reason is named here.
    for (material, implementation, why) in &build.implementation_refused {
        log_implementation_refusal(*material, *implementation, why);
    }
    // A later shader level of layer 3 that did not compile leaves its
    // items with no draw; the reason is named here.
    for (material, layer, why) in &build.layer_refused {
        if usize::from(*layer) == look::LIGHTMAP_LAYER {
            logging::warn!(target: "native_objects", "material {material} layer 3 {why} (items at that level draw nothing)");
        }
    }
    // A record can override any drawn part, including one whose own
    // material has no base pass.
    if (!overrides.is_empty() || o.hologram_material.is_some()) && sections.iter().any(|s| !s.parts.is_empty()) {
        let every_part = override_sections(&sections);
        if !overrides.is_empty() {
            let materials = overrides.iter().map(|m| &m[&OVERRIDE_MATERIAL]);
            let theirs = lit_overrides(&every_part, materials, &formats, &engine, &mut vertex, &mut image);
            for (&(layer, shader), why) in &theirs.layer_refused {
                log_override_refusal(shader, layer, why);
            }
            build.input.append(theirs);
        }
        if let Some(source) = &mut o.hologram_material {
            build.input.append(source.compile(&every_part, &formats, &engine).input);
        }
    }
    o.overrides = Some(overrides);
    build
}

/// Whether a model's layers draw under the sorted handlers, which copy
/// the view for them ([`object_engine_stages`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortedHandlers {
    /// A world object's: the camouflage handler's layer copies the view
    /// (`native_layers_glue`) and makes the scene copy the camouflage and
    /// hologram layers sample (engine texture 17).
    Drawn,
    /// The first person's: `0x0003fdf0` draws its layers under no sorted
    /// handler, so nothing copies the view for them.
    None,
}

/// The engine stages the host binds an object model's programs, for the
/// world's objects and the first person alike. The record writer's
/// lighting choice `0x0002d000` gives a model record implementation 2 or
/// 3 when its `+0xc` bits 18..28 are `0x7ff` (1 only for a BSP lightmap
/// instance, 0 only for the BSP), and in those the object templates'
/// layer 3 samples the texture accumulation target (engine texture 3) at
/// stage 0 (Lockout's `fp_arms`: `old_lightmap_tangentspace`,
/// `lightmap_dynamic`). The guest binds it for any list's record while
/// `0x0001dcc0` gives it (`world_layers::Texaccum::read`, read at each
/// call), and each pass binds the frame graph's `Game(1)`
/// ([`texaccum_level`]). Only the view and scene copies depend on
/// `sorted`.
pub fn object_engine_stages(
    normalization: bool,
    lightmap: Option<Image>,
    sorted: SortedHandlers,
) -> EngineStages {
    let copies = sorted == SortedHandlers::Drawn;
    EngineStages {
        texaccum: true,
        view: copies,
        scene_copy: copies,
        camera: copies,
        normalization,
        lightmap,
        weapon_screen: false,
        live_cubes: false,
    }
}

/// What an object's layer-3 draw samples where its pass reads the
/// lightmap (`native_render::object_program::OBJECT_LIGHTMAP`): the
/// globals' rasterizer bitmap at `+0x64`, decoded as stage 3 samples it,
/// when it is uniform (then the coordinates the draw adds do not matter).
pub fn object_lightmap(o: &mut Opened) -> Result<Image, String> {
    let lib = &o.lib;
    engine_lightmap(&mut o.map, lib, &mut o.raw.0, &mut o.decoder, &mut o.images, 3)
}

/// What a lightmap stage samples when the current page is -1 (an
/// object's record, `0x0004d2c4`; every decorator draw, `0x0004e277`):
/// the globals' rasterizer bitmap at `+0x64`
/// (`object_program::OBJECT_LIGHTMAP`), decoded as stage `stage` samples
/// it, taken only when uniform, since the coordinates the draw adds (an
/// object's: the BSP's stream `0x2e`) or leaves (a decorator's: none)
/// then do not matter.
pub fn engine_lightmap<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>, lib: &tags_material::ShaderLibrary, files: &mut assets::ResourceFiles,
    decoder: &mut StageDecoder, images: &mut StageImages, stage: usize,
) -> Result<Image, String> {
    let matg = map
        .tags()
        .iter()
        .find(|t| t.group.0 == *b"matg")
        .and_then(|t| t.location.as_ref().map(|l| l.address))
        .ok_or("no matg")?;
    let read = |a: u32, n: usize| lib.metadata().bytes(a, n).ok().map(<[u8]>::to_vec);
    let bitmap = rasterizer_textures::rasterizer_bitmap(&read, matg, native_render::object_program::OBJECT_LIGHTMAP)
        .ok_or("the globals' rasterizer data names no bitmap at +0x64")?;
    decoder.decode(map, files, images, bitmap, 0, stage, false)?;
    let image = images.get(&decoder.stage_key((bitmap, 0), stage)).cloned().ok_or("its image does not decode")?;
    if !uniform(&image) {
        return Err(format!(
            "the globals' rasterizer bitmap {bitmap:?} ({}x{}) is not uniform, so the coordinates the draw adds or leaves would matter",
            image.width, image.height
        ));
    }
    Ok(image)
}

/// Vertex shader `vs`'s program and input semantics for a section of
/// geometry classification `geometry` and influences `influences`, as
/// `0x0001cb20` picks its classification.
pub fn object_vertex_program(o: &mut Opened, vs: TagId, geometry: u16, influences: u8) -> Result<(Vec<u8>, Vec<u16>), String> {
    vertex_program(&o.map, &o.lib, vs, geometry, influences)
}

/// [`object_vertex_program`] over any opened map: the first person's
/// loader takes the same programs (`native_first_person_load`).
pub fn vertex_program(
    map: &NativeMap,
    lib: &tags_material::ShaderLibrary,
    vs: TagId,
    geometry: u16,
    influences: u8,
) -> Result<(Vec<u8>, Vec<u16>), String> {
    let address = map
        .tag(vs)
        .ok()
        .and_then(|t| t.location)
        .map(|l| l.address)
        .ok_or("the vertex shader tag has no address")?;
    let meta = lib.metadata();
    let count = look::classification_count(meta, address)
        .ok_or("the vertex shader's classifications do not read")?;
    let class = object_streams::classification(geometry, influences, count)
        .ok_or_else(|| format!("geometry classification {geometry}"))?;
    let code = look::vertex_program(meta, address, class)
        .ok_or_else(|| format!("classification {class} has no program"))?;
    let semantics = look::vertex_semantics(meta, address, class)
        .ok_or_else(|| format!("classification {class}'s inputs do not read"))?;
    Ok((code, semantics))
}
