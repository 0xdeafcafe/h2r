//! Live instances in the native renderer (docs/apps/studio/blockout.md,
//! "Into the running game"; docs/engine/native-render/objects/native-objects.md,
//! "Live instances"): once a frame the agent's instance set
//! (`agent::hot::instances::latest`, `world.instance.set`) goes to the
//! world pass as one model per light model. Glazing is drawn from that
//! same model at the view's transparent stage
//! (`native_render::instance_models`, `native_render::bodies::publish_instances`),
//! `quick` lit by the sun and the sky at each vertex's baked shares
//! (`built_light`), `draft` flat. The first frame says `drawn: true` in every
//! `world.instance.*` answer.
//!
//! Incursion's two shelter fabrics and projections are procedural.
//! Other materials use the tag
//! path `content/blockout/materials.yaml` picks (`blockout_build::Starter`),
//! its base map read from the running level's map, else the disc map the set
//! was picked from, and bound per material by the world pass, on the
//! build's world-aligned texture coordinates. Incursion loads the Forerunner
//! kit and olive human wall panels with the world. Other faces draw white
//! until their base maps load (one thread per material), or where the
//! material is `dev` or names no shader.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use agent::hot::instances::{self, Instance};
use blockout_build::Starter;
use blockout_build::materials::Resolved;
use native_render::bodies::{self, Body, BodyModel, InstanceGroup, ModelLight, Set};
use native_render::gpu::Image;
use native_render::instance_models::{self, Face, Solid};
use native_render::model_gpu::{BuiltLight, Lighting};

use crate::built_light::{self, Item, Key};

mod formation;
mod lamp;
mod projection;
pub(crate) use formation::ground as incursion_ground;

/// Keep the entire mesh for visibility and collision. The moving sun
/// needs only the opaque triangles of each mixed-material instance.
pub(crate) fn caster_indices(model: &BodyModel, pane: Option<u16>) -> std::borrow::Cow<'_, [u32]> {
    let m = &model.model;
    let Some(pane) = pane else { return std::borrow::Cow::Borrowed(&m.indices) };
    let mut opaque = Vec::new();
    for draw in m.draws.iter().filter(|d| d.material != pane) {
        let start = draw.first_index as usize;
        opaque.extend_from_slice(&m.indices[start..start + draw.index_count as usize]);
    }
    std::borrow::Cow::Owned(opaque)
}

// The blue byte of the existing vertex light stream. Channels 1..=8
// belong to the gate. These two select procedural surfaces in models.wgsl.
fn fabric_channel(name: &str) -> Option<u8> {
    match name {
        "incursion/canvas" => Some(9),
        "incursion/mesh" => Some(10),
        _ => None,
    }
}

// The Delta biome's ground roles (content/new-map/incursion.yaml, delta.*).
const DELTA_GROUND: [&str; 3] = [
    r"shad:scenarios\shaders\solo\deltatemple\ground_moss_a",
    r"shad:scenarios\shaders\solo\deltatemple\granite_mossy",
    r"shad:scenarios\shaders\solo\deltatemple\stone_walls",
];

// Both the heightfield and the freestanding cliff hulls use these roles.
pub(crate) fn natural_surface(name: &str) -> bool {
    DELTA_GROUND.contains(&name) || matches!(name,
        r"shad:scenarios\shaders\multi\halo\coagulation\coag_ground"
        | ROCK
        | CLIFF
        | agent_proto::hot::BEACH_SAND
        | "starter/covenant_rock"
    )
}

// Only fabric replaces its bitmap. Rocks and lamps retain their source.
fn surface_channel(name: &str) -> Option<u8> {
    match name {
        // The ocean shelf needs its physical depth even at grazing angles.
        agent_proto::hot::BEACH_SAND => Some(15),
        _ if natural_surface(name) => Some(11),
        "starter/forerunner_light" => Some(12),
        _ => fabric_channel(name),
    }
}

/// Only quick instances have a baked light stream. Face fans have private
/// vertices, but one draw can contain several separated faces of a hull.
/// Record exact runs once on mesh build so intervening steel stays bare.
fn bind_surfaces(incursion: bool, groups: &mut [(&str, InstanceGroup)]) {
    if !incursion {
        return;
    }
    for (light, group) in groups {
        if *light != "quick" || !group.materials.iter().any(|m| surface_channel(m).is_some()) {
            continue;
        }
        let mut spans = group.formation.spans.to_vec();
        for (index, body) in group.set.models.iter().enumerate() {
            let model = &body.model;
            for draw in &model.draws {
                let Some(channel) = surface_channel(&group.materials[usize::from(draw.material)]) else { continue };
                let first = draw.first_index as usize;
                let mut vertices = model.indices[first..first + draw.index_count as usize].to_vec();
                vertices.sort_unstable();
                vertices.dedup();
                for run in vertices.chunk_by(|a, b| *b == *a + 1) {
                    spans.push((index, run[0] as usize..run[run.len() - 1] as usize + 1, channel));
                }
            }
        }
        group.formation.spans = spans.into();
    }
}

/// What `quick` lights with: the sun's direction when the world has one, the
/// ambient the level's objects are lit by (`instance_models::ambient`, from
/// their lighting records) else the model path's default
/// (`Lighting::DEFAULT`), and its diffuse; `draft` is flat.
pub fn lighting(light: &str, to_sun: Option<[f32; 3]>, ambient: Option<[f32; 3]>) -> Lighting {
    match light {
        "draft" => Lighting { ambient: [1.0; 3], direction: Lighting::DEFAULT.direction, diffuse: 0.0 },
        _ => Lighting {
            direction: to_sun.unwrap_or(Lighting::DEFAULT.direction),
            ambient: ambient.unwrap_or(Lighting::DEFAULT.ambient),
            ..Lighting::DEFAULT
        },
    }
}

/// The groups to draw for `all` (change count `rev`): one model of every
/// instance of each light model, its body at the origin, each material's
/// base map as `image_of` has it (a material it has none for draws white),
/// the draws culled by their own boxes.
pub fn groups(
    rev: u64,
    all: &[Instance],
    to_sun: Option<[f32; 3]>,
    ambient: Option<[f32; 3]>,
    image_of: &dyn Fn(&str) -> Option<Image>,
) -> Vec<(&'static str, InstanceGroup)> {
    built_groups(rev, all, to_sun, ambient, image_of).into_iter().map(|(light, group, _)| (light, group)).collect()
}

