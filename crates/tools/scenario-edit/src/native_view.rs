//! The viewport's world on the game's renderer (docs/apps/studio/frame.md,
//! "One World"): one BSP loaded with `native_render::load::load_world`,
//! built as the game builds it (`native_render::level_world::GameWorld`)
//! and drawn by the game's world stage (`level_world::GameWorldDraw`), with
//! the world layers 1, 5, 7, 8, 15 and 20 in their own translated passes
//! ([`NativeLayers`]). The Lighting menu's looks are the game renderer's
//! own views ([`Lighting::debug_mode`]): Flat and Lightmap only draw the
//! same world through the renderer's debug pass
//! (`level_world::encode_debug`), Collision draws the collision BSP in its
//! place. Nothing else draws the level: a BSP the game's world cannot draw
//! is a named gap ([`NativeWorld::gap`]).
use crate::geometry::{Camera, Marker};
use assets::ResourceFiles;
use gfx::dxt::BcKind;
use map::{Map, TagId};
use native_render::camera::RenderCamera;
use native_render::cull::CullStats;
use native_render::frame_graph::targets::{ACCUMULATION, COLOUR_FORMAT, DEPTH_FORMAT, GUEST, Target};
use native_render::debug_mode::DebugMode;
use native_render::gpu::{DepthRule, GpuWorld, Image, PassStencil, PassViewport};
use native_render::instances::ObjectInput;
use native_render::layers_load::{self, LayersView, StaticLayer};
use native_render::load;
use native_render::model::{Model, NodeMatrix};
use native_render::model_gpu::GpuModels;
use native_render::program::{GAME_VIEW_GIVEN, ViewFog, ViewInputs};
use native_render::stage_images::{StageDecoder, StageImages};
use native_render::world::{LightmapKey, Owner, World, WorldDraw, WorldVertex, keep_draws};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek};
use std::sync::Arc;

/// Supplies the same baked property waves used by the game before planning
/// the level's layers. The retail shader property evaluator at 0x0001b230
/// calls 0x0013b390. Its periodic sampler at 0x0017c900 indexes 1024-byte
/// tables from 0x00468d48, including waves 9 and 10 (0x0046b148 and
/// 0x0046b548). The known procedural tables in the slab validate the image.
pub fn install_wave_tables(xbe: &xbe::Xbe<'_>) -> Result<(), String> {
    use tags::effects::function::Tables;
    let slab = xbe
        .bytes_at(Tables::ENGINE_SLAB.start, Tables::ENGINE_SLAB.len())
        .map_err(|e| format!("the property wave tables do not read: {e}"))?;
    Tables::install_engine_slab(slab).map_err(|e| format!("the property wave tables are invalid: {e}"))
}

/// The 256 ARGB words the disc executable supplies for the device's default palette.
#[derive(Clone, Debug)]
pub struct ScenePalette([u32; 256]);

impl From<[u32; 256]> for ScenePalette {
    fn from(words: [u32; 256]) -> Self {
        Self(words)
    }
}

impl ScenePalette {
    /// Read the palette copied at startup from the open source's Xbox image
    /// (`tags::lighting::scene_palette`, which the light bake reads too).
    pub fn read(xbe: &xbe::Xbe<'_>) -> Result<Self, String> {
        tags::lighting::scene_palette(|va, len| xbe.bytes_at(va, len).ok()).map(Self)
    }

    /// The 256 ARGB words.
    pub fn words(&self) -> &[u32; 256] {
        &self.0
    }

    /// Decodes a stage's bitmap by these palettes.
    pub fn decoder(palette: Option<&Self>) -> StageDecoder {
        StageDecoder::new(Self::stage_palettes(palette))
    }

    /// The palettes the scene binds at stages 0 to 3: `0x15b70` sets the
    /// default on every stage; structure draws can replace stage 3 at
    /// `0x4d416` with the current lightmap's palette.
    pub fn stage_palettes(palette: Option<&Self>) -> native_render::stage_images::StagePalettes {
        let entries = palette.map(|p| p.0.to_vec());
        [entries.clone(), entries.clone(), entries, None]
    }
}

/// The source executable's object stream formats
/// (`native_render::object_streams::STREAM_FORMATS`), `None` when they
/// do not read.
pub fn stream_formats(xbe: &xbe::Xbe<'_>) -> Option<native_render::object_streams::StreamFormats> {
    use native_render::object_streams::{STREAM_FORMATS, STREAM_FORMAT_SIZE, STREAM_TYPES};
    let bytes = xbe.bytes_at(STREAM_FORMATS, STREAM_TYPES * STREAM_FORMAT_SIZE).ok()?;
    Some(native_render::object_streams::StreamFormats::from_bytes(bytes))
}

/// The source executable's object input defaults
/// (`scene_extract::layout::object_lighting::defaults_from_image`).
pub fn object_defaults(xbe: &xbe::Xbe<'_>) -> Option<scene_extract::layout::object_lighting::Defaults> {
    scene_extract::layout::object_lighting::defaults_from_image(|va, len| xbe.bytes_at(va, len).ok().map(<[u8]>::to_vec))
}

/// The source executable's sky constants
/// (`scene_extract::layout::sky_rows::SkyConstants::read`).
pub fn sky_constants(xbe: &xbe::Xbe<'_>) -> Result<scene_extract::layout::sky_rows::SkyConstants, String> {
    scene_extract::layout::sky_rows::SkyConstants::read(|va, len| xbe.bytes_at(va, len).ok().map(<[u8]>::to_vec))
}

/// What the viewport's world shows (the Lighting menu): the game's picture
/// or one of the game renderer's own views of the level, each drawn by the
/// game's renderer with its camera, depth and post.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lighting {
    /// The game's picture: the world's programs, layers, lightmap and sun.
    #[default]
    Game,
    /// The renderer's flat view (`debug_mode` `flat`): each surface's base
    /// colour, unlit: geometry in dark places.
    Flat,
    /// The renderer's lightmap view (`debug_mode` `lightmap`): the
    /// lightmap alone.
    LightmapOnly,
    /// The renderer's texel-density view (`debug_mode` `lightmap_density`):
    /// lightmap texels a world unit as a colour ramp, with the texel grid
    /// near the camera.
    LightmapDensity,
    /// The level's collision BSP, drawn by the collision stage in place of
    /// the world (`level_frame::collision`).
    Collision,
}

impl Lighting {
    pub const ALL: [Self; 5] = [Self::Game, Self::Flat, Self::LightmapOnly, Self::LightmapDensity, Self::Collision];

    /// The menu's name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Game => "Game",
            Self::Flat => "Flat",
            Self::LightmapOnly => "Lightmap only",
            Self::LightmapDensity => "Texel density",
            Self::Collision => "Collision",
        }
    }

    /// The id the socket API and the saved layout use.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Flat => "flat",
            Self::LightmapOnly => "lightmap",
            Self::LightmapDensity => "lightmap_density",
            Self::Collision => "collision",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    /// Whether this is one of the debug views (Flat, Lightmap only,
    /// Collision) rather than the game's lit picture.
    pub const fn is_debug(self) -> bool {
        !matches!(self, Self::Game)
    }

    /// The game renderer's debug mode this look draws the world and the
    /// objects in (`native_render::debug_mode`, set for the frame by the
    /// host): Game the programs (`lit`), Flat `flat`, Lightmap only
    /// `lightmap`. Collision draws no world, and its objects lit.
    pub const fn debug_mode(self) -> DebugMode {
        match self {
            Self::Game | Self::Collision => DebugMode::Lit,
            Self::Flat => DebugMode::Flat,
            Self::LightmapOnly => DebugMode::Lightmap,
            Self::LightmapDensity => DebugMode::LightmapDensity,
        }
    }

    /// Whether the world's BSPs draw in this look: all but Collision, whose
    /// collision stage draws the level instead.
    pub const fn draws_world(self) -> bool {
        !matches!(self, Self::Collision)
    }
}

/// `rgba` (`width` by `height`) with `mips` further levels, each a box
/// filter of the one before (rounded to nearest, an odd edge repeating
/// its last row or column); `None` when `rgba` is not that size.
pub fn box_chain(width: u32, height: u32, rgba: &[u8], mips: usize) -> Option<Image> {
    if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
        return None;
    }
    let mut levels: Vec<Vec<u8>> = Vec::with_capacity(mips);
    let (mut w, mut h) = (width as usize, height as usize);
    for _ in 0..mips {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let prev: &[u8] = levels.last().map_or(rgba, Vec::as_slice);
        let mut next = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                let xs = [(x * 2).min(w - 1), (x * 2 + 1).min(w - 1)];
                let ys = [(y * 2).min(h - 1), (y * 2 + 1).min(h - 1)];
                for c in 0..4 {
                    let sum: u32 = ys
                        .iter()
                        .flat_map(|&yy| xs.iter().map(move |&xx| (yy, xx)))
                        .map(|(yy, xx)| u32::from(prev[(yy * w + xx) * 4 + c]))
                        .sum();
                    next.push(((sum + 2) / 4) as u8);
                }
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    Some(Image::from_rgba(width, height, rgba.to_vec(), levels))
}

/// `image` with every level as blocks of `format` too, as a texture of a
/// compressed bitmap takes it (`GpuWorld::rewrite_image`). Any other format
/// leaves it as it is.
fn blocked(image: Image, format: wgpu::TextureFormat) -> Image {
    let kind = match format {
        wgpu::TextureFormat::Bc1RgbaUnorm => BcKind::Bc1,
        wgpu::TextureFormat::Bc2RgbaUnorm => BcKind::Bc2,
        wgpu::TextureFormat::Bc3RgbaUnorm => BcKind::Bc3,
        _ => return image,
    };
    let (width, height) = (image.width as usize, image.height as usize);
    let levels = std::iter::once(&image.rgba)
        .chain(&image.mips)
        .enumerate()
        .map(|(n, rgba)| blocks_of(kind, (width >> n).max(1), (height >> n).max(1), rgba))
        .collect();
    image.with_blocks(format, levels)
}

/// `rgba` (`w` by `h`) in 4 by 4 blocks, one past an edge repeating its last
/// row and column.
fn blocks_of(kind: BcKind, w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    (0..h)
        .step_by(4)
        .flat_map(|y| (0..w).step_by(4).map(move |x| (x, y)))
        .flat_map(|(x, y)| assets::encode::encode_block(kind, &std::array::from_fn(|i| at(x + i % 4, y + i / 4))))
        .collect()
}

/// The depth rule the editor's models and overlays write: view depth over
/// the far plane floored to D24's step, the W-buffer the game's world
/// programs and its debug pass (`world.wgsl`) store ([`depth_of`]), so a
/// surface drawn over the level at the level's depth passes its depth test.
pub const DEPTH_RULE: DepthRule = DepthRule {
    full_scale: native_render::camera::D24_SCALE,
    floor: true,
};

/// The depth [`DEPTH_RULE`] stores for world point `p` seen by `camera`.
pub fn depth_of(camera: &RenderCamera, p: [f32; 3]) -> f32 {
    native_render::camera::w_depth(camera.depth_of(p), camera.far, DEPTH_RULE.full_scale)
}

/// The editor's camera as the renderer's, for a `size` (width, height)
/// target. Its view-projection is the editor's ([`Camera::view_proj`]).
pub fn render_camera(camera: &Camera, [width, height]: [u32; 2]) -> RenderCamera {
    let [forward, _, up] = camera.basis();
    let (near, far) = camera.near_far();
    let side = |v: u32| v.clamp(1, i16::MAX as u32) as i16;
    RenderCamera {
        position: camera.eye(),
        forward,
        up,
        fov: camera.fov_y,
        projection_xy: None,
        viewport: [0, 0, side(height), side(width)],
        near,
        far,
    }
}

/// The view constants the editor's world passes take for `camera` on a
/// `size` target: every register a game view's setup uploads
/// (`program::GAME_VIEW_GIVEN`): the camera's projection rows
/// (`ViewInputs::from_camera`), `0x00012fa0`'s block `c[4..11]` for it
/// (`ViewInputs::with_game_view_block`) and the fog ramps `c[12..17]`
/// `0x00025a10` makes from `fog` (`ViewInputs::with_view_fog`).
pub fn editor_view_inputs(
    camera: &RenderCamera,
    size: (u32, u32),
    fog: &ViewFog,
) -> ViewInputs {
    // Projection uses the editor lens. Window coordinates (including target
    // 1's texel addresses) use the guest viewport even on a resized target.
    let guest_camera = RenderCamera {
        viewport: [0, 0, GUEST.1 as i16, GUEST.0 as i16],
        ..*camera
    };
    let mut inputs = ViewInputs::from_camera(camera, GUEST)
        .with_game_view_block(&guest_camera)
        .with_view_fog(fog, camera);
    inputs.size = size;
    inputs
}

/// A map's raw resources for the loader.
pub struct Files<'a>(pub &'a mut ResourceFiles);

impl tags::geometry::RawSource for Files<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.0
            .read(pointer.file, pointer.offset, size)
            .map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

/// What the viewport's world counts ([`NativeLoad::stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeStats {
    pub draws: usize,
    pub batches: usize,
    pub materials: usize,
    pub lightmap_pages: usize,
    /// Draws left out: no base map decoded.
    pub untextured: usize,
    /// Lit draws whose lightmap page did not decode: drawn, with a white
    /// page in its place (`NativeLoad::new`).
    pub pageless: usize,
    /// Sections that did not decode.
    pub failed_sections: u32,
}

