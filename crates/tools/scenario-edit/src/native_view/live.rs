//! The game's world of a BSP compiled a few materials at a time, for a host
//! whose memory and frames do not hold all of it in one call
//! (docs/apps/studio-web/viewport-desk.md, "The level's live light").
//!
//! ```text
//!  Shape::whole ─> Live::new ─> programs(some materials) ─> take ─> ... ─> light ─> finish
//! ```
//!
//! It makes what `level_world::GameWorld::read` makes, of the same public
//! pieces and in its order, without the probe volume: that is traced on a
//! thread, and a page has none. Levels light their rooms with it, so an indoor
//! surface in shade is darker than in the game.
//!
//! The steps change nothing until [`Live::take`]: a page runs a step again when
//! bytes of the disc were still missing.

use native_render::level_world::{GameWorld, Layer3Compiler, clusters, sky_sun, vertex_lit_materials};
use native_render::layers_load::Layer3Materials;
use native_render::look::LIGHTMAP_LAYER;
use native_render::program::{self, MaterialProgram};
use native_render::stage_images::{LayeredImages, SharedDecodes};

use super::materials::Parts;
use super::sketch::Shape;
use super::*;

/// The game's world of a BSP, on its way.
pub struct Live {
    index: usize,
    bsp: TagId,
    names: Arc<[String]>,
    /// All of the BSP, grouped by the program that draws each part.
    world: World,
    layer3: Layer3Materials,
    /// How many materials it had before the grouping.
    materials: usize,
    placed: HashSet<u16>,
    pages: HashMap<LightmapKey, Image>,
    made: Programs,
}

/// What some of its materials are drawn with.
#[derive(Default)]
pub struct Programs {
    programs: HashMap<u16, MaterialProgram>,
    images: StageImages,
    layered: LayeredImages,
    refused: BTreeMap<String, usize>,
}

/// What the light needs beside the programs.
pub struct Lights {
    cutouts: [HashMap<u16, Arc<native_render::sun_casters::Cutout>>; 2],
    sky_sun: Option<native_render::nobake::AuthoredSun>,
    clusters: Result<native_render::cluster_light::ClusterInputs, String>,
    names: HashMap<u16, String>,
}

/// The bytes `image` takes in memory: its pixels, its levels and its blocks.
fn held(image: &Image) -> usize {
    let levels = |levels: &[Vec<u8>]| levels.iter().map(Vec::len).sum::<usize>();
    image.rgba.len() + levels(&image.mips) + image.blocks.as_ref().map_or(0, |blocks| levels(&blocks.levels))
}

/// `image` as the blocks it came in, without its pixels: what a device that
/// samples blocks is given. One with no blocks stays as it is.
fn as_blocks(image: Image) -> Image {
    let Some(blocks) = &image.blocks else { return image };
    let none = vec![Vec::new(); image.mips.len()];
    Image::from_rgba(image.width, image.height, Vec::new(), none).with_blocks(blocks.format, blocks.levels.clone())
}

impl Programs {
    /// Keeps no pixels of the images that have blocks, for a device that
    /// samples those: they are four or eight times as large.
    pub fn as_blocks(mut self) -> Self {
        self.images = self.images.into_iter().map(|(key, image)| (key, as_blocks(image))).collect();
        self
    }

    /// The memory its images take.
    pub fn bytes(&self) -> usize {
        let deep = |image: &native_render::light_gpu::LayeredImage| image.rgba.len() + image.mips.iter().map(Vec::len).sum::<usize>();
        self.images.values().map(held).sum::<usize>() + self.layered.values().map(deep).sum::<usize>()
    }
}

impl Live {
    pub fn new(shape: &Shape) -> Self {
        let loaded = &shape.loaded;
        let mut world = loaded.world.clone();
        let layer3 = Layer3Materials::group(&mut world, &loaded.shaders, loaded.lightmap_bitmap.is_some(), &loaded.per_vertex_placements);
        let placed = world.draws.iter().filter(|d| matches!(d.owner, Owner::Instance(_))).map(|d| d.material).collect();
        Self {
            index: shape.index,
            bsp: loaded.bsp,
            names: Arc::clone(&shape.names),
            materials: loaded.shaders.len(),
            world,
            layer3,
            placed,
            pages: shape.game_pages(),
            made: Programs::default(),
        }
    }

