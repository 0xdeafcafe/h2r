//! A level drawn before its materials are compiled, and its reads made on
//! every core (docs/apps/studio/level-view.md, "The order of the
//! pictures").
//!
//! ```text
//!  Shape (geometry, lightmap pages) ─┬─> sketch: each base map grey, then
//!                                    │   coarse, then whole, times its page
//!                                    └─> NativeLoad::of_shape: the game's world
//! ```
//!
//! A sketch draws by the fixed pass the debug views draw with, so it needs
//! no world program and nothing traced. Studio in the browser starts from one
//! too ([`Shape::plain`], [`Shape::plain_sketch`]): it reads the parts one
//! after another in the frames it draws, keeps them small
//! ([`side_that_fits`]), and then takes the materials as they fit
//! ([`super::materials`]).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use native_render::light_gpu::TextureDim;
use native_render::stage_images::{LayeredImages, MapStageSource, SharedDecodes, StageSource};
use native_render::world::Aabb;

use super::*;
use crate::geometry::{Tri, cross, normalize, sub};
use crate::save::{MapReader, MapSource};

/// The lightmap pages as the fixed pass needs them to draw the level as bright
/// as the game does. The game doubles what its programs multiply; the fixed
/// pass, which the debug views share, does not. A texel over half keeps its
/// colour and stops at full.
pub(super) fn as_bright<'a>(pages: impl IntoIterator<Item = (&'a LightmapKey, &'a Image)>) -> HashMap<LightmapKey, Image> {
    let double = |level: &Vec<u8>| {
        let mut level = level.clone();
        for texel in level.chunks_exact_mut(4) {
            let most = u32::from(texel[0].max(texel[1]).max(texel[2])).max(1);
            for c in &mut texel[..3] {
                *c = (u32::from(*c) * 2).min(u32::from(*c) * 255 / most) as u8;
            }
        }
        level
    };
    let page = |p: &Image| Image::from_rgba(p.width, p.height, double(&p.rgba), p.mips.iter().map(double).collect());
    pages.into_iter().map(|(key, p)| (*key, page(p))).collect()
}

/// What stands for a base map that is not there.
pub(super) const GREY: [u8; 4] = [128, 128, 128, 255];

/// One BSP as the map holds it, with its lightmap pages and no base map.
pub struct Shape {
    pub(super) index: usize,
    pub(super) loaded: load::LoadedWorld,
    /// The lightmap bitmap's images, by page.
    images: Vec<tags::Image>,
    pub(super) pages: HashMap<LightmapKey, Image>,
    /// The bitmap each material's base map comes from.
    pub(super) base: HashMap<u16, TagId>,
    /// Each material's shader, by its tag path; empty when it has no name.
    pub(super) names: Arc<[String]>,
}

/// The see-through parts of a BSP ([`Shape::see_through`]).
#[derive(Clone)]
pub struct SeeThrough {
    pub bsp: TagId,
    /// The scenario's index of it.
    pub index: usize,
    /// Its structure checksum.
    pub checksum: u32,
    /// The shaders its parts' materials index.
    pub shaders: Vec<TagId>,
    /// Its vertices and indices, its see-through parts, and where those it
    /// draws whole are.
    pub world: World,
    /// The parts it draws whole, each its material and its range of the
    /// indices: the ground its water lies on.
    pub solid: Vec<Solid>,
    /// The lightmap pages the see-through parts and the whole ones name,
    /// where they decoded.
    pub pages: HashMap<LightmapKey, Image>,
}

/// A part a BSP draws whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Solid {
    /// Its place in [`SeeThrough::shaders`].
    pub material: u16,
    pub lightmap: Option<LightmapKey>,
    pub first_index: u32,
    pub index_count: u32,
}

