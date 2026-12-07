//! The viewport's world on the native renderer (docs/apps/studio/editor.md, "What the viewport shows, and what it does not yet"): one BSP
//! loaded with `native_render::load::load_world`, its base maps and
//! lightmap pages decoded by the renderer's own decodes, uploaded with
//! `GpuWorld::new` and drawn with the editor's camera into the viewport's
//! colour and depth targets. The look is base map times lightmap, drawn
//! as a translated pass (`native_render::base_look`; the renderer's
//! `world.wgsl` when that does not compile). The Lighting menu's modes
//! swap the images the world is uploaded with ([`Lighting`]).
//!
//! Step 2 (slice P15) adds the world layers 1, 5, 7, 8, 15 and 20 with their
//! own translated passes ([`NativeLayers`]): loaded as the game loads
//! them, planned with no game, drawn in the Game mode around the base
//! look, and every material left out named with its cause in
//! `view.stats`.
use crate::geometry::{Camera, Marker};
use assets::ResourceFiles;
use map::{Map, TagId};
use native_render::base_look::{self, PassKey, SetKeys};
use native_render::camera::RenderCamera;
use native_render::cull::CullStats;
use native_render::frame_graph::targets::{ACCUMULATION, GUEST, Target};
use native_render::gpu::{DepthRule, GpuWorld, Image, PassStencil, PassViewport};
use native_render::instances::ObjectInput;
use native_render::layers_load::{self, LayersView, StaticLayer};
use native_render::load;
use native_render::look::{HostStage, Stage};
use native_render::model::{Model, NodeMatrix};
use native_render::model_gpu::GpuModels;
use native_render::program::{GAME_VIEW_GIVEN, ViewFog, ViewInputs};
use native_render::stage_images::{StageDecoder, StageImages};
use native_render::world::{LightmapKey, Owner, World, keep_draws};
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

impl ScenePalette {
    /// Read the palette copied at startup from the open source's Xbox image
    /// (`tags::lighting::scene_palette`, which the light bake reads too).
    pub fn read(xbe: &xbe::Xbe<'_>) -> Result<Self, String> {
        tags::lighting::scene_palette(|va, len| xbe.bytes_at(va, len).ok()).map(Self)
    }

    fn decoder(palette: Option<&Self>) -> StageDecoder {
        // 0x15b70 sets the default on every stage. Structure draws can
        // replace stage 3 at 0x4d416 with the current lightmap's palette.
        let entries = palette.map(|p| p.0.to_vec());
        StageDecoder::new([entries.clone(), entries.clone(), entries, None])
    }
}

/// What the viewport's world shows (the Lighting menu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lighting {
    /// The native renderer's picture: base map times lightmap.
    #[default]
    Game,
    /// Base maps at full brightness, no lightmap: geometry in dark places.
    Flat,
    /// The lightmap on white: the lighting alone.
    LightmapOnly,
    /// Flat at a third of its strength, for the collision layers on top.
    Collision,
}

impl Lighting {
    pub const ALL: [Self; 4] = [Self::Game, Self::Flat, Self::LightmapOnly, Self::Collision];

    /// The menu's name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Game => "Game",
            Self::Flat => "Flat",
            Self::LightmapOnly => "Lightmap only",
            Self::Collision => "Collision",
        }
    }

    /// The id the socket API and the saved layout use.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Flat => "flat",
            Self::LightmapOnly => "lightmap",
            Self::Collision => "collision",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    /// Whether this is one of the editor's own debug looks (Flat, Lightmap
    /// only, Collision): Studio's stand-ins, not the game's picture. A
    /// render view draws none of them (docs/apps/studio/frame.md, "One
    /// World").
    pub const fn is_debug(self) -> bool {
        !matches!(self, Self::Game)
    }

    /// A material's base map as this mode draws it.
    pub fn base(self, image: &Image) -> Image {
        match self {
            Self::Game | Self::Flat => image.clone(),
            Self::LightmapOnly => Image::solid([255; 4]),
            Self::Collision => scaled(image, 1, 3),
        }
    }

    /// A lightmap page as this mode draws it; `None` draws white.
    pub fn page(self, image: &Image) -> Option<Image> {
        match self {
            Self::Game | Self::LightmapOnly => Some(image.clone()),
            Self::Flat | Self::Collision => None,
        }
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

/// `image` with its colour (not alpha) times `num / den`, every level.
/// Its BC blocks are dropped: they no longer match the pixels.
fn scaled(image: &Image, num: u16, den: u16) -> Image {
    let scale = |rgba: &[u8]| -> Vec<u8> {
        rgba.chunks_exact(4)
            .flat_map(|p| {
                let c = |v: u8| (u16::from(v) * num / den) as u8;
                [c(p[0]), c(p[1]), c(p[2]), p[3]]
            })
            .collect()
    };
    Image::from_rgba(
        image.width,
        image.height,
        scale(&image.rgba),
        image.mips.iter().map(|m| scale(m)).collect(),
    )
}

/// The depth rule the editor's world writes: view depth over the far
/// plane floored to D24's step, the W-buffer's, which the translated base
/// look stores (`base_look`, `xps_w_depth`) and the `world.wgsl` pass,
/// the models and the overlays write too ([`depth_of`]), so a surface
/// drawn over the level at the level's depth passes its depth test.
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
struct Files<'a>(&'a mut ResourceFiles);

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