/// [`groups`], each with the vertex range in its model of every instance
/// of its light model, in the order of `all`.
fn built_groups(
    rev: u64,
    all: &[Instance],
    to_sun: Option<[f32; 3]>,
    ambient: Option<[f32; 3]>,
    image_of: &dyn Fn(&str) -> Option<Image>,
) -> Vec<(&'static str, InstanceGroup, Arc<[Range<usize>]>)> {
    instances::LIGHTS
        .iter()
        .filter_map(|light| {
            let solids: Vec<Solid> = all
                .iter()
                .filter(|i| i.light == *light)
                .map(|i| Solid {
                    faces: i
                        .hulls
                        .iter()
                        .flat_map(|h| h.faces.iter())
                        .map(projection::face)
                        .collect(),
                })
                .collect();
            if solids.is_empty() {
                return None;
            }
            // Each material's repeat is the starter set's, as a build of the
            // same brushes takes it (`Starter::repeat`).
            let repeat = |m: &str| starter().map_or(instance_models::UNITS_PER_REPEAT, |s| s.repeat(m) as f32);
            let mut built = instance_models::build_with(&solids, &repeat);
            built.model.bounds?;
            let ranges: Arc<[Range<usize>]> = built.vertices.into();
            let mut spans = all.iter().filter(|i| i.light == *light)
                .zip(ranges.iter().cloned())
                .filter_map(|(i, range)| Some((0, range, formation::instance(&i.id)?)))
                .collect::<Vec<_>>();
            let glazing = projection::bind(&mut built.model, &built.materials, &mut spans);
            let bases = built
                .materials
                .iter()
                .enumerate()
                .filter_map(|(m, name)| Some((m as u16, image_of(name)?)))
                .collect();
            let parts = native_render::instances::part_boxes(&built.model);
            let model = Arc::new(BodyModel { model: built.model, bases, parts, details: Vec::new(), terrain_layers: Vec::new() });
            Some((*light, InstanceGroup {
                rev,
                glazing,
                materials: built.materials,
                set: Set {
                    models: vec![model],
                    bodies: vec![Body {
                        model: 0,
                        position: [0.0; 3],
                        yaw: 0.0,
                        pitch: 0.0,
                        highlight: [0; 4],
                        sphere: built.sphere,
                    }],
                },
                lighting: lighting(light, to_sun, ambient),
                terrain_frequency: None,
                sections: Vec::new(),
                built: None,
                lights: Vec::new(),
                lamp: None,
                fixtures: Default::default(),
                formation: bodies::Formation { spans: spans.into(), ..Default::default() },
                depth_offset: Some(instance_models::DEPTH_OFFSET),
            }, ranges))
        })
        .collect()
}

/// Where a material's shader is read from: its tag path, and the maps to
/// look in, the running level's first (a build holds the shaders it used),
/// then the disc map the starter set was picked from. `dev` and a name the
/// starter set does not resolve have none (they draw white).
pub fn shader_sources(starter: &Starter, material: &str, running: Option<&str>) -> Option<(String, Vec<String>)> {
    let Resolved::Base(path) = starter.resolve(material).ok()? else { return None };
    let mut maps: Vec<String> = running.map(str::to_owned).into_iter().collect();
    let source = if material == agent_proto::hot::BEACH_SAND {
        Some("zanzibar")
    } else {
        starter.map_of_path(&path)
    };
    if let Some(picked) = source
        && !maps.iter().any(|m| m.eq_ignore_ascii_case(picked))
    {
        maps.push(picked.to_owned());
    }
    Some((path, maps))
}

/// The starter set, read once.
fn starter() -> Option<&'static Starter> {
    static STARTER: OnceLock<Option<Starter>> = OnceLock::new();
    STARTER
        .get_or_init(|| {
            Starter::builtin()
                .inspect_err(|e| logging::warn!(target: "instance_draw", "no starter materials: {e}"))
                .ok()
        })
        .as_ref()
}

/// The world units one repeat of `material`'s own picture spans.
pub(crate) fn repeat_of(material: &str) -> f32 {
    starter().map_or(blockout_build::materials::REPEAT, |s| s.repeat(material)) as f32
}

const FIELD_PANEL: &str = "starter/human_wall";
const SANDSTONE: &str = r"scenarios\bitmaps\detail_maps\nature\rock\sandstone";
pub(crate) const CLIFF: &str = r"shad:scenarios\shaders\multi\halo\coagulation\blood_cliffs";
pub(crate) const ROCK: &str = r"shad:scenarios\shaders\multi\halo\coagulation\coag_rocks";

// Both installed shaders use this detail. Keep the terrain's four
// material slots and all other model materials independent of it.
fn bind_sandstone(group: &mut InstanceGroup, image: &Image) {
    for model in &mut group.set.models {
        let model = Arc::make_mut(model);
        model.details = model.bases.iter().filter_map(|(id, _)| {
            matches!(group.materials.get(*id as usize)?.as_str(), CLIFF | ROCK)
                .then(|| (*id, image.clone()))
        }).collect();
    }
}

/// Keep the donor's panel joints and stains as diffuse value variation.
/// The live model pass samples level zero as RGBA8 UNORM. Replacing the
/// donor chroma avoids a blue cast through the olive paint.
fn field_paint(base: &Image) -> Image {
    let mut rgba = base.rgba.clone();
    let luma = |p: &[u8]| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
    let sum: f64 = rgba.chunks_exact(4).map(|p| f64::from(luma(p))).sum();
    let mean = (sum / (rgba.len() / 4).max(1) as f64) as f32;
    for pixel in rgba.chunks_exact_mut(4) {
        let value = (1.0 + (luma(pixel) - mean) / mean.max(32.)).clamp(0.20, 1.85);
        pixel[..3].copy_from_slice(&[91., 95., 69.].map(|c| (c * value).round() as u8));
    }
    Image::from_rgba(base.width, base.height, rgba, Vec::new())
}

/// Keep the original for terrain even when a patch and a panel name the same role.
enum Slot {
    Loading,
    Ready(Option<Image>),
    Panel { base: Image, paint: Image },
}

impl Slot {
    fn resolved(running: &str, material: &str, image: Option<Image>) -> Self {
        match image {
            Some(base) if material == FIELD_PANEL && agent::hot::region::is_incursion(Some(running)) => {
                Self::Panel { paint: field_paint(&base), base }
            }
            image => Self::Ready(image),
        }
    }
}

type Images = HashMap<(String, String), Slot>;

pub(crate) struct Preload {
    pictures: Images,
    pub(crate) water: Option<crate::native_water_h2::Bump>,
}

#[derive(Default)]
struct ImageCache {
    slots: Images,
    pending: Images,
    revision: u64,
}

impl ImageCache {
    fn begin(&mut self, key: &(String, String)) -> bool {
        if self.slots.contains_key(key) {
            return false;
        }
        self.slots.insert(key.clone(), Slot::Loading);
        true
    }

    // Only a vacant slot can start a request. A BSP preload replaces
    // Loading with its result, retiring that request even if its read failed.
    fn complete(&mut self, key: (String, String), slot: Slot) -> bool {
        if !matches!(self.slots.get(&key), Some(Slot::Loading)) {
            return false;
        }
        self.pending.insert(key, slot);
        true
    }

    // Only the frame boundary changes visible images. A preload wins
    // over completions queued before it as well as late completions.
    fn publish(&mut self, preload: Option<Preload>) -> u64 {
        if !self.pending.is_empty() || preload.is_some() {
            self.slots.extend(self.pending.drain());
            if let Some(preload) = preload {
                self.slots.extend(preload.pictures);
            }
            self.revision = self.revision.wrapping_add(1);
        }
        self.revision
    }

    fn image(&self, running: &str, material: &str, instance: bool) -> Option<Image> {
        match self.slots.get(&(running.to_owned(), material.to_owned()))? {
            Slot::Panel { base, paint } => Some(if instance { paint.clone() } else { base.clone() }),
            Slot::Ready(image) => image.clone(),
            Slot::Loading => None,
        }
    }
}

static IMAGES: LazyLock<Mutex<ImageCache>> = LazyLock::new(|| Mutex::new(ImageCache::default()));

/// Which of a shader's bitmaps (`names`, in parameter order) a face draws,
/// and whether it is a detail: the first that reads as a base map
/// (`native_render::load::is_base_map_name`), as the objects' models take
/// theirs. A `detail_blend` template's base map is a tint and a blend mask
/// laid over the whole level by the structure's own texture coordinates
/// (Coagulation's ground, Delta Halo's), which a face tiled by world
/// position cannot place: there the picture is the first detail after it
/// (the next bitmap that is no default, bump or fade map), which the
/// level's pass draws times its base map times two.
pub fn picture_index(template: &str, names: &[String]) -> Option<(usize, bool)> {
    let base = names.iter().position(|n| !n.is_empty() && native_render::load::is_base_map_name(n))?;
    if template.to_ascii_lowercase().contains("detail_blend") {
        let plain = |n: &String| {
            let lower = n.to_ascii_lowercase();
            let last = lower.rsplit('\\').next().unwrap_or(&lower);
            let stock = lower.split('\\').any(|c| c == "default_bitmaps" || c == "rasterizer");
            !lower.is_empty() && !stock && !["bump", "_bmp", "default", "fade"].iter().any(|w| last.contains(w))
        };
        if let Some(detail) = (base + 1..names.len()).find(|&i| plain(&names[i])) {
            return Some((detail, true));
        }
    }
    Some((base, false))
}