impl Shape {
    /// BSP `index` with its pages.
    pub(super) fn read<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, index: usize) -> Result<Self, String> {
        let mut shape = Self::geometry(map, files, index)?;
        for key in shape.loaded.world.lightmap_keys() {
            if let Some(page) = shape.page(files, key) {
                shape.pages.insert(key, page);
            }
        }
        Ok(shape)
    }

    /// BSP `index` with no page decoded.
    pub(super) fn geometry<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, index: usize) -> Result<Self, String> {
        let loaded = load::load_world(map, &mut Files(files), index, None).map_err(|e| e.to_string())?;
        let base = loaded
            .world
            .materials()
            .into_iter()
            .filter_map(|m| Some((m, load::base_map(map, *loaded.shaders.get(usize::from(m))?)?)))
            .collect();
        let name = |id: &TagId| map.tag(*id).ok().and_then(|tag| tag.name.clone()).unwrap_or_default();
        let names = loaded.shaders.iter().map(name).collect();
        let images = loaded
            .lightmap_bitmap
            .and_then(|id| tags::DecodedTag::read(map, id).ok())
            .and_then(|tag| match tag.data {
                tags::TagData::Bitmap(b) => Some(b.images),
                _ => None,
            })
            .unwrap_or_default();
        Ok(Self { index, loaded, images, pages: HashMap::new(), base, names })
    }

    /// [`Self::geometry`] for a picture that is only ever a sketch, in half
    /// the memory: the vertices the game's programs read are left out.
    pub fn plain<R: Read + Seek>(map: &mut Map<R>, files: &mut ResourceFiles, index: usize) -> Result<Self, String> {
        let mut shape = Self::geometry(map, files, index)?;
        shape.loaded.world.program_vertices = Vec::new();
        Ok(shape)
    }

    /// The bytes its vertices and indices take.
    pub fn bytes(&self) -> usize {
        let world = &self.loaded.world;
        std::mem::size_of_val(&world.vertices[..])
            + std::mem::size_of_val(&world.program_vertices[..])
            + std::mem::size_of_val(&world.indices[..])
    }

    /// The bitmaps its materials' base maps come from, each once.
    pub fn base_bitmaps(&self) -> Vec<TagId> {
        let mut bitmaps: Vec<TagId> = self.base.values().copied().collect();
        bitmaps.sort_unstable_by_key(|id| id.0);
        bitmaps.dedup();
        bitmaps
    }

    /// The lightmap pages it is lit by, each with its image.
    pub fn page_images(&self) -> Vec<(LightmapKey, &tags::Image)> {
        let keys = self.loaded.world.lightmap_keys();
        keys.into_iter().filter_map(|key| Some((key, self.images.get(usize::from(key.page))?))).collect()
    }

    /// Page `key`, no wider than `side`; `None` when it does not decode. A
    /// part lit by a page [`Self::light`] was not given is drawn unlit.
    pub fn page_within(&self, files: &mut ResourceFiles, key: LightmapKey, side: u32) -> Option<Image> {
        self.page(files, key).map(|page| within(page, side))
    }

    /// Takes `page` as its page `key`.
    pub fn light(&mut self, key: LightmapKey, page: Image) {
        self.pages.insert(key, page);
    }

    /// The triangles [`Self::plain_sketch`] draws, by what they belong to:
    /// those of the shaders `with` does not take by their tag paths, and
    /// those of the ones it does.
    pub fn surface(&self, with: &dyn Fn(&str) -> bool) -> [Vec<(Owner, Vec<Tri>)>; 2] {
        let world = &self.loaded.world;
        let at = |i: &u32| world.vertices.get(*i as usize).map(|v| v.position);
        let mut both: [BTreeMap<Owner, Vec<Tri>>; 2] = Default::default();
        for draw in &world.draws {
            // A shader level draws its material's own parts.
            let base = native_render::world::material_level(draw.material).map_or(draw.material, |(base, _)| base);
            let taken = self.names.get(usize::from(base)).is_some_and(|name| with(name));
            let parts = &mut both[usize::from(taken)];
            let first = draw.first_index as usize;
            let Some(indices) = world.indices.get(first..first + draw.index_count as usize) else { continue };
            parts.entry(draw.owner).or_default().extend(indices.chunks_exact(3).filter_map(|t| {
                let p = [at(&t[0])?, at(&t[1])?, at(&t[2])?];
                Some(Tri { p, n: normalize(cross(sub(p[1], p[0]), sub(p[2], p[0]))) })
            }));
        }
        both.map(|parts| parts.into_iter().collect())
    }

    /// What of it is seen through (glass, water), for a layer that draws some
    /// of it by a pass of its own. A BSP with none of that may still have an
    /// open sea, which is no part of it.
    pub fn see_through(&self) -> SeeThrough {
        let world = &self.loaded.world;
        // The whole parts' pages as the game binds them: a linear page's
        // coordinates are not ones to read it by.
        let mut pages = self.game_pages();
        let named: HashSet<LightmapKey> = world.draws.iter().filter_map(|d| d.lightmap).collect();
        pages.retain(|key, _| named.contains(key));
        for key in world.transparents.iter().filter_map(|t| t.lightmap) {
            if let Some(page) = self.pages.get(&key) {
                pages.insert(key, page.clone());
            }
        }
        SeeThrough {
            bsp: self.loaded.bsp,
            index: self.index,
            checksum: self.loaded.checksum,
            shaders: self.loaded.shaders.clone(),
            solid: world
                .draws
                .iter()
                .map(|d| Solid { material: native_render::world::material_level(d.material).map_or(d.material, |(base, _)| base), lightmap: d.lightmap, first_index: d.first_index, index_count: d.index_count })
                .collect(),
            pages,
            world: World {
                vertices: world.vertices.clone(),
                indices: world.indices.clone(),
                transparents: world.transparents.clone(),
                draws: world.draws.clone(),
                ..World::default()
            },
        }
    }

    /// The BSP of the map it is.
    pub fn bsp(&self) -> TagId {
        self.loaded.bsp
    }

    /// [`Self::sketch`] for a picture that stays one: a part with no base
    /// map at all is grey too, and leaves no hole.
    pub fn plain_sketch(&self, images: &HashMap<TagId, Image>) -> NativeLoad {
        self.sketch_of(self.loaded.world.clone(), images)
    }

    /// The sketch of `world`, some of the BSP or all of it, with the pages its
    /// parts are lit by.
    pub(super) fn sketch_of(&self, world: World, images: &HashMap<TagId, Image>) -> NativeLoad {
        let draws = world.draws.iter().filter_map(|d| d.lightmap);
        let lit_by: HashSet<LightmapKey> = draws.chain(world.transparents.iter().filter_map(|t| t.lightmap)).collect();
        let pages = as_bright(self.pages.iter().filter(|(key, _)| lit_by.contains(key)));
        NativeLoad {
            sketch: true,
            names: Arc::clone(&self.names),
            ..NativeLoad::new(self.loaded.bsp, world, self.grey_base(images), pages)
        }
    }

    /// What an object that stands on the BSP is lit by: its parts, their base
    /// maps in `images`, and its pages as they are stored. A sketch's are
    /// brighter, for the pass that draws it.
    pub(super) fn floors(&self, images: &HashMap<TagId, Image>) -> NativeLoad {
        let world = &self.loaded.world;
        let mut floors = NativeLoad::new(self.loaded.bsp, World::default(), HashMap::new(), self.pages.clone());
        floors.base = self.grey_base(images);
        floors.world = World {
            vertices: world.vertices.clone(),
            indices: world.indices.clone(),
            draws: world.draws.clone(),
            ..World::default()
        };
        floors
    }

    fn page(&self, files: &mut ResourceFiles, key: LightmapKey) -> Option<Image> {
        let image = self.images.get(usize::from(key.page))?;
        let palette = load::page_palette(&self.loaded.palettes, key).ok()?;
        load::decode_lightmap(image, palette, files, false).ok()
    }

    /// The pages the game's world binds: a linear page's coordinates are in
    /// texels, which it refuses.
    pub(super) fn game_pages(&self) -> HashMap<LightmapKey, Image> {
        let linear = |k: &LightmapKey| self.images.get(usize::from(k.page)).is_some_and(tags::Image::is_linear);
        self.pages.iter().filter(|(k, _)| !linear(k)).map(|(k, image)| (*k, image.clone())).collect()
    }

    /// The BSP by its base maps in `images` times its lightmap; a base map
    /// that is not there yet is grey.
    pub fn sketch(&self, images: &HashMap<TagId, Image>) -> NativeLoad {
        let grey = Image::solid(GREY);
        let base = self.base.iter().map(|(&m, bitmap)| (m, images.get(bitmap).unwrap_or(&grey).clone())).collect();
        let names = Arc::clone(&self.names);
        let pages = as_bright(&self.pages);
        NativeLoad { sketch: true, names, ..NativeLoad::new(self.loaded.bsp, self.loaded.world.clone(), base, pages) }
    }
}

