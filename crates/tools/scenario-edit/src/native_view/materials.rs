//! A BSP drawn by its materials' own programs, a few materials at a time,
//! for a host whose memory does not hold them all at once
//! (docs/apps/studio-web/viewport-desk.md, "The level's materials").
//!
//! ```text
//!  Shape::whole ─> needs ─> decode ─> dressed(some of them) ─> NativeLoad, what it draws
//!                             ^── the next ones ──┘                 │
//!  Shape::undressed(what is drawn so far): the rest, a sketch <─────┘
//! ```
//!
//! Each such load has the vertices of its own parts alone, so the loads of a
//! BSP together take what the BSP does. Their layer 3 is
//! [`NativeLayers`]' own: the game's world (`level_world::GameWorld::read`)
//! reads every material in one call and traces the light volume with them.

use native_render::stage_images::SharedDecodes;
use native_render::world::is_water_template;

use super::sketch::{GREY, Shape, decode_stage};
use super::*;

/// Layer 3's passes at the first shader level.
const FIRST_LOD: usize = 0;

/// Which parts of a BSP: each by its section and its number there.
pub type Parts = HashSet<(Owner, u32)>;

/// What a material of a BSP is drawn with.
pub struct Need {
    pub material: u16,
    /// Something behind it may show: it is blended, water, or has holes.
    pub see_through: bool,
    /// How many indices are drawn with it.
    pub drawn: usize,
    pub bitmaps: Vec<TagId>,
}

impl Shape {
    /// The BSP of `sketch` again, with all that programs read of its vertices
    /// and the pages `sketch` has.
    pub fn whole<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, sketch: &Self) -> Result<Self, String> {
        let mut shape = Self::geometry(map, files, sketch.index)?;
        shape.pages = sketch.pages.clone();
        Ok(shape)
    }

    /// What each of its materials needs: those that can be seen through first,
    /// then those most of it is drawn with.
    pub fn needs<R: Read + Seek>(&self, map: &mut Map<R>) -> Vec<Need> {
        let world = &self.loaded.world;
        let mut of: BTreeMap<u16, (bool, usize)> = BTreeMap::new();
        for d in &world.draws {
            of.entry(d.material).or_default().1 += d.index_count as usize;
        }
        for d in &world.transparents {
            let of = of.entry(d.material).or_default();
            *of = (true, of.1 + d.index_count as usize);
        }
        let need = |(material, (blended, drawn)): (u16, (bool, usize))| {
            let shader = *self.loaded.shaders.get(usize::from(material))?;
            let (template, bitmaps) = load::shader_bitmaps(map, shader).unwrap_or_default();
            let see_through = blended || is_water_template(&template) || template.contains("alpha_test");
            Some(Need { material, see_through, drawn, bitmaps })
        };
        let mut needs: Vec<Need> = of.into_iter().filter_map(need).collect();
        needs.sort_by_key(|n| (!n.see_through, std::cmp::Reverse(n.drawn), n.material));
        needs
    }

    /// The parts drawn with `materials`, as the game draws them in their baked
    /// light, and which parts those are. `stages` has what is decoded of their
    /// bitmaps; `images` are the base maps, for the plain looks. A part whose
    /// program is refused is not among them.
    pub fn dressed<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        materials: &HashSet<u16>,
        palette: Option<&ScenePalette>,
        stages: Arc<SharedDecodes>,
        images: &HashMap<TagId, Image>,
    ) -> (NativeLoad, Parts) {
        let world = taken(&self.loaded.world, &|_, material| materials.contains(&material), true);
        let mut decoder = ScenePalette::decoder(palette);
        decoder.share(stages);
        let mut layers = NativeLayers::read_for_scene(
            map,
            files,
            &self.loaded.shaders,
            &world,
            &self.game_pages(),
            self.loaded.lightmap_bitmap.is_none(),
            &self.loaded.per_vertex_placements,
            0.0,
            decoder,
            true,
        );
        let left = layers.leave_undrawn(&world, &self.loaded.shaders);
        let parts = world.draws.iter().map(|d| (d.owner, d.part)).chain(world.transparents.iter().map(|d| (d.owner, d.part)));
        let parts = parts.filter(|part| !left.contains(part)).collect();
        let world = keep_draws(world, &|d| !left.contains(&(d.owner, d.part)));
        let load = NativeLoad {
            layers: Some(Arc::new(layers)),
            some: true,
            names: Arc::clone(&self.names),
            ..NativeLoad::new(self.loaded.bsp, world, self.grey_base(images), self.pages.clone())
        };
        (load, parts)
    }

    /// [`Self::plain_sketch`] of the parts that are not in `dressed`.
    pub fn undressed(&self, images: &HashMap<TagId, Image>, dressed: &Parts) -> NativeLoad {
        let world = taken(&self.loaded.world, &|part, _| !dressed.contains(&part), false);
        NativeLoad {
            sketch: true,
            names: Arc::clone(&self.names),
            ..NativeLoad::new(self.loaded.bsp, world, self.grey_base(images), self.pages.clone())
        }
    }

    /// The base map of each material, grey for one that is not in `images`.
    pub(super) fn grey_base(&self, images: &HashMap<TagId, Image>) -> HashMap<u16, Image> {
        let grey = Image::solid(GREY);
        let of = |m: &u16| self.base.get(m).and_then(|bitmap| images.get(bitmap)).unwrap_or(&grey).clone();
        self.loaded.world.materials().iter().map(|m| (*m, of(m))).collect()
    }
}