/// One BSP's world and its decoded images, on the CPU: uploaded once for
/// every Lighting look ([`NativeWorld::new`]).
#[derive(Clone, Debug)]
pub struct NativeLoad {
    pub bsp: TagId,
    world: World,
    base: HashMap<u16, Image>,
    /// The bitmap each material's base map came from
    /// ([`NativeLoad::read`]; none for a load built from images), so the
    /// viewport follows a painted bitmap ([`NativeWorld::repaint_base`]).
    base_bitmaps: HashMap<u16, TagId>,
    pages: HashMap<LightmapKey, Image>,
    /// Draw and index offset per lightmapped triangle. Built on the first
    /// placement sample and shared by every subsequent view of this BSP.
    floor: std::sync::OnceLock<crate::scene::FloorGrid<(usize, usize)>>,
    stats: NativeStats,
    /// Why the lightmap did not read, when it did not.
    pub lightmap_error: Option<String>,
    /// The world layers, when the BSP was read from a map
    /// ([`NativeLoad::read`]).
    layers: Option<Arc<NativeLayers>>,
    /// The parts the last [`NativeWorld`] made from this load leaves out,
    /// as `layer N: material M: cause` with how many: found when it binds
    /// its sets and when it first draws them ([`NativeLoad::parts_refused`]).
    gpu_refused: Arc<std::sync::Mutex<BTreeMap<String, usize>>>,
    /// The world as the game builds it (`native_render::level_world`):
    /// what every look draws, through the game's world programs or its
    /// debug pass. `None` for a load built from images.
    game: Option<Arc<native_render::level_world::GameWorld>>,
    /// Our bake of the BSP as the game's loader takes it
    /// (`level_light::relight::level_bake`; [`NativeLoad::take_bake`]):
    /// the Game mode binds it, else the no-bake path.
    bake: Option<native_render::level_world::Baked>,
    /// What [`NativeLoad::take_bake`] found: the source (`bundle`,
    /// `stale`, `retail`) and why, for `view.stats`.
    bake_note: Option<(String, String)>,
    /// The BSP's structure checksum, which its bake is keyed by.
    checksum: Option<u32>,
    /// The scenario's BSP index it was read from.
    index: Option<usize>,
    /// It is drawn by its base maps and pages alone
    /// ([`sketch::Shape::sketch`]).
    sketch: bool,
    /// It has some of the BSP's parts, and another load the rest
    /// ([`sketch::Shape::dressed`]).
    some: bool,
    /// It is the game's world alone, over loads that draw its other layers and
    /// its other looks ([`live::Live`]).
    live: bool,
    /// Each material's shader, by its tag path; none for a load built from
    /// images.
    names: Arc<[String]>,
}

/// The light on a level's floors ([`NativeLoad::level_light`]), kept
/// without the images and the materials the loads hold.
#[derive(Clone, Debug, Default)]
pub struct LevelLights(Vec<NativeLoad>);

impl LevelLights {
    /// The lights of `loads`, indexed here so no later sample waits for it.
    pub fn of(loads: &[NativeLoad]) -> Self {
        Self::indexed(loads.iter().map(NativeLoad::floors).collect())
    }

    /// [`Self::of`] for BSPs that are drawn as sketches
    /// ([`sketch::Shape::plain_sketch`]), whose pages are not as they are
    /// stored. `images` has their base maps.
    pub fn of_shapes(shapes: &[sketch::Shape], images: &HashMap<TagId, Image>) -> Self {
        Self::indexed(shapes.iter().map(|shape| shape.floors(images)).collect())
    }

    fn indexed(floors: Vec<NativeLoad>) -> Self {
        let lights = Self(floors);
        lights.at([0.0; 3]);
        lights
    }

    /// The light under `p` and the way it comes from.
    pub fn at(&self, p: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
        NativeLoad::level_light(&self.0, p)
    }

    /// The highest floor under `p`, as the game samples it for an object.
    pub fn sample(&self, p: [f32; 3]) -> Option<FloorSample> {
        NativeLoad::level_floor(&self.0, p)
    }
}

/// A floor as the game samples it to light an object: colours as they are
/// stored, 0 to 1, with no conversion to linear light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorSample {
    /// The lightmap page's texel, the one the game reads
    /// ([`game_texel`]).
    pub page: [f32; 3],
    /// The base map's texel, as fine as the load holds it.
    pub base: [f32; 3],
    /// The lighting vector: toward the light, longer the more of the light
    /// comes from one way.
    pub way: [f32; 3],
}

/// Where a ray down from an object meets the level
/// ([`NativeLoad::floor_under`]).
struct Floor<'a> {
    z: f32,
    draw: &'a WorldDraw,
    page: &'a Image,
    corners: [&'a WorldVertex; 3],
    /// How much of each corner is at the point.
    shares: [f32; 3],
}

impl Floor<'_> {
    fn mix<const N: usize>(&self, of: impl Fn(&WorldVertex) -> [f32; N]) -> [f32; N] {
        let each = self.corners.map(of);
        std::array::from_fn(|k| (0..3).map(|c| self.shares[c] * each[c][k]).sum())
    }

    /// The page's texel, as stored.
    fn page_texel(&self) -> [u8; 3] {
        nearest(self.page, self.mix(|v| v.lightmap_uv).map(|v| v.clamp(0.0, 1.0)))
    }
}

/// The texel the game's object sample reads of a lightmap page at `uv`
/// (`0x001362b0`): the nearest to `uv` less half a texel, its place in the
/// page then taken as a row and a column of a page that is stored swizzled
/// (`0x00136140` on the locked texture, whose swizzle flag is never set). So
/// it is another texel of the same page than the one that is drawn there,
/// and an object in a shadow may take the light of a lit place
/// (`engine::sim_lightmap::sample::texture`).
fn game_texel(image: &Image, uv: [f32; 2]) -> [u8; 3] {
    let (w, h) = (image.width, image.height);
    if !w.is_power_of_two() || !h.is_power_of_two() {
        return nearest(image, uv.map(|v| v.clamp(0.0, 1.0)));
    }
    let axis = |t: f32, n: u32| (n as f32 * t - 0.5).round_ties_even() as i32 as u32 & (n - 1);
    let [x, y] = unswizzled(axis(uv[1], h) * w + axis(uv[0], w), [w, h]);
    let at = (y * w + x) as usize * 4;
    [0, 1, 2].map(|k| image.rgba[at + k])
}

/// The column and row of the texel stored `index`th in a swizzled image of
/// `size`, each a power of two (`0x000358d0` the other way): the bits of the
/// two in turn, the column's first, as many as the shorter side has, and the
/// longer side's rest above them.
fn unswizzled(index: u32, [w, h]: [u32; 2]) -> [u32; 2] {
    let bits = w.ilog2().min(h.ilog2());
    let every_other = |v: u32| (0..bits).fold(0, |out, b| out | (v >> (2 * b) & 1) << b);
    let rest = (index >> (2 * bits)) << bits;
    let [x, y] = [every_other(index), every_other(index >> 1)];
    if w > h { [x | rest, y] } else { [x, y | rest] }
}

/// The texel of `image` at `uv`, each 0 to 1. The image is not empty.
fn nearest(image: &Image, uv: [f32; 2]) -> [u8; 3] {
    let (w, h) = (image.width as usize, image.height as usize);
    let x = ((uv[0] * w as f32) as usize).min(w - 1);
    let y = ((uv[1] * h as f32) as usize).min(h - 1);
    let at = (y * w + x) * 4;
    [0, 1, 2].map(|k| image.rgba[at + k])
}

/// A texel of a retail lightmap page ([`NativeLoad::page_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageAt {
    pub key: LightmapKey,
    /// The page's coordinates there, 0 to 1.
    pub uv: [f32; 2],
    pub size: [usize; 2],
    pub texel: [usize; 2],
    /// The texel through its palette, as the game samples it: 0 to 1.
    pub stored: [f32; 3],
}

impl NativeLoad {
    /// The screen fog's ramp ([`NativeLayers::fog_ramp`]); `ramp_unread` for a
    /// load with no layers.
    pub fn fog_ramp(&self) -> Result<&Image, String> {
        self.layers.as_ref().ok_or("ramp_unread")?.fog_ramp()
    }