/// A camera's place and direction, for what it sees first.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: [f32; 3],
    pub forward: [f32; 3],
}

impl View {
    /// How far `b` is, and whether any of it may be in the picture: a corner
    /// within 60 degrees of straight ahead, or the eye in it or beside it.
    fn sees(&self, b: &Aabb) -> (f32, bool) {
        let apart = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|k| p[k] - self.eye[k]) };
        let length = |d: [f32; 3]| d.iter().map(|v| v * v).sum::<f32>().sqrt();
        let near = length(apart(std::array::from_fn(|k| self.eye[k].max(b.min[k]).min(b.max[k]))));
        let ahead = (0..8).any(|corner: usize| {
            let d = apart(std::array::from_fn(|k| if corner >> k & 1 == 0 { b.min[k] } else { b.max[k] }));
            d.iter().zip(self.forward).map(|(a, b)| a * b).sum::<f32>() > 0.5 * length(d)
        });
        (near, ahead || near < 1.0)
    }
}

/// The base maps of `shapes`, each once: those `view` may see, and the rest,
/// the nearest first in both. With no view they are all in the first.
pub fn base_maps(shapes: &[Shape], view: Option<View>) -> (Vec<TagId>, Vec<TagId>) {
    let mut found: HashMap<TagId, (bool, f32)> = HashMap::new();
    for shape in shapes {
        for draw in &shape.loaded.world.draws {
            let Some(&bitmap) = shape.base.get(&draw.material) else { continue };
            let (far, seen) = view.map_or((0.0, true), |v| v.sees(&draw.bounds));
            let held = found.entry(bitmap).or_insert((!seen, far));
            // A part in the picture goes before any that is not.
            if (!seen, far) < *held {
                *held = (!seen, far);
            }
        }
    }
    let mut order: Vec<(TagId, (bool, f32))> = found.into_iter().collect();
    order.sort_by(|(a, x), (b, y)| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(a.0.cmp(&b.0)));
    let seen = order.partition_point(|(_, (hidden, _))| !hidden);
    let ids = |part: &[(TagId, (bool, f32))]| part.iter().map(|(id, _)| *id).collect();
    (ids(&order[..seen]), ids(&order[seen..]))
}