/// One BSP's world and its decoded images, on the CPU: uploaded again
/// when the Lighting mode changes.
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
    stats: NativeStats,
    /// Why the lightmap did not read, when it did not.
    pub lightmap_error: Option<String>,
    /// The world layers, when the BSP was read from a map
    /// ([`NativeLoad::read`]).
    layers: Option<Arc<NativeLayers>>,
    /// The base look's translated passes ([`base_passes_of`]), or why
    /// `world.wgsl` draws it instead.
    base_passes: Result<Arc<BasePasses>, String>,
    /// Why the GPU did not bind the base look's passes, when a
    /// [`NativeWorld`] found that it could not (the check above passed).
    base_unbound: Arc<std::sync::OnceLock<String>>,
    /// The parts the last [`NativeWorld`] made from this load leaves out,
    /// as `layer N: material M: cause` with how many: found when it binds
    /// its sets and when it first draws them ([`NativeLoad::parts_refused`]).
    gpu_refused: Arc<std::sync::Mutex<BTreeMap<String, usize>>>,
    /// The world as the game builds it (`native_render::level_world`):
    /// what the Game mode draws, through the game's world programs.
    /// `None` for a load built from images.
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
}

/// The base look's programs by key ([`base_look::base_programs`]).
type BasePasses = HashMap<PassKey, Vec<native_render::fog_gpu::FogProgram>>;

/// `world`'s base look as translated passes, or why it cannot be: a
/// program that does not compile, or a placement with no model rows (the
/// rigid program reads them; `FogSet::new` leaves such a part out). The
/// world holds only draws with a base map, and a lit draw's page falls
/// back to white, so every other part binds.
fn base_passes_of(
    world: &World,
    samplers: &dyn Fn(u16) -> base_look::BaseSamplers,
) -> Result<Arc<BasePasses>, String> {
    let programs = base_look::base_programs_sampled(
        world
            .draws
            .iter()
            .map(|d| (d.material, d.lightmap.is_some())),
        samplers,
    )
    .map_err(|why| format!("the base look does not compile: {why}"))?;
    for d in &world.draws {
        if let Owner::Instance(i) = d.owner
            && world.rows(i).is_none()
        {
            return Err(format!("placement {i} has no model rows"));
        }
    }
    Ok(Arc::new(programs))
}

/// Each material's base-look samplers ([`base_look::BaseSamplers`]) from
/// the game's own layer-3 passes (`game`'s programs, compiled as the
/// game's world load compiles them; else the passes `layers` compiled for
/// the Shader tab): the base map's stage states
/// where the material's pass samples its base-map bitmap (`base_bitmaps`),
/// the lightmap's where it samples its page, and for a material whose
/// pass did not compile the page's states most layer-3 passes of the BSP
/// sample with (the game's filtering of the same pages).
pub fn base_samplers(
    layers: Option<&NativeLayers>,
    game: Option<&native_render::level_world::GameWorld>,
    base_bitmaps: &HashMap<u16, TagId>,
) -> Box<dyn Fn(u16) -> base_look::BaseSamplers> {
    use tags::shader::StageStates;
    let mut own: HashMap<u16, base_look::BaseSamplers> = HashMap::new();
    let mut pages: Vec<(StageStates, usize)> = Vec::new();
    let mut materials: Vec<(u16, &native_render::program::MaterialProgram)> = match game {
        Some(g) => g.programs.iter().map(|(&m, p)| (m, p)).collect(),
        None => layers
            .and_then(|l| l.layer3.as_ref())
            .map(|l3| l3.data.programs.iter().filter_map(|(&m, ps)| Some((m, &ps.first()?.program))).collect())
            .unwrap_or_default(),
    };
    materials.sort_by_key(|(m, _)| *m);
    for (m, p) in materials {
        let at = |want: &dyn Fn(Stage) -> bool| {
            (0..4)
                .find(|&n| p.dims[n].is_some() && want(p.stages[n]))
                .and_then(|n| p.samplers[n])
        };
        let lightmap = at(&|s| s == Stage::Lightmap);
        let base = base_bitmaps
            .get(&m)
            .and_then(|&b| at(&|s| matches!(s, Stage::Bitmap { bitmap, .. } if bitmap == b)));
        if let Some(l) = lightmap {
            match pages.iter_mut().find(|(s, _)| *s == l) {
                Some((_, n)) => *n += 1,
                None => pages.push((l, 1)),
            }
        }
        own.insert(m, base_look::BaseSamplers { base, lightmap });
    }
    // The first of the most common, in material order.
    let common = pages
        .iter()
        .fold(None::<(StageStates, usize)>, |best, &(s, n)| match best {
            Some((_, b)) if b >= n => best,
            _ => Some((s, n)),
        })
        .map(|(s, _)| s);
    Box::new(move |m| {
        let mut s = own.get(&m).copied().unwrap_or_default();
        s.lightmap = s.lightmap.or(common);
        s
    })
}

