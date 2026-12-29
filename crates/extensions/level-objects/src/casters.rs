//! The objects' sun caster models and their alpha tests.

use native_render::sun_casters::{ReceiverKey, ReceiverMesh, SunWorld, WorldPart, WorldReceivers};
use native_render::sun_tiles::SunCaster;
use native_render::world::{Aabb, Owner, World, WorldDraw, WorldVertex};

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
    /// Why a definition's model was not built, for a host to say (with
    /// `rest` kept).
    pub refused: HashMap<u32, String>,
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
                let geo = geo.map_err(|e| e.to_string());
                if let Ok(g) = &geo
                    && !self.cutouts.contains_key(&mode)
                {
                    self.cutouts.insert(mode, Arc::new(caster_cutouts(o, g)));
                }
                let keep_rest = self.rest.is_some();
                let shared = geo.and_then(|g| {
                    // The game picks one of several permutations as it makes
                    // an object (a marine's head). A host has no such object,
                    // so it shows the first.
                    let first = keep_rest.then(|| {
                        let mut one = resolved.clone();
                        first_of_each(&mut one.regions);
                        one
                    });
                    let built = native_render::model_load::default_model(&g, first.as_ref().unwrap_or(resolved)).map_err(|e| e.to_string())?;
                    let rest = keep_rest.then(|| Arc::new(host::RestModel::of(&g, &built)));
                    Ok((Arc::new(built.model), rest))
                });
                let shared = match shared {
                    Ok(built) => Some(built),
                    Err(why) => {
                        if keep_rest {
                            self.refused.insert(definition.0, why);
                        }
                        None
                    }
                };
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

    /// Render model `mode` by itself, from its geometry `geo`, each region
    /// in its first permutation. Refused with nothing opaque in it.
    pub fn add_bare(&mut self, mode: TagId, geo: &RenderModelGeometry, o: &mut Opened) -> Result<(), String> {
        let built = native_render::model_load::variant_model(geo, &[]).map_err(|e| e.to_string())?;
        let cutouts = Arc::clone(self.cutouts.entry(mode).or_insert_with(|| Arc::new(caster_cutouts(o, geo))));
        self.cutouts_by_definition.insert(mode.0, cutouts);
        if let Some(rest) = &mut self.rest {
            rest.insert(mode.0, Arc::new(host::RestModel::of(geo, &built)));
        }
        self.by_definition.insert(mode.0, Arc::new(built.model));
        Ok(())
    }

    /// Whether `mode` was built with `regions`, or refused with them.
    pub fn has(&self, mode: TagId, regions: &[tags::object::RegionChoice]) -> bool {
        self.built.get(&mode).is_some_and(|seen| seen.iter().any(|(own, _)| own == regions))
    }

    /// The models built so far, while the load goes on adding to the set: a
    /// publication's.
    pub fn snapshot(&self) -> SunModels {
        SunModels::of(self.by_definition.clone(), self.cutouts_by_definition.clone())
    }
}