/// The smallest stored detail of a bitmap's first image: a sixteenth of the
/// texels, or all of them for one stored at a single detail.
pub fn coarse(map: &mut Map<MapReader>, files: &mut ResourceFiles, bitmap: TagId) -> Option<Image> {
    let mut image = tags::Image::read(map, bitmap, 0).ok()?;
    let last = image.lods.iter().rposition(Option::is_some)?;
    image.lods[..last].fill(None);
    load::colour_levels(assets::decode_image(&image, files).ok()?.levels)
}

/// `image` from its first level no wider than `side`; as it is when its chain
/// has none so small.
fn within(image: Image, side: u32) -> Image {
    let wide = image.width.max(image.height);
    let Some(drop) = (1..=image.mips.len()).find(|&n| wide >> n <= side).filter(|_| wide > side) else { return image };
    let at = |v: u32| (v >> drop).max(1);
    Image::from_rgba(at(image.width), at(image.height), image.mips[drop - 1].clone(), image.mips[drop..].to_vec())
}

/// The bytes `image` takes decoded with its chain, no wider than `side`.
pub fn bytes_within(image: &tags::Image, side: u32) -> usize {
    let [w, h, _] = image.dimensions.map(u32::from);
    let drop = (0u32..16).find(|&n| w.max(h) >> n <= side).unwrap_or(16);
    let texels = (w >> drop).max(1) as usize * (h >> drop).max(1) as usize;
    texels * 4 * 4 / 3
}

