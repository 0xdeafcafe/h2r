//! The objects' sun caster models and their alpha tests.

use super::*;

/// Each definition's model for Vibey's sun tiles
/// (docs/engine/native-render/lighting/vibey-lighting.md, "Sun shadows from objects"): its render
/// model with its default variant (`model_load::default_model`), the CPU
/// mesh the sun's casters are skinned from. Definitions of one render
/// model that choose the same regions share one model. A definition whose
/// model is refused has none, and its objects cast no object shadow: the
/// frame graph's shadow stage and the Dynamic cascades leave them out
/// (`native_render::sun_casters::models_for`).
#[derive(Default)]
pub struct CasterSet {
    pub by_definition: HashMap<u32, Arc<native_render::model::Model>>,
    /// Per render model, each variant's regions seen, its model and its
    /// rest pose (with `rest` kept).
    pub built: HashMap<TagId, Vec<(Vec<tags::object::RegionChoice>, Option<(Arc<native_render::model::Model>, Option<Arc<host::RestModel>>)>)>>,
    /// Each definition's sections and rest pose, for a host with no game
    /// that places the definitions itself ([`host::HostObjects`]); `None`
    /// for the game's load, which reads its objects' records.
    pub rest: Option<HashMap<u32, Arc<host::RestModel>>>,
    /// Per render model, its materials' alpha tests ([`caster_cutouts`]).
    pub cutouts: HashMap<TagId, Arc<ModelCutouts>>,
    /// Each definition's model's alpha tests.
    pub cutouts_by_definition: HashMap<u32, Arc<ModelCutouts>>,
}

impl CasterSet {
    /// `definition`'s model, from `geo` when the caller has just read
    /// `mode`'s geometry, else read again for a variant not seen yet.
    pub fn add(
        &mut self, definition: TagId, mode: TagId, resolved: &tags::object::ResolvedModel,
        geo: Option<RenderModelGeometry>, o: &mut Opened,
    ) {
        let seen = self.built.entry(mode).or_default();
        let shared = match seen.iter().find(|(regions, _)| *regions == resolved.regions) {
            Some((_, shared)) => shared.clone(),
            None => {
                let geo = match geo {
                    Some(g) => Ok(g),
                    None => RenderModelGeometry::read_in(&mut o.map, mode, &mut o.raw, Some(&o.ctx.meta)),
                };
                if let Ok(g) = &geo
                    && !self.cutouts.contains_key(&mode)
                {
                    self.cutouts.insert(mode, Arc::new(caster_cutouts(o, g)));
                }
                let keep_rest = self.rest.is_some();
                let shared = geo.ok().and_then(|g| {
                    let built = native_render::model_load::default_model(&g, resolved).ok()?;
                    let rest = keep_rest.then(|| Arc::new(host::RestModel::of(&g, &built)));
                    Some((Arc::new(built.model), rest))
                });
                seen.push((resolved.regions.clone(), shared.clone()));
                shared
            }
        };
        if let Some((m, rest)) = shared {
            self.by_definition.insert(definition.0, m);
            if let Some(cutouts) = self.cutouts.get(&mode) {
                self.cutouts_by_definition.insert(definition.0, Arc::clone(cutouts));
            }
            if let (Some(kept), Some(rest)) = (self.rest.as_mut(), rest) {
                kept.insert(definition.0, rest);
            }
        }
    }

    pub fn finish(self) -> SunModels {
        static CASTERS: mem_watch::Counter = mem_watch::Counter::new("native.sun_caster_model_bytes");
        let bytes = sun_model_bytes(self.by_definition.values());
        SunModels(self.by_definition, CASTERS.track(bytes), self.cutouts_by_definition)
    }

    /// The models built so far, as [`Self::finish`] makes them, while the
    /// load goes on adding to the set: a publication's.
    pub fn snapshot(&self) -> SunModels {
        static CASTERS: mem_watch::Counter = mem_watch::Counter::new("native.sun_caster_model_bytes");
        let bytes = sun_model_bytes(self.by_definition.values());
        SunModels(self.by_definition.clone(), CASTERS.track(bytes), self.cutouts_by_definition.clone())
    }
}

/// A render model's materials' caster alpha tests: those read at its load
/// (Halo 2's, by material), and the stored Halo 3 shaders' that wait for
/// the level's texture pack, which the world installs when its BSP loads,
/// after the models may have (`h3_render::objects::Level`).
pub struct ModelCutouts {
    /// By material; `None` casts solid. A Halo 3 material's slot is `None`
    /// until `resolved` reads it.
    pub solid: Vec<Option<Arc<Cutout>>>,
    /// The stored Halo 3 shaders by material index.
    pub h3: Vec<(usize, H3Look)>,
    /// `solid` with the Halo 3 materials' alpha tests filled in from the
    /// pack of the first level installed when a caster pass asks.
    pub resolved: std::sync::OnceLock<Vec<Option<Arc<Cutout>>>>,
}