impl NativeLoad {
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
        let loaded = load::load_world(map, &mut Files(files), index).map_err(|e| e.to_string())?;
        let mut base = HashMap::new();
        let mut base_bitmaps = HashMap::new();
        for m in loaded.world.materials() {
            let bitmap = loaded
                .shaders
                .get(usize::from(m))
                .and_then(|&shader| load::base_map(map, shader));
            let image = bitmap.and_then(|bitmap| load::decode_first(map, files, bitmap));
            if let (Some(bitmap), Some(image)) = (bitmap, image) {
                base.insert(m, image);
                base_bitmaps.insert(m, bitmap);
            }
        }
        let bitmap = loaded
            .lightmap_bitmap
            .and_then(|id| tags::DecodedTag::read(map, id).ok())
            .and_then(|tag| match tag.data {
                tags::TagData::Bitmap(b) => Some(b),
                _ => None,
            });
        let mut pages = HashMap::new();
        // The game's pages carry their mip chains (`native_world_glue::load_ready`).
        let mut game_pages = HashMap::new();
        for k in loaded.world.lightmap_keys() {
            let mut decoded = |mips| {
                bitmap
                    .as_ref()
                    .and_then(|b| b.images.get(usize::from(k.page)))
                    .zip(load::page_palette(&loaded.palettes, k).ok())
                    .and_then(|(image, palette)| load::decode_lightmap(image, palette, files, mips).ok())
            };
            if let Some(image) = decoded(false) {
                pages.insert(k, image);
            }
            if let Some(image) = decoded(true) {
                game_pages.insert(k, image);
            }
        }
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
            palette,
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
            &mut ScenePalette::decoder(palette),
        );
        let mut out = Self::new(loaded.bsp, loaded.world, base, pages);
        // The base look samples as the game's own passes do.
        let samplers = base_samplers(Some(&layers), Some(&game), &base_bitmaps);
        out.base_passes = base_passes_of(&out.world, &*samplers);
        out.base_bitmaps = base_bitmaps;
        out.layers = Some(Arc::new(layers));
        out.game = Some(Arc::new(game));
        out.stats.failed_sections = loaded.failed_sections;
        out.checksum = Some(loaded.checksum);
        out.index = Some(index);
        out.lightmap_error = loaded.lightmap_error;
        Ok(out)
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
        let base_passes = base_passes_of(&world, &|_| base_look::BaseSamplers::default());
        Self {
            bsp,
            world,
            base,
            base_bitmaps: HashMap::new(),
            pages,
            stats,
            lightmap_error: None,
            layers: None,
            base_passes,
            base_unbound: Default::default(),
            gpu_refused: Default::default(),
            game: None,
            bake: None,
            bake_note: None,
            checksum: None,
            index: None,
        }
    }

    /// Takes BSP `index`'s bake (`level`, its map) as the game's world
    /// load does (`level_light::relight::level_bake` over `checkout` and
    /// the data `root`; docs/engine/native-render/world/level-world.md,
    /// "Our bake"): the bundle of the BSP's state, else a stale one of its
    /// structure, else none, with the live bounce beside it. Returns
    /// whether the bake the Game mode binds changed (a new upload is due).
    pub fn take_bake<R: Read + Seek>(
        &mut self,
        level: &mut Map<R>,
        index: usize,
        checkout: &std::path::Path,
        root: Option<&std::path::Path>,
    ) -> bool {
        let (true, Ok(index), Some(checksum)) = (self.game.is_some(), u16::try_from(index), self.checksum) else { return false };
        let picked = level_light::relight::level_bake(level, index, checksum, checkout, root, false);
        let note = (picked.chosen.source.name().to_owned(), picked.chosen.why.clone());
        let state = |b: &Option<native_render::level_world::Baked>| {
            b.as_ref().map(|b| (b.bundle.manifest.state_hash, b.live.as_ref().map(|l| l.state_hash)))
        };
        let baked = picked.into_baked();
        let changed = state(&baked) != state(&self.bake);
        self.bake = baked;
        self.bake_note = Some(note);
        changed
    }

    /// [`Self::take_bake`] for the BSP this load read, from `roots`.
    pub fn retake_bake<R: Read + Seek>(&mut self, level: &mut Map<R>, roots: &crate::session::BakeRoots) -> bool {
        match self.index {
            Some(index) => self.take_bake(level, index, &roots.checkout, Some(&roots.data)),
            None => false,
        }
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

    /// The game's world when `lighting` draws it: the Game mode, and the
    /// world has a compiled program. A world none of whose materials
    /// compile draws the base look ([`Self::upload`]), so stats and picking
    /// read the base look's.
    fn game_drawn(&self, lighting: Lighting) -> Option<&native_render::level_world::GameWorld> {
        self.game().filter(|g| lighting == Lighting::Game && !g.programs.is_empty())
    }

    /// The render view's gap for this BSP (docs/apps/studio/frame.md, "One
    /// World"): the game's world draws nothing of it, so the render view
    /// shows nothing there and names why. `None` when the game's world
    /// draws it.
    pub fn render_gap(&self) -> Option<String> {
        self.game_drawn(Lighting::Game).is_none().then(|| no_game_world(self.bsp))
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

    /// Why `world.wgsl` draws this BSP's base look in place of its
    /// translated pass, when it does; the world layers are off then (their
    /// depths would not agree with it).
    pub fn base_fallback(&self) -> Option<&str> {
        match &self.base_passes {
            Err(why) => Some(why),
            Ok(_) => self.base_unbound.get().map(String::as_str),
        }
    }

    /// What `lighting` draws: in the Game mode the game's world's parts.
    pub fn stats(&self, lighting: Lighting) -> NativeStats {
        let mut s = self.stats;
        if let Some(g) = self.game_drawn(lighting) {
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

    /// The world `lighting` draws: the game's in the Game mode (its
    /// vertices and indices are the load's), the base look's else.
    fn drawn(&self, lighting: Lighting) -> &World {
        match self.game_drawn(lighting) {
            Some(g) => &g.world,
            None => &self.world,
        }
    }

    /// The triangles `lighting` draws in world space, for picking with the
    /// same ray code as the editor's world ([`crate::geometry::surface`]).
    /// What is picked is what is seen.
    pub fn triangles(&self, lighting: Lighting) -> Vec<crate::geometry::Tri> {
        use crate::geometry::{cross, normalize, sub};
        let w = self.drawn(lighting);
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
}

/// The main scene draws this layer into target 1 before the base look.
pub const LAYERS_BEFORE: [u8; 1] = [1];
/// The layers drawn after the base look, in the game's order: 5, 8 and 20 with the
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
/// A map's load reads no layer 3 of its own: its Game mode draws the
/// game's world (`level_world::GameWorld`). The Shader tab's preview
/// loads layer 3 with its own translated passes
/// (`layers_load::load_layer3`, planned by `layers_load::plan_layer3`)
/// for its one material.
pub struct NativeLayers {
    view: LayersView,
    /// The world's draws and placements before the base-map filter: a
    /// layer draws a part whatever its base map, from the same buffers.
    world: World,
    images: StageImages,
    /// Layer 3 with its own translated passes
    /// (`layers_load::load_layer3`), read for the Shader tab's preview
    /// alone; its plan is in `plans` under 3 then.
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
        Self::read_for_scene(map, files, shaders, world, pages, unlit_bsp, &[], time, None, true)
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
        palette: Option<&ScenePalette>,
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
        let mut decoder = ScenePalette::decoder(palette);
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
    /// Layer 1 and the base: the frame's Opaque slot.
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

pub(crate) fn read_all_with_palette<R: Read + Seek>(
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

/// A [`NativeLoad`] on the GPU in one Lighting mode.
pub struct NativeWorld {
    /// The BSP it draws.
    bsp: TagId,
    gpu: GpuWorld,
    lighting: Lighting,
    pool: gfx::ring::UploadPool,
    /// The last view's shared target 1. Its sampled group is valid until resize.
    accumulation: Option<Target>,
    /// The base look as a translated pass ([`base_look`]): what it draws.
    /// `None` when it could not be ([`NativeLoad::base_fallback`]):
    /// `world.wgsl` draws the base look then, and no layer is drawn over it
    /// (their depths would not agree).
    base: Option<DrawnLayer>,
    /// The uploaded layers (the Game mode only): what each draws.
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
    /// (`level_world::GameWorldDraw`); `None` draws the base look.
    game_parts: Option<Vec<(Owner, u8)>>,
    /// The game's renderer only (Studio's render view,
    /// [`Self::set_game_only`]): a world that cannot draw the game's
    /// world draws nothing, named by [`Self::gap`], never the base look.
    game_only: bool,
}

/// Each part's bounds centre, the layered draws' and the transparents',
/// for a layer drawn back to front ([`back_to_front`]).
fn part_centres(world: &World) -> HashMap<(Owner, u8), [f32; 3]> {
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

/// The key the base look's set is held under in the `GpuWorld` (the
/// game's layer 3, which the base look stands in for).
const BASE_LAYER: u8 = 3;

/// The parts `load`'s base-look set draws, in the world's draw order,
/// each with its material's base look, lit or not.
pub fn base_parts(load: &NativeLoad) -> Vec<(&native_render::world::WorldDraw, PassKey)> {
    load.world
        .draws
        .iter()
        .map(|d| (d, PassKey::Base { material: d.material, lit: d.lightmap.is_some() }))
        .collect()
}

/// `load`'s base look in `lighting` (an editor view: Flat, Lightmap only,
/// Collision) as translated passes ([`NativeLoad::base_passes`],
/// [`base_parts`]): each draw's base map (the mode's), times its
/// lightmap page (the mode's, white where the mode has none or the page
/// did not decode) or white when unlit. A part that does not bind is left
/// out and named ([`DrawnLayer::refused`]), and the rest still draw. The
/// cause when the passes did not compile or no part binds. The Game mode
/// draws the game's world instead ([`NativeLoad::game`]).
fn base_set(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    load: &NativeLoad,
    lighting: Lighting,
) -> Result<(native_render::fog_gpu::FogSet, DrawnLayer), String> {
    let base = load.base_passes.as_ref().map_err(Clone::clone)?;
    let chosen = base_parts(load);
    let (set, keys, parts) = base_upload(device, queue, load, lighting, base, &chosen)?;
    let mut refused = BTreeMap::new();
    let mut selected = Vec::with_capacity(parts.len());
    for &((owner, part), (_, _, _, slot)) in &parts {
        if set.draws_part(owner, part) {
            selected.push((owner, part));
            continue;
        }
        let what = match keys.key(slot) {
            Some(PassKey::Base { material, .. }) => format!("material {material} (base look)"),
            _ => format!("slot {slot}"),
        };
        *refused
            .entry(format!("layer 3: {what}: its images, page or rigid program did not bind"))
            .or_default() += 1;
    }
    if selected.is_empty() {
        return Err(format!("the base look binds none of {} parts", parts.len()));
    }
    let fogs = parts
        .iter()
        .map(|&(_, (_, _, _, m))| (m, (shaders::psh::fog::Fog::OFF, [0.0; 4])))
        .collect();
    Ok((
        set,
        DrawnLayer {
            layer: BASE_LAYER,
            constants: native_render::fog_gpu::LayerSamples::new(),
            selected,
            fogs,
            names: Some(keys),
            centres: HashMap::new(),
            refused,
        },
    ))
}

/// The base look's set for `chosen` (each part and what it draws), with
/// the slots it keys the parts by and the parts list it was given.
#[allow(clippy::type_complexity)]
fn base_upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    load: &NativeLoad,
    lighting: Lighting,
    base: &BasePasses,
    chosen: &[(&native_render::world::WorldDraw, PassKey)],
) -> Result<(native_render::fog_gpu::FogSet, SetKeys, Vec<layers_load::Part>), String> {
    // Each part's key, through the set's slots (`FogSet` keys by `u16`).
    let mut keys = SetKeys::default();
    let mut programs = HashMap::new();
    let mut parts: Vec<layers_load::Part> = Vec::new();
    for &(d, key) in chosen {
        let slot = keys.slot(key)?;
        if let std::collections::hash_map::Entry::Vacant(entry) = programs.entry(slot) {
            entry.insert(base.get(&key).ok_or("a part has no pass")?.clone());
        }
        parts.push(((d.owner, d.part), (d.first_index, d.index_count, d.lightmap, slot)));
    }
    let white = Image::solid([255; 4]);
    let set = native_render::fog_gpu::FogSet::new(
        device,
        queue,
        &load.world,
        parts.clone(),
        programs,
        &mut |s| match s {
            Stage::Host(HostStage::White) => Some(white.clone()),
            Stage::Host(HostStage::BaseMap(m)) => load.base.get(&m).map(|i| lighting.base(i)),
            Stage::Bitmap { .. } | Stage::Empty | Stage::Lightmap | Stage::Engine(_) => None,
        },
        &mut |k| Some(load.pages.get(&k).and_then(|i| lighting.page(i)).unwrap_or_else(|| white.clone())),
    );
    Ok((set, keys, parts))
}

/// One uploaded layer: the parts its set draws, the fog they draw with
/// and the parts it leaves out.
struct DrawnLayer {
    layer: u8,
    constants: native_render::fog_gpu::LayerSamples,
    selected: Vec<(Owner, u8)>,
    fogs: layers_load::Fogs,
    /// What the base look's slots stand for (its set keys parts by slot,
    /// not material), to name a refused part.
    names: Option<SetKeys>,
    /// Each part's bounds centre, for a layer drawn back to front
    /// ([`layers_load::TRANSPARENT_LAYER`]): empty for the others.
    centres: HashMap<(Owner, u8), [f32; 3]>,
    /// The parts left out when the set was bound, as `layer N: material
    /// M: cause` with how many.
    refused: BTreeMap<String, usize>,
}

impl DrawnLayer {
    /// The name of `material` in this layer's set: the base look's slot
    /// as what it stands for.
    fn material_name(&self, material: Option<u16>) -> String {
        match (material, &self.names) {
            (None, _) => "material ?".to_owned(),
            (Some(slot), Some(keys)) => match keys.key(slot) {
                Some(PassKey::Layer3(m)) => format!("material {m} (own pass)"),
                Some(PassKey::Base { material, .. }) => format!("material {material} (base look)"),
                None => format!("slot {slot}"),
            },
            (Some(m), None) => format!("material {m}"),
        }
    }

    /// The parts to draw seen from `eye`: back to front by their bounds
    /// centres for a sorted layer, else in the set's order.
    fn order(&self, eye: [f32; 3]) -> std::borrow::Cow<'_, [(Owner, u8)]> {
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
    selected: &[(Owner, u8)],
    centres: &HashMap<(Owner, u8), [f32; 3]>,
    eye: [f32; 3],
) -> Vec<(Owner, u8)> {
    let distance = |k: &(Owner, u8)| {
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
    selected: &[(Owner, u8)],
) -> BTreeMap<String, usize> {
    let bound: std::collections::HashSet<&(Owner, u8)> = selected.iter().collect();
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

/// The render view's gap for a BSP the game's world cannot draw
/// ([`NativeLoad::render_gap`], [`NativeWorld::gap`]).
fn no_game_world(bsp: TagId) -> String {
    format!("BSP {:#x}: the game's world compiles no material here, so nothing of it is drawn (no stand-in look)", bsp.0)
}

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
        // The Game mode is the game's world (`level_world::GameWorld`):
        // its programs under the bundle scope, the sky's sun, the cascades.
        // A world none of whose materials compile (an invented level with
        // no templates) draws the base look, named in `view.stats`.
        let mut refused = BTreeMap::new();
        let game = load.game_drawn(lighting);
        let (mut gpu, game_parts) = match game {
            Some(g) => {
                let (gpu, sky) = g.upload(device, queue, load.bake.as_ref());
                for (why, n) in g.refused.iter().chain(&sky) {
                    *refused.entry(format!("layer 3: {why}")).or_default() += n;
                }
                (gpu, Some(g.parts.clone()))
            }
            None => {
                if lighting == Lighting::Game && load.game.is_some() {
                    let _ = load.base_unbound.set("the game's world compiles no material: the base look is drawn".to_owned());
                }
                let gpu = GpuWorld::new(
                    device,
                    queue,
                    load.world.clone(),
                    &mut |m| load.base.get(&m).map(|i| lighting.base(i)),
                    &mut |k| load.pages.get(&k).and_then(|i| lighting.page(i)),
                );
                (gpu, None)
            }
        };
        // The layers are the game's look: the other modes draw the base
        // look alone.
        let mut layers = Vec::new();
        if let Some(l) = load
            .layers()
            .filter(|_| lighting == Lighting::Game && (game_parts.is_some() || load.base_passes.is_ok()))
        {
            // Layer 3 is the game's world above.
            for (&layer, plan) in l.plans.iter().filter(|(k, _)| **k != BASE_LAYER) {
                let Some(set) = layers_load::upload_static(
                    &l.view,
                    layer,
                    plan,
                    &l.images,
                    device,
                    queue,
                    &l.world,
                    &mut |k| load.pages.get(&k).cloned(),
                ) else {
                    continue;
                };
                gpu.set_layer(layer, set.set);
                let mut refused = unbound_parts(layer, plan, &set.selected);
                // The engine textures the host gives (the default texture
                // for 16, 18 and 27); a part whose pass reads another is
                // skipped at the draw and named there.
                if let Err(why) =
                    gpu.supply_layer(layer, device, &HashMap::new(), &set.selected)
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
                    fogs: set.fogs,
                    names: None,
                    centres,
                    refused,
                });
            }
        }
        let base = match game_parts.is_none().then(|| base_set(device, queue, load, lighting)) {
            None => None,
            Some(Ok((set, drawn))) => {
                gpu.set_layer(BASE_LAYER, set);
                Some(drawn)
            }
            Some(Err(why)) => {
                // Named in `view.stats` ([`NativeLoad::base_fallback`]).
                if load.base_passes.is_ok() {
                    let _ = load.base_unbound.set(why);
                }
                layers.clear();
                None
            }
        };
        let mut base_of: HashMap<TagId, Vec<(u16, usize)>> = HashMap::new();
        for (&m, &bitmap) in &load.base_bitmaps {
            if let Some(image) = load.base.get(&m) {
                base_of.entry(bitmap).or_default().push((m, image.mips.len()));
            }
        }
        base_of.values_mut().for_each(|v| v.sort_unstable());
        for l in base.iter().chain(&layers) {
            add_counts(&mut refused, l.refused.clone());
        }
        *load.gpu_refused.lock().unwrap_or_else(|e| e.into_inner()) = refused;
        Self {
            bsp: load.bsp,
            gpu,
            lighting,
            pool: Default::default(),
            accumulation: None,
            base,
            layers,
            base_of,
            refused: Arc::clone(&load.gpu_refused),
            checked: false,
            view_fog: ViewFog::NONE,
            game_parts,
            game_only: false,
        }
    }

    /// The game's world `game` alone (no layers, no base look), as the
    /// Game mode draws its layer 3: for a host or a test that holds a
    /// [`native_render::level_world::GameWorld`] of its own.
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
            base: None,
            layers: Vec::new(),
            base_of: HashMap::new(),
            refused: Arc::new(std::sync::Mutex::new(refused)),
            checked: false,
            view_fog: ViewFog::NONE,
            game_parts: Some(game.parts.clone()),
            game_only: false,
        }
    }

    /// Whether this world draws the game's world programs (the Game mode
    /// of a map whose materials compile).
    pub fn draws_game_world(&self) -> bool {
        self.game_parts.is_some()
    }

    /// Draw the game's renderer only, from the next record on: with `on`,
    /// a world that does not draw the game's world (a debug look, or the
    /// Game mode of a world none of whose materials compile) records
    /// nothing at all (no base look, no layers, no `world.wgsl`) and
    /// [`Self::gap`] says why. Studio's render view sets it
    /// (docs/apps/studio/frame.md, "One World").
    pub fn set_game_only(&mut self, on: bool) {
        self.game_only = on;
    }

    /// Why this world draws nothing under [`Self::set_game_only`]: the
    /// game's renderer cannot draw it, and no stand-in is drawn in its
    /// place. `None` when it draws the game's world, or stand-ins are
    /// allowed.
    pub fn gap(&self) -> Option<String> {
        if !self.stands_in() {
            return None;
        }
        Some(if self.lighting.is_debug() {
            format!("BSP {:#x}: the {} look is a debug view, not the game's renderer", self.bsp.0, self.lighting.id())
        } else {
            no_game_world(self.bsp)
        })
    }

    /// Whether this world would draw a stand-in that the render view
    /// forbids ([`Self::set_game_only`]).
    fn stands_in(&self) -> bool {
        self.game_only && self.game_parts.is_none()
    }

    /// Whether some material's base map came from `bitmap`.
    pub fn draws_bitmap(&self, bitmap: TagId) -> bool {
        self.base_of.contains_key(&bitmap)
    }

    /// Redraw `bitmap`'s image 0 (`width` by `height`, `rgba` rows) as the
    /// base map of every material that took it, through the same Lighting
    /// mode's transform the upload used and with a box-filtered chain of
    /// the level count the upload had: the viewport follows a painted
    /// bitmap (docs/apps/studio/realtime-edits.md, R15). Returns how many
    /// textures were written; an image of another size is refused by the
    /// GPU side and writes none. The mode that draws white keeps it.
    pub fn repaint_base(
        &self,
        queue: &wgpu::Queue,
        bitmap: TagId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> usize {
        if self.lighting == Lighting::LightmapOnly {
            return 0;
        }
        let mut written = 0;
        for &(material, mips) in self.base_of.get(&bitmap).into_iter().flatten() {
            let Some(image) = box_chain(width, height, rgba, mips) else { continue };
            let image = self.lighting.base(&image);
            written += self.gpu.rewrite_base_map(queue, material, &image).unwrap_or(0);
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

    /// Whether this world drew a section for `owner`.
    pub fn has_section(&self, owner: Owner) -> bool {
        self.gpu.world().section(owner).is_some()
    }

    /// Rebuild the layer-3 groups only when the shared target changes.
    fn bind_accumulation(&mut self, device: &wgpu::Device, target: &Target) {
        if self.accumulation.as_ref().is_some_and(|old| old.texture == target.texture) {
            return;
        }
        if let Some(base) = &self.base {
            let views = HashMap::from([(native_render::object_program::TEXACCUM_TEXTURE, target.layers.clone())]);
            if let Err(why) = self.gpu.supply_layer(BASE_LAYER, device, &views, &base.selected) {
                self.refused.lock().unwrap_or_else(|e| e.into_inner())
                    .insert(format!("layer 3: engine textures: {why}"), 1);
            }
        }
        self.accumulation = Some(target.clone());
    }

    /// Records the uploaded layer and returns the number of parts encoded.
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
        if self.stands_in() {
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
        for l in self.base.iter().chain(&self.layers) {
            let stencil = if matches!(l.layer, 1 | BASE_LAYER) { structure } else { &off };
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
                    .entry(format!("layer {}: {}: {why}", l.layer, l.material_name(material)))
                    .or_default() += 1;
            }
        }
        add_counts(
            &mut self.refused.lock().unwrap_or_else(|e| e.into_inner()),
            skipped,
        );
    }

    pub fn lighting(&self) -> Lighting {
        self.lighting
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
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("editor native world"),
        });
        clear_pass(&mut encoder, color, depth, clear);
        let drawn = Self::record_all(
            worlds, device, queue, &mut encoder, &arena, color, color_format, depth,
            depth_format, size, &view, camera.eye(), native_render::Lighting::Retail,
            |w| editor_view_inputs(&view, extent, &w.view_fog),
        );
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
            depth, depth_format, size, camera, camera.position, lighting, |_| inputs.clone(),
        );
        // The patches go to the queue ahead of the frame's encoder, which
        // the frame graph submits after its stages record.
        let patches = arena.upload_commands(queue);
        queue.submit(patches);
        queue.on_submitted_work_done(move || drop(arena));
        drawn
    }

    /// Every BSP of a map drawn on `encoder` for one slot of a frame the
    /// caller owns ([`Phase`]): the Opaque slot's layer 1 and base, the
    /// AfterLights slot's later layers. The uploads the Opaque phase makes
    /// serve the After phase of the same frame, so the phases run in order.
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
            size, camera, camera.position, lighting, |_| inputs.clone(),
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
            // The layers after the base need none of the opaque phase's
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
            let inputs = inputs_of(world);
            for l in world.base.iter().chain(&world.layers) {
                let guest = (l.layer == BASE_LAYER && accumulation.is_some()).then_some(ACCUMULATION.size);
                world.gpu.prepare_layer_with_accumulation(
                    l.layer, &mut uploads, &inputs, &l.fogs, &l.constants, guest,
                );
            }
            if world.game_parts.is_none() {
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
            if let Some(parts) = &world.game_parts {
                // The game's world stage's draw (`level_world::GameWorldDraw`):
                // its packets under the Lighting row, its sun frame.
                let draw = native_render::level_world::GameWorldDraw { parts, camera: view, stencil: structure.clone(), time: None };
                let on = native_render::level_world::On { uploads: arena, device, queue, color, depth, depth_format, size: extent };
                let texaccum = accumulation.as_ref().map(|t| (&t.view, ACCUMULATION.size));
                let inputs = inputs_of(world);
                match draw.encoded(&mut world.gpu, &on, (color_format, depth_format), lighting, &inputs, texaccum) {
                    Ok(drawn) => {
                        // A material that cannot draw leaves out its own
                        // parts: named, with how many, in `view.stats`.
                        let mut refused = world.refused.lock().unwrap_or_else(|e| e.into_inner());
                        for (material, why, parts) in &drawn.dropped {
                            refused.insert(format!("layer 3: material {material} draws nothing ({why})"), *parts);
                        }
                        drop(refused);
                        (drawn.encoded.commands)(encoder);
                    }
                    Err(why) => {
                        *world.refused.lock().unwrap_or_else(|e| e.into_inner())
                            .entry(format!("layer 3: the game's world draws nothing ({why})")).or_default() += 1;
                    }
                }
            } else if world.stands_in() {
                // The render view: the gap is named (`NativeWorld::gap`),
                // nothing stands in for the game's world.
            } else if let Some(b) = &world.base {
                world.gpu.encode_layer_stencil(BASE_LAYER, device, encoder, color, color_format,
                    depth, depth_format, extent, &b.selected, &b.constants, &structure);
            } else {
                world.gpu.encode(device, encoder, color, color_format, depth, depth_format,
                    viewport, extent);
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
}

impl NativeModel {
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
    })
}

/// The placed objects on the GPU: every model of a [`NativeModels`] in
/// one Lighting mode, and the placements to draw, each in its rest pose.
pub struct NativeObjects {
    gpu: GpuModels,
    /// GPU model index per object tag.
    uploaded: HashMap<TagId, u32>,
    /// (GPU model, node matrices, world sphere, highlight) per placement.
    placed: Vec<(u32, Vec<NodeMatrix>, ([f32; 3], f32), [u8; 4])>,
    pool: gfx::ring::UploadPool,
}

impl NativeObjects {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        models: &NativeModels,
        lighting: Lighting,
    ) -> Self {
        let mut gpu = GpuModels::new(device, queue);
        let mut uploaded = HashMap::new();
        let mut objects: Vec<_> = models.models.values().collect();
        objects.sort_by_key(|m| m.object.0);
        for m in objects {
            let index = gpu.add_model(device, queue, m.model.clone(), &mut |k| {
                m.base.get(&k).map(|i| lighting.base(i))
            });
            uploaded.insert(m.object, index);
        }
        Self {
            gpu,
            uploaded,
            placed: Vec::new(),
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
        self.placed = markers
            .into_iter()
            .filter_map(|m| {
                let object = m.object?;
                let index = *self.uploaded.get(&object)?;
                let model = &models.of(object)?.model;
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
        self.placed = entries
            .into_iter()
            .filter_map(|(object, nodes, sphere)| {
                let index = *self.uploaded.get(object)?;
                Some((index, nodes.to_vec(), sphere, [0; 4]))
            })
            .collect();
    }

    /// How many placements are drawn.
    pub fn placed(&self) -> usize {
        self.placed.len()
    }

    /// How many of them are highlighted as selected.
    pub fn highlighted(&self) -> usize {
        self.placed.iter().filter(|p| p.3[3] > 0).count()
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
            .map(|(model, nodes, sphere, highlight)| ObjectInput {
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
pub mod preview;

#[cfg(test)]
mod tests;