/// The widest of `sides`, the widest first, at which every one of `images`
/// is in memory at once in `most` bytes; the last of them when none is.
pub fn side_that_fits<'a>(images: impl Iterator<Item = &'a tags::Image> + Clone, sides: &[u32], most: usize) -> u32 {
    let fits = |side: &&u32| images.clone().map(|image| bytes_within(image, **side)).sum::<usize>() <= most;
    sides.iter().find(fits).or(sides.last()).copied().unwrap_or(1)
}

/// An image no wider than `side`, read at the largest stored detail that is
/// not: no more of the file is read than is kept.
pub fn image_within(image: &tags::Image, files: &mut ResourceFiles, side: u32) -> Option<Image> {
    let [w, h, _] = image.dimensions.map(u32::from);
    let last = image.lods.iter().rposition(Option::is_some)?;
    let from = (0..last).find(|&i| image.lods[i].is_some() && w.max(h) >> i <= side).unwrap_or(last);
    let mut image = image.clone();
    image.lods[..from].fill(None);
    load::colour_levels(assets::decode_image(&image, files).ok()?.levels).map(|image| within(image, side))
}

/// A bitmap's first image, whole.
pub fn whole(map: &mut Map<MapReader>, files: &mut ResourceFiles, bitmap: TagId) -> Option<Image> {
    load::decode_first(map, files, bitmap)
}

/// What a load was given already decoded; it decodes the rest.
#[derive(Default)]
pub struct Decoded {
    pub base: HashMap<TagId, Image>,
    /// The stage images of the world's materials.
    pub stages: Option<Arc<SharedDecodes>>,
}

/// Decodes the first image of `bitmap` into `shared`, as a material's stage
/// samples it.
pub(super) fn decode_stage<R: Read + Seek>(
    shared: &Arc<SharedDecodes>,
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bitmap: TagId,
    palette: Option<&ScenePalette>,
) {
    let mut decoder = ScenePalette::decoder(palette);
    decoder.share(Arc::clone(shared));
    let (mut images, mut layered) = (StageImages::new(), LayeredImages::new());
    let mut source = MapStageSource { map, files, decoder: &mut decoder, images: &mut images, layered: &mut layered };
    // A cube or a volume is decoded by asking for its shape.
    if matches!(source.dimension(bitmap, 0), Ok(TextureDim::D2)) {
        let _ = source.image(0, bitmap, 0);
    }
}

