//! What a host loads of a map's objects: all its definitions together
//! ([`HostObjects::load_with`]), or one after another, each read before
//! anything of it is uploaded, for a host whose bytes come late or whose
//! memory is small (docs/engine/native-render/objects/native-objects-host.md,
//! "One by one").
//!
//! ```text
//!  open ─> share ─> read ──────────> add ─────────> objects
//!                   the map alone    the device     what is loaded so far
//!                    ^── the next ────┘
//! ```

use native_render::light_gpu::LayeredImage;

use super::at_rest::variant_value;
use super::*;

/// One image of a bitmap as one stage samples it, of the mounted map that
/// has it when that is another.
type Picture = (Option<&'static str>, usize, TagId, u32);

/// An object definition read from the map: nothing of it is on the device.
pub struct HostRead {
    definition: TagId,
    resolved: Definition,
    /// Its render model, when the loader had not tried it yet.
    model: Option<ReadModel>,
}

impl HostRead {
    fn model(&self) -> Option<&LitModelInput> {
        Some(&self.model.as_ref()?.as_ref().ok()?.0.lit)
    }
}

/// The definitions a host has loaded, and the map it reads the next from.
pub struct HostLoader {
    o: Opened,
    loaded: Loaded,
    /// Per definition datum, its render model.
    index: HashMap<u32, TagId>,
    shadow: HashMap<u32, ShadowTags>,
    colours: HashMap<u32, [[f32; 3]; 4]>,
    at_rest: HashMap<u32, Arc<AtRest>>,
    swings: HashMap<u32, f64>,
    drawless: HashSet<u32>,
    gaps: Vec<String>,
    lights: LightRules,
    multiplayer: bool,
    /// The stage palettes used by decoders that are gone.
    used: StagePalettes,
    /// The images the models added brought with them.
    pictures: HashSet<Picture>,
}

impl HostLoader {
    /// The arguments are those of [`HostObjects::load`].
    pub fn open(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>, seams: Seams,
    ) -> Result<Self, String> {
        let mut o = opened(map, files, palettes, formats, false, seams).map_err(|e| e.to_string())?;
        let mut loaded = Loaded::default();
        loaded.casters.rest = Some(HashMap::new());
        let mut gaps = Vec::new();
        let lights = LightRules::read(&mut o).unwrap_or_else(|why| {
            gaps.push(why);
            LightRules::default()
        });
        let multiplayer = o.map.scenario().map(|s| s.id).is_some_and(|s| tag_word(&o, s, 0x10).is_ok_and(|w| w & 0xffff != 0));
        Ok(Self {
            o,
            loaded,
            index: HashMap::new(),
            shadow: HashMap::new(),
            colours: HashMap::new(),
            at_rest: HashMap::new(),
            swings: HashMap::new(),
            drawless: HashSet::new(),
            gaps,
            lights,
            multiplayer,
            used: StagePalettes::default(),
            pictures: HashSet::new(),
        })
    }

    /// Reads what every model of the map draws with besides its own
    /// materials, so that a later [`Self::read`] keeps nothing here that a
    /// caller may have to drop.
    pub fn share(&mut self) {
        read_shared(&mut self.o);
    }

    /// The tags of the map.
    pub fn tags(&self) -> &tags::object::Context {
        &self.o.ctx
    }

    fn group(&self, tag: TagId) -> Option<map::FourCC> {
        self.o.map.tag(tag).map(|t| t.group).ok()
    }

    /// Whether `tag` is an object, and not a model a host shows by itself.
    fn is_object(&self, tag: TagId) -> bool {
        self.group(tag).is_none_or(tags::object::is_object_group)
    }

    /// Reads `definition` and what it is drawn with. It uploads nothing. After
    /// [`Self::share`] it changes nothing here but the decoded images, which
    /// [`Self::release`] lets go: a caller whose bytes were not all there
    /// drops what it got and asks again.
    pub fn read(&mut self, definition: TagId) -> HostRead {
        let mut resolved = resolve_shown(&self.o, definition);
        let mut model = None;
        if let Ok(Some(found)) = &mut resolved {
            let mode = found.mode;
            match self.loaded.tried.get(&mode) {
                None => {
                    let read = load_model(&mut self.o, mode).map_err(|e| e.to_string());
                    if let Ok((_, _, geometry)) = &read {
                        found.cutouts = Some(caster_cutouts(&mut self.o, geometry));
                    }
                    model = Some(read);
                }
                // Another variant of a model that is here casts by its own.
                Some(Ok(())) if !self.loaded.casters.has(mode, &found.model.regions) => {
                    let o = &mut self.o;
                    found.geometry = RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)).ok();
                }
                Some(_) => {}
            }
        }
        HostRead { definition, resolved, model }
    }

    /// Lets go of the decoded images, and of what the decoder knows of them.
    pub fn release(&mut self) {
        let decoder = StageDecoder::new(self.o.decoder.palettes().clone());
        let decoder = std::mem::replace(&mut self.o.decoder, decoder);
        merge_used_palettes(&mut self.used, decoder.used().clone());
        self.o.release_decoded();
    }

    /// How many bytes `read` takes on `device`: its vertices and indices, and
    /// the images that no model added so far has brought.
    pub fn bytes(&self, read: &HostRead, device: &wgpu::Device) -> u64 {
        let Some(model) = read.model() else { return 0 };
        let blocks = device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let mut seen = HashSet::new();
        let pictures = pictures(model, blocks).into_iter();
        let new = pictures.filter(|(picture, _)| !self.pictures.contains(picture) && seen.insert(*picture));
        geometry_bytes(model) + new.map(|(_, bytes)| bytes).sum::<u64>()
    }

    /// Uploads `read`, with the names of its functions, its colours and its
    /// shadow. False when it has no model to draw. What does not load is a
    /// gap of [`Self::objects`] too.
    pub fn add(&mut self, mut read: HostRead, gpu: (&wgpu::Device, &wgpu::Queue)) -> Result<bool, String> {
        let brought: Vec<Picture> = read.model().map(|m| pictures(m, false)).unwrap_or_default().into_iter().map(|(p, _)| p).collect();
        let definition = read.definition;
        let object = self.is_object(definition);
        let stands = match &read.resolved {
            Ok(Some(found)) if object => {
                let variant = variant_value(found.model.variant.index(), found.model.variant_count);
                Stands::read(&self.o, definition, variant)
            }
            _ => Stands::ALONE,
        };
        match load_definition(&mut self.o, &mut self.loaded, gpu, definition, read.resolved, &mut |_| read.model.take()) {
            Ok(Some((mode, _))) => {
                self.pictures.extend(brought);
                if let Some(why) = self.loaded.casters.refused.remove(&definition.0) {
                    self.gaps.push(format!("object {:#010x}: {why}", definition.0));
                }
                self.index.insert(definition.0, mode);
                if object {
                    if let Some(c) = change_colours_of(&self.o, definition) {
                        self.colours.insert(definition.0, c);
                    }
                    match ShadowTags::read(&self.o, definition) {
                        Ok(tags) => {
                            self.shadow.insert(definition.0, tags);
                        }
                        Err(why) => self.gaps.push(format!("object {:#010x}: its shadow's tags ({why})", definition.0)),
                    }
                } else {
                    self.shadow.insert(definition.0, ShadowTags::ALONE);
                }
                self.name(definition, mode, stands);
                Ok(true)
            }
            Ok(None) => {
                self.drawless.insert(definition.0);
                Ok(false)
            }
            Err(why) => {
                let name = self.o.map.tag(definition).ok().and_then(|t| t.name.clone()).unwrap_or_else(|| format!("{:#010x}", definition.0));
                self.gaps.push(format!("object {name}: {why}"));
                Err(why)
            }
        }
    }

    /// Whether `tag` is a render model, which [`Self::add_bare`] loads.
    pub fn is_bare(&self, tag: TagId) -> bool {
        self.group(tag) == Some(MODE)
    }

    /// Loads render model `mode` by itself. Why it does not load is a gap of
    /// [`Self::objects`] too.
    pub fn add_bare(&mut self, mode: TagId, gpu: (&wgpu::Device, &wgpu::Queue)) -> Result<(), String> {
        let loaded = load_bare(&mut self.o, &mut self.loaded, gpu, mode);
        match &loaded {
            Ok(()) => {
                self.index.insert(mode.0, mode);
                self.shadow.insert(mode.0, ShadowTags::ALONE);
                self.name(mode, mode, Stands::ALONE);
            }
            Err(why) => self.gaps.push(format!("render model {:#010x}: {why}", mode.0)),
        }
        loaded
    }

    /// Notes the names the shaders of `definition` read, from the shaders its
    /// drawn parts name (every layer alike), with what each gives of an object
    /// that `stands`; and how long those that follow the clock take.
    fn name(&mut self, definition: TagId, mode: TagId, stands: Stands) {
        let mut read = Vec::new();
        let coverage = self.loaded.coverage.read().unwrap_or_else(|e| e.into_inner());
        if let Some(cover) = coverage.get(&mode) {
            let shaders = cover.part_shaders.values().flatten().map(|&(_, s)| s);
            let sorted = cover.view_sections.values().flat_map(|v| &v.sorted).map(|&(_, s, _)| s);
            let mut seen = HashSet::new();
            for shader in shaders.chain(sorted).filter(|s| seen.insert(*s)) {
                shader_function_names(&self.o, shader, &mut read);
                for period in shader_properties(&self.o, shader).iter().filter_map(clock_period) {
                    let longest = self.swings.entry(definition.0).or_insert(period);
                    *longest = longest.max(period);
                }
            }
        }
        drop(coverage);
        let at_rest = AtRest::of(&self.o, definition, self.is_object(definition), stands, read);
        self.at_rest.insert(definition.0, Arc::new(at_rest));
    }

    /// What is loaded so far, ready to draw. What is added later is not in it,
    /// but the models and their programs are shared: a caller takes the newest
    /// and drops the one before.
    pub fn objects(&self) -> HostObjects {
        let mut used = self.used.clone();
        merge_used_palettes(&mut used, self.o.decoder.used().clone());
        self.publish(used)
    }

    fn publish(&self, palettes: StagePalettes) -> HostObjects {
        let Loaded { coverage, lit, h1, h3, casters, .. } = &self.loaded;
        let of = |definition: &u32| Some(Arc::clone(casters.rest.as_ref()?.get(definition)?));
        let rest = self.index.iter().filter_map(|(d, &mode)| Some((*d, (mode, of(d)?)))).collect();
        let casters = Arc::new(casters.snapshot());
        let mut models = Models::default();
        models.seams = self.o.seams;
        models.lit = Arc::clone(lit);
        models.h1 = Arc::clone(h1);
        models.h3 = Arc::clone(h3);
        models.coverage = Arc::clone(coverage);
        models.index = self.index.iter().map(|(&d, &mode)| (d as u16, mode.0)).collect();
        models.palettes = palettes;
        models.sun_models = Some(Arc::clone(&casters) as _);
        HostObjects {
            models: Arc::new(models),
            rest,
            shadow: self.shadow.clone(),
            colours: self.colours.clone(),
            at_rest: self.at_rest.clone(),
            swings: self.swings.clone(),
            multiplayer: self.multiplayer,
            emblem: None,
            ranking: Mutex::default(),
            drawless: self.drawless.clone(),
            lights: self.lights.clone(),
            ground: None,
            gaps: self.gaps.clone(),
            geometry: HashMap::new(),
            own: HashMap::new(),
            casters,
        }
    }
}