/// `bitmaps` decoded as materials' stages sample them, for
/// [`Shape::dressed`].
pub fn decode<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bitmaps: &[TagId],
    palette: Option<&ScenePalette>,
) -> Arc<SharedDecodes> {
    let shared = Arc::new(SharedDecodes::default());
    for &bitmap in bitmaps {
        decode_stage(&shared, map, files, bitmap, palette);
    }
    shared
}

/// The screen fog's ramp ([`NativeLoad::fog_ramp`]) with no material read.
pub fn fog_ramp<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, palette: Option<&ScenePalette>) -> Result<Image, String> {
    let library = tags_material::ShaderLibrary::read(map).map_err(|_| "ramp_unread")?;
    let datum = |offset| library.rasterizer_datum(offset);
    let (bitmap, default) = (datum(tags_material::RASTERIZER_BITMAP_14), datum(tags_material::RASTERIZER_DEFAULT));
    let mut images = StageImages::new();
    let ramp = layers_load::fog_ramp(map, files, &mut images, &mut ScenePalette::decoder(palette), bitmap, default)?;
    images.remove(&(ramp, 0)).ok_or_else(|| "ramp_image: not decoded".to_owned())
}

/// The parts of `world` that `keep` takes by themselves and their material,
/// with only the vertices and the indices they are drawn from; those of
/// `World::program_vertices` too with `programs`.
fn taken(world: &World, keep: &dyn Fn((Owner, u32), u16) -> bool, programs: bool) -> World {
    let programs = programs && world.program_vertices.len() == world.vertices.len();
    let mut out = World { bounds: world.bounds, stats: world.stats, ..Default::default() };
    // Where each kept vertex went, by where it was.
    let mut went = vec![u32::MAX; world.vertices.len()];
    let mut take = |first: &mut u32, count: u32| {
        let from = *first as usize;
        let Some(indices) = world.indices.get(from..from + count as usize) else { return false };
        if indices.iter().any(|&i| i as usize >= went.len()) {
            return false;
        }
        *first = out.indices.len() as u32;
        out.indices.extend(indices);
        indices.iter().for_each(|&i| went[i as usize] = 0);
        true
    };
    let draws = world.draws.iter().copied().filter_map(|mut d| {
        (keep((d.owner, d.part), d.material) && take(&mut d.first_index, d.index_count)).then_some(d)
    });
    let draws: Vec<WorldDraw> = draws.collect();
    let transparents = world.transparents.iter().copied().filter_map(|mut d| {
        (keep((d.owner, d.part), d.material) && take(&mut d.first_index, d.index_count)).then_some(d)
    });
    let transparents: Vec<_> = transparents.collect();
    // As much as it takes and no more: a page that grows them a step at a time
    // holds the old ones and the new ones at once.
    let kept = went.iter().filter(|to| **to != u32::MAX).count();
    out.vertices.reserve_exact(kept);
    if programs {
        out.program_vertices.reserve_exact(kept);
    }
    // In the order they were in, so a section's stay together.
    for (i, to) in went.iter_mut().enumerate().filter(|(_, to)| **to != u32::MAX) {
        *to = out.vertices.len() as u32;
        out.vertices.push(world.vertices[i]);
        if programs {
            out.program_vertices.push(world.program_vertices[i]);
        }
    }
    out.indices.iter_mut().for_each(|i| *i = went[*i as usize]);
    for run in &world.sections {
        let from = run.first_vertex as usize;
        let Some(of) = went.get(from..from + run.vertex_count as usize) else { continue };
        let mut kept = of.iter().filter(|to| **to != u32::MAX);
        let Some(&first) = kept.next() else { continue };
        let mut run = *run;
        (run.first_vertex, run.vertex_count) = (first, 1 + kept.count() as u32);
        out.sections.push(run);
    }
    let owners: HashSet<Owner> = out.sections.iter().map(|s| s.owner).collect();
    let placed = world.placements.iter().filter(|(i, _)| owners.contains(&Owner::Instance(*i)));
    out.placements = placed.cloned().collect();
    (out.draws, out.transparents) = (draws, transparents);
    keep_draws(out, &|_| true)
}