struct Reader {
    map: Map<MapReader>,
    files: ResourceFiles,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One map open several times, so its tags and textures are read on that
/// many threads at once. Not for wasm32, which has no threads.
pub struct Readers {
    each: Vec<Mutex<Reader>>,
    /// Run at the start of each thread: its priority is the caller's to say.
    on_start: fn(),
}

impl Readers {
    /// `source` open `count` times (at least once).
    pub fn open(source: &MapSource, count: usize, on_start: fn()) -> Result<Self, String> {
        let open = || -> Result<Mutex<Reader>, String> {
            let map = source.open().map_err(|e| e.to_string())?;
            Ok(Mutex::new(Reader { map, files: crate::scene::resource_files(source) }))
        };
        let each = std::thread::scope(|s| {
            let opening: Vec<_> = (0..count.max(1)).map(|_| s.spawn(open)).collect();
            opening
                .into_iter()
                .map(|t| t.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect::<Result<Vec<_>, _>>()
        })?;
        Ok(Self { each, on_start })
    }

    /// `work` on every item, in the items' order, one thread a reader. Items
    /// are begun in order.
    pub fn each<I: Sync, T: Send>(
        &self,
        items: &[I],
        work: impl Fn(&mut Map<MapReader>, &mut ResourceFiles, &I) -> T + Sync,
    ) -> Vec<T> {
        let next = AtomicUsize::new(0);
        let (next, work) = (&next, &work);
        let mut done: Vec<(usize, T)> = std::thread::scope(|s| {
            let threads: Vec<_> = self
                .each
                .iter()
                .take(items.len())
                .map(|reader| {
                    s.spawn(move || {
                        (self.on_start)();
                        let reader = &mut *lock(reader);
                        let mut done = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(i) else { return done };
                            done.push((i, work(&mut reader.map, &mut reader.files, item)));
                        }
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        });
        done.sort_by_key(|(i, _)| *i);
        done.into_iter().map(|(_, t)| t).collect()
    }

    /// Every BSP of the scenario with its lightmap pages, and why each one
    /// that did not read did not, by BSP index.
    pub fn shapes(&self) -> (Vec<Shape>, Vec<(usize, String)>) {
        let count = load::scenario_bsps(&mut lock(&self.each[0]).map).map_or(0, |b| b.len());
        let (mut shapes, mut errors) = (Vec::new(), Vec::new());
        let read = self.each(&(0..count).collect::<Vec<_>>(), |map, files, &index| Shape::geometry(map, files, index));
        for (index, shape) in read.into_iter().enumerate() {
            match shape {
                Ok(shape) => shapes.push(shape),
                Err(why) => errors.push((index, why)),
            }
        }
        let keys: Vec<(usize, LightmapKey)> = shapes
            .iter()
            .enumerate()
            .flat_map(|(i, shape)| shape.loaded.world.lightmap_keys().into_iter().map(move |k| (i, k)))
            .collect();
        let pages = self.each(&keys, |_, files, &(i, key)| shapes[i].page(files, key));
        for ((i, key), page) in keys.into_iter().zip(pages) {
            if let Some(page) = page {
                shapes[i].pages.insert(key, page);
            }
        }
        (shapes, errors)
    }

    /// `bitmaps` as `decode` reads them ([`coarse`], [`whole`]), without
    /// those that do not decode.
    pub fn images(
        &self,
        bitmaps: &[TagId],
        decode: fn(&mut Map<MapReader>, &mut ResourceFiles, TagId) -> Option<Image>,
    ) -> HashMap<TagId, Image> {
        let read = self.each(bitmaps, |map, files, &bitmap| decode(map, files, bitmap));
        bitmaps.iter().zip(read).filter_map(|(&bitmap, image)| Some((bitmap, image?))).collect()
    }

    /// The bitmaps the materials of `shapes` name, decoded as their stages
    /// sample them: what [`Self::worlds`] would decode one after another.
    pub fn stages(&self, shapes: &[Shape], palette: Option<&ScenePalette>) -> Arc<SharedDecodes> {
        let shaders: HashSet<TagId> = shapes.iter().flat_map(|s| s.loaded.shaders.iter().copied()).collect();
        let shaders: Vec<TagId> = shaders.into_iter().collect();
        let named = self.each(&shaders, |map, _, &shader| load::shader_bitmaps(map, shader).map_or(Vec::new(), |(_, ids)| ids));
        let mut bitmaps: Vec<TagId> = named.into_iter().flatten().collect();
        bitmaps.sort_unstable_by_key(|id| id.0);
        bitmaps.dedup();
        let shared = Arc::new(SharedDecodes::default());
        self.each(&bitmaps, |map, files, &bitmap| decode_stage(&shared, map, files, bitmap, palette));
        shared
    }

    /// The game's world of each of `shapes` ([`NativeLoad::of_shape`]).
    pub fn worlds(&self, shapes: Vec<Shape>, palette: Option<&ScenePalette>, decoded: &Decoded) -> Vec<NativeLoad> {
        let shapes: Vec<_> = shapes.into_iter().map(|shape| Mutex::new(Some(shape))).collect();
        self.each(&shapes, |map, files, shape| {
            let shape = lock(shape).take()?;
            Some(NativeLoad::of_shape(map, files, shape, palette, decoded))
        })
        .into_iter()
        .flatten()
        .collect()
    }

    /// The models of `objects`, as [`NativeModels::read`] reads them.
    pub fn models(&self, mut objects: Vec<TagId>) -> NativeModels {
        objects.sort_unstable_by_key(|o| o.0);
        objects.dedup();
        // The object tags' context is read once a share.
        let shares: Vec<&[TagId]> = objects.chunks(objects.len().div_ceil(self.each.len()).max(1)).collect();
        let read = self.each(&shares, |map, files, share| NativeModels::read(map, files, share.iter().copied()));
        let mut out = NativeModels::default();
        for part in read {
            out.models.extend(part.models);
            for (tag, why) in part.errors {
                if !out.errors.iter().any(|(t, _)| *t == tag) {
                    out.errors.push((tag, why));
                }
            }
        }
        out
    }
}

/// Takes the bakes of `loads` from `roots` as a session takes them.
/// `custom`: a map people made ([`crate::Session::is_custom`]).
pub fn take_bakes(source: &MapSource, loads: &mut [NativeLoad], custom: bool, roots: &crate::session::BakeRoots) -> Result<(), String> {
    use level_light::relight::MapOrigin;
    let origin = if custom { MapOrigin::Custom } else { MapOrigin::Shipped };
    let mut map = source.open().map_err(|e| e.to_string())?;
    for load in loads {
        load.retake_bake(&mut map, origin, roots);
    }
    Ok(())
}

/// What the scenario places, read without anything of the structure.
pub struct Placed {
    pub opening: crate::session::OpeningPoses,
    pub markers: Vec<Marker>,
    /// Every object tag a placement can name, repeats among them
    /// ([`crate::Session::placed_object_tags`]).
    pub objects: Vec<TagId>,
}

impl Placed {
    pub fn read(source: &MapSource) -> Result<Self, String> {
        let mut map = source.open().map_err(|e| e.to_string())?;
        let scenario = crate::Scenario::read(&mut map).map_err(|e| e.to_string())?;
        let markers = crate::geometry::markers(&scenario);
        let objects = crate::session::placed_objects(&scenario, &markers);
        let opening = crate::session::OpeningPoses::of(&scenario, &markers, map.header().cache_type == map::CacheType::Multiplayer);
        Ok(Self { markers, objects, opening })
    }
}

/// The sun and fog of the scenario's sky, without the rest of its scene.
pub fn atmosphere(source: &MapSource) -> Result<crate::scene::Atmosphere, String> {
    let mut map = source.open().map_err(|e| e.to_string())?;
    let mut raw = crate::geometry::RawFiles::open(source).map_err(|e| e.to_string())?;
    let mut builder = crate::scene::SceneBuilder::new(&mut map, &mut raw, ResourceFiles::new());
    builder.atmosphere();
    Ok(builder.finish().atmosphere)
}

#[cfg(test)]
#[path = "sketch_tests.rs"]
mod tests;