    /// The programs of `materials`, by the numbers the BSP has them under, with
    /// what `stages` has of their images.
    pub fn programs<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        materials: &HashSet<u16>,
        palette: Option<&ScenePalette>,
        stages: Arc<SharedDecodes>,
    ) -> Result<Programs, String> {
        let mut compiler = Layer3Compiler::read(map)?;
        let mut decoder = ScenePalette::decoder(palette);
        decoder.share(stages);
        let mut made = Programs::default();
        // A material that is drawn in two ways has a second number.
        let shaders: HashSet<TagId> = materials.iter().filter_map(|&m| self.layer3.shaders.get(usize::from(m)).copied()).collect();
        let asked = |m: &u16| match usize::from(*m) {
            at if at < self.materials => materials.contains(m),
            at => self.layer3.shaders.get(at).is_some_and(|shader| shaders.contains(shader)),
        };
        // The lit passes take the light at their lightmap stage.
        let _bundle = program::bundle_scope();
        for m in self.world.materials().into_iter().filter(|m| *m != u16::MAX && asked(m)) {
            let shader = self.layer3.shaders[usize::from(m)];
            // A template with no such pass draws nothing there in the game.
            if let Ok(instance) = compiler.lib.shader(shader)
                && let Ok(template) = compiler.lib.template(instance.template.id)
                && let Ok(compiled) = template.compiled()
                && compiled.lods.first().is_some_and(|lod| lod.layer_mask & (1 << LIGHTMAP_LAYER) == 0)
            {
                continue;
            }
            let implementation = self.layer3.implementations[usize::from(m)];
            let placed = self.placed.contains(&m);
            match compiler.compile(map, files, shader, 0, implementation, placed, true, &mut made.layered, &mut decoder, &mut made.images) {
                Ok(compiled) => {
                    if let Some(why) = compiled.rigid_refused {
                        *made.refused.entry(format!("placements: {why}")).or_default() += 1;
                    }
                    made.programs.insert(m, compiled.program);
                }
                Err(why) => *made.refused.entry(why).or_default() += 1,
            }
        }
        Ok(made)
    }

    pub fn take(&mut self, more: Programs) {
        self.made.programs.extend(more.programs);
        self.made.images.extend(more.images);
        self.made.layered.extend(more.layered);
        for (why, n) in more.refused {
            *self.made.refused.entry(why).or_default() += n;
        }
    }

    /// The memory the images of its programs take so far.
    pub fn bytes(&self) -> usize {
        self.made.bytes()
    }

    /// The sun, the rooms and the holes its shadows have.
    pub fn light<R: Read + Seek>(&self, map: &mut Map<R>, files: &mut ResourceFiles, palette: Option<&ScenePalette>) -> Lights {
        let mut decoder = ScenePalette::decoder(palette);
        let shaders = &self.layer3.shaders;
        let cutouts = [
            native_render::cutouts::world_cutouts(map, files, &mut decoder, shaders, &self.world),
            native_render::cutouts::world_layer3_cutouts(map, files, &mut decoder, shaders, &self.world),
        ];
        let name = map.header().name.clone();
        let bsp = self.bsp;
        let clusters = clusters::read(map, &self.world, &name, bsp, self.index, None, [0.0; 3]).map(|(_, inputs)| inputs);
        let named = |&m: &u16| {
            let shader = shaders.get(usize::from(m)).copied()?;
            Some((m, map.tag(shader).ok()?.name.clone()?))
        };
        let names = self.made.programs.keys().filter_map(named).collect();
        Lights { cutouts, sky_sun: sky_sun(map, self.index), clusters, names }
    }

    /// The game's world of those of `parts` that its programs draw; `None`
    /// when they draw none.
    pub fn finish(self, lights: Lights, parts: &Parts) -> Option<NativeLoad> {
        let Self { index, bsp, names, world, layer3, pages, made, .. } = self;
        let Programs { mut programs, images, layered, mut refused } = made;
        let page = |k: LightmapKey| {
            if pages.contains_key(&k) { Ok(()) } else { Err("a part's lightmap page does not decode".to_owned()) }
        };
        let mut fits = Parts::new();
        for d in world.draws.iter().filter(|d| parts.contains(&(d.owner, d.part))) {
            let Some(p) = programs.get(&d.material) else { continue };
            let inputs = match d.owner {
                Owner::Cluster(_) => Ok(p.inputs),
                Owner::Instance(i) if world.rows(i).is_none() => Err("placement rows unavailable".to_owned()),
                Owner::Instance(_) => p.rigid.as_ref().map(|r| r.inputs).ok_or_else(|| "rigid vertex program unavailable".to_owned()),
            };
            match inputs.and_then(|inputs| program::part_fit(d, inputs, p, &page)) {
                Ok(()) => {
                    fits.insert((d.owner, d.part));
                }
                Err(why) => *refused.entry(why).or_default() += 1,
            }
        }
        if fits.is_empty() {
            return None;
        }
        let mut world = keep_draws(world, &|d| fits.contains(&(d.owner, d.part)));
        let drawn: HashSet<u16> = world.draws.iter().map(|d| d.material).collect();
        programs.retain(|m, _| drawn.contains(m));
        program::split_lighting_clusters(&mut world, |m| programs.contains_key(&m));
        let clusters = lights.clusters.unwrap_or_else(|why| {
            refused.insert(format!("Dynamic uses open sky for the level ({why})"), 1);
            clusters::open(&world, [0.0; 3])
        });
        for m in vertex_lit_materials(&layer3.implementations, programs.keys().copied()) {
            let name = lights.names.get(&m).cloned().unwrap_or_else(|| format!("material {m}"));
            refused.insert(format!("Dynamic gap: {name} (a per-vertex lit placement reads its baked vertex colour; no Dynamic arm)"), 1);
        }
        let parts = world.draws.iter().map(|d| (d.owner, d.part)).collect();
        let bounds = world.bounds;
        let [cutouts, layer3_cutouts] = lights.cutouts;
        let game = GameWorld {
            clusters,
            volume: None,
            world,
            programs,
            images,
            layered,
            pages,
            sky_sun: lights.sky_sun,
            refused,
            parts,
            cutouts,
            layer3_cutouts,
            shader_names: lights.names,
        };
        Some(NativeLoad {
            game: Some(Arc::new(game)),
            index: Some(index),
            some: true,
            live: true,
            names,
            ..NativeLoad::new(bsp, World { bounds, ..Default::default() }, HashMap::new(), HashMap::new())
        })
    }
}