/// Reads the picture of `path`'s shader (`shad`) from the first of `maps`
/// that holds it ([`picture_index`] over `native_render::load::shader_bitmaps`,
/// `decode_first`), and whether it is a detail.
pub fn read_picture(path: &str, maps: &[String]) -> Option<(Image, bool)> {
    maps.iter().find_map(|name| {
        let (mut map, mut files) = crate::native_map::open(name).ok()?;
        picture_from(&mut map, &mut files, path)
    })
}

fn picture_from(
    map: &mut crate::native_map::NativeMap, files: &mut assets::ResourceFiles, path: &str,
) -> Option<(Image, bool)> {
    let shader = map.tag(map::TagQuery::NameInGroup(path, map::FourCC(*b"shad"))).ok()?.id;
    let (template, bitmaps) = native_render::load::shader_bitmaps(map, shader).ok()?;
    let names: Vec<String> =
        bitmaps.iter().map(|&b| map.tag(b).ok().and_then(|t| t.name.clone()).unwrap_or_default()).collect();
    let (index, detail) = picture_index(&template, &names)?;
    let mut image = native_render::load::decode_first(map, files, bitmaps[index])?;
    // `tex_bump` draws base times detail times two (`lightmap_tex_detail`'s
    // stage 2), the detail at its own scale: the base alone is colourless.
    if template.to_ascii_lowercase().ends_with(r"opaque\tex_bump")
        && let Some(at) = names.iter().position(|n| n.to_ascii_lowercase().contains(r"\detail_maps\"))
        && let Some(scale) = native_render::load::shader_vectors(map, shader).ok().and_then(|v| v.get(2).map(|v| v[0]))
        && let Some(grain) = native_render::load::decode_first(map, files, bitmaps[at])
    {
        image = detail_composite(&image, &grain, scale);
    }
    // The level's pass draws detail times base times two.
    if detail
        && let Some(base) = names.iter().position(|n| !n.is_empty() && native_render::load::is_base_map_name(n))
        && let Some(base) = native_render::load::decode_first(map, files, bitmaps[base])
        && let Some(tint) = detail_tint(path, &base.rgba)
    {
        image = tinted(&image, tint);
    }
    Some((image, detail))
}

/// The live kit can arrive in one region commit. Resolve its materials
/// before that first draw, using the same map priority as a later edit.
fn incursion_pictures(
    starter: &Starter, running: &str, mut read: impl FnMut(&str, &str) -> Option<Image>,
) -> Images {
    let mut pictures = Images::new();
    let kit = starter.sets.get("forerunner").into_iter().flatten()
        .map(|role| format!("starter/{role}"));
    for name in kit.chain([FIELD_PANEL.to_owned(), agent_proto::hot::BEACH_SAND.to_owned()]) {
        let Some((path, maps)) = shader_sources(starter, &name, Some(running)) else { continue };
        let image = maps.iter().find_map(|source| read(source, &path));
        if image.is_none() {
            logging::warn!(target: "instance_draw", "{name}: no base map for {path} in {}", maps.join(", "));
        }
        let slot = Slot::resolved(running, &name, image);
        pictures.insert((running.to_owned(), name), slot);
    }
    pictures
}

/// Runs on the BSP worker. Reuse its active map and open each donor once.
/// The result travels with its world, including across a swap reload.
pub(crate) fn preload_incursion(
    key: &crate::native_world_glue::BspKey, map: &mut crate::native_map::NativeMap, files: &mut assets::ResourceFiles,
) -> Option<Preload> {
    let running = key.map();
    if !agent::hot::region::is_incursion(Some(running)) {
        return None;
    }
    let starter = starter()?;
    let mut donors = HashMap::new();
    let mut pictures = incursion_pictures(starter, running, |source, path| {
        let (map, files) = if source == running {
            (&mut *map, &mut *files)
        } else {
            let donor = donors.entry(source.to_owned()).or_insert_with(|| crate::native_map::open(source).ok());
            let (map, files) = donor.as_mut()?;
            (map, files)
        };
        picture_from(map, files, path).map(|(image, _)| image)
    });
    let sandstone = |map: &mut crate::native_map::NativeMap, files: &mut assets::ResourceFiles| {
        let id = map.tag(map::TagQuery::NameInGroup(SANDSTONE, map::FourCC(*b"bitm"))).ok()?.id;
        native_render::load::decode_first(map, files, id)
    };
    let detail = sandstone(map, files).or_else(|| {
        let (map, files) = donors.entry("coagulation".to_owned())
            .or_insert_with(|| crate::native_map::open("coagulation").ok()).as_mut()?;
        sandstone(map, files)
    });
    if detail.is_none() {
        logging::warn!(target: "instance_draw", "no cliff detail map for {SANDSTONE}");
    }
    pictures.insert((running.to_owned(), SANDSTONE.to_owned()), Slot::Ready(detail));
    // The sand and the water share one Zanzibar read on the BSP worker.
    // Keep the signed slopes out of the diffuse-image colour correction.
    const WATER: &str = r"scenarios\bitmaps\water\water_mip";
    let water = (|| {
        let (map, files) = donors.entry("zanzibar".to_owned())
            .or_insert_with(|| crate::native_map::open("zanzibar").ok()).as_mut()?;
        let id = map.tag(map::TagQuery::NameInGroup(WATER, map::FourCC(*b"bitm"))).ok()?.id;
        let image = tags::Image::read(map, id, 0).ok()?;
        water_bump(image.format, assets::decode_image(&image, files).ok()?.levels)
    })();
    if let Some(bump) = &water {
        logging::info!(target: "native_world", "Incursion water slopes from {WATER}, side {}", bump.side);
    } else {
        logging::warn!(target: "native_world", "Incursion could not read {WATER} from Zanzibar, using preset ripples");
    }
    Some(Preload { pictures, water })
}

// The asset decoder preserves the two's-complement bytes of V8U8.
// Bump::of expects biased slopes, including when it filters the base
// level. Convert once here, before resampling and building water mips.
fn water_bump(format: tags::PixelFormat, levels: Vec<assets::Level>) -> Option<crate::native_water_h2::Bump> {
    let base = levels.into_iter().find(|l| l.face == 0 && l.level == 0 && l.depth == 1)?;
    let mut image = Image::level(base.width, base.height, base.rgba)?;
    if format == tags::PixelFormat::V8U8 {
        native_render::program::bias_signed(&mut image, [true, true, false, false]);
    }
    Some(crate::native_water_h2::Bump::of(&image))
}

// The beach atlas includes dark margins, cliff shadows and weed beds.
// Use its sunlit sand for the dry albedo. Live lights supply the shade
// and the ocean pass attenuates the same material below the waterline.
fn detail_tint(path: &str, rgba: &[u8]) -> Option<[f32; 3]> {
    if agent_proto::hot::BEACH_SAND.strip_prefix("shad:") != Some(path) {
        return mean_colour(rgba);
    }
    let mut bins = [[0u64; 4]; 256];
    for p in rgba.chunks_exact(4) {
        let luma = (54 * usize::from(p[0]) + 183 * usize::from(p[1]) + 19 * usize::from(p[2])) >> 8;
        let bin = &mut bins[luma];
        for i in 0..3 {
            bin[i] += u64::from(p[i]);
        }
        bin[3] += 1;
    }
    // Average the brightest tenth instead of picking a single highlight.
    let mut sum = [0u64; 4];
    for bin in bins.iter().rev() {
        for i in 0..4 {
            sum[i] += bin[i];
        }
        if sum[3] > 0 && sum[3] * 10 >= (rgba.len() / 4) as u64 {
            return Some(std::array::from_fn(|i| sum[i] as f32 / (255. * sum[3] as f32)));
        }
    }
    None
}

/// The mean colour of RGBA8 pixels, 0 to 1; `None` for none.
pub fn mean_colour(rgba: &[u8]) -> Option<[f32; 3]> {
    let n = rgba.len() / 4;
    if n == 0 {
        return None;
    }
    let mut sum = [0u64; 3];
    for px in rgba.chunks_exact(4) {
        for k in 0..3 {
            sum[k] += u64::from(px[k]);
        }
    }
    Some(sum.map(|s| s as f32 / (255.0 * n as f32)))
}

/// Every level of `image` times `tint` times two, alpha kept: a detail map
/// under its base map's mean colour.
pub fn tinted(image: &Image, tint: [f32; 3]) -> Image {
    let mut rgba = image.rgba.clone();
    let mut mips = image.mips.clone();
    for px in std::iter::once(&mut rgba).chain(&mut mips).flat_map(|level| level.chunks_exact_mut(4)) {
        for k in 0..3 {
            px[k] = (f32::from(px[k]) * 2.0 * tint[k] + 0.5).min(255.0) as u8;
        }
    }
    Image::from_rgba(image.width, image.height, rgba, mips)
}

/// `base` times `detail` repeated `scale` times across it, times two, as
/// one tile: the larger of the base and `scale` details wide, capped at
/// 1024, each level box-filtered from the one above.
pub fn detail_composite(base: &Image, detail: &Image, scale: f32) -> Image {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let size = |b: u32, d: u32| b.max((d as f32 * scale) as u32).next_power_of_two().clamp(1, 1024);
    let (w, h) = (size(base.width, detail.width), size(base.height, detail.height));
    // Bilinear, wrapping, in 0..1 texture space.
    let sample = |img: &Image, u: f32, v: f32| -> [f32; 3] {
        let (iw, ih) = (img.width as usize, img.height as usize);
        let x = u.rem_euclid(1.0) * iw as f32 - 0.5;
        let y = v.rem_euclid(1.0) * ih as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |dx: i32, dy: i32| {
            let px = (x0 as i32 + dx).rem_euclid(iw as i32) as usize;
            let py = (y0 as i32 + dy).rem_euclid(ih as i32) as usize;
            let i = (py * iw + px) * 4;
            [0, 1, 2].map(|k| f32::from(img.rgba[i + k]))
        };
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        std::array::from_fn(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
    };
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let b = sample(base, u, v);
            let d = sample(detail, u * scale, v * scale);
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                rgba[i + k] = (b[k] * d[k] * 2.0 / 255.0).round().min(255.0) as u8;
            }
        }
    }
    with_sizes(w, h, rgba)
}