impl HostObjects {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn load_with(
        map: NativeMap, files: assets::ResourceFiles, palettes: StagePalettes, formats: Option<StreamFormats>,
        definitions: &[TagId], device: &wgpu::Device, queue: &wgpu::Queue, seams: Seams, again: Option<Reopen<'_>>, keep: bool,
    ) -> Result<Self, String> {
        let mut loader = HostLoader::open(map, files, palettes, formats, seams)?;
        let mut seen = HashSet::new();
        let (bare, whole): (Vec<TagId>, Vec<TagId>) =
            definitions.iter().copied().filter(|d| seen.insert(*d)).partition(|&d| loader.group(d) == Some(MODE));
        let resolved: Vec<_> = whole.into_iter()
            .map(|definition| (definition, resolve_shown(&loader.o, definition))).collect();
        let mut modes = HashSet::new();
        let modes = resolved.iter().filter_map(|(_, found)| Some(found.as_ref().ok()?.as_ref()?.mode))
            .filter(|&mode| modes.insert(mode)).collect();
        let shared = again.and_then(|_| read_ahead::Shared::new(modes, device));
        let used = std::thread::scope(|threads| {
            let mut ahead = again.zip(shared.as_ref())
                .map(|(again, shared)| read_ahead::ReadAhead::start(threads, shared, again, &loader.o, (device, queue)));
            for (definition, mut resolved) in resolved {
                let mut model = None;
                if let Ok(Some(found)) = &mut resolved
                    && let Some((read, cutouts)) = ahead.as_mut().and_then(|ahead| ahead.take(found.mode))
                {
                    model = Some(read);
                    found.cutouts = cutouts;
                }
                // What does not load is named in the gaps.
                let _ = loader.add(HostRead { definition, resolved, model }, (device, queue));
            }
            for mode in bare {
                // Why not is among the gaps.
                let _ = loader.add_bare(mode, (device, queue));
            }
            let used = loader.o.decoder.used().clone();
            match ahead {
                Some(ahead) => ahead.finish(used),
                None => used,
            }
        });
        // Flush queued texture writes before the models draw.
        queue.submit([]);
        let mut objects = loader.publish(used);
        let o = &mut loader.o;
        for &mode in loader.index.values().filter(|_| keep) {
            if !objects.geometry.contains_key(&mode) {
                match RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)) {
                    Ok(read) => {
                        objects.geometry.insert(mode, read);
                    }
                    Err(why) => objects.gaps.push(format!("render model {:#010x}: its geometry again ({why})", mode.0)),
                }
            }
        }
        Ok(objects)
    }
}