impl NativeLayers {
    /// Leaves out of every layer the parts that have a pass of layer 3 which
    /// does not draw, so that a host draws all of them another way. Which they
    /// are: those of a material that did not resolve too.
    fn leave_undrawn(&mut self, world: &World, shaders: &[TagId]) -> Parts {
        let third = self.plans.get(&LAYER_3);
        let drawn: Parts = third.into_iter().flat_map(|plan| plan.parts.iter().map(|(part, _)| *part)).collect();
        // A material with no such pass draws nothing there in the game either.
        let has_none = |material: u16| {
            let shader = shaders.get(usize::from(material)).and_then(|s| self.view.materials.get(&s.0));
            shader.is_some_and(|m| {
                !m.layers.iter().any(|l| l.lod == FIRST_LOD && l.layer == usize::from(LAYER_3) && !l.passes.is_empty())
            })
        };
        let opaque = world.draws.iter().map(|d| ((d.owner, d.part), d.material));
        let left: Parts = opaque.filter(|(part, material)| !drawn.contains(part) && !has_none(*material)).map(|(part, _)| part).collect();
        for plan in self.plans.values_mut() {
            plan.parts.retain(|(part, _)| !left.contains(part));
            let kept: HashSet<u16> = plan.parts.iter().map(|&(_, (_, _, _, material))| material).collect();
            plan.drawn.retain(|material| kept.contains(material));
            plan.constants.retain(|material, _| kept.contains(material));
        }
        left
    }
}

impl NativeLoad {
    /// The bytes the images of its layers take on a device, by their `blocks`
    /// where it takes those: what of them each layer's drawn passes sample.
    pub fn image_bytes(&self, blocks: bool) -> u64 {
        let Some(layers) = &self.layers else { return 0 };
        let levels = |levels: &[Vec<u8>]| levels.iter().map(Vec::len).sum::<usize>() as u64;
        let flat = layers.images.values().map(|image| match &image.blocks {
            Some(own) if blocks => levels(&own.levels),
            _ => image.rgba.len() as u64 + levels(&image.mips),
        });
        let deep = layers.view.layered.values().map(|image| image.rgba.len() as u64 + levels(&image.mips));
        flat.chain(deep).sum()
    }

    /// Why materials of it have a pass that does not draw, by cause, with how
    /// many.
    pub fn refusals(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for (layer, plan) in self.layers.iter().flat_map(|l| &l.plans) {
            for (why, n) in plan.refused.iter().chain(&plan.parts_refused) {
                *out.entry(format!("layer {layer}: {why}")).or_default() += n;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use native_render::world::{Placement, WorldBuilder};
    use native_render::world::{PartInput, SectionInput};

    use super::*;

    /// A square of two triangles, one of each material.
    fn section(materials: [u16; 2]) -> SectionInput {
        let part = |material, triangle| PartInput { material, transparent: false, triangles: vec![triangle] };
        SectionInput {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: vec![[0.0; 2]; 4],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            parts: vec![part(materials[0], [0, 1, 2]), part(materials[1], [0, 2, 3])],
            ..Default::default()
        }
    }

    /// The parts of one material keep their own vertices, their section and
    /// where they are, and the two halves are all of it.
    #[test]
    fn a_world_is_taken_apart_by_material() {
        let mut builder = WorldBuilder::default();
        for owner in [Owner::Cluster(0), Owner::Cluster(1)] {
            builder.add_section(owner, &section([0, 1]), &Placement::IDENTITY, None);
        }
        let world = builder.finish();
        let corners = |world: &World, owner| -> Vec<[f32; 3]> {
            let d = world.draws.iter().find(|d| d.owner == owner).unwrap();
            let range = d.first_index as usize..(d.first_index + d.index_count) as usize;
            world.indices[range].iter().map(|&i| world.vertices[i as usize].position).collect()
        };
        let one = taken(&world, &|_, material| material == 1, true);
        assert_eq!((one.draws.len(), one.vertices.len(), one.indices.len()), (2, 6, 6));
        assert_eq!(one.program_vertices.len(), 6);
        assert_eq!(one.sections.iter().map(|s| (s.first_vertex, s.vertex_count)).collect::<Vec<_>>(), [(0, 3), (3, 3)]);
        assert_eq!(corners(&one, Owner::Cluster(1)), [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]);
        let parts: Parts = one.draws.iter().map(|d| (d.owner, d.part)).collect();
        let rest = taken(&world, &|part, _| !parts.contains(&part), false);
        assert!(rest.program_vertices.is_empty());
        assert_eq!(rest.draws.iter().map(|d| d.material).collect::<Vec<_>>(), [0, 0]);
    }
}