/// RGBA8 rows as an image with its whole mip chain, each level box-filtered
/// from the one above.
pub(crate) fn with_sizes(w: u32, h: u32, rgba: Vec<u8>) -> Image {
    let mut mips = Vec::new();
    let (mut lw, mut lh) = (w, h);
    let mut last = rgba.clone();
    while lw > 1 || lh > 1 {
        let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                for k in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (sx, sy) = ((2 * x + dx).min(lw - 1), (2 * y + dy).min(lh - 1));
                        sum += u32::from(last[((sy * lw + sx) * 4 + k) as usize]);
                    }
                    next[((y * nw + x) * 4 + k) as usize] = ((sum + 2) / 4) as u8;
                }
            }
        }
        mips.push(next.clone());
        (last, lw, lh) = (next, nw, nh);
    }
    Image::from_rgba(w, h, rgba, mips)
}

/// The picture alone ([`read_picture`]).
pub fn read_base_map(path: &str, maps: &[String]) -> Option<Image> {
    read_picture(path, maps).map(|(image, _)| image)
}

/// Starts the base map of each of `names` not yet asked for, on a thread
/// each: the map's file is read away from the frame.
pub(crate) fn request(names: &[String], running: Option<&str>) {
    let Some(starter) = starter() else { return };
    let key = running.unwrap_or_default().to_owned();
    let mut held = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    for name in names {
        let slot = (key.clone(), name.clone());
        if !held.begin(&slot) {
            continue;
        }
        let Some((path, maps)) = shader_sources(starter, name, running) else {
            held.slots.insert(slot, Slot::Ready(None));
            continue;
        };
        let done = slot.clone();
        let spawned = std::thread::Builder::new().name("instance-material".into()).spawn(move || {
            let image = match blockout_build::ground::source(&done.1) {
                Some(source) => crate::ground_tile::read(source)
                    .inspect_err(|e| logging::warn!(target: "instance_draw", "{}: {e}", done.1))
                    .ok(),
                None => read_base_map(&path, &maps),
            };
            let missing = image.is_none();
            let result = Slot::resolved(&done.0, &done.1, image);
            let accepted = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).complete(done, result);
            if accepted && missing {
                logging::warn!(target: "instance_draw", "no base map for {path} in {}", maps.join(", "));
            }
        });
        if spawned.is_err() {
            held.slots.insert(slot, Slot::Ready(None));
        }
    }
}

/// The image revision published for this frame, shared with terrain.
pub(crate) fn loads() -> u64 {
    IMAGES.lock().unwrap_or_else(|e| e.into_inner()).revision
}

pub(crate) fn image_of(material: &str, running: Option<&str>) -> Option<Image> {
    let held = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    held.image(running.unwrap_or_default(), material, false)
}

/// The materials the instances name, once each.
fn materials_of(all: &[Instance]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for face in all.iter().flat_map(|i| i.hulls.iter()).flat_map(|h| h.faces.iter()) {
        if !names.contains(&face.material) {
            names.push(face.material.clone());
        }
    }
    names
}

/// A group's change count for the GPU: the instances' count and the base
/// map loads' together, so either moving uploads the models again.
pub fn group_rev(rev: u64, loads: u64) -> u64 {
    rev.wrapping_shl(20) | (loads & 0xf_ffff)
}