    /// Load BSP `index` of the scenario with its base maps and pages.
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        index: usize,
    ) -> Result<Self, String> {
        Self::read_with_palette(map, files, index, None)
    }

    fn read_with_palette<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        index: usize,
        palette: Option<&ScenePalette>,
    ) -> Result<Self, String> {
        let shape = sketch::Shape::read(map, files, index)?;
        Ok(Self::of_shape(map, files, shape, palette, &sketch::Decoded::default()))
    }

    /// The game's world of `shape`, with what `decoded` holds of its images
    /// and the rest decoded here.
    fn of_shape<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shape: sketch::Shape,
        palette: Option<&ScenePalette>,
        decoded: &sketch::Decoded,
    ) -> Self {
        let game_pages = shape.game_pages();
        let sketch::Shape { index, loaded, pages, base: mut base_bitmaps, names, .. } = shape;
        let mut base = HashMap::new();
        base_bitmaps.retain(|&m, &mut bitmap| {
            let image = decoded.base.get(&bitmap).cloned().or_else(|| load::decode_first(map, files, bitmap));
            image.is_some_and(|image| base.insert(m, image).is_none())
        });
        let decoder = || {
            let mut decoder = ScenePalette::decoder(palette);
            if let Some(stages) = &decoded.stages {
                decoder.share(Arc::clone(stages));
            }
            decoder
        };
        // Layers 1, 5, 7, 8, 15 and 20; layer 3 is the game's world below
        // (its own compile is the Shader tab's alone).
        let layers = NativeLayers::read_for_scene(
            map,
            files,
            &loaded.shaders,
            &loaded.world,
            &pages,
            loaded.lightmap_bitmap.is_none(),
            &loaded.per_vertex_placements,
            0.0,
            decoder(),
            false,
        );
        // The game's world, compiled and kept as the game's load keeps it.
        let game = native_render::level_world::GameWorld::read(
            map,
            files,
            index,
            loaded.world.clone(),
            &loaded.shaders,
            loaded.lightmap_bitmap.is_some(),
            &loaded.per_vertex_placements,
            game_pages,
            &mut decoder(),
        );
        let mut out = Self::new(loaded.bsp, loaded.world, base, pages);
        out.base_bitmaps = base_bitmaps;
        out.layers = Some(Arc::new(layers));
        out.game = Some(Arc::new(game));
        out.stats.failed_sections = loaded.failed_sections;
        out.checksum = Some(loaded.checksum);
        out.index = Some(index);
        out.lightmap_error = loaded.lightmap_error;
        out.names = names;
        out
    }

    /// The same BSP by its base maps and pages alone, for a picture while the
    /// game's world is uploaded again.
    pub fn sketched(&self) -> Self {
        Self {
            sketch: true,
            game: None,
            layers: None,
            bake: None,
            pages: sketch::as_bright(&self.pages),
            base_bitmaps: HashMap::new(),
            gpu_refused: Default::default(),
            ..self.clone()
        }
    }

    /// A world and its images: the draws with no base map are left out; a
    /// lit draw whose page did not decode is kept and draws a white page
    /// (counted as `pageless`), so a missing page leaves no hole.
    pub fn new(
        bsp: TagId,
        world: World,
        base: HashMap<u16, Image>,
        pages: HashMap<LightmapKey, Image>,
    ) -> Self {
        let all = world.draws.len();
        let world = keep_draws(world, &|d| base.contains_key(&d.material));
        let pageless = world
            .draws
            .iter()
            .filter(|d| d.lightmap.is_some_and(|k| !pages.contains_key(&k)))
            .count();
        let stats = NativeStats {
            draws: world.draws.len(),
            batches: world.batches.len(),
            materials: world.materials().len(),
            lightmap_pages: world.lightmap_keys().len(),
            untextured: all - world.draws.len(),
            pageless,
            failed_sections: 0,
        };
        Self {
            bsp,
            world,
            base,
            base_bitmaps: HashMap::new(),
            pages,
            floor: Default::default(),
            stats,
            lightmap_error: None,
            layers: None,
            gpu_refused: Default::default(),
            game: None,
            bake: None,
            bake_note: None,
            checksum: None,
            index: None,
            sketch: false,
            some: false,
            live: false,
            names: Arc::default(),
        }
    }

    /// Takes BSP `index`'s bake (`level`, its map) as the game's world
    /// load does (`level_light::relight::level_bake` over `checkout` and
    /// the data `root`; docs/engine/native-render/world/level-world.md,
    /// "Our bake"): the bundle of the BSP's state, else a stale one of its
    /// structure, else none. Returns
    /// whether the bake the Game mode binds changed (a new upload is due).
    pub fn take_bake<R: Read + Seek>(
        &mut self,
        level: &mut Map<R>,
        origin: level_light::relight::MapOrigin,
        index: usize,
        checkout: &std::path::Path,
        root: Option<&std::path::Path>,
    ) -> bool {
        let (true, Ok(index), Some(checksum)) = (self.game.is_some(), u16::try_from(index), self.checksum) else { return false };
        let picked = level_light::relight::level_bake(level, origin, index, checksum, checkout, root);
        let note = (picked.chosen.source.name().to_owned(), picked.chosen.why.clone());
        let state = |b: &Option<native_render::level_world::Baked>| {
            b.as_ref().map(|b| b.bundle.manifest.state_hash)
        };
        let baked = picked.into_baked();
        let changed = state(&baked) != state(&self.bake);
        self.bake = baked;
        self.bake_note = Some(note);
        changed
    }

    /// [`Self::take_bake`] for the BSP this load read, from `roots`.
    pub fn retake_bake<R: Read + Seek>(&mut self, level: &mut Map<R>, origin: level_light::relight::MapOrigin, roots: &crate::session::BakeRoots) -> bool {
        match self.index {
            Some(index) => self.take_bake(level, origin, index, &roots.checkout, Some(&roots.data)),
            None => false,
        }
    }

    /// The scenario's BSP index it was read from.
    pub fn bsp_index(&self) -> Option<usize> {
        self.index
    }

    /// The bake the Game mode binds ([`Self::take_bake`]).
    pub fn bake(&self) -> Option<&native_render::level_world::Baked> {
        self.bake.as_ref()
    }

    /// Where the bake came from (`bundle`, `stale`, `retail`) and why,
    /// once [`Self::take_bake`] ran.
    pub fn bake_note(&self) -> Option<(&str, &str)> {
        self.bake_note.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))
    }

    /// The world as the game builds it, when the load was read from a map.
    pub fn game(&self) -> Option<&native_render::level_world::GameWorld> {
        self.game.as_deref()
    }

    /// The game's world when it draws: the world has a compiled program.
    /// Every look draws it (the debug views through the debug pass), so
    /// stats and picking read it.
    fn game_drawn(&self) -> Option<&native_render::level_world::GameWorld> {
        self.game().filter(|g| !g.programs.is_empty())
    }

    /// This BSP's gap (docs/apps/studio/frame.md, "One World"): the game's
    /// world draws nothing of it, so the viewport shows nothing there and
    /// names why. `None` when the game's world draws it.
    pub fn render_gap(&self) -> Option<String> {
        self.game_drawn().is_none().then(|| no_game_world(self.bsp))
    }

    /// The parts the viewport's world leaves out on the GPU, as `layer N:
    /// material M: cause` with how many parts: a part its set did not
    /// bind, and one the draw skips (`FogSet::refused`). Empty until a
    /// world made from this load has drawn once.
    pub fn parts_refused(&self) -> BTreeMap<String, usize> {
        self.gpu_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What the viewport draws: the game's world's parts when it compiled.
    pub fn stats(&self) -> NativeStats {
        let mut s = self.stats;
        if let Some(g) = self.game_drawn() {
            let all = s.draws + s.untextured;
            s.draws = g.world.draws.len();
            s.batches = g.world.batches.len();
            s.materials = g.programs.len();
            s.untextured = all.saturating_sub(s.draws);
        }
        s
    }

    /// The world layers and their plans, when they were read.
    pub fn layers(&self) -> Option<&NativeLayers> {
        self.layers.as_deref()
    }

    /// The world as drawn: what picking and the stats read.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The world the viewport draws: the game's (its vertices and indices
    /// are the load's) when it compiled, the load's else.
    fn drawn(&self) -> &World {
        match self.game_drawn() {
            Some(g) => &g.world,
            None => &self.world,
        }
    }

    /// The triangles the world draws in world space, for picking with the
    /// same ray code as the editor's world ([`crate::geometry::surface`]).
    /// What is picked is what is seen.
    pub fn triangles(&self) -> Vec<crate::geometry::Tri> {
        use crate::geometry::{cross, normalize, sub};
        let w = self.drawn();
        let at = |i: u32| w.vertices.get(i as usize).map(|v| v.position);
        w.draws
            .iter()
            .flat_map(|d| {
                let start = d.first_index as usize;
                let end = start + d.index_count as usize;
                w.indices.get(start..end).unwrap_or(&[]).chunks_exact(3)
            })
            .filter_map(|t| {
                let p = [at(t[0])?, at(t[1])?, at(t[2])?];
                let n = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
                Some(crate::geometry::Tri { p, n })
            })
            .collect()
    }

    /// The lightmap texel of the lightmapped surface at `p`: the nearest
    /// within `touch` of it that faces `toward`. `None` where the world
    /// draws no such surface, or its page did not decode.
    pub fn page_at(&self, p: [f32; 3], toward: [f32; 3], touch: f32) -> Option<PageAt> {
        let w = self.drawn();
        let mut best: Option<(f32, PageAt)> = None;
        for d in &w.draws {
            let near = (0..3).all(|k| d.bounds.min[k] - touch <= p[k] && p[k] <= d.bounds.max[k] + touch);
            let Some((key, page)) = d.lightmap.filter(|_| near).and_then(|k| Some((k, self.pages.get(&k)?))) else { continue };
            let (pw, ph) = (page.width as usize, page.height as usize);
            if pw == 0 || ph == 0 || page.rgba.len() < pw * ph * 4 {
                continue;
            }
            let start = d.first_index as usize;
            for t in w.indices.get(start..start + d.index_count as usize).unwrap_or(&[]).as_chunks::<3>().0 {
                let [Some(a), Some(b), Some(c)] = t.map(|i| w.vertices.get(i as usize)) else { continue };
                let Some((off, k, n)) = crate::geometry::on_triangle(&[a.position, b.position, c.position], p, touch) else { continue };
                if crate::geometry::dot(n, toward) <= 0.0 || best.as_ref().is_some_and(|(least, _)| *least <= off) {
                    continue;
                }
                let uv: [f32; 2] = std::array::from_fn(|i| k[0] * a.lightmap_uv[i] + k[1] * b.lightmap_uv[i] + k[2] * c.lightmap_uv[i]);
                let at = |t: f32, n: usize| ((t.clamp(0.0, 1.0) * n as f32) as usize).min(n - 1);
                let texel = [at(uv[0], pw), at(uv[1], ph)];
                let i = (texel[1] * pw + texel[0]) * 4;
                best = Some((off, PageAt {
                    key,
                    uv,
                    size: [pw, ph],
                    texel,
                    stored: std::array::from_fn(|k| f32::from(page.rgba[i + k]) / 255.0),
                }));
            }
        }
        best.map(|(_, at)| at)
    }

    /// The light on the floor under `p`: the lightmap texel of the highest
    /// lightmapped part under it (at most [`crate::scene::FLOOR_ABOVE`]
    /// above, [`crate::scene::FLOOR_BELOW`] below), as a lightmapped
    /// surface is lit ([`crate::scene::lightmap_light`]), as
    /// `Scene::light_at` reads the editor's scene. What the game lights an
    /// object by, and the lightmap's lighting vector there (stream `30`,
    /// interpolated; zero without one): the way the light comes from.
    /// `None` with no lightmapped floor under `p`.
    pub fn light_at(&self, p: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
        self.floor_light(p).map(|(_, light)| light)
    }

    /// What [`Self::floor_light`] reads of the load.
    fn floors(&self) -> Self {
        let world = self.drawn();
        let mut floors = Self::new(self.bsp, World::default(), HashMap::new(), self.pages.clone());
        floors.base = self.base.clone();
        floors.world = World {
            vertices: world.vertices.clone(),
            indices: world.indices.clone(),
            draws: world.draws.clone(),
            ..World::default()
        };
        floors
    }

    /// The highest floor under `p` across `loads`, as the game samples it
    /// for an object.
    pub fn level_floor(loads: &[Self], p: [f32; 3]) -> Option<FloorSample> {
        let floors = loads.iter().filter_map(|load| load.floor_sample(p));
        floors.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, floor)| floor)
    }

    /// The light on the highest floor across adjoining or overlapping BSPs.
    pub fn level_light(loads: &[Self], p: [f32; 3]) -> Option<([f32; 3], [f32; 3])> {
        loads.iter().filter_map(|l| l.floor_light(p)).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, light)| light)
    }

    /// The floor's height, its light as the surface is lit, and the way it
    /// comes from.
    fn floor_light(&self, p: [f32; 3]) -> Option<(f32, ([f32; 3], [f32; 3]))> {
        use crate::scene::{lightmap_light, srgb_to_linear};
        let floor = self.floor_under(p)?;
        let light = lightmap_light(floor.page_texel().map(srgb_to_linear));
        Some((floor.z, (light, floor.mix(|v| v.lighting))))
    }

    /// The floor's height, and what the game samples of it. A base map that
    /// was not read is the game's middle grey.
    fn floor_sample(&self, p: [f32; 3]) -> Option<(f32, FloorSample)> {
        let floor = self.floor_under(p)?;
        let stored = |texel: [u8; 3]| texel.map(|v| f32::from(v) / 255.0);
        let base = self
            .base
            .get(&floor.draw.material)
            .filter(|i| i.width > 0 && i.height > 0 && i.rgba.len() >= i.width as usize * i.height as usize * 4)
            .map_or([0.5; 3], |image| stored(nearest(image, floor.mix(|v| v.uv).map(|v| v.rem_euclid(1.0)))));
        // A page with a palette is retail's, stored swizzled. A colour page
        // is a converted level's, which the game reads where it is drawn.
        let page = match floor.draw.lightmap {
            Some(LightmapKey { palette: Some(_), .. }) => game_texel(floor.page, floor.mix(|v| v.lightmap_uv)),
            _ => floor.page_texel(),
        };
        Some((floor.z, FloorSample { page: stored(page), base, way: floor.mix(|v| v.lighting) }))
    }

    /// The highest lightmapped floor under `p`, or just above it.
    fn floor_under(&self, p: [f32; 3]) -> Option<Floor<'_>> {
        use crate::scene::{FLOOR_ABOVE, FLOOR_BELOW, barycentric_xy};
        let w = self.drawn();
        let floor = self.floor.get_or_init(|| {
            let mut grid = crate::scene::FloorGrid::default();
            for (draw, d) in w.draws.iter().enumerate() {
                let Some(page) = d.lightmap.and_then(|k| self.pages.get(&k)) else { continue };
                let (pw, ph) = (page.width as usize, page.height as usize);
                if pw == 0 || ph == 0 || page.rgba.len() < pw * ph * 4 {
                    continue;
                }
                let start = d.first_index as usize;
                let end = start + d.index_count as usize;
                for (n, t) in w.indices.get(start..end).unwrap_or(&[]).as_chunks::<3>().0.iter().enumerate() {
                    let [Some(a), Some(b), Some(c)] = t.map(|i| w.vertices.get(i as usize)) else { continue };
                    grid.insert(&[a.position, b.position, c.position], (draw, start + n * 3));
                }
            }
            grid
        });
        let mut best = None;
        for (draw, i) in floor.candidates(p) {
            let v = [i, i + 1, i + 2].map(|j| &w.vertices[w.indices[j] as usize]);
            let tri = v.map(|v| v.position);
            let Some(b) = barycentric_xy(&tri, [p[0], p[1]]) else { continue };
            let z = b[0] * tri[0][2] + b[1] * tri[1][2] + b[2] * tri[2][2];
            if z > p[2] + FLOOR_ABOVE || z < p[2] - FLOOR_BELOW || best.is_some_and(|(top, _, _, _)| top >= z) {
                continue;
            }
            best = Some((z, draw, v, b));
        }
        let (z, draw, corners, shares) = best?;
        let draw = &w.draws[draw];
        let page = self.pages.get(&draw.lightmap?)?;
        Some(Floor { z, draw, page, corners, shares })
    }
}

/// The main scene draws this layer into target 1 before layer 3.
pub const LAYERS_BEFORE: [u8; 1] = [1];
/// The layers drawn after layer 3, in the game's order: 5, 8 and 20 with the
/// base layers, then 7 at the start of the middle passes, then the
/// structure's transparents (layer 15) in the late passes, back to front
/// (docs/engine/engine/render-loop.md, "Late passes").
pub const LAYERS_AFTER: [u8; 5] = [5, 8, 20, 7, layers_load::TRANSPARENT_LAYER];

/// Every layer the editor plans with no game: the game's planned layers
/// and the transparents (layer 15); layer 3 is planned on its own
/// (`layers_load::plan_layer3`).
pub const PLANNED_LAYERS: [u8; 6] = [1, 5, 7, 8, 20, layers_load::TRANSPARENT_LAYER];

/// One BSP's world layers 1, 5, 7, 8, 15 and 20 for the viewport (slice
/// P15), on the CPU. Loaded as the game loads them
/// (`layers_load::load_with`) from the world's draws before the base-map
/// filter, with every view constant a game view gives
/// (`program::GAME_VIEW_GIVEN`: the camera's, the view setup's block
/// `c[4..11]` for it and the fog ramps `c[12..17]` from the sky's fog
/// block, [`NativeWorld::render`], [`NativeWorld::set_view_fog`]) and the
/// disc's scene palette for stage bitmaps at stages 0..2 when supplied.
/// Each layer is planned with no game
/// (`layers_load::plan_without_game` at the requested render time).
/// A map's load reads no layer 3 of its own: the game's world
/// (`level_world::GameWorld`) is its layer 3. The Shader tab's preview,
/// which has no game world, loads layer 3 with its own translated passes
/// (`layers_load::load_layer3`, planned by `layers_load::plan_layer3`)
/// for its one material, and draws them as its layer 3. So does Studio in
/// the browser, for some of a BSP's materials at a time ([`materials`]).
pub struct NativeLayers {
    view: LayersView,
    /// The world's draws and placements before the base-map filter: a
    /// layer draws a part whatever its base map, from the same buffers.
    world: World,
    images: StageImages,
    /// Layer 3 with its own translated passes
    /// (`layers_load::load_layer3`), read where there is no game world
    /// beside them; its plan is in `plans` under 3 then.
    layer3: Option<layers_load::Layer3>,
    plans: BTreeMap<u8, StaticLayer>,
}