/// Leaves each region one permutation: the first that is drawn, else the
/// first.
fn first_of_each(regions: &mut [tags::object::RegionChoice]) {
    for region in regions {
        if region.permutations.len() < 2 {
            continue;
        }
        let first = region.permutations.iter().position(|p| !p.hidden).unwrap_or(0);
        region.permutations.swap(0, first);
        region.permutations.truncate(1);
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

impl SunModels {
    fn of(models: HashMap<u32, Arc<native_render::model::Model>>, cutouts: HashMap<u32, Arc<ModelCutouts>>) -> Self {
        static CASTERS: mem_watch::Counter = mem_watch::Counter::new("native.sun_caster_model_bytes");
        let bytes = sun_model_bytes(models.values());
        Self(models, CASTERS.track(bytes), cutouts)
    }

    pub(crate) fn of_definition(&self, definition: u32) -> Option<Arc<native_render::model::Model>> {
        self.0.get(&definition).cloned()
    }

    /// These models with `model` as `definition`'s
    /// ([`host::HostObjects::wear`]).
    pub fn dressed(&self, definition: u32, model: Arc<native_render::model::Model>) -> Self {
        let mut models = self.0.clone();
        models.insert(definition, model);
        Self::of(models, self.2.clone())
    }
}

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

/// The level the shadows of placed objects fall on where no game offers its
/// own (`native_render::sun_casters::set_world`): every opaque part of its
/// BSPs. A frame with no game says neither which clusters nor which
/// placements are in the view, so a shadow is tried on all it meets.
///
/// Two BSPs number their clusters alike, so a part's owner is named by its
/// own index and its BSP's above the low 16 bits.
pub struct ShadowGround(Vec<GroundBsp>);

/// One BSP's parts, and what they are of.
struct GroundBsp {
    parts: SunWorld,
    clusters: Vec<u16>,
    placements: Vec<u16>,
}

impl ShadowGround {
    /// The ground of `worlds`, a level's BSPs.
    pub fn of<'a>(worlds: impl IntoIterator<Item = &'a World>) -> Self {
        let bsp = |world: &World| {
            let (mut clusters, mut placements) = (Vec::new(), Vec::new());
            for draw in &world.draws {
                let (of, index) = match draw.owner {
                    Owner::Cluster(index) => (&mut clusters, index),
                    Owner::Instance(index) => (&mut placements, index),
                };
                of.extend(u16::try_from(index));
            }
            for of in [&mut clusters, &mut placements] {
                of.sort_unstable();
                of.dedup();
            }
            GroundBsp { parts: SunWorld::new(world), clusters, placements }
        };
        Self(worlds.into_iter().map(bsp).collect())
    }

    /// A level floor at height `z`, `reach` each way from the origin: what
    /// an object shown on its own stands on.
    pub fn flat(z: f32, reach: f32) -> Self {
        let corners = [[-reach, -reach, z], [reach, -reach, z], [reach, reach, z], [-reach, reach, z]];
        let vertices = corners.map(|position| WorldVertex { position, normal: [0.0, 0.0, 1.0], ..Default::default() });
        let draw = WorldDraw {
            owner: Owner::Cluster(0),
            part: 0,
            material: 0,
            lightmap: None,
            first_index: 0,
            index_count: 6,
            bounds: Aabb { min: corners[0], max: corners[2] },
            batch: 0,
            inputs: 1,
        };
        let floor = World { vertices: vertices.to_vec(), indices: vec![0, 1, 2, 0, 2, 3], draws: vec![draw], ..World::default() };
        Self::of([&floor])
    }

    /// The parts `of` each BSP, each named with its BSP.
    fn named(&self, of: impl Fn(&GroundBsp) -> Vec<ReceiverMesh>) -> Vec<ReceiverMesh> {
        let mut all = Vec::new();
        for (above, bsp) in (0u32..).step_by(1 << 16).zip(&self.0) {
            all.extend(of(bsp).into_iter().map(|mut mesh| {
                if let ReceiverKey::World(owner, _) = &mut mesh.key {
                    *owner = match *owner {
                        Owner::Cluster(index) => Owner::Cluster(index + above),
                        Owner::Instance(index) => Owner::Instance(index + above),
                    };
                }
                mesh
            }));
        }
        all
    }
}

impl WorldReceivers for ShadowGround {
    fn shadow_parts(&self, _: &[u16], _: &[u16], caster: &SunCaster) -> Vec<ReceiverMesh> {
        self.named(|bsp| bsp.parts.shadow_parts(&bsp.clusters, &bsp.placements, caster))
    }

    fn cone_parts(&self, _: &[u16], cone: &native_render::cone_shadows::Cone) -> Vec<ReceiverMesh> {
        self.named(|bsp| bsp.parts.cone_parts(&bsp.clusters, cone))
    }

    fn part(&self, owner: Owner, part: u32) -> Option<WorldPart> {
        let split = |index: u32| (self.0.get((index >> 16) as usize), index & 0xffff);
        match owner {
            Owner::Cluster(index) => {
                let (bsp, own) = split(index);
                bsp?.parts.part(Owner::Cluster(own), part)
            }
            Owner::Instance(index) => {
                let (bsp, own) = split(index);
                bsp?.parts.part(Owner::Instance(own), part)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game picks a marine's head as it makes him. A page that shows him
    /// has no such moment, and must not show nobody.
    #[test]
    fn a_region_with_several_permutations_shows_the_first_that_is_drawn() {
        use tags::object::{PermutationChoice, RegionChoice};
        let pick = |name: Option<&str>| PermutationChoice {
            name: name.map(str::to_owned),
            probability: 0.5,
            hidden: name.is_none(),
            model_permutation: None,
        };
        let region = |name: &str, permutations| RegionChoice { region: Some(name.to_owned()), model_region: 0, permutations };
        let mut regions = [
            region("head", vec![pick(Some("bald")), pick(Some("cap"))]),
            region("pack", vec![pick(None), pick(Some("radio"))]),
            region("goggles", vec![pick(None)]),
            region("body", Vec::new()),
        ];
        first_of_each(&mut regions);
        let left: Vec<Vec<Option<&str>>> =
            regions.iter().map(|r| r.permutations.iter().map(|p| p.name.as_deref()).collect()).collect();
        assert_eq!(left, [vec![Some("bald")], vec![Some("radio")], vec![None], vec![]]);
    }

    /// A BSP of one triangle on the ground, its cluster 3's part 0.
    fn bsp() -> World {
        let corners = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let vertices = corners.map(|position| WorldVertex { position, normal: [0.0, 0.0, 1.0], ..Default::default() });
        let draw = WorldDraw {
            owner: Owner::Cluster(3),
            part: 0,
            material: 0,
            lightmap: None,
            first_index: 0,
            index_count: 3,
            bounds: Aabb { min: [0.0; 3], max: [1.0, 1.0, 0.0] },
            batch: 0,
            inputs: 1,
        };
        World { vertices: vertices.to_vec(), indices: vec![0, 1, 2], draws: vec![draw], ..World::default() }
    }

    /// With no view to say what is in it, an object's shadow falls on every
    /// BSP below it, and each part is told from the other BSP's of the same
    /// number.
    #[test]
    fn a_shadow_falls_on_the_ground_of_every_bsp() {
        let ground = ShadowGround::of([&bsp(), &bsp()]);
        let caster = |x: f32| SunCaster {
            id: 1,
            centre: [x, 0.5, 2.0],
            radius: 1.0,
            screen_diameter: 100.0,
            towards_light: [0.0, 0.0, 1.0],
            strength: 0.5,
            rows: 0,
        };
        let below = ground.shadow_parts(&[], &[], &caster(0.5));
        let keys: Vec<_> = below.iter().map(|part| part.key).collect();
        let second = Owner::Cluster(3 + (1 << 16));
        assert_eq!(keys, [ReceiverKey::World(Owner::Cluster(3), 0), ReceiverKey::World(second, 0)]);
        let held = ground.part(second, 0).unwrap();
        assert!(Arc::ptr_eq(&held.mesh, &below[1].mesh));
        assert!(!Arc::ptr_eq(&held.mesh, &below[0].mesh));
        assert!(ground.part(Owner::Cluster(3 + (2 << 16)), 0).is_none());
        assert!(ground.shadow_parts(&[], &[], &caster(50.0)).is_empty());
    }

    /// An object shown on its own has a floor under it as far as the floor
    /// reaches, at the height it was put.
    #[test]
    fn a_flat_floor_takes_the_shadow_of_what_stands_on_it() {
        let ground = ShadowGround::flat(-0.5, 10.0);
        let caster = |x: f32| SunCaster {
            id: 1,
            centre: [x, 0.0, 0.0],
            radius: 1.0,
            screen_diameter: 100.0,
            towards_light: [0.3, 0.0, 0.95],
            strength: 0.5,
            rows: 0,
        };
        let below = ground.shadow_parts(&[], &[], &caster(0.0));
        assert_eq!(below.len(), 1);
        assert_eq!(below[0].centre, [0.0, 0.0, -0.5]);
        assert!(ground.shadow_parts(&[], &[], &caster(50.0)).is_empty());
    }
}