impl ModelCutouts {
    /// The cutouts by material: the Halo 3 materials' once the level's pack
    /// is installed; before it they cast solid.
    pub fn cutouts(&self) -> &[Option<Arc<Cutout>>] {
        if self.h3.is_empty() {
            return &self.solid;
        }
        if let Some(done) = self.resolved.get() {
            return done;
        }
        let Some(pack) = h3_render::objects::level().and_then(|l| l.pack.clone()) else { return &self.solid };
        self.resolved.get_or_init(|| {
            let mut out = self.solid.clone();
            for (index, look) in &self.h3 {
                match h3_render::objects::alpha_cutout(&look.shader, &pack) {
                    Ok(cutout) => out[*index] = cutout.map(Arc::new),
                    Err(why) => logging::gap!(
                        (),
                        "object shadows: halo 3 material {index}'s caster alpha test: {why}; it casts a solid shadow"
                    ),
                }
            }
            out
        })
    }
}

/// Each model-local material's alpha test in the object shadows' caster
/// pass (docs/engine/native-render/lighting/native-shadows.md, "Cutout
/// casters"): `None` where the material casts solid. A material whose test
/// cannot be read is reported once and casts solid. A stored Halo 3
/// shader's test is its `alpha_test` option's map ([`ModelCutouts`]); a
/// Halo 1 shader's is not read yet.
pub fn caster_cutouts(o: &mut Opened, geo: &RenderModelGeometry) -> ModelCutouts {
    let mut other = 0usize;
    let mut h3 = Vec::new();
    let solid: Vec<_> = geo
        .materials
        .iter()
        .enumerate()
        .map(|(index, m)| {
            if let Some(look) = H3Look::read(&o.lib, m.shader.id) {
                match look {
                    Ok(look) => h3.push((index, look)),
                    Err(why) => logging::gap!((), "object shadows: {why}; it casts a solid shadow"),
                }
                return None;
            }
            if native_render::cutouts::other_game_shader(&o.lib, m.shader.id) {
                other += 1;
                return None;
            }
            match caster_cutout(o, m.shader.id) {
                Ok(cutout) => cutout.map(Arc::new),
                Err(why) => {
                    logging::gap!(
                        (),
                        "object shadows: material {:#010x}'s caster alpha test: {why}; it casts a solid shadow",
                        m.shader.id.0
                    );
                    None
                }
            }
        })
        .collect();
    if other > 0 {
        // Expected, not a fault: one line for every model, whatever the count.
        logging::gap!(
            (),
            "object shadows: materials of Halo 1 shaders cast solid (their alpha test is not read yet)"
        );
    }
    ModelCutouts { solid, h3, resolved: std::sync::OnceLock::new() }
}

/// The alpha test of `shader`'s object caster pass
/// (`native_render::cutouts::pass_cutout` with the model implementation).
pub fn caster_cutout(o: &mut Opened, shader: TagId) -> Result<Option<Cutout>, String> {
    native_render::cutouts::pass_cutout(&mut o.map, &mut o.raw.0, &mut o.lib, &mut o.decoder, &mut o.images, shader, true)
}

/// The CPU bytes of the distinct models in `models` (definitions of one
/// render model share an `Arc`): the vertex and index arrays that dominate.
pub fn sun_model_bytes<'a>(models: impl Iterator<Item = &'a Arc<native_render::model::Model>>) -> u64 {
    let mut seen = HashSet::new();
    models
        .filter(|m| seen.insert(Arc::as_ptr(m)))
        .map(|m| {
            (m.vertices.capacity() * size_of::<native_render::model::ModelVertex>()
                + m.indices.capacity() * size_of::<u32>()) as u64
        })
        .sum()
}

/// The models [`CasterSet`] built, by object definition datum, and their
/// bytes on the `native.sun_caster_model_bytes` probe.
pub struct SunModels(
    HashMap<u32, Arc<native_render::model::Model>>,
    #[allow(dead_code)] mem_watch::Gauge,
    HashMap<u32, Arc<ModelCutouts>>,
);

impl native_render::sun_casters::CasterModels for SunModels {
    fn model(&self, definition: u32) -> Option<&native_render::model::Model> {
        self.0.get(&definition).map(|m| &**m)
    }

    fn cutouts(&self, definition: u32) -> &[Option<Arc<Cutout>>] {
        self.2.get(&definition).map_or(&[], |c| c.cutouts())
    }

    fn tile_direct_share(&self, centre: [f32; 3], radius: f32) -> f32 {
        h3_render::object_light::tile_direct_share(centre, radius).unwrap_or(1.0)
    }
}