impl NativeLayers {
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shaders: &[TagId],
        world: &World,
        pages: &HashMap<LightmapKey, Image>,
        unlit_bsp: bool,
    ) -> Self {
        Self::read_at(map, files, shaders, world, pages, unlit_bsp, 0.0)
    }

    /// [`Self::read`] with each layer planned at render time `time`
    /// seconds (the Shader tab's preview clock): the plan evaluates a
    /// pass's animated properties there.
    pub fn read_at<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shaders: &[TagId],
        world: &World,
        pages: &HashMap<LightmapKey, Image>,
        unlit_bsp: bool,
        time: f64,
    ) -> Self {
        let decoder = ScenePalette::decoder(None);
        Self::read_for_scene(map, files, shaders, world, pages, unlit_bsp, &[], time, decoder, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_for_scene<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        shaders: &[TagId],
        world: &World,
        pages: &HashMap<LightmapKey, Image>,
        unlit_bsp: bool,
        per_vertex_placements: &[bool],
        time: f64,
        mut decoder: StageDecoder,
        with_layer3: bool,
    ) -> Self {
        let world = World {
            draws: world.draws.clone(),
            batches: world.batches.clone(),
            transparents: world.transparents.clone(),
            placements: world.placements.clone(),
            ..Default::default()
        };
        let mut images = StageImages::new();
        let mut view = layers_load::load_with(
            map,
            files,
            shaders,
            &world,
            pages,
            &mut images,
            &mut decoder,
            Some(&GAME_VIEW_GIVEN),
        );
        // Layer 3's cubes and volumes (engine texture 1's normalization
        // map) beside the layers' own, for the Shader tab.
        let layer3 = with_layer3.then(|| {
            layers_load::load_layer3(
                map,
                files,
                shaders,
                &world,
                pages,
                &mut images,
                &mut view.layered,
                &mut decoder,
                unlit_bsp,
                per_vertex_placements,
                Some(&GAME_VIEW_GIVEN),
            )
        });
        let mut plans: BTreeMap<u8, StaticLayer> = PLANNED_LAYERS
            .into_iter()
            .map(|layer| {
                let plan = layers_load::plan_without_game(&view, shaders, layer, time);
                (layer, plan)
            })
            .collect();
        if let Some(layer3) = &layer3 {
            let three = layer3_with_producers(layer3, time, &plans[&1], view.layers.get(&1));
            plans.insert(layers_load::LAYER_3, three);
        }
        Self {
            view,
            world,
            images,
            layer3,
            plans,
        }
    }

    /// Each layer's plan: what compiled, what draws and why the rest
    /// does not.
    pub fn plans(&self) -> &BTreeMap<u8, StaticLayer> {
        &self.plans
    }

    /// The world materials that did not resolve, by cause, with how
    /// many: they have no layer passes.
    pub fn unresolved(&self) -> &BTreeMap<String, usize> {
        &self.view.unresolved
    }

    /// Image 0 of the screen fog strip's ramp bitmap
    /// (`layers_load::LayersView::fog_ramp`), or why there is none:
    /// `ramp_unread` when the shader tags did not read.
    pub fn fog_ramp(&self) -> Result<&native_render::gpu::Image, String> {
        let bitmap = self.view.fog_ramp.clone().unwrap_or_else(|| Err("ramp_unread".into()))?;
        self.images.get(&(bitmap, 0)).ok_or_else(|| "ramp_image: not decoded".into())
    }
}

/// A combined layer-3 pass samples the same part's colour written on
/// target 1. Its EQUAL test also needs the depth written by that prepass.
fn layer3_with_producers(
    layer3: &layers_load::Layer3,
    time: f64,
    layer1: &StaticLayer,
    data: Option<&layers_load::LayerData>,
) -> StaticLayer {
    let mut plan = layers_load::plan_layer3(layer3, time);
    let writers: HashMap<_, _> = layer1.parts.iter()
        .filter_map(|&(key, (_, count, _, material))| {
            let passes = data?.programs.get(&material)?;
            let writes_colour = passes.iter().any(|p| !p.state.color_writes.is_empty());
            let writes_depth = passes.iter().any(|p| p.state.depth_write);
            (count > 0 && writes_colour).then_some((key, writes_depth))
        })
        .collect();
    let mut refused_materials = BTreeMap::new();
    plan.parts.retain(|&(key, (_, _, _, slot))| {
        let Some(pass) = layer3.data.programs[&slot].iter()
            .find(|p| p.program.texaccum_stages().contains(&true))
        else {
            return true;
        };
        let reason = match writers.get(&key) {
            None => "target 1: the part has no layer-1 colour writer",
            Some(false) if pass.state.depth_compare == wgpu::CompareFunction::Equal =>
                "target 1: the part's layer-1 pass does not write depth for EQUAL",
            _ => return true,
        };
        *plan.parts_refused.entry(reason.to_owned()).or_default() += 1;
        refused_materials.insert(slot, reason);
        false
    });
    let retained: HashSet<_> = plan.parts.iter().map(|(_, (_, _, _, slot))| *slot).collect();
    for (slot, reason) in refused_materials {
        if !retained.contains(&slot) {
            plan.drawn.remove(&slot);
            plan.constants.remove(&slot);
            *plan.refused.entry(reason.to_owned()).or_default() += 1;
        }
    }
    plan
}

impl std::fmt::Debug for NativeLayers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeLayers")
            .field("unresolved", &self.view.unresolved)
            .field("plans", &self.plans)
            .finish_non_exhaustive()
    }
}

/// Which slot of a frame the caller owns a world is drawn for
/// ([`NativeWorld::record_worlds`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Layer 1 and layer 3 (the world): the frame's Opaque slot.
    Opaque,
    /// Layers 5, 8, 20, 7 and the transparent layer: the AfterLights slot.
    After,
    /// Both, in one encoder.
    All,
}

/// Scene clears before the BSPs draw. Depth clears to the far plane and
/// stencil to zero. A sky behind the world keeps its scene colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clear {
    /// In the target view's encoding: the viewport's native passes write
    /// its plain view (`render::Shading::Gamma`), so an sRGB-encoded
    /// colour.
    pub color: Option<[f64; 3]>,
    pub depth: bool,
}

impl Clear {
    pub const NONE: Self = Self {
        color: None,
        depth: false,
    };
    pub const fn all(color: [f64; 3]) -> Self {
        Self {
            color: Some(color),
            depth: true,
        }
    }
}

/// Every BSP of the scenario ([`NativeLoad::read`]), with why each one
/// that did not load did not, by BSP index.
pub fn read_all<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
) -> (Vec<NativeLoad>, Vec<(usize, String)>) {
    read_all_with_palette(map, files, None)
}

/// [`read_all`] with the source executable's scene palette, as the
/// session reads its own map's worlds.
pub fn read_all_with_palette<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    palette: Option<&ScenePalette>,
) -> (Vec<NativeLoad>, Vec<(usize, String)>) {
    let count = load::scenario_bsps(map).map_or(0, |b| b.len());
    let (mut loads, mut errors) = (Vec::new(), Vec::new());
    for index in 0..count {
        match NativeLoad::read_with_palette(map, files, index, palette) {
            Ok(l) => loads.push(l),
            Err(e) => errors.push((index, e)),
        }
    }
    (loads, errors)
}

/// A [`NativeLoad`] on the GPU: the game's world with its debug maps, drawn
/// in the Lighting look last set ([`Self::set_lighting`]).
pub struct NativeWorld {
    /// The BSP it draws.
    bsp: TagId,
    gpu: GpuWorld,
    lighting: Lighting,
    pool: gfx::ring::UploadPool,
    /// The last view's shared target 1. Its sampled group is valid until resize.
    accumulation: Option<Target>,
    /// The uploaded layers: what each draws. Drawn in the Game look only.
    /// Layer 3 is among them for a load with no game world that read its
    /// own (the Shader tab's preview).
    layers: Vec<DrawnLayer>,
    /// The materials whose base map came from each bitmap, with the level
    /// count of the image uploaded for each ([`NativeWorld::repaint_base`]).
    base_of: HashMap<TagId, Vec<(u16, usize)>>,
    /// The load's refused parts ([`NativeLoad::parts_refused`]), which the
    /// first draw adds the parts it skips to.
    refused: Arc<std::sync::Mutex<BTreeMap<String, usize>>>,
    /// Whether the draw's skips have been counted (after the first
    /// render, once the pipelines are made).
    checked: bool,
    /// The view's fog block, from which the translated passes' fog ramps
    /// `c[12..17]` are made for the camera ([`NativeWorld::set_view_fog`]).
    view_fog: ViewFog,
    /// The game's world's parts, when this world draws it
    /// (`level_world::GameWorldDraw`); `None` for a load whose game world
    /// compiled nothing, or that has none.
    game_parts: Option<Vec<(Owner, u32)>>,
    /// The Game look draws the fixed pass: base map times lightmap page
    /// ([`sketch::Shape::sketch`]).
    sketch: bool,
    /// It draws some of the BSP's parts ([`sketch::Shape::dressed`]).
    some: bool,
    /// It draws the Game look alone ([`live::Live`]).
    live: bool,
    /// The game's world has drawn a frame, without the parts of these
    /// materials ([`Self::lit_parts`]).
    lit_without: Option<HashSet<u16>>,
    /// That is another than it was in the frame before ([`Self::relit`]).
    relit: bool,
    /// The frame's object shadow casters and the map epoch of their caster
    /// models ([`Self::set_casters`]): the game's world's sun frame casts
    /// them under Dynamic.
    casters: (u64, Vec<frame_scene::NearbyCaster>),
    /// Each material's shader, by its tag path.
    names: Arc<[String]>,
    /// The clusters some of whose parts are left out, each with where its
    /// vertices were ([`Self::leave_out`]); `None` with nothing left out.
    folded: Option<Vec<(Owner, Vec<[f32; 3]>)>>,
    /// The sections left out ([`Self::leave_sections`]), each with where its
    /// vertices were in its own space.
    without: HashMap<Owner, Vec<[f32; 3]>>,
    /// The parts that go with the level's open sea ([`Self::leave_sea`]),
    /// those of `game_parts` among them, and the parts of layer 3 another world
    /// draws ([`Self::leave_lit`]).
    sea: HashSet<(Owner, u32)>,
    game_left: Vec<(Owner, u32)>,
    lit_elsewhere: HashSet<(Owner, u32)>,
    /// When it was made: the clock its materials animate by, unless
    /// [`Self::at`] gave them another.
    since: timeline::host_clock::Instant,
    clock: Option<f64>,
    /// Why the game's world drew nothing in the last frame of the Game
    /// look, when it did not ([`Self::gap`]).
    undrawn: Option<String>,
}

/// Where `p` is in the space of what `place` puts there, whose axes are at
/// right angles.
fn out_of(place: &native_render::world::Placement, p: [f32; 3]) -> [f32; 3] {
    let from: [f32; 3] = std::array::from_fn(|k| p[k] - place.position[k]);
    place.basis.map(|axis| axis.iter().zip(from).map(|(a, d)| a * d).sum::<f32>() / place.scale)
}

/// Where the vertices of cluster `owner` go so that its parts of a material
/// `gone` takes cover nothing: all of theirs to one point, but those another
/// part has too. With where they are; `None` when it has no such part.
fn folded(world: &World, owner: Owner, gone: &dyn Fn(u16) -> bool) -> Option<[Vec<[f32; 3]>; 2]> {
    let run = world.section(owner)?;
    let first = run.first_vertex as usize;
    let were: Vec<[f32; 3]> = world.vertices.get(first..first + run.vertex_count as usize)?.iter().map(|v| v.position).collect();
    let (mut goes, mut stays) = (vec![false; were.len()], vec![false; were.len()]);
    let opaque = world.draws.iter().map(|d| (d.owner, d.material, d.first_index, d.index_count));
    let blended = world.transparents.iter().map(|d| (d.owner, d.material, d.first_index, d.index_count));
    for (_, material, from, count) in opaque.chain(blended).filter(|d| d.0 == owner) {
        // A shader level draws its material's own parts.
        let base = native_render::world::material_level(material).map_or(material, |(base, _)| base);
        let of = if gone(base) { &mut goes } else { &mut stays };
        for &i in world.indices.get(from as usize..(from + count) as usize)? {
            *of.get_mut((i as usize).checked_sub(first)?)? = true;
        }
    }
    let alone = |i: &usize| goes[*i] && !stays[*i];
    let point = were[(0..were.len()).find(alone)?];
    let now = were.iter().enumerate().map(|(i, p)| if alone(&i) { point } else { *p }).collect();
    Some([were, now])
}

/// Each part's bounds centre, the layered draws' and the transparents',
/// for a layer drawn back to front ([`back_to_front`]).
fn part_centres(world: &World) -> HashMap<(Owner, u32), [f32; 3]> {
    let centre = |b: &native_render::world::Aabb| -> [f32; 3] {
        std::array::from_fn(|i| (b.min[i] + b.max[i]) * 0.5)
    };
    world
        .draws
        .iter()
        .map(|d| ((d.owner, d.part), centre(&d.bounds)))
        .chain(
            world
                .transparents
                .iter()
                .map(|d| ((d.owner, d.part), centre(&d.bounds))),
        )
        .collect()
}

/// One uploaded layer: the parts its set draws, the fog they draw with
/// and the parts it leaves out.
struct DrawnLayer {
    layer: u8,
    constants: native_render::fog_gpu::LayerSamples,
    selected: Vec<(Owner, u32)>,
    /// Those another world of the frame draws ([`NativeWorld::leave_lit`]),
    /// and those no one does ([`NativeWorld::leave_sea`]).
    left: Vec<(Owner, u32)>,
    fogs: layers_load::Fogs,
    /// Each part's bounds centre, for a layer drawn back to front
    /// ([`layers_load::TRANSPARENT_LAYER`]): empty for the others.
    centres: HashMap<(Owner, u32), [f32; 3]>,
    /// The parts left out when the set was bound, as `layer N: material
    /// M: cause` with how many.
    refused: BTreeMap<String, usize>,
}

impl DrawnLayer {
    /// The name of `material` in this layer's set.
    fn material_name(material: Option<u16>) -> String {
        material.map_or_else(|| "material ?".to_owned(), |m| format!("material {m}"))
    }