/// The models of the set as of the instances' change count and the loads'
/// count, built once per change.
/// With each group, the vertex ranges of its instances ([`built_groups`]).
#[allow(clippy::type_complexity)]
static BUILT: Mutex<Option<((u64, u64, bool), Vec<(&'static str, InstanceGroup)>, Vec<Arc<[Range<usize>]>>)>> = Mutex::new(None);

/// Once a frame: publishes the live instances to the frame graph, and says
/// the renderer draws them. The sun is the world's, as the frame's sun pass
/// last noted it; the ambient the level's objects'.
pub fn frame() {
    frame_with_preload(None, None);
}

pub(crate) fn frame_with_preload(preload: Option<Preload>, mem: Option<&dyn guest_layout::GuestMemory>) -> crate::native_water_authored::inlets::Mask {
    instances::consumers().set_drawn(true);
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| agent::hot::region::set_render_stats(native_render::level_world::section_stats));
    let (map_epoch, (rev, all, preview), terrain) = agent::hot::region::snapshot();
    let mesh_rev = terrain.0;
    let to_sun = native_render::glamour::sun();
    let ambient = instance_models::ambient();
    let running = crate::native_map::running_name();
    let loads = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).publish(preload);
    let mut held = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    let incursion = agent::hot::region::is_incursion(running.as_deref());
    let key = (rev, loads, incursion);
    if held.as_ref().is_none_or(|(at, _, _)| *at != key) {
        let mut names = materials_of(&all);
        if incursion {
            names.retain(|name| fabric_channel(name).is_none() && projection::channel(name).is_none());
        }
        request(&names, running.as_deref());
        let instance_image = |m: &str| IMAGES.lock().unwrap_or_else(|e| e.into_inner())
            .image(running.as_deref().unwrap_or_default(), m, true);
        let (mut built, ranges): (Vec<_>, Vec<_>) = built_groups(group_rev(rev, loads), &all, to_sun, ambient, &instance_image)
            .into_iter()
            .map(|(light, group, ranges)| ((light, group), ranges))
            .unzip();
        bind_surfaces(incursion, &mut built);
        if incursion {
            let sandstone = instance_image(SANDSTONE);
            for (_, group) in built.iter_mut().filter(|(light, _)| *light == "quick") {
                if let Some(detail) = &sandstone {
                    bind_sandstone(group, detail);
                }
                group.fixtures = built_light::fixtures(&all).collect();
            }
        }
        *held = Some((key, built, ranges));
    }
    let out: Vec<(&'static str, InstanceGroup)> = held
        .as_ref()
        .map(|(_, g, _)| {
            g.iter()
                .map(|(light, group)| (*light, InstanceGroup { lighting: lighting(light, to_sun, ambient), ..group.clone() }))
                .collect()
        })
        .unwrap_or_default();
    let ranges: Vec<(&'static str, Arc<[Range<usize>]>)> = held
        .as_ref()
        .map(|(_, g, r)| g.iter().map(|(light, _)| *light).zip(r.iter().cloned()).collect())
        .unwrap_or_default();
    drop(held);
    // Built ground's light (`built_light`): `quick` instances and every
    // patch take the sun and the sky at each vertex's baked shares, under
    // the light that casts; `draft` stays flat.
    let balance = built_light::Balance::for_map(running.as_deref());
    let to_light = built_light::to_light(balance);
    let sky = balance.light(built_light::sky());
    let (patches, patch_items, grids, mut inlets) = crate::terrain_draw::frame(to_light, running.as_deref(), &all, terrain);
    let sections = patch_items.len();
    let gpu_revision = patches.as_ref().map(|g| g.rev);
    let mut items: Vec<Item> = out
        .iter()
        .filter(|(light, _)| *light == "quick")
        .filter_map(|(light, group)| {
            let model = group.set.models.first()?;
            let b = model.model.bounds.as_ref()?;
            Some(Item { key: Key::Group(light), model: Arc::clone(model), lattice: None, skirt: None, lo: b.min, hi: b.max })
        })
        .collect();
    let lit_groups = items.len();
    items.extend(patch_items);
    let (lights, reported) = built_light::frame(running.as_deref(), (map_epoch, mesh_rev, rev), &grids, &all, &items, to_light);
    let mut out: Vec<InstanceGroup> = out
        .into_iter()
        .map(|(light, mut group)| {
            if let Some(at) = items[..lit_groups].iter().position(|i| i.key == Key::Group(light)) {
                group.lighting.direction = to_light;
                group.built = Some(sky);
                group.lights = vec![ModelLight { model: 0, ..lights[at].clone() }];
            }
            group
        })
        .collect();
    let patch_group = patches.is_some().then_some(out.len());
    if let Some(mut group) = patches {
        if let Some(source) = out.iter().find(|g| !g.fixtures.is_empty()) {
            group.fixtures = Arc::clone(&source.fixtures);
        }
        group.built = Some(sky);
        group.lights = lights[lit_groups..].iter().enumerate().map(|(model, l)| ModelLight { model, ..l.clone() }).collect();
        out.push(group);
    }
    // The reports follow the bakes and the sky they draw under.
    let mut last = REPORTED.lock().unwrap_or_else(|e| e.into_inner());
    if reported || *last != Some(sky) {
        *last = Some(sky);
        let of = |key: &Key| built_light::report(key, &sky);
        agent::hot::patches::consumers().set_lights(items[lit_groups..].iter().filter_map(|i| match &i.key {
            Key::Patch(id) => Some((id.clone(), of(&i.key)?)),
            Key::Group(_) => None,
        }));
        instances::consumers().set_lights(items[..lit_groups].iter().filter_map(|i| match &i.key {
            Key::Group(light) => Some(((*light).to_owned(), of(&i.key)?)),
            Key::Patch(_) => None,
        }));
    }
    drop(last);
    // Each instance's and patch's vertices, for the paint-in.
    let mut pieces = Vec::new();
    for (group, (light, ranges)) in ranges.iter().enumerate() {
        let drawn = all.iter().filter(|i| i.light == *light).zip(ranges.iter());
        pieces.extend(drawn.map(|(i, range)| formation::Piece { id: &i.id, group, model: 0, vertices: range.clone(), instance: Some(i) }));
    }
    if let Some(group) = patch_group {
        for (model, item) in items[lit_groups..].iter().enumerate() {
            if let Key::Patch(id) = &item.key {
                let vertices = 0..item.model.model.vertices.len();
                pieces.push(formation::Piece { id, group, model, vertices, instance: None });
            }
        }
    }
    let player = mem.filter(|_| incursion).and_then(lamp::player);
    let forming = formation::frame(
        running.as_deref(),
        player.map(|(x, _)| x),
        player.is_some() && out.is_empty() && mem.is_some_and(game_core::incursion_menu::local_director),
        grids.keys().map(String::as_str),
        all.iter().map(|i| i.id.as_str()),
        &pieces,
        &mut out,
    );
    let drawn = formation::batch::frame(preview.as_ref(), running.as_deref(), &pieces, &mut out);
    if incursion {
        let lamp = player.and_then(|(_, lamp)| lamp);
        let seconds = projection::seconds();
        for group in out.iter_mut().filter(|g| g.built.is_some()) {
            group.lamp = lamp;
            group.formation.shape[3] = seconds;
        }
    }
    if !agent::hot::region::drawn(map_epoch, mesh_rev, sections, gpu_revision) {
        bodies::publish_instances(Vec::new());
        return 0;
    }
    bodies::publish_instances(out);
    if let Some((batch, ticks)) = preview.zip(drawn) {
        batch.drawn(ticks);
    }
    if let Some(slot @ 0..=4) = forming {
        inlets = crate::native_water_authored::inlets::without_slot(inlets, slot);
    }
    inlets
}

/// The sky the last reports were made under.
static REPORTED: Mutex<Option<BuiltLight>> = Mutex::new(None);

#[cfg(test)]
mod tests {
    use super::*;
    use agent::hot::instances::{Face as F, Hull};
    use native_render::gpu::Image;

    #[test]
    fn zanzibar_water_slopes_cross_signed_zero_before_filtering() {
        use crate::native_water_h2::{slope_texels, stacked};
        let format = tags::PixelFormat::V8U8;
        let desc = gfx::TextureDesc::new(assets::d3d_format(format, false).unwrap(), gfx::texture::TextureKind::D2, 2, 2, 1, 1);
        // Alternating (-1, 0) and (0, -1) on an almost-flat crest.
        let levels = assets::bitmap::decode_bytes(&desc, &[255, 0, 0, 255, 255, 0, 0, 255]).unwrap();
        let bump = water_bump(format, levels).unwrap();
        assert_eq!(&bump.rgba[..2], &[127, 128]);
        assert_eq!(&bump.rgba[4..6], &[128, 127]);
        let mips = stacked(bump.side, &[slope_texels(&bump)]);
        // Project the packed bytes through water.wgsl's ocean slope
        // range. Without the bias this one-step change spans -0.24..0.24.
        let slope = |c: u8| ((f32::from(c) - 128.) / 127. - 0.5) * 0.48;
        for pixel in mips.iter().flat_map(|m| m.chunks_exact(4)) {
            assert!(slope(pixel[0]).abs() < 0.002 && slope(pixel[1]).abs() < 0.002);
        }
    }

    fn one_box(material: &str, light: &str) -> Instance {
        let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| F { ring: vec![a, b, c, d], material: material.into() };
        Instance {
            id: "box".into(),
            light: light.into(),
            hulls: vec![Hull {
                faces: vec![
                    q([0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]),
                    q([0., 1., 0.], [1., 1., 0.], [1., 0., 0.], [0., 0., 0.]),
                    q([1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]),
                    q([0., 1., 0.], [0., 0., 0.], [0., 0., 1.], [0., 1., 1.]),
                    q([1., 1., 0.], [0., 1., 0.], [0., 1., 1.], [1., 1., 1.]),
                    q([0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]),
                ],
                planes: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_projection_uses_only_the_lens_corners_and_never_casts_a_shadow() {
        for (marker, channel) in [("incursion/bridge_projection", 13), ("incursion/relic_projection", 14)] {
            let mut lens = one_box("starter/forerunner_light", "quick");
            lens.hulls[0].faces[0].material = marker.into();
            let pane = one_box("starter/forerunner_glass", "quick");
            let mut built = groups(1, &[lens.clone(), pane], None, None, &|_| None);
            bind_surfaces(true, &mut built);
            let group = &built[0].1;
            let body = &group.set.models[0];
            assert_eq!(group.materials[usize::from(group.glazing.unwrap())], "starter/forerunner_glass");
            assert_eq!(caster_indices(body, group.glazing).len(), 30);
            assert_eq!(&*group.formation.spans, &[(0, 0..4, channel), (0, 4..24, 12)]);
            assert_eq!(body.model.vertices[0].uv, [-1., -1.]);
            assert_eq!(body.model.vertices[2].uv, [1., 1.]);
            assert!((body.model.vertices[2].position[2] - 1.84).abs() < 0.0001);
            assert_eq!(lens.hulls[0].faces[0].ring[2][2], 1.);
            let alone = groups(2, &[lens], None, None, &|_| None);
            let single = &alone[0].1;
            assert_eq!(caster_indices(&single.set.models[0], single.glazing).len(), 30);
        }
    }

    #[test]
    fn a_mixed_glass_hull_keeps_every_face_but_casts_only_its_frame() {
        let mut box_ = one_box("starter/forerunner_glass", "quick");
        box_.hulls[0].faces[0].material = "starter/forerunner_metal".into();
        let built = groups(1, &[box_], None, None, &|_| None);
        let group = &built[0].1;
        let model = &group.set.models[0];
        assert_eq!(group.materials[usize::from(group.glazing.unwrap())], "starter/forerunner_glass");
        assert_eq!(model.model.indices.len(), 36);
        assert_eq!(caster_indices(model, group.glazing).len(), 6);
        assert_eq!(caster_indices(model, None).len(), 36);
    }

    #[test]
    fn shelter_fabric_only_tags_matching_quick_faces_in_incursion() {
        let mut frame = one_box("starter/human_metal", "quick");
        let faces = &mut frame.hulls[0].faces;
        faces[0].material = "incursion/mesh".into();
        faces[2].material = "incursion/canvas".into();
        faces[5].material = "incursion/mesh".into();
        let mut gate = one_box("starter/forerunner_panel", "quick");
        gate.id = "live.0.web.1:0".into();
        let all = [frame, gate, one_box("incursion/canvas", "draft")];
        let mut built = groups(1, &all, None, None, &|_| None);
        let spans = |g: &[(&str, InstanceGroup)]| {
            g.iter().find(|(light, _)| *light == "quick").unwrap().1.formation.spans.clone()
        };
        bind_surfaces(false, &mut built);
        assert_eq!(&*spans(&built), &[(0, 24..48, 5)]);
        bind_surfaces(true, &mut built);
        assert_eq!(&*spans(&built), &[(0, 24..48, 5), (0, 0..4, 10), (0, 20..24, 10), (0, 8..12, 9)]);
        assert!(built.iter().find(|(light, _)| *light == "draft").unwrap().1.formation.spans.is_empty());
        assert_eq!(fabric_channel("incursion/mesh_trim"), None);
        assert_eq!(fabric_channel("starter/human_wall"), None);
    }

    #[test]
    fn sandstone_is_local_to_rock_faces_with_resolved_bases() {
        let all = [CLIFF, ROCK, "starter/human_wall", agent_proto::hot::BEACH_SAND]
            .map(|name| one_box(name, "quick"));
        let base = Image::solid([170, 140, 95, 255]);
        let grain = Image::from_rgba(2, 2, vec![151; 16], vec![vec![127; 4]]);
        for missing in [None, Some(CLIFF)] {
            let mut built = groups(1, &all, None, None, &|name| {
                (Some(name) != missing).then(|| base.clone())
            });
            let group = &mut built[0].1;
            bind_sandstone(group, &grain);
            let model = &group.set.models[0];
            assert_eq!(model.details.len(), if missing.is_none() { 2 } else { 1 });
            for (id, image) in &model.details {
                let name = group.materials[*id as usize].as_str();
                assert!(matches!(name, CLIFF | ROCK) && Some(name) != missing);
                assert_eq!(image, &grain);
            }
            assert!(model.bases.iter().all(|(_, image)| image == &base));
        }
    }

    #[test]
    fn cliff_hulls_share_the_ground_channel_without_tagging_the_structure() {
        let cliff = r"shad:scenarios\shaders\multi\halo\coagulation\blood_cliffs";
        assert_eq!(fabric_channel(cliff), None);
        let mut built = groups(1, &[
            one_box(cliff, "quick"),
            one_box("starter/human_wall", "quick"),
            one_box("starter/covenant_rock", "quick"),
            one_box(agent_proto::hot::BEACH_SAND, "quick"),
        ], None, None, &|_| None);
        bind_surfaces(false, &mut built);
        assert!(built[0].1.formation.spans.is_empty());
        bind_surfaces(true, &mut built);
        let mut spans = built[0].1.formation.spans.to_vec();
        spans.sort_by_key(|(_, r, _)| r.start);
        assert_eq!(spans, [(0, 0..24, 11), (0, 48..72, 11), (0, 72..96, 15)]);
    }

    #[test]
    fn the_recess_light_keeps_its_picture_and_only_emits_in_incursion() {
        let name = "starter/forerunner_light";
        assert_eq!(fabric_channel(name), None);
        let mut built = groups(1, &[one_box(name, "quick")], None, None, &|_| None);
        bind_surfaces(false, &mut built);
        assert!(built[0].1.formation.spans.is_empty());
        bind_surfaces(true, &mut built);
        assert_eq!(&*built[0].1.formation.spans, &[(0, 0..24, 12)]);
    }

    #[test]
    fn formation_ranges_follow_drawable_solids_across_a_gate_cut() {
        let make = |id: &str| Instance { id: id.into(), ..one_box("dev", "quick") };
        let mut empty = make("live.0.web.1:0");
        empty.hulls.clear();
        let mut all = vec![make("live.0.cut.7:0"), make("live.0.web.0:0"), empty, make("live.1.fork:0")];
        let spans = |all: &[Instance]| {
            let g = groups(1, all, None, None, &|_| None);
            g[0].1.formation.spans.clone()
        };
        assert_eq!(&*spans(&all), &[(0, 0..24, 1), (0, 24..48, 5), (0, 48..48, 5)]);
        all.remove(1);
        assert_eq!(&*spans(&all), &[(0, 0..24, 1), (0, 24..24, 5)]);
    }

    #[test]
    fn a_snapshot_with_one_box_draws_its_material() {
        let g: Vec<_> = groups(7, &[one_box("starter/human_floor", "quick")], Some([0.0, 0.0, 1.0]), None, &|_| None).into_iter().map(|(_, g)| g).collect();
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].rev, g[0].materials.as_slice()), (7, ["starter/human_floor".to_owned()].as_slice()));
        let model = &g[0].set.models[0].model;
        assert_eq!((model.draws.len(), model.draws[0].material, model.draws[0].index_count), (1, 0, 36));
        assert_eq!(g[0].set.bodies.len(), 1);
        assert_eq!(g[0].lighting.direction, [0.0, 0.0, 1.0], "lit by the level's sun");
    }

    #[test]
    fn each_light_model_is_a_group_and_draft_is_flat() {
        let mut flat = one_box("dev", "draft");
        flat.id = "flat".into();
        let g: Vec<_> = groups(1, &[one_box("dev", "quick"), flat], None, None, &|_| None).into_iter().map(|(_, g)| g).collect();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].lighting, Lighting::DEFAULT);
        assert_eq!(g[1].lighting.diffuse, 0.0);
        assert_eq!(g[1].lighting.ambient, [1.0; 3]);
        // No instance has a light of its own: `draft` draws its base map
        // whole on every face, and `quick` by the group's light alone.
        assert!(g.iter().all(|g| g.built.is_none() && g.lights.is_empty()), "the frame gives `quick` its light; `draft` takes none");
        assert_eq!(native_render::model_gpu::lit(&g[1].lighting, None, [0.3, -0.4, 0.5], None), [1.0; 3]);
        assert!(groups(1, &[], None, None, &|_| None).is_empty());
    }

    fn moved(mut i: Instance, by: [f32; 3]) -> Instance {
        for f in i.hulls.iter_mut().flat_map(|h| h.faces.iter_mut()) {
            for p in &mut f.ring {
                *p = [p[0] + by[0], p[1] + by[1], p[2] + by[2]];
            }
        }
        i
    }

    #[test]
    fn a_material_binds_the_base_map_of_its_starter_shader() {
        let starter = Starter::builtin().unwrap();
        let (path, maps) = shader_sources(&starter, "starter/human_floor", Some("bay")).unwrap();
        assert_eq!(path, r"scenarios\shaders\solo\spacestation\panel_floor_rubber");
        assert_eq!(maps, ["bay", "03a_oldmombasa"], "the level's map first, then the set's disc map");
        assert_eq!(shader_sources(&starter, "starter/human_floor", Some("03A_OldMombasa")).unwrap().1.len(), 1);
        let (path, _) = shader_sources(&starter, r"shad:scenarios\shaders\x\y", None).unwrap();
        assert_eq!(path, r"scenarios\shaders\x\y");
        assert!(shader_sources(&starter, "dev", None).is_none(), "dev is the ruler, not a shader");
        // The model's material carries the image it was loaded with, and a
        // material with none draws white.
        let image = Image::solid([10, 20, 30, 255]);
        let g = groups(1, &[one_box("starter/human_floor", "quick")], None, None, &|m| {
            (m == "starter/human_floor").then(|| image.clone())
        });
        assert_eq!(g[0].1.set.models[0].bases.len(), 1);
        assert_eq!(g[0].1.set.models[0].bases[0].0, 0);
        let none = groups(1, &[one_box("dev", "quick")], None, None, &|_| None);
        assert!(none[0].1.set.models[0].bases.is_empty());
        assert_ne!(group_rev(3, 0), group_rev(3, 1), "a load uploads the models again");
        assert_ne!(group_rev(3, 1), group_rev(4, 1));
    }

    #[test]
    fn field_paint_preserves_luma_detail_and_alpha_only_on_incursion_instance_panels() {
        let base = Image::from_rgba(3, 1, vec![30, 40, 60, 7, 60, 80, 120, 21, 90, 120, 180, 33], Vec::new());
        let map = r"levels\Incursion.map";
        let mut cache = ImageCache::default();
        for (running, role) in [
            (map, FIELD_PANEL), ("ascension", FIELD_PANEL), (map, "starter/human_floor"),
            (map, "starter/human_metal"), (map, "starter/human_trim"), (map, "starter/human_concrete"),
            (map, "starter/forerunner_panel"), (map, "shad:nm_panel_bluegrey"),
        ] {
            let key = (running.to_owned(), role.to_owned());
            assert!(cache.begin(&key));
            assert!(cache.complete(key, Slot::resolved(running, role, Some(base.clone()))));
            cache.publish(None);
            assert_eq!(cache.image(running, role, false).unwrap(), base, "terrain");
            let bound = cache.image(running, role, true).unwrap();
            if running == map && role == FIELD_PANEL {
                assert_eq!(&bound.rgba[4..8], &[91, 95, 69, 21]);
                assert!(bound.rgba[0] < 91 && bound.rgba[8] > 91);
                assert_eq!((bound.rgba[3], bound.rgba[11]), (7, 33));
            } else {
                assert_eq!(bound, base);
            }
        }
    }

    #[test]
    fn incursion_binds_the_kit_on_its_first_draw_and_prefers_local_shaders() {
        let starter = Starter::builtin().unwrap();
        let level = "incursion";
        let wall = starter.picks["forerunner_wall"].as_deref().unwrap();
        let panel = starter.picks["human_wall"].as_deref().unwrap();
        let mut donor_reads = 0;
        let pictures = incursion_pictures(&starter, level, |source, path| {
            if source == level {
                return (path == wall).then(|| Image::solid([10, 0, 0, 255]));
            }
            if path == panel {
                assert_eq!(source, "03a_oldmombasa");
                return Some(Image::solid([64, 80, 110, 255]));
            }
            if source == "zanzibar" {
                assert_eq!(format!("shad:{path}"), agent_proto::hot::BEACH_SAND);
                return Some(Image::solid([176, 158, 114, 255]));
            }
            assert_eq!(source, "08a_deltacliffs");
            assert_ne!(path, wall);
            donor_reads += 1;
            Some(Image::solid([20, 0, 0, 255]))
        });
        assert_eq!(donor_reads, 7);
        let all = ["wall", "panel", "trim", "metal", "floor", "tech", "light", "glass"]
            .map(|role| one_box(&format!("starter/forerunner_{role}"), "quick"));
        let mut cache = ImageCache::default();
        let floor = (level.to_owned(), "starter/forerunner_floor".to_owned());
        let wall_key = (level.to_owned(), "starter/forerunner_wall".to_owned());
        assert!(cache.begin(&floor));
        assert!(!cache.begin(&floor), "a second request shares the in-flight read");
        assert!(cache.begin(&wall_key));
        // The wall read ends before the BSP is drawn, the floor read after.
        assert!(cache.complete(wall_key, Slot::Ready(None)));
        let revision = cache.publish(Some(Preload { pictures, water: None }));
        assert_eq!(revision, 1);
        assert_eq!(cache.image(level, agent_proto::hot::BEACH_SAND, false).unwrap().rgba, [176, 158, 114, 255]);
        assert!(!cache.begin(&floor), "terrain reuses the preloaded floor");
        let panels = groups(group_rev(1, revision), &[one_box(FIELD_PANEL, "quick")], None, None,
            &|name| cache.image(level, name, true));
        assert_eq!(panels[0].1.set.models[0].bases[0].1.rgba, [91, 95, 69, 255]);
        assert_eq!(cache.image(level, FIELD_PANEL, false).unwrap().rgba, [64, 80, 110, 255]);
        let first = groups(group_rev(1, revision), &all, None, None, &|name| cache.image(level, name, true));
        let bases = &first[0].1.set.models[0].bases;
        assert_eq!(bases.len(), all.len());
        for (index, image) in bases {
            let material = &first[0].1.materials[usize::from(*index)];
            assert_eq!(image.rgba[0], if material == "starter/forerunner_wall" { 10 } else { 20 });
        }
        assert!(!cache.complete(floor.clone(), Slot::Ready(None)));
        assert!(!cache.complete(floor.clone(), Slot::Ready(Some(Image::solid([99; 4])))));
        use sim_collision::patches::{Grid, SAMPLES};
        let patches = [agent::hot::patches::Patch {
            id: "road".into(),
            grid: Arc::new(Grid::new([0, 0], 0, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap()),
            materials: vec![floor.1],
            weights: None,
            solid: true,
            reveal: 1.0,
        }];
        let mut meshes = crate::terrain_draw::Meshes::default();
        assert!(meshes.refresh(1, cache.revision, &patches, &|name| cache.image(level, name, false)));
        let (ground, _) = meshes.group(group_rev(1, cache.revision), &patches, [0., 0., 1.], 0);
        assert!(ground.formation.spans.is_empty());
        assert_eq!(ground.rev, first[0].1.rev);
        assert_eq!(ground.set.models[0].bases[0].1.rgba[0], 20);
        assert_eq!(cache.publish(None), revision, "late reads cannot trigger a new upload");
    }

    #[test]
    fn a_worker_finishing_between_instance_and_terrain_reads_waits_for_the_next_frame() {
        let mut cache = ImageCache::default();
        let key = ("level".to_owned(), "face".to_owned());
        assert!(cache.begin(&key));
        let revision = cache.publish(None);
        assert!(cache.complete(key, Slot::Ready(Some(Image::solid([42; 4])))));
        assert_eq!(cache.revision, revision);
        assert!(cache.image("level", "face", true).is_none());
        assert_eq!(cache.publish(None), revision + 1);
        assert_eq!(cache.image("level", "face", true).unwrap().rgba[0], 42);
    }

    #[test]
    fn beach_sand_uses_the_exposed_part_of_its_atlas_only() {
        let path = agent_proto::hot::BEACH_SAND.strip_prefix("shad:").unwrap();
        let mut pixels = [40, 35, 29, 255].repeat(18);
        pixels.extend([190, 160, 130, 0, 210, 180, 150, 255]);
        assert_eq!(detail_tint(path, &pixels), Some([200., 170., 140.].map(|c| c / 255.)));
        assert_eq!(detail_tint("other", &pixels), mean_colour(&pixels));
        assert_eq!(detail_tint(path, &[]), None);
    }

    #[test]
    fn a_detail_is_tinted_by_twice_its_base_maps_mean_colour() {
        assert_eq!(mean_colour(&[]), None);
        let mean = mean_colour(&[255, 0, 0, 9, 0, 255, 0, 9]).unwrap();
        assert_eq!(mean, [0.5, 0.5, 0.0]);
        let detail = Image::from_rgba(2, 1, vec![100, 100, 100, 7, 200, 40, 255, 8], vec![vec![150, 70, 178, 9]]);
        // Twice a mean of a half leaves the detail as it is; a darker base
        // darkens it, a brighter one stops at white. Alpha is kept.
        assert_eq!(tinted(&detail, [0.5; 3]).rgba, detail.rgba);
        let warm = tinted(&detail, [0.75, 0.25, 0.0]);
        assert_eq!(warm.rgba, vec![150, 50, 0, 7, 255, 20, 0, 8]);
        assert_eq!(warm.mips, vec![vec![225, 35, 0, 9]]);
        assert_eq!((warm.width, warm.height), (2, 1));
    }

    #[test]
    fn a_detail_blend_shader_draws_its_first_detail_and_any_other_its_base_map() {
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        // Coagulation's ground (`h2 shader coagulation ...\coag_ground`).
        let ground = names(&[
            r"scenarios\bitmaps\detail_maps\nature\ground\dirt_pebble_bmp",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_ground",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_grass",
            r"scenarios\bitmaps\detail_maps\nature\ground\dirt_pebble",
            r"shaders\default_bitmaps\bitmaps\default_detail",
        ]);
        let blend = r"shaders\shader_templates\opaque\tex_bump_detail_blend_detail";
        assert_eq!(picture_index(blend, &ground), Some((2, true)), "the grass, not the level-wide tint");
        assert_eq!(picture_index(r"shaders\shader_templates\opaque\tex_bump", &ground), Some((1, false)));
        // Its cliffs: a plain template keeps its base map.
        let cliffs = names(&[
            r"scenarios\bitmaps\multi\halo\coagulation\coag_cliffs_bump",
            r"rasterizer\default_2d",
            r"scenarios\bitmaps\multi\halo\coagulation\coag_cliffs",
            r"scenarios\bitmaps\detail_maps\nature\rock\sandstone",
        ]);
        assert_eq!(picture_index(r"shaders\shader_templates\opaque\tex_bump", &cliffs), Some((2, false)));
        // A blend with nothing after its base map keeps the base map.
        let alone = names(&[r"a\b\ground", r"shaders\default_bitmaps\bitmaps\default_detail", r"rasterizer\linear_corner_fade"]);
        assert_eq!(picture_index(blend, &alone), Some((0, false)));
        assert_eq!(picture_index(blend, &names(&["", r"a\b_bump"])), None, "no base map, no picture");
    }

    #[test]
    fn quick_takes_the_levels_ambient_and_falls_back_to_the_model_default() {
        let lit = lighting("quick", Some([0.0, 0.0, 1.0]), Some([0.2, 0.3, 0.4]));
        assert_eq!(lit.ambient, [0.2, 0.3, 0.4]);
        assert_eq!((lit.direction, lit.diffuse), ([0.0, 0.0, 1.0], Lighting::DEFAULT.diffuse));
        assert_eq!(lighting("quick", None, None), Lighting::DEFAULT);
        assert_eq!(lighting("draft", None, Some([0.2; 3])).ambient, [1.0; 3], "draft stays flat");
        let g = groups(1, &[one_box("dev", "quick")], None, Some([0.2, 0.3, 0.4]), &|_| None);
        assert_eq!(g[0].1.lighting.ambient, [0.2, 0.3, 0.4]);
    }

    #[test]
    fn every_group_draws_with_the_depth_offset_that_beats_coplanar_structure() {
        let g = groups(1, &[one_box("dev", "quick"), one_box("dev", "draft")], None, None, &|_| None);
        assert_eq!(g.len(), 2);
        for (_, group) in g {
            assert_eq!(group.depth_offset, Some(instance_models::DEPTH_OFFSET));
        }
    }

    #[test]
    fn each_part_has_its_own_box_not_the_groups_sphere() {
        let near = one_box("dev", "quick");
        let far = moved(one_box("dev", "quick"), [100.0, 0.0, 0.0]);
        let g = groups(1, &[near, far], None, None, &|_| None);
        let parts = &g[0].1.set.models[0].parts;
        assert_eq!(parts.len(), 2, "a part per instance");
        let mut boxes: Vec<_> = parts.iter().map(|p| (p.min, p.max)).collect();
        boxes.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        assert_eq!(boxes[0], ([0.0; 3], [1.0; 3]));
        assert_eq!(boxes[1], ([100.0, 0.0, 0.0], [101.0, 1.0, 1.0]));
        assert!(g[0].1.set.bodies[0].sphere.1 > 50.0, "the group's one sphere spans both");
    }

    #[test]
    fn the_first_frame_turns_the_drawn_switch_on() {
        // The one test that publishes: it owns the global set and switch.
        instances::consumers().set_drawn(false);
        frame();
        assert!(instances::consumers().drawn());
        assert!(bodies::instances_registered());
        instances::consumers().set_drawn(false);
    }
}