/// The vertices and the indices of `model`.
fn geometry_bytes(model: &LitModelInput) -> u64 {
    let bytes = |b: &native_render::object_program_gpu::LitBufferInput| size_of_val(&b.vertices[..]) + size_of_val(&b.indices[..]);
    model.buffers.iter().map(bytes).sum::<usize>() as u64
}

/// Each image the programs of `model` sample, and its bytes: those of its
/// `blocks` where the device takes them.
fn pictures(model: &LitModelInput, blocks: bool) -> Vec<(Picture, u64)> {
    let levels = |levels: &[Vec<u8>]| levels.iter().map(Vec::len).sum::<usize>() as u64;
    let flat = |image: &Image| match &image.blocks {
        Some(own) if blocks => levels(&own.levels),
        _ => image.rgba.len() as u64 + levels(&image.mips),
    };
    let deep = |image: &LayeredImage| image.rgba.len() as u64 + levels(&image.mips);
    let mut out = Vec::new();
    for program in &model.programs {
        for (n, stage) in program.pass.program.stages.iter().enumerate() {
            let look::Stage::Bitmap { bitmap, image } = *stage else { continue };
            let picture = |image: u32| (program.source_map, n, bitmap, image);
            out.extend(program.images[n].iter().map(|i| (picture(image), flat(i))));
            out.extend(program.layered[n].iter().map(|i| (picture(image), deep(i))));
            out.extend((0..).zip(&program.frames[n]).map(|(k, i)| (picture(k), flat(i))));
            out.extend((0..).zip(&program.layered_frames[n]).map(|(k, i)| (picture(k), deep(i))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use native_render::object_program_gpu::LitBufferInput;

    use super::*;

    /// What a model takes on the device is told before it is uploaded.
    #[test]
    fn a_models_geometry_is_its_vertices_and_its_indices() {
        let buffer = |vertices, indices| LitBufferInput { vertices: vec![[0; 16]; vertices], indices: vec![0; indices], ..Default::default() };
        let model = LitModelInput { buffers: vec![buffer(3, 3), buffer(4, 6)], ..Default::default() };
        assert_eq!(geometry_bytes(&model), 7 * 16 + 9 * 4);
        assert!(pictures(&model, true).is_empty());
    }
}