    /// The parts to draw seen from `eye`: back to front by their bounds
    /// centres for a sorted layer, else in the set's order.
    fn order(&self, eye: [f32; 3]) -> std::borrow::Cow<'_, [(Owner, u32)]> {
        if self.centres.is_empty() {
            return std::borrow::Cow::Borrowed(&self.selected);
        }
        std::borrow::Cow::Owned(back_to_front(&self.selected, &self.centres, eye))
    }
}

/// `selected` farthest first from `eye` by each part's centre in
/// `centres` (a part with none first), ties in the given order: the
/// order the game draws the structure's transparents in
/// (docs/engine/engine/render-loop.md, layer 15 "drawn in back-to-front
/// order").
pub fn back_to_front(
    selected: &[(Owner, u32)],
    centres: &HashMap<(Owner, u32), [f32; 3]>,
    eye: [f32; 3],
) -> Vec<(Owner, u32)> {
    let distance = |k: &(Owner, u32)| {
        centres.get(k).map_or(f32::INFINITY, |c| {
            (0..3).map(|i| (c[i] - eye[i]).powi(2)).sum::<f32>()
        })
    };
    let mut out = selected.to_vec();
    out.sort_by(|a, b| distance(b).total_cmp(&distance(a)));
    out
}

/// The parts of `plan` that `selected` (what the uploaded set binds)
/// leaves out, as `layer N: material M: cause` with how many.
fn unbound_parts(
    layer: u8,
    plan: &StaticLayer,
    selected: &[(Owner, u32)],
) -> BTreeMap<String, usize> {
    let bound: std::collections::HashSet<&(Owner, u32)> = selected.iter().collect();
    let mut out = BTreeMap::new();
    for (k, (_, _, _, m)) in &plan.parts {
        if !bound.contains(k) {
            *out.entry(format!(
                "layer {layer}: material {m}: its images, page or rigid program did not bind"
            ))
            .or_default() += 1;
        }
    }
    out
}

/// The gap for a BSP the game's world cannot draw
/// ([`NativeLoad::render_gap`], [`NativeWorld::gap`]).
fn no_game_world(bsp: TagId) -> String {
    format!("BSP {:#x}: the game's world compiles no material here, so the game's renderer draws nothing of it", bsp.0)
}

/// Layer 3: the game's world, or the preview's own layer-3 passes.
const LAYER_3: u8 = layers_load::LAYER_3;

/// Adds `more` to the counts in `into`.
fn add_counts(into: &mut BTreeMap<String, usize>, more: impl IntoIterator<Item = (String, usize)>) {
    for (why, n) in more {
        *into.entry(why).or_default() += n;
    }
}