#[cfg(test)]
mod tests {
    use native_render::world::{PartInput, Placement, SectionInput, WorldBuilder};

    use super::*;

    fn live() -> Live {
        let mut builder = WorldBuilder::default();
        let part = |material, triangle| PartInput { material, transparent: false, triangles: vec![triangle] };
        let section = SectionInput {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: vec![[0.0; 2]; 4],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            parts: vec![part(0, [0, 1, 2]), part(1, [0, 2, 3])],
            ..Default::default()
        };
        builder.add_section(Owner::Cluster(0), &section, &Placement::IDENTITY, None);
        let mut world = builder.finish();
        let layer3 = Layer3Materials::group(&mut world, &[TagId(1), TagId(2)], true, &[]);
        Live {
            index: 0,
            bsp: TagId(9),
            names: Arc::default(),
            materials: 2,
            world,
            layer3,
            placed: HashSet::new(),
            pages: HashMap::new(),
            made: Programs::default(),
        }
    }

    /// With no program there is nothing to put in the picture, and what was
    /// drawn before stays.
    #[test]
    fn a_world_no_program_draws_is_none() {
        let lights = Lights { cutouts: Default::default(), sky_sun: None, clusters: Err("none".to_owned()), names: HashMap::new() };
        let parts = [(Owner::Cluster(0), 0), (Owner::Cluster(0), 1)].into_iter().collect();
        assert!(live().finish(lights, &parts).is_none());
    }

    /// An image in blocks goes without its pixels, and is as large as it was;
    /// one with none keeps them.
    #[test]
    fn blocks_go_without_their_pixels() {
        let block = wgpu::TextureFormat::Bc1RgbaUnorm;
        let pixels = Image::from_rgba(4, 4, vec![9; 64], vec![vec![9; 16]]);
        let slim = as_blocks(pixels.clone().with_blocks(block, vec![vec![1; 8], vec![2; 8]]));
        let blocks = slim.blocks.as_ref().expect("it is in blocks");
        assert_eq!((slim.width, slim.height, held(&slim), blocks.levels.len()), (4, 4, 16, 2));
        assert_eq!(as_blocks(pixels.clone()), pixels);
    }

    /// What some materials came to adds up, their images once.
    #[test]
    fn programs_add_up() {
        let mut live = live();
        let more = || Programs {
            images: [((TagId(5), 0), Image::solid([1, 2, 3, 4]))].into_iter().collect(),
            refused: [("why".to_owned(), 1)].into_iter().collect(),
            ..Default::default()
        };
        live.take(more());
        let once = live.bytes();
        live.take(more());
        assert!(once > 0);
        assert_eq!((live.bytes(), live.made.refused["why"]), (once, 2));
    }
}