impl NativeWorld {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        load: &NativeLoad,
        lighting: Lighting,
    ) -> Self {
        // The game's world (`level_world::GameWorld`): its programs under
        // the bundle scope, the sky's sun, the cascades, with each batch's
        // base map and page bound for the renderer's debug views (flat,
        // lightmap: `level_world::encode_debug`), so one upload serves
        // every look. A load with no game world that compiled (one built
        // from images: the Shader tab's preview) uploads its world for the
        // debug pass alone; its Game look draws its own layer 3 when it
        // read one, else nothing, and the gap is named ([`Self::gap`]).
        let mut refused = BTreeMap::new();
        let (mut gpu, game_parts) = match load.game_drawn() {
            Some(g) => {
                let (gpu, sky) =
                    g.upload_with_debug_maps(device, queue, load.bake.as_ref(), &mut |m| load.base.get(&m).cloned());
                for (why, n) in g.refused.iter().chain(&sky) {
                    *refused.entry(format!("layer 3: {why}")).or_default() += n;
                }
                (gpu, Some(g.parts.clone()))
            }
            None => {
                let gpu = GpuWorld::new(
                    device,
                    queue,
                    load.world.clone(),
                    &mut |m| load.base.get(&m).cloned(),
                    &mut |k| load.pages.get(&k).cloned(),
                );
                (gpu, None)
            }
        };
        // The world layers in their own translated passes, over the game's
        // world or the preview's own layer 3. With neither, they draw as the
        // game's would over a missing layer 3, and the gap is named.
        let mut layers = Vec::new();
        if let Some(l) = load.layers() {
            let own_layer3 = game_parts.is_none().then_some(l.layer3.as_ref()).flatten();
            for (&layer, plan) in &l.plans {
                let set = if layer == LAYER_3 {
                    // The game's world is layer 3 when there is one.
                    let Some(layer3) = own_layer3 else { continue };
                    layers_load::upload_static_data(
                        &layer3.data, &l.view, plan, &l.images, device, queue, &l.world,
                        &mut |k| load.pages.get(&k).cloned(),
                    )
                } else {
                    layers_load::upload_static(
                        &l.view, layer, plan, &l.images, device, queue, &l.world,
                        &mut |k| load.pages.get(&k).cloned(),
                    )
                };
                let Some(set) = set else { continue };
                gpu.set_layer(layer, set.set);
                let mut refused = unbound_parts(layer, plan, &set.selected);
                // The engine textures the host gives (the default texture
                // for 16, 18 and 27; layer 3's target 1 at its first draw,
                // `bind_accumulation`); a part whose pass reads another is
                // skipped at the draw and named there.
                if layer != LAYER_3
                    && let Err(why) = gpu.supply_layer(layer, device, &HashMap::new(), &set.selected)
                {
                    *refused
                        .entry(format!("layer {layer}: engine textures: {why}"))
                        .or_default() += 1;
                }
                let centres = if layer == layers_load::TRANSPARENT_LAYER {
                    part_centres(&l.world)
                } else {
                    HashMap::new()
                };
                layers.push(DrawnLayer {
                    layer,
                    constants: plan.constants.clone(),
                    selected: set.selected,
                    left: Vec::new(),
                    fogs: set.fogs,
                    centres,
                    refused,
                });
            }
        }
        let mut base_of: HashMap<TagId, Vec<(u16, usize)>> = HashMap::new();
        for (&m, &bitmap) in &load.base_bitmaps {
            if let Some(image) = load.base.get(&m) {
                base_of.entry(bitmap).or_default().push((m, image.mips.len()));
            }
        }
        base_of.values_mut().for_each(|v| v.sort_unstable());
        for l in &layers {
            add_counts(&mut refused, l.refused.clone());
        }
        *load.gpu_refused.lock().unwrap_or_else(|e| e.into_inner()) = refused;
        Self {
            bsp: load.bsp,
            gpu,
            lighting,
            pool: Default::default(),
            accumulation: None,
            layers,
            base_of,
            refused: Arc::clone(&load.gpu_refused),
            checked: false,
            view_fog: ViewFog::NONE,
            game_parts,
            sketch: load.sketch,
            some: load.some,
            live: load.live,
            lit_without: None,
            relit: false,
            casters: (0, Vec::new()),
            names: Arc::clone(&load.names),
            folded: None,
            without: HashMap::new(),
            sea: HashSet::new(),
            lit_elsewhere: HashSet::new(),
            game_left: Vec::new(),
            since: timeline::host_clock::Instant::now(),
            clock: None,
            undrawn: None,
        }
    }

    /// The game's world `game` alone (no layers), as the Game look draws
    /// its layer 3: for a host or a test that holds a
    /// [`native_render::level_world::GameWorld`] of its own. It has no
    /// base maps for the debug views: they are its gap ([`Self::gap`]).
    pub fn from_game(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        game: &native_render::level_world::GameWorld,
        bake: Option<&native_render::level_world::Baked>,
    ) -> Self {
        let (gpu, sky) = game.upload(device, queue, bake);
        let mut refused = BTreeMap::new();
        for (why, n) in game.refused.iter().chain(&sky) {
            *refused.entry(format!("layer 3: {why}")).or_default() += n;
        }
        Self {
            bsp: TagId::NULL,
            gpu,
            lighting: Lighting::Game,
            pool: Default::default(),
            accumulation: None,
            layers: Vec::new(),
            base_of: HashMap::new(),
            refused: Arc::new(std::sync::Mutex::new(refused)),
            checked: false,
            view_fog: ViewFog::NONE,
            game_parts: Some(game.parts.clone()),
            sketch: false,
            some: false,
            live: false,
            lit_without: None,
            relit: false,
            casters: (0, Vec::new()),
            names: Arc::default(),
            folded: None,
            without: HashMap::new(),
            sea: HashSet::new(),
            lit_elsewhere: HashSet::new(),
            game_left: Vec::new(),
            since: timeline::host_clock::Instant::now(),
            clock: None,
            undrawn: None,
        }
    }

    /// The object shadow casters of the frame's view (its scene's, as the
    /// game's world stage takes them, `Stage::set_casters`) and the map
    /// epoch their caster models are offered for: the game's world casts
    /// them into the sun's cascades under Dynamic.
    pub fn set_casters(&mut self, map_epoch: u64, casters: Vec<frame_scene::NearbyCaster>) {
        self.casters = (map_epoch, casters);
    }

    /// Whether it is the BSP by its base maps and pages alone
    /// ([`sketch::Shape::sketch`]).
    pub fn is_sketch(&self) -> bool {
        self.sketch
    }

    /// Draws the materials as they are at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was made.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    fn time(&self) -> f64 {
        self.clock.unwrap_or_else(|| self.since.elapsed().as_secs_f64())
    }

    /// Leaves the see-through parts `parts` to another layer of the frame that
    /// draws them: the level's water, for one.
    pub fn leave_see_through(&mut self, parts: &std::collections::HashSet<(Owner, u32)>) {
        for layer in self.layers.iter_mut().filter(|l| l.layer == layers_load::TRANSPARENT_LAYER) {
            layer.selected.retain(|part| !parts.contains(part));
        }
    }

    /// Whether it is the game's world alone ([`live::Live`]).
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Why the game's world drew nothing in the last frame, when it did not.
    pub fn undrawn(&self) -> Option<&str> {
        self.undrawn.as_deref()
    }

    /// The parts the game's world drew in the last frame: none before its
    /// first, or when it was refused.
    pub fn lit_parts(&self) -> HashSet<(Owner, u32)> {
        let (Some(parts), Some(without), None) = (&self.game_parts, &self.lit_without, &self.undrawn) else { return HashSet::new() };
        parts.iter().copied().filter(|&part| self.gpu.part_material(part).is_none_or(|m| !without.contains(&m))).collect()
    }

    /// Whether [`Self::lit_parts`] are others than when this was last asked.
    pub fn relit(&mut self) -> bool {
        std::mem::take(&mut self.relit)
    }

    /// Leaves layer 3 of `parts` to another world of the frame, and draws that
    /// of every other part.
    pub fn leave_lit(&mut self, parts: &HashSet<(Owner, u32)>) {
        self.lit_elsewhere.clone_from(parts);
        self.part_out();
    }

    /// Draws none of `parts`, which lie along the level's open sea and go with
    /// it, and draws again those that were left out before and are not among
    /// them.
    pub fn leave_sea(&mut self, parts: &HashSet<(Owner, u32)>) {
        if self.sea != *parts {
            self.sea.clone_from(parts);
            self.part_out();
        }
    }

    /// Parts what is drawn from what is not, by who else draws it and by the
    /// sea.
    fn part_out(&mut self) {
        let (sea, lit) = (&self.sea, &self.lit_elsewhere);
        let part = |selected: &mut Vec<(Owner, u32)>, left: &mut Vec<(Owner, u32)>, lit: Option<&HashSet<(Owner, u32)>>| {
            let all = std::mem::take(selected).into_iter().chain(std::mem::take(left));
            (*left, *selected) = all.partition(|part| sea.contains(part) || lit.is_some_and(|lit| lit.contains(part)));
        };
        for layer in &mut self.layers {
            part(&mut layer.selected, &mut layer.left, (layer.layer == LAYER_3).then_some(lit));
        }
        if let Some(parts) = &mut self.game_parts {
            part(parts, &mut self.game_left, None);
        }
    }

    /// Whether this world draws the game's world programs (a map whose
    /// materials compile).
    pub fn draws_game_world(&self) -> bool {
        self.game_parts.is_some()
    }

    /// Why this world draws nothing of its BSP in its look, when it does
    /// not (docs/apps/studio/frame.md, "One World"): in the Game look the
    /// game's world compiled no material (and there is no own layer 3),
    /// or its last frame was refused whole;
    /// in Flat and Lightmap only the world was uploaded without the debug
    /// views' base maps. Nothing stands in for it. Collision draws no
    /// world by design (its collision stage draws the level): no gap.
    pub fn gap(&self) -> Option<String> {
        match self.lighting {
            Lighting::Collision => None,
            // The loads under it draw every other look.
            _ if self.live && self.lighting != Lighting::Game => None,
            Lighting::Game if self.undrawn.is_some() => self.undrawn.as_ref()
                .map(|why| format!("BSP {:#x}: the game's world draws nothing ({why})", self.bsp.0)),
            // Some of a BSP may have no layer 3 at all: glass, for one.
            Lighting::Game if self.sketch || self.some => None,
            Lighting::Game => (self.game_parts.is_none() && !self.layers.iter().any(|l| l.layer == LAYER_3))
                .then(|| no_game_world(self.bsp)),
            Lighting::Flat | Lighting::LightmapOnly | Lighting::LightmapDensity => (!self.gpu.has_debug_maps()).then(|| {
                format!(
                    "BSP {:#x}: the world was uploaded without the base maps the {} view draws",
                    self.bsp.0,
                    self.lighting.id()
                )
            }),
        }
    }

    /// Whether some material's base map came from `bitmap`.
    pub fn draws_bitmap(&self, bitmap: TagId) -> bool {
        self.base_of.contains_key(&bitmap)
    }

    /// Redraw `bitmap`'s image 0 (`width` by `height`, `rgba` rows) in the
    /// textures made from it, each with a box-filtered chain of the level
    /// count the upload had: the debug views' base map of every material
    /// that took it (`GpuWorld::rewrite_debug_base`) and the game's world
    /// programs' and layers' stages that sample it
    /// (`GpuWorld::rewrite_image`, all or nothing). The viewport follows a
    /// painted bitmap (docs/apps/studio/realtime-edits.md, R15). A
    /// compressed bitmap's textures take the image in blocks of their
    /// format. Returns how many textures were written: none for an image of
    /// another size, and none when the game's world cannot take it, so that
    /// the caller shows it another way.
    pub fn repaint_base(
        &self,
        queue: &wgpu::Queue,
        bitmap: TagId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> usize {
        let materials = self.base_of.get(&bitmap).map_or(&[][..], Vec::as_slice);
        let mut written = 0;
        for &(material, mips) in materials {
            let Some(image) = box_chain(width, height, rgba, mips) else { continue };
            written += self.gpu.rewrite_debug_base(queue, material, &image);
        }
        if let Some(mut image) = materials.first().and_then(|&(_, mips)| box_chain(width, height, rgba, mips)) {
            let held = self.gpu.held(bitmap, 0);
            if let Some(format) = held.iter().map(|(texture, ..)| texture.format()).find(|f| f.is_compressed()) {
                image = blocked(image, format);
            }
            let decoded = self.gpu.image_stages(bitmap, 0).into_iter().map(|n| (n, image.clone())).collect();
            // The debug views alone took it: the game's view is not as it is.
            let Ok(taken) = self.gpu.rewrite_image(queue, bitmap, 0, &decoded) else { return 0 };
            written += taken;
        }
        written
    }

    /// The BSP this world draws.
    pub fn bsp(&self) -> TagId {
        self.bsp
    }

    /// Move one section's vertices (the Modeling tool's live preview):
    /// see `GpuWorld::set_section_vertices`.
    pub fn set_section_vertices(
        &mut self,
        queue: &wgpu::Queue,
        owner: Owner,
        positions: &[[f32; 3]],
        normals: Option<&[[f32; 3]]>,
        uvs: Option<&[[f32; 2]]>,
    ) -> bool {
        self.gpu.set_section_vertices(queue, owner, positions, normals, uvs)
    }

    /// With `out`, the clusters' parts whose shader `with` takes by its tag
    /// path are drawn no more, in any look, and without it they are again.
    /// Costs nothing when they are so already.
    pub fn leave_out(&mut self, queue: &wgpu::Queue, with: &dyn Fn(&str) -> bool, out: bool) {
        if out == self.folded.is_some() {
            return;
        }
        if let Some(were) = self.folded.take() {
            for (owner, positions) in were {
                self.gpu.set_section_vertices(queue, owner, &positions, None, None);
            }
            return;
        }
        let mut held = Vec::new();
        if self.names.iter().any(|name| with(name)) {
            let gone = |material: u16| self.names.get(usize::from(material)).is_some_and(|name| with(name));
            let world = self.gpu.world();
            let clusters = world.sections.iter().map(|s| s.owner).filter(|o| matches!(o, Owner::Cluster(_)));
            let all: Vec<_> = clusters.filter_map(|o| Some((o, folded(world, o, &gone)?))).collect();
            for (owner, [were, now]) in all {
                self.gpu.set_section_vertices(queue, owner, &now, None, None);
                held.push((owner, were));
            }
        }
        self.folded = Some(held);
    }

    /// Draws no section of `gone`, in any look, and draws again those that
    /// were left out before and are not among them.
    pub fn leave_sections(&mut self, queue: &wgpu::Queue, gone: &HashSet<Owner>) {
        let back: Vec<Owner> = self.without.keys().filter(|owner| !gone.contains(owner)).copied().collect();
        for owner in back {
            if let Some(were) = self.without.remove(&owner) {
                self.gpu.set_section_vertices(queue, owner, &were, None, None);
            }
        }
        for &owner in gone {
            if self.without.contains_key(&owner) {
                continue;
            }
            let world = self.gpu.world();
            let Some(run) = world.section(owner) else { continue };
            let first = run.first_vertex as usize;
            let Some(vertices) = world.vertices.get(first..first + run.vertex_count as usize) else { continue };
            let were: Vec<[f32; 3]> = vertices.iter().map(|v| out_of(&run.place, v.position)).collect();
            // All of it in one point covers nothing.
            self.gpu.set_section_vertices(queue, owner, &vec![[0.0; 3]; were.len()], None, None);
            self.without.insert(owner, were);
        }
    }

    /// Whether this world drew a section for `owner`.
    pub fn has_section(&self, owner: Owner) -> bool {
        self.gpu.world().section(owner).is_some()
    }

    /// Rebuild layer 3's target-1 group only when the shared target
    /// changes: the preview's own layer-3 passes sample it (the game's
    /// world takes it at its draw, `GameWorldDraw::encoded`).
    fn bind_accumulation(&mut self, device: &wgpu::Device, target: &Target) {
        if self.accumulation.as_ref().is_some_and(|old| old.texture == target.texture) {
            return;
        }
        if let Some(l3) = self.layers.iter().find(|l| l.layer == LAYER_3) {
            let views = HashMap::from([(native_render::object_program::TEXACCUM_TEXTURE, target.layers.clone())]);
            let parts: Vec<_> = l3.selected.iter().chain(&l3.left).copied().collect();
            if let Err(why) = self.gpu.supply_layer(LAYER_3, device, &views, &parts) {
                self.refused.lock().unwrap_or_else(|e| e.into_inner())
                    .insert(format!("layer 3: engine textures: {why}"), 1);
            }
        }
        self.accumulation = Some(target.clone());
    }

    /// Records the uploaded layer and returns the number of parts encoded:
    /// none outside the Game look (the debug views draw the world alone).
    fn encode_layer(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        eye: [f32; 3],
        stencil: &PassStencil,
    ) -> usize {
        if self.lighting != Lighting::Game {
            return 0;
        }
        let Some(l) = self.layers.iter().find(|l| l.layer == layer) else { return 0 };
        self.gpu.encode_layer_stencil(
            layer, device, encoder, color, color_format, depth, depth_format,
            size.into(), &l.order(eye), &l.constants, stencil,
        )
    }

    /// Adds the parts the draws skip ([`GpuWorld::layer_refused`]) to the
    /// load's refused parts, once: their pipelines are made by the first
    /// render.
    fn count_skips(
        &mut self,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        structure: &PassStencil,
    ) {
        if self.checked {
            return;
        }
        self.checked = true;
        let mut skipped = BTreeMap::new();
        let off = PassStencil::default();
        for l in &self.layers {
            let stencil = if matches!(l.layer, 1 | LAYER_3) { structure } else { &off };
            for (_, material, why) in self.gpu.layer_refused_stencil(
                l.layer,
                device,
                if l.layer == 1 { ACCUMULATION.format.native() } else { color_format },
                depth_format,
                &l.selected,
                &l.constants,
                stencil,
            ) {
                *skipped
                    .entry(format!("layer {}: {}: {why}", l.layer, DrawnLayer::material_name(material)))
                    .or_default() += 1;
            }
        }
        add_counts(
            &mut self.refused.lock().unwrap_or_else(|e| e.into_inner()),
            skipped,
        );
    }

    /// Compiles every program the Game look draws with on the frame
    /// graph's targets, and waits for them. A draw waits for each program
    /// it lacks in turn, so a host that keeps drawing something else calls
    /// this on another thread first. All are queued before the first wait,
    /// so the compile workers share them. A program that does not compile
    /// is named by the draw.
    pub fn compile(&mut self, device: &wgpu::Device) {
        if self.lighting != Lighting::Game {
            return;
        }
        let (color, depth) = (COLOUR_FORMAT, DEPTH_FORMAT);
        let marks = native_render::object_state::structure_stencil(0);
        let structure = Self::structure_stencil(depth);
        // The cull and the stencil `GameWorldDraw::encoded` draws with: they
        // are part of a program's key.
        self.gpu.set_inherited_cull(native_render::program::InheritedCull {
            device: None, placements: true, clusters: true, turned: false, replay: false,
        });
        self.gpu.set_stencil(structure.clone());
        let parts = self.game_parts.as_deref().unwrap_or_default();
        let selection = self.gpu.select_unculled(parts).filter(|_| !parts.is_empty());
        if let Some(selection) = &selection {
            self.gpu.prewarm_world(device, color, depth, selection);
        }
        let format = |layer: u8| if layer == 1 { ACCUMULATION.format.native() } else { color };
        for l in &self.layers {
            let stencil = if matches!(l.layer, 1 | LAYER_3) { marks } else { Default::default() };
            self.gpu.prewarm_layer(l.layer, device, format(l.layer), depth, &stencil);
        }
        if let Some(selection) = &selection {
            let unready = self.gpu.unready_materials(device, color, depth, selection);
            let kept = self.gpu.without_materials(parts, &unready);
            if let Some(kept) = self.gpu.select_unculled(&kept) {
                // The programs of a level from another game are asked for
                // only here.
                self.gpu.prepare_refusal(device, color, depth, &kept);
            }
        }
        let off = PassStencil::default();
        for l in &self.layers {
            let stencil = if matches!(l.layer, 1 | LAYER_3) { &structure } else { &off };
            self.gpu.layer_refused_stencil(l.layer, device, format(l.layer), depth, &l.selected, &l.constants, stencil);
        }
    }

    pub fn lighting(&self) -> Lighting {
        self.lighting
    }

    /// Draw in `lighting` from the next record on: the same upload serves
    /// every look ([`Lighting::debug_mode`]).
    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.lighting = lighting;
    }

    /// Draw the blended passes of the sorted transparent geometry. Surface
    /// lighting stages can blend over opaque surfaces and keep their own passes.
    pub fn set_transparent_geometry(&mut self, show: bool) {
        self.gpu.set_layer_blending(layers_load::TRANSPARENT_LAYER, show);
    }

    /// Draw with the fog block `fog` from the next render on: the
    /// translated passes take its ramps `c[12..17]` for the camera as a
    /// game view's do (`ViewInputs::with_view_fog`; `0x00025a10`). The
    /// viewport gives the sky's block with the Fog layer on
    /// (`ViewFog::of_sky`) and [`ViewFog::NONE`], a fogless view's, with
    /// it off.
    pub fn set_view_fog(&mut self, fog: ViewFog) {
        self.view_fog = fog;
    }

    /// Draw one BSP, including its layer-1 target. Returns the number of
    /// layer-1 parts encoded. The viewport draws all BSPs with [`Self::render_all`].
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &Camera,
        clear: Clear,
    ) -> usize {
        Self::render_all(std::slice::from_mut(self), device, queue, color, color_format,
            depth, depth_format, size, camera, clear)
    }

    /// The main view binds target 1 at 0x0002bde2 and draws layer 1 at
    /// 0x0002be45. Every BSP contributes before any layer-3 pass samples it.
    pub(crate) fn render_all(
        worlds: &mut [Self],
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &Camera,
        clear: Clear,
    ) -> usize {
        let Some(first) = worlds.first() else { return 0 };
        let arena = first.pool.begin();
        let extent = (size[0], size[1]);
        let view = render_camera(camera, size);
        // A draw of its own (the Shader tab's preview) runs in its look's
        // debug mode, and leaves the process's as it found it; a hosted
        // frame's host sets it ([`Self::record_worlds`]).
        let before = native_render::debug_mode::current();
        native_render::debug_mode::set(first.lighting.debug_mode());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("editor native world"),
        });
        clear_pass(&mut encoder, color, depth, clear);
        let drawn = Self::record_all(
            worlds, device, queue, &mut encoder, &arena, color, color_format, depth,
            depth_format, size, &view, camera.eye(), native_render::Lighting::Retail,
            |w| editor_view_inputs(&view, extent, &w.view_fog),
        );
        native_render::debug_mode::set(before);
        let patches = arena.upload_commands(queue);
        queue.submit(patches.into_iter().chain([encoder.finish()]));
        queue.on_submitted_work_done(move || drop(arena));
        for world in worlds {
            world.count_skips(device, color_format, depth_format, &Self::structure_stencil(depth_format));
        }
        drawn
    }

    fn structure_stencil(depth_format: wgpu::TextureFormat) -> PassStencil {
        PassStencil::from_device(&native_render::object_state::structure_stencil(0), depth_format)
    }

    /// The world drawn on `encoder` over what `color` and `depth` hold,
    /// for a host that owns the frame (`level-frame`'s world stage on the
    /// frame graph's attachments): [`Self::render_all`] with no clear and
    /// no submit. `inputs` are the view's constants by world (the graph's
    /// own for the scene's camera, with its fog rows); the caller submits
    /// `arena.upload_commands` ahead of `encoder`.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &RenderCamera,
        inputs: &ViewInputs,
        lighting: native_render::Lighting,
    ) -> usize {
        let arena = self.pool.begin();
        let drawn = Self::record_all(
            std::slice::from_mut(self), device, queue, encoder, &arena, color, color_format,
            depth, depth_format, size, camera, camera.position, lighting, |_| *inputs,
        );
        // The patches go to the queue ahead of the frame's encoder, which
        // the frame graph submits after its stages record.
        let patches = arena.upload_commands(queue);
        queue.submit(patches);
        queue.on_submitted_work_done(move || drop(arena));
        drawn
    }

    /// Every BSP of a map drawn on `encoder` for one slot of a frame the
    /// caller owns ([`Phase`]): the Opaque slot's layer 1 and world, the
    /// AfterLights slot's later layers. The uploads the Opaque phase makes
    /// serve the After phase of the same frame, so the phases run in order.
    /// The caller sets the frame's debug mode to the worlds' look
    /// ([`Lighting::debug_mode`]).
    pub fn record_worlds(
        worlds: &mut [Self],
        phase: Phase,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &RenderCamera,
        inputs: &ViewInputs,
        lighting: native_render::Lighting,
    ) -> usize {
        let Some(first) = worlds.first() else { return 0 };
        let arena = first.pool.begin();
        let drawn = Self::record_phase(
            worlds, phase, device, queue, encoder, &arena, color, color_format, depth, depth_format,
            size, camera, camera.position, lighting, |_| *inputs,
        );
        let patches = arena.upload_commands(queue);
        queue.submit(patches);
        queue.on_submitted_work_done(move || drop(arena));
        drawn
    }

    /// The live sky term at the time of day, noted for the frame's later
    /// passes (the clouds, the volumes) when the world has no sun bake:
    /// the world stage's own call when Dynamic finds no sun
    /// (`GpuWorld::sky_frame`).
    pub fn sky_frame(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> native_render::day_cycle::Light {
        self.gpu.sky_frame(device, queue)
    }

    fn record_all(
        worlds: &mut [Self],
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        arena: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        view: &RenderCamera,
        eye: [f32; 3],
        lighting: native_render::Lighting,
        inputs_of: impl Fn(&Self) -> ViewInputs,
    ) -> usize {
        Self::record_phase(
            worlds, Phase::All, device, queue, encoder, arena, color, color_format, depth, depth_format,
            size, view, eye, lighting, inputs_of,
        )
    }

    fn record_phase(
        worlds: &mut [Self],
        phase: Phase,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        arena: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        view: &RenderCamera,
        eye: [f32; 3],
        lighting: native_render::Lighting,
        inputs_of: impl Fn(&Self) -> ViewInputs,
    ) -> usize {
        let Some(first) = worlds.first() else { return 0 };
        if phase == Phase::After {
            // The layers after layer 3 need none of the opaque phase's
            // setup: their uploads went in with it.
            let off = PassStencil::default();
            for layer in LAYERS_AFTER {
                for world in &mut *worlds {
                    world.encode_layer(layer, device, encoder, color, color_format,
                        depth, depth_format, size, eye, &off);
                }
            }
            return 0;
        }
        let extent = (size[0], size[1]);
        let accumulation = (first.lighting == Lighting::Game).then(|| {
            first.accumulation.as_ref().filter(|t| t.size == extent).cloned()
                .unwrap_or_else(|| ACCUMULATION.allocate(device, "editor layer 1", extent))
        });
        let viewport = PassViewport {
            x: 0.0, y: 0.0, width: size[0] as f32, height: size[1] as f32,
        };
        if let Some(target) = &accumulation {
            // 0x0002be01: transparent black, also for a view with no layer-1 draws.
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("editor layer 1 clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
        }
        let mut uploads = gfx::ring::EncoderUploads { device, queue, encoder: &mut *encoder, arena };
        for world in &mut *worlds {
            if let Some(target) = &accumulation {
                world.bind_accumulation(device, target);
            }
            if world.lighting != Lighting::Game {
                continue;
            }
            let inputs = inputs_of(world);
            for l in &world.layers {
                let guest = (l.layer == LAYER_3 && accumulation.is_some()).then_some(ACCUMULATION.size);
                world.gpu.prepare_layer_with_accumulation(
                    l.layer, &mut uploads, &inputs, &l.fogs, &l.constants, guest,
                );
            }
            if world.game_parts.is_none() {
                // The preview's own layer 3 culls with the world's frame.
                world.gpu.prepare(&mut uploads, view, viewport, DEPTH_RULE);
            }
        }

        // Mode 1 (0x0002be36). The section switch at 0x0004d6b5 takes
        // mode 2 for record bit 14. The BSP gather at 0x00134390 leaves
        // its source (visibility-row bit 9) clear for clusters and placements.
        let structure = Self::structure_stencil(depth_format);
        let off = PassStencil::default();
        let mut drawn = 0;
        if let Some(target) = &accumulation {
            for layer in LAYERS_BEFORE {
                for world in &mut *worlds {
                    drawn += world.encode_layer(layer, device, encoder, &target.view, target.format,
                        depth, depth_format, size, eye, &structure);
                }
            }
        }
        for world in &mut *worlds {
            match world.lighting {
                // The collision stage draws the level in this look.
                Lighting::Collision => {}
                Lighting::Flat | Lighting::LightmapOnly | Lighting::LightmapDensity if world.live => {}
                Lighting::Flat | Lighting::LightmapOnly | Lighting::LightmapDensity => {
                    // The game renderer's debug pass over the same world,
                    // in the frame's debug mode (`level_world::encode_debug`).
                    let mut uploads = gfx::ring::EncoderUploads { device, queue, encoder: &mut *encoder, arena };
                    if let Err(why) = native_render::level_world::encode_debug(
                        &mut world.gpu, &mut uploads, view, color, depth, (color_format, depth_format), extent,
                    ) {
                        *world.refused.lock().unwrap_or_else(|e| e.into_inner())
                            .entry(format!("layer 3: the {} view draws nothing ({why})", world.lighting.id()))
                            .or_default() += 1;
                    }
                }
                Lighting::Game => {
                    if let Some(parts) = &world.game_parts {
                        // The game's world stage's draw (`level_world::GameWorldDraw`):
                        // its packets under the Lighting row, its sun frame.
                        // An animated material samples only at a time: with
                        // none the whole world is refused.
                        let time = world.time();
                        let casters = (world.casters.0, world.casters.1.as_slice());
                        let draw = native_render::level_world::GameWorldDraw { parts, camera: view, stencil: structure.clone(), time: Some(time), casters };
                        let on = native_render::level_world::On { uploads: arena, device, queue, color, depth, depth_format, size: extent };
                        let texaccum = accumulation.as_ref().map(|t| (&t.view, ACCUMULATION.size));
                        let inputs = inputs_of(world);
                        let was_undrawn = world.undrawn.take().is_some();
                        match draw.encoded(&mut world.gpu, &on, (color_format, depth_format), lighting, &inputs, texaccum) {
                            Ok(drawn) => {
                                // A material that cannot draw leaves out its own
                                // parts: named, with how many, in `view.stats`.
                                let mut refused = world.refused.lock().unwrap_or_else(|e| e.into_inner());
                                for (material, why, parts) in &drawn.dropped {
                                    refused.insert(format!("layer 3: material {material} draws nothing ({why})"), *parts);
                                }
                                drop(refused);
                                let without: HashSet<u16> = drawn.dropped.iter().map(|(material, ..)| *material).collect();
                                world.relit |= was_undrawn || world.lit_without.as_ref() != Some(&without);
                                world.lit_without = Some(without);
                                (drawn.encoded.commands)(encoder);
                            }
                            Err(why) => {
                                *world.refused.lock().unwrap_or_else(|e| e.into_inner())
                                    .entry(format!("layer 3: the game's world draws nothing ({why})")).or_default() += 1;
                                world.undrawn = (!parts.is_empty()).then_some(why);
                                world.relit |= !was_undrawn;
                            }
                        }
                    } else if world.sketch {
                        world.gpu.encode(device, encoder, color, color_format, depth, depth_format, viewport, extent);
                    } else {
                        // The preview's own layer 3; with none, nothing
                        // stands in and the gap is named (`NativeWorld::gap`).
                        world.encode_layer(LAYER_3, device, encoder, color, color_format,
                            depth, depth_format, size, eye, &structure);
                    }
                }
            }
        }
        if phase == Phase::All {
            for layer in LAYERS_AFTER {
                for world in &mut *worlds {
                    world.encode_layer(layer, device, encoder, color, color_format,
                        depth, depth_format, size, eye, &off);
                }
            }
        }
        drawn
    }

    /// What the last [`NativeWorld::render`]'s cull kept, read back from
    /// the GPU (blocking).
    pub fn cull_stats(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> CullStats {
        self.gpu.read_cull_stats(device, queue)
    }
}

/// Clear what `clear` names of the target, in a pass of its own.
fn clear_pass(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clear: Clear,
) {
    if clear.color.is_some() || clear.depth {
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("editor native clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: match clear.color {
                        Some([r, g, b]) => wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        None => wgpu::LoadOp::Load,
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: if clear.depth {
                        wgpu::LoadOp::Clear(1.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: depth.texture().format().has_stencil_aspect().then_some(wgpu::Operations {
                    load: if clear.depth { wgpu::LoadOp::Clear(0) } else { wgpu::LoadOp::Load },
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
    }
}

/// A selected placement's model: mixed 0.45 of the way to the scene's
/// selection orange (`render.rs`, `Instance::at` and the scene shader's
/// `mix(.., vec3(1.0, 0.78, 0.25), tint.a)`), as RGBA8.
pub const SELECTED_HIGHLIGHT: [u8; 4] = [255, 199, 64, 115];

/// The inverse of a rigid node matrix with a uniform scale: `invert(m)
/// ∘ m` is the identity.
pub fn invert(m: &NodeMatrix) -> NodeMatrix {
    let s = if m.scale != 0.0 { 1.0 / m.scale } else { 0.0 };
    // The rows of the transposed rotation are the axes' components.
    let col = |k: usize| [m.forward[k], m.left[k], m.up[k]];
    let r = NodeMatrix {
        scale: s,
        forward: col(0),
        left: col(1),
        up: col(2),
        position: [0.0; 3],
    };
    let p = r.point(m.position);
    NodeMatrix {
        position: [-p[0], -p[1], -p[2]],
        ..r
    }
}

/// A placement's transform as a node matrix: its axes, scale and
/// position ([`crate::scene::model_to_world`]).
pub fn placement_matrix(m: &Marker) -> NodeMatrix {
    NodeMatrix {
        scale: m.scale,
        forward: m.axes[0],
        left: m.axes[1],
        up: m.axes[2],
        position: m.position,
    }
}

/// A model's nodes in their rest pose under `placement`: each node's
/// world matrix is the placement after the node's rest frame (the inverse
/// of its inverse rest frame), so every vertex lands where the placement
/// puts its model-space position.
pub fn rest_nodes(model: &Model, placement: &NodeMatrix) -> Vec<NodeMatrix> {
    let rest = |inv: &NodeMatrix| placement.compose(&invert(inv));
    if model.inverse_binds.is_empty() {
        vec![*placement]
    } else {
        model.inverse_binds.iter().map(rest).collect()
    }
}

/// One node of a render model's skeleton, as a pose needs it: the parent
/// link and the node's own default channels (`mode` node `+4` parent,
/// `+0xc` translation, `+0x18` orientation, `+0x28` scale).
/// [`super::native_view::preview::Piece`] carries one per node, in model
/// node order, which is the animation graph's node order too (the engine
/// writes an animation's channels by node index into the object's nodes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkeletonNode {
    pub parent: i16,
    pub translation: [f32; 3],
    /// Unit quaternion `[x, y, z, w]`, the node's default orientation.
    pub rotation: [f32; 4],
    /// The channel's default scale: the `mode` node stores none (the
    /// words at `+0x28` are its inverse rest frame), so 1.
    pub scale: f32,
}

/// A column-major `T·R·S` matrix, as `tags::anim_sample` composes one, as
/// a node matrix: the rotation's columns as the axes, the uniform scale
/// their length, the translation the position.
fn mat4_node(m: &tags::anim_sample::Mat4) -> NodeMatrix {
    let length =
        |c: usize| (m[c][0] * m[c][0] + m[c][1] * m[c][1] + m[c][2] * m[c][2]).sqrt();
    let scale = length(0).max(length(1)).max(length(2));
    let axis = |c: usize| {
        let s = if scale > 0.0 { 1.0 / scale } else { 0.0 };
        [m[c][0] * s, m[c][1] * s, m[c][2] * s]
    };
    NodeMatrix {
        scale,
        forward: axis(0),
        left: axis(1),
        up: axis(2),
        position: [m[3][0], m[3][1], m[3][2]],
    }
}

/// A model's nodes under a sampled pose, in place of [`rest_nodes`]: the
/// animation's channels over the node defaults, composed up the render
/// model's node tree, then placed. `pose` is a clip's sample at a frame
/// ([`tags::anim_sample::AnimationClip::sample`]), merged with
/// `skeleton`'s defaults first (a channel the animation supplies none for
/// is the node's own); an overlay can have been applied to it already
/// with [`tags::anim_sample::Pose::add_overlay`]. This is the engine's
/// own composition (docs/engine/sim-anim/anim-sampling.md; the Halo 1 converter
/// writes rotations in this convention and its disc round-trip
/// `h1-assets/src/models/skin_tests.rs` checks it), settled for the pose
/// viewer by slice M1 of docs/apps/studio/rich-editors.md.
pub fn posed_nodes(
    skeleton: &[SkeletonNode],
    pose: &tags::anim_sample::Pose,
    placement: &NodeMatrix,
) -> Result<Vec<NodeMatrix>, String> {
    let defaults: Vec<tags::anim_sample::NodeDefault> = skeleton
        .iter()
        .map(|n| tags::anim_sample::NodeDefault {
            parent: n.parent,
            rotation: n.rotation,
            translation: n.translation,
            scale: n.scale,
        })
        .collect();
    let merged = pose.merged(&defaults).map_err(|e| e.to_string())?;
    let parents: Vec<i16> = skeleton.iter().map(|n| n.parent).collect();
    let worlds = merged.world_matrices(&parents).map_err(|e| e.to_string())?;
    Ok(worlds
        .iter()
        .map(|w| placement.compose(&mat4_node(w)))
        .collect())
}

/// A model's bounding sphere under `placement`: its box's centre and
/// half diagonal, placed and scaled.
pub fn placed_sphere(model: &Model, placement: &NodeMatrix) -> ([f32; 3], f32) {
    let Some(b) = model.bounds else {
        return (placement.position, 0.0);
    };
    let c: [f32; 3] = std::array::from_fn(|k| (b.min[k] + b.max[k]) * 0.5);
    let h: f32 = (0..3)
        .map(|k| (b.max[k] - b.min[k]).powi(2))
        .sum::<f32>()
        .sqrt()
        * 0.5;
    (placement.point(c), h * placement.scale.abs())
}

/// A placed object's model for the native renderer, with the base map of
/// each material it draws.
#[derive(Clone, Debug)]
pub struct NativeModel {
    /// The object tag the model is drawn for (a collection's first entry).
    pub object: TagId,
    pub model: Model,
    base: HashMap<u16, Image>,
    base_value: HashMap<u16, f32>,
}

impl NativeModel {
    /// Object `object`'s model with no base map: each material is drawn in
    /// the preview's grey.
    pub fn of_model(object: TagId, model: Model) -> Self {
        Self { object, model, base: HashMap::new(), base_value: HashMap::new() }
    }

    /// The same, with `image` on `material`.
    pub fn with_base(mut self, material: u16, image: Image) -> Self {
        self.base.insert(material, image);
        self
    }

    /// The base map material `material` is drawn with (a material with
    /// none decoded has the preview's grey): Studio's CPU pictures read
    /// it (the Pixels bench's 3D preview).
    pub fn base_map(&self, material: u16) -> Option<&Image> {
        self.base.get(&material)
    }

    /// The materials with a base map, in no order.
    pub fn base_materials(&self) -> impl Iterator<Item = u16> + '_ {
        self.base.keys().copied()
    }
}

/// The models of the object tags the open map places, read once each
/// when the map opens.
#[derive(Clone, Debug, Default)]
pub struct NativeModels {
    /// Shared, so a copy (a tag read after the map opened, while the
    /// viewport holds the old set) copies no model.
    models: HashMap<TagId, std::sync::Arc<NativeModel>>,
    /// Each tag that has no model to draw, and why.
    pub errors: Vec<(TagId, String)>,
}

impl NativeModels {
    /// Read the model of every tag in `objects` (each once).
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        objects: impl IntoIterator<Item = TagId>,
    ) -> Self {
        let mut out = Self::default();
        out.add(map, files, objects);
        out
    }

    /// Read the model of each tag in `objects` not read before (modelled
    /// or refused): a tag placed after the map opened. Nothing is read
    /// once the map's tag metadata has failed (its error is under
    /// `TagId::NULL`).
    pub fn add<R: Read + Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        objects: impl IntoIterator<Item = TagId>,
    ) {
        let mut objects: Vec<TagId> = objects
            .into_iter()
            .filter(|&o| o != TagId::NULL && !self.has_read(o))
            .collect();
        if objects.is_empty() || self.has_read(TagId::NULL) {
            return;
        }
        objects.sort_by_key(|o| o.0);
        objects.dedup();
        let ctx = match tags::object::Context::read(map) {
            Ok(c) => c,
            Err(e) => {
                self.errors.push((TagId::NULL, e.to_string()));
                return;
            }
        };
        for object in objects {
            match read_model(map, &ctx, files, object) {
                Ok(m) => {
                    self.models.insert(object, std::sync::Arc::new(m));
                }
                Err(e) => self.errors.push((object, e)),
            }
        }
    }

    /// Whether `object`'s model was read (drawn or refused).
    pub fn has_read(&self, object: TagId) -> bool {
        self.models.contains_key(&object) || self.errors.iter().any(|(t, _)| *t == object)
    }

    /// Models made elsewhere (tests): `(object tag, model, base maps)`.
    pub fn from_models(
        models: impl IntoIterator<Item = (TagId, Model, HashMap<u16, Image>)>,
    ) -> Self {
        Self {
            models: models
                .into_iter()
                .map(|(object, model, base)| {
                    (
                        object,
                        std::sync::Arc::new(NativeModel {
                            object,
                            model,
                            base,
                            base_value: HashMap::new(),
                        }),
                    )
                })
                .collect(),
            errors: Vec::new(),
        }
    }

    /// The model drawn for object tag `object`.
    pub fn of(&self, object: TagId) -> Option<&NativeModel> {
        self.models.get(&object).map(|m| m.as_ref())
    }

    pub fn len(&self) -> usize {
        self.models.len()
    }

    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }
}

/// One object tag's model: its collection resolved to the first entry,
/// its render model loaded by `native_render::model_load`, and the draws
/// whose base map decodes.
fn read_model<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &tags::object::Context,
    files: &mut ResourceFiles,
    object: TagId,
) -> Result<NativeModel, String> {
    let (definition, _) = crate::object_collision::resolve(ctx, object)?;
    let loaded =
        native_render::model_load::load_object_model(map, ctx, &mut Files(files), definition)
            .map_err(|e| e.to_string())?;
    let mut model = loaded.model;
    let mut maps = HashMap::new();
    for m in model.materials() {
        let Some(&shader) = loaded.shaders.get(usize::from(m)) else {
            continue;
        };
        let Some(bitmap) = load::base_map(map, shader) else {
            continue;
        };
        if let Some(image) = load::decode_first(map, files, bitmap) {
            maps.insert(m, image);
        }
    }
    model.draws.retain(|d| maps.contains_key(&d.material));
    if model.draws.is_empty() {
        return Err("no draw of the model has a base map".into());
    }
    Ok(NativeModel {
        object,
        model,
        base: maps,
        base_value: HashMap::new(),
    })
}

/// Ownership of one level's placements, in draw order. Locate their authored
/// origins once when a split view first needs them. Changing the camera or
/// drawing another pass of that view does not change the answer.
#[derive(Default)]
pub struct PlacementBsps {
    origins: Vec<[f32; 3]>,
    owners: Vec<Option<usize>>,
    shown: Vec<usize>,
}

impl PlacementBsps {
    pub fn push(&mut self, origin: [f32; 3]) {
        self.origins.push(origin);
    }

    /// An empty subset draws everything, including objects outside the level.
    /// Without collision yet there is no evidence for drawing a particular
    /// object in any one subset.
    pub fn show_bsps(
        &mut self,
        bsps: &[usize],
        collision: Option<&crate::collision_view::LevelCollision>,
    ) {
        self.shown.clear();
        self.shown.extend_from_slice(bsps);
        if let Some(level) = collision.filter(|_| !bsps.is_empty()) {
            for &origin in &self.origins[self.owners.len()..] {
                self.owners
                    .push(level.locate(origin, None).map(|hit| hit.bsp));
            }
        }
    }

    pub fn all(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn visible(&self, index: usize) -> bool {
        self.shown.is_empty()
            || matches!(self.owners.get(index), Some(Some(bsp)) if self.shown.contains(bsp))
    }
}

/// The placed objects on the GPU: every model of a [`NativeModels`], and
/// the placements to draw, each in its rest pose, through the game's model
/// pass (`model_gpu::GpuModels`, the frame graph's bodies stage's), in the
/// frame's debug mode.
pub struct NativeObjects {
    gpu: GpuModels,
    /// GPU model index per object tag.
    uploaded: HashMap<TagId, u32>,
    /// (GPU model, node matrices, world sphere, highlight) per placement.
    placed: Vec<(u32, Vec<NodeMatrix>, ([f32; 3], f32), [u8; 4])>,
    bsps: PlacementBsps,
    pool: gfx::ring::UploadPool,
}

impl NativeObjects {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        models: &NativeModels,
    ) -> Self {
        let mut gpu = GpuModels::new(device, queue);
        let mut uploaded = HashMap::new();
        let mut objects: Vec<_> = models.models.values().collect();
        objects.sort_by_key(|m| m.object.0);
        for m in objects {
            let index = gpu.add_model(device, queue, m.model.clone(), &mut |k| m.base.get(&k).cloned());
            uploaded.insert(m.object, index);
        }
        Self {
            gpu,
            uploaded,
            placed: Vec::new(),
            bsps: PlacementBsps::default(),
            pool: Default::default(),
        }
    }

    /// The placements to draw: each one whose object tag has a model,
    /// the `selected` ones highlighted as the scene's models are.
    pub fn place<'a>(
        &mut self,
        models: &NativeModels,
        markers: impl IntoIterator<Item = &'a Marker>,
        selected: &[(crate::BlockKind, usize)],
    ) {
        self.bsps = PlacementBsps::default();
        self.placed = markers
            .into_iter()
            .filter_map(|m| {
                let object = m.object?;
                let index = *self.uploaded.get(&object)?;
                let model = &models.of(object)?.model;
                self.bsps.push(m.position);
                let placement = placement_matrix(m);
                let highlight = if selected.contains(&(m.block, m.index)) {
                    SELECTED_HIGHLIGHT
                } else {
                    [0; 4]
                };
                Some((
                    index,
                    rest_nodes(model, &placement),
                    placed_sphere(model, &placement),
                    highlight,
                ))
            })
            .collect();
    }

    /// The placements to draw with their node matrices given (a posed
    /// model, as [`posed_nodes`] builds them), in place of the rest pose
    /// [`Self::place`] computes: one per entry whose object tag has been
    /// uploaded, with the sphere the posed vertices lie in.
    pub fn place_posed<'a>(
        &mut self,
        entries: impl IntoIterator<Item = (&'a TagId, &'a [NodeMatrix], ([f32; 3], f32))>,
    ) {
        self.bsps = PlacementBsps::default();
        self.placed = entries
            .into_iter()
            .filter_map(|(object, nodes, sphere)| {
                let index = *self.uploaded.get(object)?;
                self.bsps.push(sphere.0);
                Some((index, nodes.to_vec(), sphere, [0; 4]))
            })
            .collect();
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(
        &mut self,
        bsps: &[usize],
        collision: Option<&crate::collision_view::LevelCollision>,
    ) {
        self.bsps.show_bsps(bsps, collision);
    }

    /// How many placements are drawn.
    pub fn placed(&self) -> usize {
        if self.bsps.all() {
            return self.placed.len();
        }
        (0..self.placed.len())
            .filter(|&i| self.bsps.visible(i))
            .count()
    }

    /// How many of them are highlighted as selected.
    pub fn highlighted(&self) -> usize {
        self.placed
            .iter()
            .enumerate()
            .filter(|(i, p)| p.3[3] > 0 && self.bsps.visible(*i))
            .count()
    }

    /// Clear what `clear` names, then draw the placements over what
    /// `color` and `depth` hold, seen by `camera`, with the world pass's
    /// depth rule. Returns how many (object, part) draws were made.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &Camera,
        clear: Clear,
    ) -> usize {
        let view = render_camera(camera, size);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("editor native objects"),
        });
        clear_pass(&mut encoder, color, depth, clear);
        let arena = self.pool.begin();
        let drawn = self.record_in(
            device, queue, &mut encoder, &arena, color, color_format, depth, depth_format, size, &view,
        );
        let patches = arena.upload_commands(queue);
        queue.submit(patches.into_iter().chain([encoder.finish()]));
        queue.on_submitted_work_done(move || drop(arena));
        drawn
    }

    /// The placements drawn on `encoder` over what `color` and `depth`
    /// hold: [`Self::render`] with no clear and no submit, for a host that
    /// owns the frame (`level-frame`'s objects stage on the frame graph's
    /// attachments).
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        camera: &RenderCamera,
    ) -> usize {
        let arena = self.pool.begin();
        let drawn = self.record_in(
            device, queue, encoder, &arena, color, color_format, depth, depth_format, size, camera,
        );
        let patches = arena.upload_commands(queue);
        queue.submit(patches);
        queue.on_submitted_work_done(move || drop(arena));
        drawn
    }

    fn record_in(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        arena: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        view: &RenderCamera,
    ) -> usize {
        let objects: Vec<ObjectInput<'_>> = self
            .placed
            .iter()
            .enumerate()
            .filter(|(i, _)| self.bsps.visible(*i))
            .map(|(_, (model, nodes, sphere, highlight))| ObjectInput {
                model: *model,
                nodes,
                sphere: *sphere,
                highlight: *highlight,
            })
            .collect();
        {
            let mut uploads = gfx::ring::EncoderUploads {
                device,
                queue,
                encoder: &mut *encoder,
                arena,
            };
            self.gpu
                .prepare(device, &mut uploads, view, DEPTH_RULE, &objects);
        }
        self.gpu.encode(
            device,
            encoder,
            color,
            color_format,
            depth,
            depth_format,
            PassViewport {
                x: 0.0,
                y: 0.0,
                width: size[0] as f32,
                height: size[1] as f32,
            },
        )
    }
}

pub mod animate;
pub mod code;
pub mod live;
pub mod materials;
pub mod preview;
pub mod sketch;
pub mod surface;

#[test]
fn placement_bsps_use_the_floor_and_restore_the_whole_level() {
    use crate::fixture::{ROOM_AT, fixture_with_collision};

    let mut map = Map::from_reader(std::io::Cursor::new(fixture_with_collision())).unwrap();
    let level = crate::collision_view::LevelCollision::read(&mut map, &[]).unwrap();
    let [x, y, z] = ROOM_AT;
    let mut bsps = PlacementBsps::default();
    bsps.push([x + 3.0, y + 4.0, z + 1.0]);
    bsps.push([x - 3.0, y + 4.0, z + 1.0]);
    bsps.show_bsps(&[0], None);
    assert!(!bsps.visible(0));
    bsps.show_bsps(&[0], Some(&level));
    assert!(bsps.visible(0));
    assert!(!bsps.visible(1));
    bsps.show_bsps(&[1], Some(&level));
    assert!(!bsps.visible(0));
    bsps.show_bsps(&[1, 0], None);
    assert!(bsps.visible(0));
    bsps.show_bsps(&[], None);
    assert!(bsps.visible(0) && bsps.visible(1));
}

#[cfg(test)]
mod tests;
