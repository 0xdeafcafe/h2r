//! World geometry and materials live on the GPU for the BSP. Guest-selected
//! parts draw their index ranges in list order. Whole-world rendering draws
//! indirect slots the GPU culls ([`crate::cull_gpu`]).

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::camera::{Mat4, RenderCamera};
use crate::cull::{CullStats, Frustum};
use crate::cull_gpu::{DepthModel, GpuCull, GuestDispatch, OcclusionSkips, SLOT_SIZE, ScreenMap};
use crate::fog_gpu::FogSet;
use crate::light_gpu::{LightDraw, LightSet, LightTarget};
use crate::debug_mode::{self, DebugMode};
use crate::program::{MaterialUse, PipelineUse, ProgramSet, ViewInputs, WorldPipelines};
use crate::world::{LightmapKey, Owner, World, WorldDraw, WorldVertex};

/// The player viewport in physical target texels. External requests round
/// both edges when scaling from guest pixels.
pub(crate) fn viewport_scissor(viewport: [f32; 4], size: (u32, u32)) -> Option<[u32; 4]> {
    let [x, y, w, h] = viewport.map(|v| v.max(0.0).round() as u32);
    let (x, y) = (x.min(size.0), y.min(size.1));
    let (w, h) = (w.min(size.0 - x), h.min(size.1 - y));
    (w != 0 && h != 0).then_some([x, y, w, h])
}

/// An RGBA8 image (linear rows, no padding) with its smaller levels.
/// Clones share the decoded storage across material programs.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pixels: Arc<ImagePixels>,
}

#[derive(Debug)]
pub struct ImagePixels {
    pub rgba: Vec<u8>,
    /// Levels 1.. of the mip chain, each half the last (at least 1).
    pub mips: Vec<Vec<u8>>,
    /// The same levels as BC blocks, for a DXT image the D3D path uploads
    /// as BC ([`Image::with_blocks`]): uploaded instead of `rgba` where the
    /// device takes BC textures, so the GPU decodes them as it does the
    /// D3D path's (the CPU decoder rounds the interpolated colours down).
    pub blocks: Option<Blocks>,
    bytes: mem_watch::Gauge,
}

impl Deref for Image {
    type Target = ImagePixels;

    fn deref(&self) -> &Self::Target {
        &self.pixels
    }
}

impl PartialEq for ImagePixels {
    fn eq(&self, other: &Self) -> bool {
        self.rgba == other.rgba && self.mips == other.mips && self.blocks == other.blocks
    }
}

impl ImagePixels {
    fn new(rgba: Vec<u8>, mips: Vec<Vec<u8>>) -> Self {
        static DECODED: mem_watch::Counter = mem_watch::Counter::new("native.decoded_image_bytes");
        let bytes = DECODED.track((rgba.capacity() + mips.iter().map(Vec::capacity).sum::<usize>()) as u64);
        Self { rgba, mips, blocks: None, bytes }
    }

    fn set_blocks(&mut self, blocks: Option<Blocks>) {
        let capacity = |b: &Blocks| b.levels.iter().map(Vec::capacity).sum::<usize>() as u64;
        self.bytes.set(self.bytes.get() - self.blocks.as_ref().map_or(0, capacity)
            + blocks.as_ref().map_or(0, capacity));
        self.blocks = blocks;
    }
}

/// An image's levels as BC blocks ([`Image::blocks`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Blocks {
    /// `Bc1RgbaUnorm`, `Bc2RgbaUnorm` or `Bc3RgbaUnorm`.
    pub format: wgpu::TextureFormat,
    /// Level 0 first, rows of 4x4 blocks, tight.
    pub levels: Vec<Vec<u8>>,
}

/// Bytes per 4x4 block of a BC format (`None`: not one).
pub fn block_bytes(format: wgpu::TextureFormat) -> Option<usize> {
    match format {
        wgpu::TextureFormat::Bc1RgbaUnorm => Some(8),
        wgpu::TextureFormat::Bc2RgbaUnorm | wgpu::TextureFormat::Bc3RgbaUnorm => Some(16),
        _ => None,
    }
}

/// What BC blocks are repacked in for a device that takes only ASTC
/// (`gfx::astc`).
const ASTC: wgpu::TextureFormat =
    wgpu::TextureFormat::Astc { block: wgpu::AstcBlock::B4x4, channel: wgpu::AstcChannel::Unorm };

/// `b` in [`ASTC`].
fn repacked(b: &Blocks) -> Option<Blocks> {
    let kind = match b.format {
        wgpu::TextureFormat::Bc1RgbaUnorm => gfx::dxt::BcKind::Bc1,
        wgpu::TextureFormat::Bc2RgbaUnorm => gfx::dxt::BcKind::Bc2,
        wgpu::TextureFormat::Bc3RgbaUnorm => gfx::dxt::BcKind::Bc3,
        _ => return None,
    };
    Some(Blocks { format: ASTC, levels: b.levels.iter().map(|l| gfx::astc::from_bc(kind, l)).collect() })
}

/// Sends off what was written to `queue` once much is waiting. wgpu keeps
/// each write's own copy until the next submit, and a map load writes a
/// whole level's textures with no frame between them.
fn flush_writes(queue: &wgpu::Queue, bytes: usize) {
    const EACH: usize = 32 << 20;
    static WAITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let before = WAITING.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
    if before + bytes >= EACH {
        WAITING.store(0, std::sync::atomic::Ordering::Relaxed);
        queue.submit(None);
    }
}

impl Image {
    pub fn solid(rgba: [u8; 4]) -> Self {
        Self::from_rgba(1, 1, rgba.to_vec(), Vec::new())
    }

    /// Builds a caller-validated RGBA chain. Decoders use `from_levels`
    /// when mip dimensions and sizes come from the source.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>, mips: Vec<Vec<u8>>) -> Self {
        Self { width, height, pixels: Arc::new(ImagePixels::new(rgba, mips)) }
    }

    /// How many handles share this image's decoded storage (the CPU
    /// bytes `native.decoded_image_bytes` counts): they are freed when the
    /// last one drops.
    pub fn holders(&self) -> usize {
        Arc::strong_count(&self.pixels)
    }

    fn uncompressed_mut(&mut self) -> &mut ImagePixels {
        if Arc::get_mut(&mut self.pixels).is_none() {
            self.pixels = Arc::new(ImagePixels::new(self.rgba.clone(), self.mips.clone()));
        }
        let pixels = Arc::get_mut(&mut self.pixels).expect("image payload is unique");
        pixels.set_blocks(None);
        pixels
    }

    // Fixed lengths keep the payload's byte probe accurate.
    pub(crate) fn edit_rgba(&mut self, edit: impl FnOnce(&mut [u8], &mut [Vec<u8>])) {
        let pixels = self.uncompressed_mut();
        edit(&mut pixels.rgba, &mut pixels.mips);
    }

    /// `self` with its levels as BC blocks too, when they fit it: a BC
    /// format, the base size a multiple of 4 (wgpu's rule, and the D3D
    /// path's for passing blocks through), one level of blocks per level
    /// of `self`, each of its size. Otherwise `self` as it was.
    pub fn with_blocks(mut self, format: wgpu::TextureFormat, levels: Vec<Vec<u8>>) -> Self {
        let Some(unit) = block_bytes(format) else { return self };
        if !self.width.is_multiple_of(4) || !self.height.is_multiple_of(4) || levels.len() != 1 + self.mips.len() {
            return self;
        }
        let fits = levels.iter().enumerate().all(|(n, l)| {
            let (w, h) = ((self.width >> n).max(1), (self.height >> n).max(1));
            l.len() == w.div_ceil(4) as usize * h.div_ceil(4) as usize * unit
        });
        if fits {
            self.uncompressed_mut().set_blocks(Some(Blocks { format, levels }));
        }
        self
    }

    /// One level, no chain.
    pub fn level(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        Self::from_levels(vec![(width, height, rgba)])
    }

    /// An image from its decoded levels, largest first. The chain stops at
    /// the first level that is not half the one before (at least 1) or
    /// whose bytes do not match its size; `None` when level 0 does not.
    pub fn from_levels(levels: Vec<(u32, u32, Vec<u8>)>) -> Option<Self> {
        let mut levels = levels.into_iter();
        let (width, height, rgba) = levels.next()?;
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            return None;
        }
        let mut mips = Vec::new();
        let (mut w, mut h) = (width, height);
        for (lw, lh, bytes) in levels {
            if w == 1 && h == 1 {
                break;
            }
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            if (lw, lh) != (w, h) || bytes.len() != (w * h * 4) as usize {
                break;
            }
            mips.push(bytes);
        }
        Some(Self::from_rgba(width, height, rgba, mips))
    }
}

/// The fixed pass in [`DebugMode::Overdraw`]: every write adds to the
/// target, whatever the depth says, and none writes depth.
fn overdraw_state() -> crate::pass_state::PassState {
    crate::pass_state::PassState {
        blend: Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        }),
        blend_constant: wgpu::Color::BLACK,
        color_writes: wgpu::ColorWrites::ALL,
        depth_write: false,
        depth_compare: wgpu::CompareFunction::Always,
        primitive: wgpu::PrimitiveState::default(),
        alpha_test: None,
        stencil: None,
        depth_offset: None,
    }
}

/// Clip space into `rect` (`[x, y, width, height]` in texels, y down) of a
/// `target`-sized target: the whole target's clip square scaled and moved
/// onto the rectangle, so a view drawn with the full target's viewport
/// lands in its own part of it (a split-screen view).
fn rect_clip(rect: [f32; 4], target: (u32, u32)) -> crate::camera::Mat4 {
    let [x, y, w, h] = rect;
    let (tw, th) = (target.0.max(1) as f32, target.1.max(1) as f32);
    if w <= 0.0 || h <= 0.0 {
        return [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    }
    let (sx, sy) = (w / tw, h / th);
    let (ox, oy) = (2.0 * (x + w * 0.5) / tw - 1.0, 1.0 - 2.0 * (y + h * 0.5) / th);
    [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [ox, oy, 0.0, 1.0]]
}

/// A view's `x`, `y` and `w` clip rows over world points as a clip
/// transform, column-major, its z mid-range (`z = w / 2`): the fixed pass
/// writes its own depth from `w` (`world.wgsl`'s `w_depth`), so z only has
/// to keep every point inside.
fn clip_of_rows(rows: [[f32; 4]; 3]) -> crate::camera::Mat4 {
    let [x, y, w] = rows;
    std::array::from_fn(|c| [x[c], y[c], 0.5 * w[c], w[c]])
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct FrameUniform {
    view_proj: Mat4,
    depth: [f32; 4],
    /// x: seconds, for the materialising look's shimmer.
    clock: [f32; 4],
    /// A plane over world points the pass keeps the non-negative side of
    /// (a mirror's water plane, [`GpuWorld::write_debug_frame_rows`]);
    /// zero keeps every point.
    clip: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BatchUniform {
    /// x: 1 with a lightmap page; y: 1 when the batch draws the
    /// materialising look ([`SurfaceLook`]).
    flags: [f32; 4],
    /// rgb: the surface's average colour for the materialising look.
    tint: [f32; 4],
}

/// How a surface of the world's lightmap pass draws given what of it is
/// resident (docs/engine/native-render/native-renderer.md, "Residency
/// and the materialising look"): a surface whose base map is not resident
/// never draws flat grey or white; it draws the materialising look, the
/// shader's `materialise` branch, and its absence is logged once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceLook {
    /// Base map times lightmap (no lightmap page: the base map unlit,
    /// the textured no-bake look).
    Material,
    /// A soft scanline shimmer in the surface's colour, until its base map
    /// is resident.
    Materialising,
}

impl SurfaceLook {
    /// What a batch draws with `base_resident` (its base map decoded and
    /// uploaded). A missing lightmap page alone keeps [`Self::Material`]:
    /// the textured, unlit look is the right one while a page is absent.
    pub fn of(base_resident: bool) -> Self {
        if base_resident { Self::Material } else { Self::Materialising }
    }

    /// The batch uniform's `flags.y`.
    fn flag(self) -> f32 {
        f32::from(u8::from(self == Self::Materialising))
    }
}

/// Seconds since the first frame, wrapped, for the shimmer (cosmetic: it
/// feeds no game state).
fn shimmer_clock() -> f32 {
    static START: std::sync::OnceLock<timeline::host_clock::Instant> = std::sync::OnceLock::new();
    (START.get_or_init(timeline::host_clock::Instant::now).elapsed().as_secs_f32()) % 600.0
}

/// The colour a materialising surface takes when its average is not known:
/// a Forerunner cyan.
const MATERIALISE_TINT: [f32; 4] = [0.35, 0.62, 0.78, 1.0];

/// The depth the pass writes: the format's full scale and whether to floor
/// to its step (the game's W-buffer; [`crate::camera::w_depth`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthRule {
    pub full_scale: f32,
    pub floor: bool,
}

impl DepthRule {
    pub const D24: Self = Self {
        full_scale: crate::camera::D24_SCALE,
        floor: true,
    };
}

/// Where the pass draws, in target pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassViewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Which draws a recorded run issues: the selection's index ranges, or
/// the early or late indirect slots of the GPU cull.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slots {
    Selected,
    Early,
    Late,
}

/// The stencil test and write the layer's draws take on the D3D path, as
/// the device holds them when the native pass is asked for, and the
/// sections the game draws in its mode 2 (`frame_scene::PartFlags::STENCIL_MARK`):
/// the same state with reference [`PassStencil::MARK`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PassStencil {
    pub state: wgpu::StencilState,
    pub reference: u32,
    /// Sorted.
    pub marked: Vec<Owner>,
}

impl PassStencil {
    /// The reference mode 2 writes (`0x00015411`: `0xff` but in mode 1).
    pub const MARK: u32 = 0xff;

    /// Whether `s` is the structure draw's mode 1 (`0x0001539d`: enabled,
    /// `ALWAYS`, reference 0, masks `0xff`, `KEEP` on fail and depth fail,
    /// `REPLACE` on pass): what every item leaves after a switch, so
    /// leaving out a switching item's switches changes nothing for the
    /// items after it, and its mode 2 is this state with [`Self::MARK`].
    pub fn is_structure_mode(s: &gfx::state::StencilState) -> bool {
        use gfx::state::{CompareFunc, StencilOp};
        s.enable
            && s.func == CompareFunc::Always
            && s.reference == 0
            && s.read_mask == 0xff
            && s.write_mask == 0xff
            && s.fail == StencilOp::Keep
            && s.depth_fail == StencilOp::Keep
            && s.pass == StencilOp::Replace
    }

    /// The reference `owner`'s parts draw with.
    pub fn reference_of(&self, owner: Owner) -> u32 {
        if self.marked.binary_search(&owner).is_ok() { Self::MARK } else { self.reference }
    }

    /// The device's stencil state as the D3D path's pipeline takes it
    /// (`gfx::translate::depth_stencil_state`): off without a stencil
    /// aspect in `depth`.
    pub fn from_device(s: &gfx::state::StencilState, depth: wgpu::TextureFormat) -> Self {
        if !s.enable || !depth.has_stencil_aspect() {
            return Self::default();
        }
        use gfx::translate::{compare_function, stencil_operation};
        let face = wgpu::StencilFaceState {
            compare: compare_function(s.func),
            fail_op: stencil_operation(s.fail),
            depth_fail_op: stencil_operation(s.depth_fail),
            pass_op: stencil_operation(s.pass),
        };
        Self {
            state: wgpu::StencilState {
                front: face,
                back: face,
                read_mask: u32::from(s.read_mask),
                write_mask: u32::from(s.write_mask),
            },
            reference: u32::from(s.reference),
            marked: Vec::new(),
        }
    }
}

/// A single guest list in draw order. Only uniform destinations are deduplicated.
#[derive(Default)]
pub struct WorldSelection {
    pub texaccum: Option<(u32, u32)>,
    /// A mirror or probe sharing the view's lighting and exposure
    /// ([`crate::family::ShaderFamily::replay_write`]).
    pub replay: bool,
    /// A selected family material requests a live environment cube.
    pub live_probe: bool,
    spans: Vec<(usize, usize, usize)>,
    pub(crate) materials: HashMap<u16, MaterialUse>,
    pub(crate) vertices: HashSet<(u16, Option<u32>)>,
    /// The selected animated materials' constants at this frame's clock
    /// ([`GpuWorld::animate_selection`]).
    pub(crate) constants: HashMap<u16, crate::fog_gpu::LayerConstants>,
    /// The image each animated bitmap frame stage of a selected material
    /// binds at this frame's clock, by material
    /// ([`GpuWorld::animate_selection`]); absent for a material with none.
    pub(crate) frames: HashMap<u16, [Option<u32>; 4]>,
    /// The placements the structure draws faded this frame (retail's LOD
    /// display fade), each with the table pattern its fade selects, and
    /// the table's rows ([`GpuWorld::set_fades`]). Empty draws every
    /// placement solid.
    fades: HashMap<u32, u8>,
    stipple: Option<Box<[[u32; 32]; crate::program::STIPPLE_LEVELS]>>,
}

impl WorldSelection {
    /// The pattern placement `instance` draws with, when it is faded.
    pub(crate) fn fade_level(&self, instance: u32) -> Option<u8> {
        self.fades.get(&instance).copied()
    }

    /// The stipple table's rows, when any placement is faded.
    pub(crate) fn stipple_table(&self) -> Option<&[[u32; 32]; crate::program::STIPPLE_LEVELS]> {
        self.stipple.as_deref()
    }

    /// `family`: the draw is a shader family's look, which keeps no program
    /// state to write (its view block is written whole): only its span is
    /// kept.
    fn push(&mut self, slot: usize, draw: &WorldDraw, family: bool) {
        self.push_in(slot, draw, draw.batch as usize, draw.material, family);
    }

    /// [`Self::push`] in batch `batch` with `material`'s program: a level
    /// batch's ([`crate::world::World::add_level_batches`]).
    fn push_in(&mut self, slot: usize, draw: &WorldDraw, batch: usize, material: u16, family: bool) {
        if let Some((last, _, end)) = self.spans.last_mut() && *last == batch && *end == slot {
            *end += 1;
        } else {
            self.spans.push((batch, slot, slot + 1));
        }
        if family {
            return;
        }
        let instance = match draw.owner {
            Owner::Cluster(_) => None,
            Owner::Instance(n) => Some(n),
        };
        let usage = self.materials.entry(material).or_default();
        match instance {
            Some(_) => usage.rigid = true,
            None => usage.cluster = true,
        }
        self.vertices.insert((material, instance));
    }
}

pub struct GpuWorld {
    part_slots: std::collections::HashMap<(Owner, u32), usize>,
    /// Each level batch by the batch it is over and its shader level
    /// ([`World::level_batches`]).
    level_batches: std::collections::HashMap<(usize, u8), usize>,
    world: World,
    _geometry_bytes: mem_watch::Gauge,
    /// The stencil the next pass draws with ([`GpuWorld::set_stencil`]).
    stencil: PassStencil,
    /// The cull the next pass's inheriting programs draw with
    /// ([`GpuWorld::set_inherited_cull`]).
    inherited_cull: crate::program::InheritedCull,
    vertices: wgpu::Buffer,
    /// A retained light holds the current program vertex allocation.
    light_mesh_device: Option<wgpu::Device>,
    /// [`World::program_vertices`]: what the material programs read.
    program_vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// The whole-world pass's indirect slots and the compute cull that
    /// writes them.
    cull: GpuCull,
    /// The game views' cull of the guest's selected parts
    /// ([`GpuWorld::culled_selection_draws`]).
    guest_cull: GpuCull,
    /// The later world layers' cull of their structure items
    /// ([`GpuWorld::culled_layer_draws`]).
    layer_cull: GpuCull,
    /// The decorators' cull ([`GpuWorld::culled_decorators`]), made on
    /// first use.
    decorator_cull: Option<crate::cull_gpu::DecoratorCull>,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    /// The fixed pass's batch groups (base map, lightmap page), one a
    /// batch: a world with no programs always has them, a program world
    /// only when made with [`GpuWorld::with_programs_and_debug_maps`]
    /// (the debug views draw the fixed pass, `debug_mode`).
    batch_groups: Vec<wgpu::BindGroup>,
    /// The base maps the batch groups bind, by material, for
    /// [`GpuWorld::rewrite_debug_base`].
    debug_bases: HashMap<u16, wgpu::TextureView>,
    fixed: WorldPipelines,
    /// The fixed pass's overdraw variant (every write counted: additive,
    /// no depth test), drawn in [`DebugMode::Overdraw`].
    fixed_overdraw: WorldPipelines,
    /// The next game view draws the debug view's fixed pass with this
    /// frame block ([`GpuWorld::write_debug_frame`]); taken by its packets,
    /// which copy it in draw order, so each view of a frame (split screen,
    /// a mirror) draws through its own camera.
    debug_frame: Option<FrameUniform>,
    /// Materials drawn with their own programs ([`crate::program`]); the
    /// rest draw with stage 1's.
    programs: Option<ProgramSet>,
    /// The fog materials layer 16 draws ([`crate::fog_gpu`]).
    fog: Option<FogSet>,
    /// The materials the scene's layers 1, 5, 7, 8 and 20 draw from the
    /// scene's plan (`crate::layer_pass`), by layer: each layer's passes
    /// recorded as the fog's are.
    layers: HashMap<u8, FogSet>,
    /// The water materials layer 6 draws ([`crate::water_gpu`]).
    water: Option<crate::water_gpu::WaterSet>,
    /// The light passes (stage 4), once a light needs them.
    lights: Option<LightSet>,
    /// Batches left out of a pass because their material program could
    /// not be bound (with programs set; see [`GpuWorld::encode`]).
    unbound_batches: u64,
    /// The programs' pipelines as packets hold them
    /// ([`GpuWorld::selection_draws`]).
    packet_pipelines: HashMap<wgpu::RenderPipeline, std::sync::Arc<gfx::compile::PendingPipeline>>,
    /// The live sun's cascades and the world's depth draws
    /// ([`GpuWorld::install_sun`]); `None` without a sun bake.
    sun: Option<SunState>,
}

/// What the Dynamic Lighting row draws the world's sun with.
struct SunState {
    shared: crate::sun_world::SunShared,
    depth: Arc<crate::sun_world::SunDepth>,
    geometry: crate::sun_world::SunGeometry,
    /// How far towards the sun a static part can shadow the view, in world
    /// units: the world's own extent.
    reach: f32,
    /// The local lights' depth array and buffers, kept across frames
    /// ([`GpuWorld::sun_frame`]).
    local: std::sync::Mutex<crate::local_shadows::LocalShadowMaps>,
    device: wgpu::Device,
    /// The two-eye draw whose cascades and local faces were last drawn
    /// ([`crate::immersive::WalkEyes::draw`]): its other walks reuse them.
    cascades_drawn_for: std::sync::Mutex<Option<u64>>,
}

/// One view's sun: the writes to run ahead of the world's packets, and the
/// cascade passes to record before them ([`GpuWorld::sun_frame`]).
pub struct SunFrame {
    pub writes: Vec<(wgpu::Buffer, u64, Vec<u8>)>,
    pass: SunPass,
}

struct SunPass {
    shared: crate::sun_world::SunShared,
    depth_draws: SunDrawer,
    geometry: crate::sun_world::SunGeometry,
    /// What the sun's maps draw this frame and what the block reads of
    /// them (`SunDepth::plan`).
    plan: crate::sun_world::SunPlan,
    casters: Vec<crate::sun_tiles_gpu::SunMesh>,
    /// The view's local-light faces and the device that draws them.
    local: Option<(crate::local_shadows::LocalPass, wgpu::Device)>,
    /// The cascades and the local faces are the two-eye draw's an earlier
    /// walk drew (the first eye's): this walk draws neither. Both are fitted
    /// and planned from what is the same for both eyes (the eyes' cover,
    /// the draw's one offer, `local_shadows::take_offer`), so the second
    /// eye and a scope ring read the maps the first eye drew.
    cascades_drawn: bool,
    /// Neither the sun nor the moon casts (the sun has set and the moon
    /// is off or down, `day_cycle::Light::casts`): the cascades are not
    /// drawn, as the light they would shadow is 0. The local faces are.
    sun_off: bool,
}

/// The depth pass shared with [`GpuWorld`] so a recorded pass outlives the
/// borrow of the world that made it: the pass's own handles.
type SunDrawer = Arc<crate::sun_world::SunDepth>;

impl SunFrame {
    /// Records the cascades: the static world, then the scene's casters.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        let p = &self.pass;
        if p.cascades_drawn {
            return;
        }
        if !p.sun_off {
            p.depth_draws.record(encoder, &p.shared, &p.plan, &p.geometry, &p.casters);
        }
        if let Some((local, device)) = &p.local {
            local.record(device, encoder, &p.depth_draws, &p.geometry, &p.casters);
        }
    }

    /// Sun-map and local-face draws the pass makes (the casters count once
    /// a map or face).
    pub fn draws(&self) -> usize {
        let world = usize::from(!self.pass.geometry.ranges.is_empty());
        let faces = self.pass.local.as_ref().map_or(0, |(l, _)| l.faces());
        shadow_map_draws(world, self.pass.casters.len(), faces, &self.pass.plan, self.pass.sun_off, self.pass.cascades_drawn)
    }

    /// The render passes the sun's maps take ([`crate::sun_world::SunPlan::passes`]):
    /// none where an earlier walk of the two-eye draw drew them, or at night.
    pub fn passes(&self) -> usize {
        if self.pass.cascades_drawn || self.pass.sun_off { 0 } else { self.pass.plan.passes() }
    }
}

/// The depth draws a view's sun pass makes: the `world` once for the static
/// map when `plan` draws it (a band or the whole), the `casters` once into
/// the moving map, and the world and the casters again for each of the
/// `faces` local-light faces. None where an earlier walk of the two-eye
/// draw drew them (`drawn`); no map's where the sun is `off` (the faces'
/// still are).
fn shadow_map_draws(world: usize, casters: usize, faces: usize, plan: &crate::sun_world::SunPlan, off: bool, drawn: bool) -> usize {
    if drawn {
        return 0;
    }
    let maps = if off || !plan.casting { 0 } else { usize::from(plan.build.is_some()) * world + casters };
    maps + faces * (world + casters)
}

/// The fixed pass's WGSL: `world.wgsl` with the casters' alpha test.
static SHADER: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!("{}{}", include_str!("world.wgsl"), crate::sun_tiles_gpu::CUT_TEST_WGSL));

/// What [`texture`] makes a texture for: sampling, and writes in place (a
/// live edit's pixels, [`rewrite_texture`]). The crate's own tests also
/// read one back, which needs `COPY_SRC`; the game never does.
#[cfg(not(test))]
const SAMPLED_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::COPY_DST);
#[cfg(test)]
const SAMPLED_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING
    .union(wgpu::TextureUsages::COPY_DST)
    .union(wgpu::TextureUsages::COPY_SRC);

/// Counts the geometry `world` keeps in memory.
fn track_geometry(world: &World) -> mem_watch::Gauge {
    static GEOMETRY: mem_watch::Counter = mem_watch::Counter::new("native.world_cpu_geometry_bytes");
    let vertices = (world.vertices.capacity() + world.program_vertices.capacity()) * size_of::<WorldVertex>();
    GEOMETRY.track((vertices + world.indices.capacity() * size_of::<u32>()) as u64)
}

pub fn texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image, label: &str) -> wgpu::TextureView {
    if let Some(b) = &image.blocks {
        let takes = |feature| device.features().contains(feature);
        if takes(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            return block_texture(device, queue, image, b, label);
        }
        if takes(wgpu::Features::TEXTURE_COMPRESSION_ASTC)
            && let Some(b) = repacked(b)
        {
            return block_texture(device, queue, image, &b, label);
        }
    }
    let size = wgpu::Extent3d {
        width: image.width.max(1),
        height: image.height.max(1),
        depth_or_array_layers: 1,
    };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1 + image.mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: SAMPLED_USAGE,
        view_formats: &[],
    });
    write_rgba_levels(queue, &t, image);
    t.create_view(&wgpu::TextureViewDescriptor::default())
}

/// `image`'s RGBA8 levels over `t`, largest first.
fn write_rgba_levels(queue: &wgpu::Queue, t: &wgpu::Texture, image: &Image) {
    let (width, height) = (t.width(), t.height());
    for (level, bytes) in std::iter::once(&image.rgba).chain(&image.mips).enumerate() {
        let level = level as u32;
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        gfx::churn::upload_bytes(bytes.len());
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        flush_writes(queue, bytes.len());
    }
}

/// `image` from its BC blocks (a level
/// smaller than a block is copied at its physical, rounded-up size).
fn block_texture(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image, b: &Blocks, label: &str) -> wgpu::TextureView {
    let unit = unit_of(b.format).expect("a block format") as u32;
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: image.width, height: image.height, depth_or_array_layers: 1 },
        mip_level_count: b.levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: b.format,
        usage: SAMPLED_USAGE,
        view_formats: &[],
    });
    write_block_levels(queue, &t, b, unit);
    t.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Bytes a block of what a texture of blocks is made in.
fn unit_of(format: wgpu::TextureFormat) -> Option<usize> {
    if format == ASTC { Some(gfx::astc::BLOCK) } else { block_bytes(format) }
}

/// `b`'s levels over `t` (a level smaller than a block at its physical,
/// rounded-up size), `unit` bytes a block.
fn write_block_levels(queue: &wgpu::Queue, t: &wgpu::Texture, b: &Blocks, unit: u32) {
    let (width, height) = (t.width(), t.height());
    for (level, bytes) in b.levels.iter().enumerate() {
        let level = level as u32;
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        let (w, h) = (w.next_multiple_of(4), h.next_multiple_of(4));
        gfx::churn::upload_bytes(bytes.len());
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w / 4 * unit),
                rows_per_image: Some(h / 4),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        flush_writes(queue, bytes.len());
    }
}

/// Why a texture's pixels cannot be rewritten in place
/// ([`check_rewrite`]). The texture keeps its pixels; the edit shows
/// after a map reload (docs/apps/studio/realtime-edits.md, "Textures").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageRefusal {
    /// Not one 2D layer (a cube, volume or layered texture).
    NotPlain,
    /// The image's size differs from the texture's.
    Size,
    /// The image's level count differs from the texture's.
    Levels,
    /// The texture is block-compressed and the image has no blocks of
    /// its format.
    Format,
    /// The image did not decode.
    NotDecoded,
}

/// Whether `image` can be written over `t` as [`texture`] made it: one 2D
/// layer of the same size, level count and format. RGBA8 takes the
/// image's RGBA levels; a BC texture its blocks of the same format.
pub fn check_rewrite(t: &wgpu::Texture, image: &Image) -> Result<(), ImageRefusal> {
    if t.dimension() != wgpu::TextureDimension::D2 || t.depth_or_array_layers() != 1 {
        return Err(ImageRefusal::NotPlain);
    }
    if (t.width(), t.height()) != (image.width.max(1), image.height.max(1)) {
        return Err(ImageRefusal::Size);
    }
    let levels = if t.format() == wgpu::TextureFormat::Rgba8Unorm {
        1 + image.mips.len()
    } else {
        match &image.blocks {
            Some(b) if b.format == t.format() || t.format() == ASTC => b.levels.len(),
            _ => return Err(ImageRefusal::Format),
        }
    };
    if levels as u32 != t.mip_level_count() {
        return Err(ImageRefusal::Levels);
    }
    Ok(())
}

/// Writes every level of `image` over `t` in place ([`check_rewrite`]
/// first): a live edit's same-size pixels, visible to the next pass that
/// samples `t`.
pub fn rewrite_texture(queue: &wgpu::Queue, t: &wgpu::Texture, image: &Image) -> Result<(), ImageRefusal> {
    check_rewrite(t, image)?;
    match (t.format(), &image.blocks) {
        (wgpu::TextureFormat::Rgba8Unorm, _) => write_rgba_levels(queue, t, image),
        (ASTC, Some(b)) => {
            let b = repacked(b).ok_or(ImageRefusal::Format)?;
            write_block_levels(queue, t, &b, gfx::astc::BLOCK as u32);
        }
        (format, Some(b)) => write_block_levels(queue, t, b, block_bytes(format).ok_or(ImageRefusal::Format)? as u32),
        (_, None) => return Err(ImageRefusal::Format),
    }
    Ok(())
}

/// A texture made from a decoded stage image: the stage that sampled it
/// and the channels stored biased in it ([`crate::program::bias_signed`]).
/// What each holder reports for a live edit, and [`rewrite_held`] writes.
pub type Held = (wgpu::Texture, usize, [bool; 4]);

/// The stages of `held`, ascending, each once: what the glue decodes for
/// an edited image.
pub fn held_stages(held: &[Held]) -> Vec<usize> {
    let mut stages: Vec<usize> = held.iter().map(|&(_, n, _)| n).collect();
    stages.sort_unstable();
    stages.dedup();
    stages
}

/// Rewrites every texture of `held` in place with `decoded` (by stage),
/// biased for its signed channels as at upload. Every texture is checked
/// before the first write; a size, level count or format change refuses
/// them all (docs/apps/studio/realtime-edits.md, "The native refresh"). A
/// texture listed twice is written once. Returns how many were written.
pub fn rewrite_held(queue: &wgpu::Queue, held: &[Held], decoded: &HashMap<usize, Image>) -> Result<usize, ImageRefusal> {
    // `wgpu::Texture` hashes and compares by its id, not its interior state.
    #[allow(clippy::mutable_key_type)]
    let mut seen = std::collections::HashSet::new();
    let mut writes = Vec::new();
    for (t, n, signed) in held {
        if !seen.insert((t.clone(), *n)) {
            continue;
        }
        let mut pixels = decoded.get(n).ok_or(ImageRefusal::NotDecoded)?.clone();
        crate::program::bias_signed(&mut pixels, *signed);
        check_rewrite(t, &pixels)?;
        writes.push((t, pixels));
    }
    for (t, pixels) in &writes {
        rewrite_texture(queue, t, pixels)?;
    }
    Ok(writes.len())
}

/// The textures behind the pages a set bound (a page that did not decode
/// has none), by page.
pub(crate) fn page_textures_of(
    pages: &HashMap<LightmapKey, Option<wgpu::TextureView>>,
) -> HashMap<LightmapKey, wgpu::Texture> {
    pages.iter().filter_map(|(&k, v)| Some((k, v.as_ref()?.texture().clone()))).collect()
}

/// Rewrites each of `pages` (the textures that hold one lightmap page)
/// in place with `image`, all or nothing as [`rewrite_held`]. Returns how
/// many were written.
pub fn rewrite_pages(queue: &wgpu::Queue, pages: &[wgpu::Texture], image: &Image) -> Result<usize, ImageRefusal> {
    #[allow(clippy::mutable_key_type)]
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<&wgpu::Texture> = pages.iter().filter(|t| seen.insert((*t).clone())).collect();
    for t in &unique {
        check_rewrite(t, image)?;
    }
    for t in &unique {
        rewrite_texture(queue, t, image)?;
    }
    Ok(unique.len())
}

/// A shader family can supply the active sun without any lightmap batch
/// on the sky arm. In that case the painted sky already has the ratio of
/// direct sunlight at the live and authored elevations. Its mean tint
/// describes scattered light and belongs to the ambient term only.
fn direct_tint(
    light: &crate::day_cycle::Light,
    family_sun: bool,
    sky: Option<&crate::atmosphere::SkyTint>,
    nobake: Option<crate::nobake::AuthoredSun>,
) -> Option<[f32; 3]> {
    if let Some(moon) = light.moon {
        return Some(moon);
    }
    if family_sun {
        return sky.map(|t| t.light);
    }
    nobake.map(|n| crate::atmosphere::shape(light.to_sun, n.to_sun).sun)
}

impl GpuWorld {
    /// Uploads `world` once. `base_map` gives a material's base map and
    /// `lightmap` a page through its palette; `None` draws white (the
    /// per-material fallback to the D3D path is decided by the caller,
    /// which leaves such materials out of the world).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: World,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
    ) -> Self {
        Self::upload(device, queue, world, base_map, lightmap, None)
    }

    /// Makes the world's sun resources once its programs hold a sun bake
    /// ([`ProgramSet::install_sun`]): the cascades' depth pass over the
    /// world's geometry. `false` when no bake is installed.
    ///
    /// `cutouts`: the alpha test of each BSP material that has one
    /// (`World::draws`' `material`); its parts draw into the cascades
    /// through it (docs/engine/native-render/lighting/native-shadows.md,
    /// "Cutout casters").
    pub fn attach_sun(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cutouts: &HashMap<u16, Arc<crate::sun_casters::Cutout>>,
    ) -> bool {
        if !self.programs.as_ref().is_some_and(ProgramSet::has_sun) {
            return false;
        }
        let cut_of = |d: &crate::world::WorldDraw| cutouts.get(&d.material);
        let ranges = crate::sun_world::coalesce(
            self.world.draws.iter().filter(|d| cut_of(d).is_none()).map(|d| (d.first_index, d.index_count)),
        );
        let cut: Vec<(std::ops::Range<u32>, wgpu::BindGroup)> = self
            .world
            .draws
            .iter()
            .filter(|d| d.index_count > 0)
            .filter_map(|d| {
                let cutout = cut_of(d)?;
                Some((d.first_index..d.first_index + d.index_count, crate::sun_tiles_gpu::cut_group(device, cutout)))
            })
            .collect();
        let reach = self.world.bounds.as_ref().map_or(crate::sun_world::DEFAULT_REACH, |b| {
            let d: f32 = (0..3).map(|i| (b.max[i] - b.min[i]).powi(2)).sum::<f32>().sqrt();
            if d.is_finite() && d > 0.0 { d } else { crate::sun_world::DEFAULT_REACH }
        });
        self.sun = Some(SunState {
            shared: crate::sun_world::shared(device, queue),
            depth: Arc::new(crate::sun_world::SunDepth::new(device)),
            geometry: crate::sun_world::SunGeometry {
                vertices: self.vertices.clone(),
                indices: self.indices.clone(),
                ranges: Arc::new(ranges),
                cutouts: Arc::new(cut),
            },
            reach,
            local: std::sync::Mutex::new(crate::local_shadows::LocalShadowMaps::new(device)),
            device: device.clone(),
            cascades_drawn_for: std::sync::Mutex::new(None),
        });
        true
    }

    /// Whether a sun bake is installed.
    pub fn has_sun(&self) -> bool {
        self.sun.is_some() && self.programs.as_ref().is_some_and(ProgramSet::has_sun)
    }

    /// Drops the sun bake: the world draws retail's lightmaps again.
    pub fn discard_sun(&mut self) -> bool {
        self.sun = None;
        self.programs.as_mut().is_some_and(ProgramSet::discard_sun)
    }

    /// Notes the world's sun for the walk under every Lighting value and
    /// answers the true sun's direction: the sky tag's through the live
    /// override (`sun_live`, a render-only override of the direction,
    /// strength and time of day, the tag's own when none is set). What
    /// casts (the sun, or past sunset the moon: [`Self::note_light`]) is
    /// what `glamour::note_sun` notes, which the Sun Glare, the clouds and
    /// the volumes read. A Halo 3 level's is the sun its sky names, noted
    /// as the sky's ([`crate::glamour::sky_sun`]). `None`, and none noted,
    /// when the world has no sun bake.
    pub fn note_sun(&self) -> Option<[f32; 3]> {
        self.note_light().map(|l| l.to_sun)
    }

    /// [`Self::note_sun`]'s light: the true sun, the light that casts and
    /// its weight (docs/engine/native-render/lighting/dynamic-live-gi.md,
    /// "Day and night").
    pub fn note_light(&self) -> Option<crate::day_cycle::Light> {
        // The sky's tint is the live light's alone: `sun_frame` notes it
        // again after this, under Dynamic.
        crate::atmosphere::note_tint(None);
        // Not gated on the cascade resources (`self.sun`): a world whose
        // sun is the sky's alone (no bake) has a sun to note before, or
        // without, them, and the flares, the shafts and `render.sun` read
        // the noted one.
        let programs = self.programs.as_ref();
        let tag = programs.and_then(ProgramSet::sun_direction);
        if let Some(tag) = tag {
            crate::sun_live::note_tag(tag);
        }
        let light = tag.map(crate::sun_live::light);
        crate::sun_live::note_light(light);
        crate::glamour::note_world_sun(tag, programs.is_some_and(ProgramSet::sun_is_sky), |t| light.map_or(t, |l| l.to_light));
        light
    }

    /// Dynamic's probe volume follows the live sun: a finished background bake
    /// of its sun bounce is written, and one starts when the sun has moved
    /// ([`ProgramSet::volume_frame`]). Every Dynamic frame calls it.
    pub fn volume_frame(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(programs) = self.programs.as_ref() else { return };
        let tag = crate::sun_live::noted_tag().unwrap_or(crate::sky_visibility::STAND_IN_SUN);
        programs.volume_frame(device, queue, crate::sun_live::light(tag).to_sun);
    }

    /// Under Lighting Dynamic on a world with no sun at all (no bundle, no
    /// sun split, no family's sun and none in its sky: [`Self::sun_frame`]
    /// answers `None`),
    /// the live sky term still follows the time of day
    /// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Before the
    /// bounce exists"): the live sun moves from
    /// [`crate::sky_visibility::STAND_IN_SUN`] on the map's world
    /// (`sun_live::light`), the sky term's block and the objects' sky take
    /// the atmosphere's open sky there over the stand-in's (the night's
    /// floor once it has set), and the painted sky takes its tint. Nothing
    /// casts: the light is noted for `render.sun` alone. Answers the light.
    pub fn sky_frame(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> crate::day_cycle::Light {
        // The bundle's Dynamic blocks follow the stereo draw
        // (the four-tap `ambient` is off in it).
        if let Some(programs) = self.programs.as_ref() {
            for (buffer, offset, bytes) in programs.bundle_look_writes() {
                queue.write_buffer(&buffer, offset, &bytes);
            }
        }
        let tag = crate::sun_live::noted_tag().unwrap_or(crate::sky_visibility::STAND_IN_SUN);
        let light = crate::sun_live::light(tag);
        crate::sun_live::note_light(Some(light));
        crate::sky_visibility::note_day(crate::sky_visibility::day_of(light.to_sun, tag));
        let (buffer, offset, bytes) = crate::sky_visibility::registered(device).sky_write();
        queue.write_buffer(&buffer, offset, &bytes);
        let moved = (light.to_sun != tag).then(|| crate::atmosphere::tint(light.to_sun, tag));
        crate::atmosphere::note_tint(moved);
        // Dynamic's cluster constants follow the same light.
        if let Some(programs) = self.programs.as_ref() {
            for (buffer, offset, bytes) in programs.cluster_writes(crate::sky_visibility::day_scale(), crate::cluster_light::night_now().as_ref()) {
                queue.write_buffer(&buffer, offset, &bytes);
            }
            // The probe volume's sun bounce follows the sun in the
            // background, written when a bake lands.
            programs.volume_frame(device, queue, light.to_sun);
        }
        light
    }

    /// One view's sun: the cascades fitted to `camera` (the lens the view
    /// shows, [`crate::camera::display_camera`]) and the block the
    /// programs read for `view`, with the meshes `casters` gives (the
    /// scene's objects, [`crate::sun_tiles_gpu::SunMesh`] in world space,
    /// `crate::sun_world::caster_meshes`) drawn into the cascades after the
    /// static world. `casters` is called only for a frame that draws the
    /// cascades, with the frame's writes to push its bytes to. `None` when
    /// the world has no sun bake or the view's clip rows cannot be
    /// inverted; `casters` is then not called.
    ///
    /// In a two-eye draw ([`crate::immersive::walk_eyes`]) the cascades are
    /// fitted to the cover of both eyes ([`crate::immersive::cover`]), not
    /// to `camera` (the retail lens, which hand aim turns), and drawn once:
    /// the draw's later walks reuse them, each with its own block.
    pub fn sun_frame(
        &self, view: &ViewInputs, camera: &RenderCamera,
        casters: impl FnOnce(&mut Vec<crate::sun_tiles_gpu::BufferWrite>) -> Vec<crate::sun_tiles_gpu::SunMesh>,
        lights: &[crate::local_shadows::Candidate],
    ) -> Option<SunFrame> {
        let sun = self.sun.as_ref()?;
        // The cascade array exists from the first frame of a mode that draws
        // it (`sun_world::sync_cascades`, run by the frame graph); the
        // holder's copy is replaced when the array was made again.
        let shared = crate::sun_world::current(&sun.device, &sun.shared);
        if !shared.built {
            return None;
        }
        // The true sun (the sky's) and what casts: the sun, or past its
        // setting the moon (dynamic-live-gi.md, "Day and night").
        let light = self.note_light()?;
        let (to_sun, to_light) = (light.to_sun, light.to_light);
        let sun_off = !light.casts();
        let camera = &crate::immersive::walk_cover_or(*camera);
        let cascades_drawn = {
            let draw = crate::immersive::walk_eyes().map(|w| w.draw);
            let mut last = sun.cascades_drawn_for.lock().unwrap_or_else(|e| e.into_inner());
            let drawn = draw.is_some() && *last == draw;
            *last = draw;
            drawn
        };
        // A sun that does not cast keeps no map: the shadow pass is skipped
        // (night). A later walk of a two-eye draw reads the first walk's plan.
        let plan = sun.depth.plan(camera, to_light, sun.reach, &sun.geometry, !sun_off, !cascades_drawn);
        let boost = crate::glamour::sun_boost();
        let scale = crate::sun_live::scale();
        let strength = scale * light.weight;
        // The no-bake path (a BSP with no bundle of ours: the sky's own sun,
        // dynamic-live-gi.md, "No bake").
        let nobake = self.programs.as_ref().and_then(ProgramSet::sky_sun);
        // Dynamic's adaptive exposure (docs/engine/native-render/lighting/
        // adaptive-exposure.md): the live light's exposure follows the
        // frame's brightness inside the map's band, by day or night
        // (the night look's own factor, `day_cycle::night_light`; no clock
        // set is the sky's own day sun). Under Retail nothing is measured
        // and the block keeps the arm's light as it is.
        let dynamic = crate::material_look::weight() > 0.5;
        let night = crate::sun_live::time_now().map_or(0.0, |h| crate::day_cycle::night_light(h, &crate::day_cycle::world()).night);
        let gain = crate::exposure::apply(dynamic, night);
        let exposure = dynamic.then_some((gain, 0.0));
        // The painted sky, the fog and the clouds follow the true sun
        // (atmosphere::SkyTint), under the live light alone, from the sun
        // the world was lit for: the bundle's, else the tag's (a converted
        // Halo 1 level's sun bake, a Halo 3 level's sky). At that sun the
        // tint is 1 and no pass draws it.
        let authored = crate::sun_live::noted_tag();
        let moved = authored.filter(|a| to_sun != *a);
        let sky_tint = moved.map(|a| crate::atmosphere::tint(to_sun, a));
        crate::atmosphere::note_tint(sky_tint);
        let family_sun = self.programs.as_ref().is_some_and(ProgramSet::sun_is_sky);
        let tint = direct_tint(&light, family_sun, sky_tint.as_ref(), nobake);
        // The bundle arm's live sun is the fitted sun in the light's colour:
        // its strength is the light's weight at the live scale, so the moon
        // lights at its share of the sun, not the noon sun's.
        let live_strength = crate::sun_world::live_arm_strength(&light, scale);
        let mut block = crate::sun_world::SunBlock::new(view, camera, &plan.maps, to_light)?.static_layer(plan.layer).boosted(boost).scaled(strength).exposed(exposure).tinted(tint).live_strength(live_strength);
        // A multiview pass (docs/engine/native-render/stereo-single-pass.md):
        // the block holds both eyes' rows, the left's first. The stages
        // after the run that walk the right eye read the block with that
        // eye first ([`crate::stereo::single_pass::write_right_sun`]), and
        // the runs after the first take it back with both
        // ([`crate::stereo::single_pass::write_both_sun`]); the run's walk
        // clears the stash.
        if crate::program::drawing_multiview() {
            let second = crate::stereo::single_pass::second_eye()?;
            let right_view = ViewInputs { constants: second.constants, ..*view };
            let right = crate::sun_world::SunBlock::new(&right_view, camera, &plan.maps, to_light)?.static_layer(plan.layer).boosted(boost).scaled(strength).exposed(exposure).tinted(tint).live_strength(live_strength);
            let swapped = right.with_right(&block);
            block = block.with_right(&right);
            crate::stereo::single_pass::stash_sun(Some((
                sun.shared.block.clone(),
                bytemuck::bytes_of(&block).to_vec(),
                bytemuck::bytes_of(&swapped).to_vec(),
            )));
        }
        let mut writes = if cascades_drawn { Vec::new() } else { sun.depth.writes(&plan) };
        writes.push((sun.shared.block.clone(), 0, bytemuck::bytes_of(&block).to_vec()));
        // The no-bake path's sun and sky gain: the dial at the live sun's
        // strength (scale, weight, the clouds' share; the arm reads no
        // strength of its own), in the sky sun's colour.
        if let (Some(n), Some(programs)) = (nobake, self.programs.as_ref()) {
            let k = n.k(crate::nobake::sun_strength() * strength);
            writes.extend(programs.sky_write(k, crate::nobake::sky_gain()));
            crate::nobake::note_drawn(k);
        }
        // The live sky term's light follows the time of day
        // from the sun the world was lit for
        // (crate::sky_visibility::day_of): at night the night's floor.
        crate::sky_visibility::note_day(authored.map_or([1.0; 3], |a| crate::sky_visibility::day_of(to_sun, a)));
        writes.push(crate::sky_visibility::registered(&sun.device).sky_write());
        // Dynamic's cluster constants follow the live light: the authored
        // sky under the atmosphere's tint and the night's share, rewritten
        // when they changed (a day cycle is a small upload, no reload).
        if let Some(programs) = self.programs.as_ref() {
            writes.extend(programs.cluster_writes(crate::sky_visibility::day_scale(), crate::cluster_light::night_now().as_ref()));
        }
        let local = if cascades_drawn { None } else { self.local_frame(sun, camera, lights, &mut writes) };
        // The casters are skinned and their bytes written only where this
        // walk draws the cascades.
        let casters = if cascades_drawn || sun_off { Vec::new() } else { casters(&mut writes) };
        // A family's surfaces that read the view's cascades and local
        // shadows through a light list of their own (docs/games/h3/dynamic-lighting.md)
        // get it written live.
        if let Some(programs) = self.programs.as_ref().filter(|p| p.families().next().is_some()) {
            let published = crate::local_shadows::published(&sun.device);
            writes.extend(programs.families().filter_map(|f| f.lights_write(camera.position, published.as_ref())));
        }
        Some(SunFrame {
            writes,
            pass: SunPass {
                shared,
                depth_draws: Arc::clone(&sun.depth),
                geometry: sun.geometry.clone(),
                plan,
                casters,
                local,
                cascades_drawn,
                sun_off,
            },
        })
    }

    /// The view's local lights (docs/engine/native-render/lighting/dynamic-lighting.md, slice 6):
    /// `lights` ranked for `camera`'s eye, given layers until the depth
    /// array's are used, the frame published for the light passes
    /// ([`crate::local_shadows::publish`]) and the faces to draw after the
    /// cascades. Each light that found no layers is named once and reads as
    /// lit. `None` when no light is offered.
    fn local_frame(
        &self, sun: &SunState, camera: &RenderCamera, lights: &[crate::local_shadows::Candidate],
        writes: &mut Vec<crate::sun_tiles_gpu::BufferWrite>,
    ) -> Option<(crate::local_shadows::LocalPass, wgpu::Device)> {
        use crate::local_shadows as local;
        if lights.is_empty() {
            local::withdraw(&sun.device);
            return None;
        }
        let mut ranked = lights.to_vec();
        local::rank(&mut ranked, camera.position);
        let sources: Vec<local::Source> = ranked.iter().map(|c| c.source).collect();
        let plan = local::plan(&sources, local::max_layers(&sun.device));
        let (placed, refused) = local::slots(&ranked, &plan);
        for handle in refused {
            logging::gap!(
                (),
                "dynamic lighting: local light {handle:#x} found no layer in the shadow array, so it is lit with no shadow"
            );
        }
        let mut maps = sun.local.lock().unwrap_or_else(|e| e.into_inner());
        maps.prepare(&sun.device, &plan, writes);
        let rows: Vec<[[f32; 4]; 4]> = plan.faces.iter().map(|f| f.rows).collect();
        sun.depth.face_writes(&sun.device, &rows, writes);
        local::publish(&sun.device, maps.published(placed));
        Some((maps.pass(plan), sun.device.clone()))
    }

    /// Program worlds never bind the fixed-function batch groups.
    pub fn with_programs(device: &wgpu::Device, queue: &wgpu::Queue, world: World, programs: ProgramSet) -> Self {
        Self::upload_with(device, queue, world, &mut |_| None, &mut |_| None, Some(programs), false, &HashMap::new(), HashMap::new())
    }

    /// [`Self::with_programs`] with the fixed pass's batch groups too
    /// (each batch's base map and lightmap page, and the alpha test of each
    /// material in `cutouts`, keyed as `World::batches`' `material`, so
    /// leaves and grates keep their holes): the world's debug views
    /// (`debug_mode`: flat, lightmap, normals, ...) draw it in place of
    /// the programs ([`Self::has_debug_maps`]).
    pub fn with_programs_and_debug_maps(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: World,
        programs: ProgramSet,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
        cutouts: &HashMap<u16, Arc<crate::sun_casters::Cutout>>,
    ) -> Self {
        Self::upload_with(device, queue, world, base_map, lightmap, Some(programs), true, cutouts, HashMap::new())
    }

    /// [`Self::with_programs_and_debug_maps`] with the base maps on the
    /// device already, by material, and no lightmap pages: the structures of
    /// one level share theirs. A material that is not among them draws the
    /// materialising look.
    pub fn with_shared_debug_maps(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: World,
        programs: ProgramSet,
        base_maps: HashMap<u16, wgpu::TextureView>,
        cutouts: &HashMap<u16, Arc<crate::sun_casters::Cutout>>,
    ) -> Self {
        Self::upload_with(device, queue, world, &mut |_| None, &mut |_| None, Some(programs), true, cutouts, base_maps)
    }

    /// Gives back the memory of the vertices and indices the device has its
    /// own of. No section of this world can be edited from here on: an edit
    /// is refused as a section it does not have.
    pub fn let_go_of_geometry(&mut self) {
        self.world.let_go_of_geometry();
        self._geometry_bytes = track_geometry(&self.world);
    }

    /// Whether the fixed pass can draw every batch: the debug views'
    /// pass ([`DebugMode::replaces_programs`]).
    pub fn has_debug_maps(&self) -> bool {
        self.batch_groups.len() == self.world.batches.len()
    }

    /// Whether a game view draws the debug view's fixed pass in place of
    /// the programs: the mode replaces them and this world has their maps.
    pub fn draws_debug_view(&self) -> bool {
        let draws = debug_mode::current().replaces_programs() && self.has_debug_maps();
        // The layers' other passes follow the world that draws.
        debug_mode::note_world_drawn(draws);
        draws
    }

    /// Aims the next selection's packets ([`Self::selection_packets`]) at
    /// the debug view's fixed pass from `camera`, into `rect` (`[x, y,
    /// width, height]` in texels) of a `target`-sized colour target, when
    /// [`Self::draws_debug_view`]. The frame block is copied in draw order
    /// before the packets, so the views of one frame each draw through
    /// their own camera. `false`: the programs draw.
    pub fn write_debug_frame(&mut self, camera: &RenderCamera, rect: [f32; 4], target: (u32, u32)) -> bool {
        if !self.draws_debug_view() {
            return false;
        }
        let view_proj = crate::camera::mul(&rect_clip(rect, target), &camera.view_projection());
        self.aim_debug_frame(view_proj, camera.far, [0.0; 4]);
        true
    }

    /// [`Self::write_debug_frame`] for a view known only by its clip rows
    /// (a mirror's or a probe face's `c[0..4]`, `frame_graph::mirror`):
    /// `x`, `y` and `w` over world points, the depth from `w` (the W
    /// depth against `far`), and `clip` a world plane the pass keeps the
    /// non-negative side of (the water's side of a mirror; zero for none).
    pub fn write_debug_frame_rows(&mut self, rows: [[f32; 4]; 3], far: f32, clip: [f32; 4], rect: [f32; 4], target: (u32, u32)) -> bool {
        if !self.draws_debug_view() {
            return false;
        }
        self.aim_debug_frame(crate::camera::mul(&rect_clip(rect, target), &clip_of_rows(rows)), far, clip);
        true
    }

    fn aim_debug_frame(&mut self, view_proj: crate::camera::Mat4, far: f32, clip: [f32; 4]) {
        let depth = DepthRule::D24;
        self.debug_frame = Some(FrameUniform {
            view_proj,
            depth: [depth.full_scale, 1.0 / far, f32::from(u8::from(depth.floor)), debug_mode::current().code()],
            clock: [shimmer_clock(), 0.0, 0.0, 0.0],
            clip,
        });
    }

    /// Writes `image` over material `material`'s base map in the fixed
    /// pass's batch groups (the debug views' base colour): the editor's
    /// painted pixels. Returns how many textures were written; a texture of
    /// another size or level count, or a compressed one, is left as drawn.
    pub fn rewrite_debug_base(&self, queue: &wgpu::Queue, material: u16, image: &Image) -> usize {
        let Some(view) = self.debug_bases.get(&material) else { return 0 };
        let t = view.texture();
        let fits = t.format() == wgpu::TextureFormat::Rgba8Unorm
            && (t.width(), t.height()) == (image.width.max(1), image.height.max(1))
            && t.mip_level_count() == 1 + image.mips.len() as u32;
        if !fits {
            return 0;
        }
        write_rgba_levels(queue, t, image);
        1
    }

    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: World,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
        programs: Option<ProgramSet>,
    ) -> Self {
        let fixed_maps = programs.is_none();
        Self::upload_with(device, queue, world, base_map, lightmap, programs, fixed_maps, &HashMap::new(), HashMap::new())
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_with(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: World,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
        programs: Option<ProgramSet>,
        fixed_maps: bool,
        cutouts: &HashMap<u16, Arc<crate::sun_casters::Cutout>>,
        mut bases: HashMap<u16, wgpu::TextureView>,
    ) -> Self {
        let init = |label, contents: &[u8], usage| {
            gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        // An empty buffer cannot be bound: keep one element.
        let empty_vertex = [WorldVertex::default()];
        let verts = if world.vertices.is_empty() { &empty_vertex[..] } else { &world.vertices[..] };
        let idx = if world.indices.is_empty() { &[0][..] } else { &world.indices[..] };
        // COPY_DST: an editor moves a section's vertices in place
        // ([`GpuWorld::set_section_vertices`]).
        let vertex_usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let vertices = init("native world vertices", bytemuck::cast_slice(verts), vertex_usage);
        let program_vertices = if world.program_vertices.len() == world.vertices.len() && !world.program_vertices.is_empty() {
            init(
                "native world program vertices",
                bytemuck::cast_slice(&world.program_vertices),
                vertex_usage,
            )
        } else {
            vertices.clone()
        };
        let indices = init("native world indices", bytemuck::cast_slice(idx), wgpu::BufferUsages::INDEX);
        let cull = GpuCull::new(device, &world);
        let guest_cull = GpuCull::new(device, &world);
        let layer_cull = GpuCull::new(device, &world);
        let frame = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("native world frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native world frame"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let batch_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native world batch"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                tex_entry(1),
                tex_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform_entry(4, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let frame_group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("native world frame"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("native world"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let white = texture(device, queue, &Image::solid([255; 4]), "native world white");
        let mut missing_bases: HashSet<u16> = HashSet::new();
        let mut pages: HashMap<LightmapKey, wgpu::TextureView> = HashMap::new();
        let fixed_batches = if fixed_maps { &world.batches[..] } else { &[] };
        let mut batch_groups = Vec::with_capacity(fixed_batches.len());
        // Each cut-out material's alpha test, once; `None`: no test.
        let mut cuts: HashMap<Option<u16>, (wgpu::Buffer, wgpu::Buffer)> = HashMap::new();
        for b in fixed_batches {
            // A later shader level of a material is a synthetic slot
            // ([`crate::world::material_level`]) over the same surfaces and
            // base map: it keeps the base material's alpha test, which is the
            // one read for the material (the layer-3 pass at its first LOD),
            // not the default Always that would turn its leaves into cards.
            let cut_material = crate::world::material_level(b.material).map_or(b.material, |(base, _)| base);
            let cut_key = cutouts.contains_key(&cut_material).then_some(cut_material);
            let (cut_block, cut_texels) = cuts
                .entry(cut_key)
                .or_insert_with(|| {
                    let none = crate::sun_casters::Cutout {
                        map: crate::sun_casters::CutoutMap {
                            width: 1,
                            height: 1,
                            alpha: vec![255],
                            transform: [1.0, 1.0, 0.0, 0.0],
                            address: [crate::sun_casters::CutoutAddress::Repeat; 2],
                            linear: false,
                        },
                        multiply: None,
                        compare: crate::sun_casters::AlphaCompare::Always,
                        reference: 0,
                    };
                    let cutout = cut_key.and_then(|m| cutouts.get(&m)).map_or(&none, |c| &**c);
                    (
                        init("native world cutout", &crate::sun_tiles_gpu::cut_block(cutout), wgpu::BufferUsages::UNIFORM),
                        init("native world cutout alpha", &crate::sun_tiles_gpu::cut_texels(cutout), wgpu::BufferUsages::STORAGE),
                    )
                })
                .clone();
            let base = bases
                .entry(b.material)
                .or_insert_with(|| {
                    base_map(b.material).map_or_else(
                        || {
                            // Not resident: the batch draws the materialising
                            // look below, never a flat colour.
                            missing_bases.insert(b.material);
                            logging::warn_once!(target: "native_render", "world material {}: its base map is not resident; its surfaces draw the materialising look", b.material);
                            white.clone()
                        },
                        |i| texture(device, queue, &i, "native world base"),
                    )
                })
                .clone();
            let look = SurfaceLook::of(!missing_bases.contains(&b.material));
            let lit = b.lightmap.and_then(|k| {
                if let Some(v) = pages.get(&k) {
                    return Some(v.clone());
                }
                let v = texture(device, queue, &lightmap(k)?, "native world lightmap");
                pages.insert(k, v.clone());
                Some(v)
            });
            let uniform = init(
                "native world batch",
                bytemuck::bytes_of(&BatchUniform {
                    flags: [f32::from(u8::from(lit.is_some())), look.flag(), 0.0, 0.0],
                    tint: MATERIALISE_TINT,
                }),
                wgpu::BufferUsages::UNIFORM,
            );
            let page = lit.unwrap_or_else(|| white.clone());
            batch_groups.push(gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some("native world batch"),
                layout: &batch_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&base),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&page),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: cut_block.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: cut_texels.as_entire_binding(),
                    },
                ],
            }));
        }
        let source = crate::debug_mode::exact_edges(device, &SHADER);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("native world"),
            source: wgpu::ShaderSource::Wgsl(source.as_ref().into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("native world"),
            bind_group_layouts: &[Some(&frame_layout), Some(&batch_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2, 3 => Float32x3];
        let fixed_overdraw = WorldPipelines::new(
            device, &source, shader.clone(), layout.clone(), gfx::pipeline::ShaderId(u32::MAX - 8), "native world overdraw",
            attributes.to_vec(),
        );
        let fixed = WorldPipelines::new(device, &source, shader, layout, gfx::pipeline::ShaderId(0), "native world", attributes.to_vec());
        let part_slots = world.draws.iter().enumerate().map(|(i, d)| ((d.owner, d.part), i)).collect();
        let level_batches = world.level_batches();
        Self {
            _geometry_bytes: track_geometry(&world),
            part_slots, level_batches, world,
            stencil: PassStencil::default(),
            inherited_cull: crate::program::InheritedCull::default(),
            vertices,
            light_mesh_device: None,
            program_vertices,
            indices,
            cull,
            guest_cull,
            layer_cull,
            decorator_cull: None,
            frame,
            frame_group,
            debug_frame: None,
            batch_groups,
            debug_bases: bases,
            fixed,
            fixed_overdraw,
            programs,
            fog: None,
            layers: HashMap::new(),
            water: None,
            lights: None,
            unbound_batches: 0,
            packet_pipelines: HashMap::new(),
            sun: None,
        }
    }

    /// Batch draws left out since upload because their material program
    /// could not be bound (zero when the loader's checks hold).
    pub fn unbound_batches(&self) -> u64 {
        self.unbound_batches
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// The surfaces among the transparent `parts` (docs/engine/native-render/objects/native-particles.md,
    /// "Surfaces in front"): each part this world holds whose material
    /// does more than add light ([`GpuWorld::is_surface`]), as its range of
    /// the world's indices over the world-space vertex buffer. `None` when
    /// none is.
    pub fn surfaces(&self, parts: impl IntoIterator<Item = (Owner, u32)>) -> Option<crate::surface_depth::Surfaces> {
        let ranges: Vec<std::ops::Range<u32>> = parts
            .into_iter()
            .filter_map(|(owner, part)| self.world.transparent(owner, part))
            .filter(|t| t.index_count > 0 && self.is_surface(t.material))
            .map(|t| t.first_index..t.first_index + t.index_count)
            .collect();
        (!ranges.is_empty()).then(|| crate::surface_depth::Surfaces { vertices: self.vertices.clone(), indices: self.indices.clone(), ranges })
    }

    /// Whether a transparent part of `material` is a surface: a family's
    /// material by the blend its pipeline is made with
    /// ([`crate::family::ShaderFamily::described`]), another by its layer-15
    /// passes ([`FogSet`]); either way, one that only adds light is not
    /// (`crate::surface_depth::adds_light`). A material neither knows is not.
    pub fn is_surface(&self, material: u16) -> bool {
        let stencil = wgpu::StencilState::default();
        let (colour, depth) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth24PlusStencil8);
        if let Some(family) = self.programs.as_ref().and_then(|p| p.families().find(|f| f.has(material))) {
            return family
                .described(material, colour, depth, &stencil)
                .is_some_and(|key| !crate::surface_depth::adds_light(key.color_target.blend));
        }
        self.layer(crate::layers_load::TRANSPARENT_LAYER).and_then(|set| set.adds_light(material)) == Some(false)
    }


    /// The installed family `T` with what it draws on: `f` gets the family,
    /// the world and the world's program vertex and index buffers. `None`
    /// when the world has no programs or no family of that type. A game
    /// crate draws its sorted parts through this (docs/dev/multi-game.md,
    /// "Seams").
    pub fn with_family<T: crate::family::ShaderFamily, R>(
        &mut self,
        f: impl FnOnce(&mut T, &World, &wgpu::Buffer, &wgpu::Buffer) -> R,
    ) -> Option<R> {
        let family = self.programs.as_mut()?.family_mut::<T>()?;
        Some(f(family, &self.world, &self.program_vertices, &self.indices))
    }

    /// The level's water, when its game bound any
    /// ([`ProgramSet::install_level_water`]).
    pub fn level_water(&self) -> Option<&crate::water::gpu::Water> {
        self.programs.as_ref()?.level_water()
    }

    /// The horizontal planes of the level's water, for the lake mirrors
    /// (`crate::water::planes`); `None` when it has no water.
    pub fn level_water_planes(&self) -> Option<Vec<crate::world::WaterPlane>> {
        self.level_water().map(|w| w.planes().to_vec())
    }

    /// Move `owner`'s section to `positions` (and `normals`), in its own
    /// space, and write its run of both vertex buffers: the editor's
    /// live preview of a geometry edit (docs/tools/mesh-edit/modeling.md, "The
    /// tools in the window"). False when the world has no such section
    /// or the counts differ. Culling bounds stay as uploaded.
    pub fn set_section_vertices(
        &mut self,
        queue: &wgpu::Queue,
        owner: Owner,
        positions: &[[f32; 3]],
        normals: Option<&[[f32; 3]]>,
        uvs: Option<&[[f32; 2]]>,
    ) -> bool {
        let Some(run) = self.world.set_section_vertices(owner, positions, normals, uvs) else {
            return false;
        };
        self.write_run(queue, run);
        true
    }

    /// Replace `owner`'s section with `section`, decoded again from the
    /// edited map, and write its run of both vertex buffers: a live
    /// edit's native refresh (docs/apps/studio/realtime-edits.md, "The native
    /// refresh"). The draw and world bounds the culling and the guest's
    /// admission read are recomputed ([`World::replace_section`]). A
    /// refusal changes nothing; the host reloads the world.
    pub fn replace_section(
        &mut self,
        queue: &wgpu::Queue,
        owner: Owner,
        section: &crate::world::SectionInput,
    ) -> Result<crate::world::SectionRun, crate::world::SectionRefusal> {
        let run = self.world.replace_section(owner, section)?;
        self.write_run(queue, run);
        self.cull.write_bounds(queue, &self.world);
        self.guest_cull.write_bounds(queue, &self.world);
        self.layer_cull.write_bounds(queue, &self.world);
        Ok(run)
    }

    /// Every texture of the world that is made from image `image` of
    /// `bitmap`: the material programs' stages, the fog's, each layer's
    /// and the water's.
    pub fn held(&self, bitmap: map::TagId, image: u32) -> Vec<Held> {
        let mut held = self.programs.as_ref().map_or_else(Vec::new, |p| p.held(bitmap, image));
        if let Some(f) = &self.fog {
            held.extend(f.held(bitmap, image));
        }
        let mut layers: Vec<_> = self.layers.iter().collect();
        layers.sort_by_key(|(l, _)| **l);
        for (_, f) in layers {
            held.extend(f.held(bitmap, image));
        }
        if let Some(w) = &self.water {
            held.extend(w.held(bitmap, image));
        }
        held
    }

    /// Rewrite the textures that hold material `material`'s base map (the
    /// editor's base look, `HostStage::BaseMap`) with `image`, as
    /// [`GpuWorld::rewrite_image`] does for a tag's image: the viewport
    /// follows a painted bitmap. Returns how many textures were written;
    /// a different size, level count or format refuses them all.
    pub fn rewrite_base_map(&self, queue: &wgpu::Queue, material: u16, image: &Image) -> Result<usize, ImageRefusal> {
        let want = crate::look::Stage::Host(crate::look::HostStage::BaseMap(material));
        let mut held = Vec::new();
        let mut layers: Vec<_> = self.layers.iter().collect();
        layers.sort_by_key(|(l, _)| **l);
        for (_, f) in layers {
            held.extend(f.held_stage(want));
        }
        let decoded = held_stages(&held).into_iter().map(|n| (n, image.clone())).collect();
        rewrite_held(queue, &held, &decoded)
    }

    /// The stages of the world's textures that sample image `image` of
    /// `bitmap`, ascending, each once: what [`GpuWorld::rewrite_image`]
    /// needs decoded (a palettized image expands through its stage's
    /// palette).
    pub fn image_stages(&self, bitmap: map::TagId, image: u32) -> Vec<usize> {
        held_stages(&self.held(bitmap, image))
    }

    /// The program material `material` draws with, if it has one.
    pub fn material_program(&self, material: u16) -> Option<&crate::program::MaterialProgram> {
        self.programs.as_ref()?.program(material)
    }

    /// Puts `edited` (each material's program compiled from an edited
    /// shader) in place, as [`ProgramSet::refresh`] does: constants
    /// rewritten in place, other changes rebuilt. Without programs there
    /// is nothing to refresh, and a non-empty `edited` is refused.
    pub fn refresh_programs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        edited: HashMap<u16, crate::program::MaterialProgram>,
        stage_image: &mut dyn FnMut(crate::look::Stage) -> Option<crate::gpu::Image>,
        layered: &HashMap<(map::TagId, u32), crate::light_gpu::LayeredImage>,
    ) -> Result<crate::program::Refreshed, String> {
        if edited.is_empty() {
            return Ok(crate::program::Refreshed::default());
        }
        let programs = self.programs.as_mut().ok_or("the world draws no material programs")?;
        programs.refresh(device, queue, &self.world, edited, stage_image, layered)
    }

    /// Rewrite every texture made from image `image` of `bitmap` with
    /// `decoded` (by stage, [`GpuWorld::image_stages`]), each signed
    /// variant biased as at load, in the material programs, the fog, the
    /// layers and the water. All or nothing: a texture whose size, level
    /// count or format differs refuses the lot. Returns how many textures
    /// were written.
    pub fn rewrite_image(
        &self,
        queue: &wgpu::Queue,
        bitmap: map::TagId,
        image: u32,
        decoded: &HashMap<usize, Image>,
    ) -> Result<usize, ImageRefusal> {
        rewrite_held(queue, &self.held(bitmap, image), decoded)
    }

    /// The textures that hold lightmap page `key`: the material programs',
    /// the fog's, each layer's and the water's.
    pub fn page_textures(&self, key: LightmapKey) -> Vec<wgpu::Texture> {
        let mut pages = self.programs.as_ref().map_or_else(Vec::new, |p| p.page_textures(key));
        if let Some(f) = &self.fog {
            pages.extend(f.page_textures(key));
        }
        let mut layers: Vec<_> = self.layers.iter().collect();
        layers.sort_by_key(|(l, _)| **l);
        for (_, f) in layers {
            pages.extend(f.page_textures(key));
        }
        if let Some(w) = &self.water {
            pages.extend(w.page_textures(key));
        }
        pages
    }

    /// Rewrite every texture of lightmap page `key` with `image` (the
    /// page decoded through its palette, as at load). Returns how many
    /// textures were written; a changed size or format refuses them all.
    pub fn rewrite_page(&self, queue: &wgpu::Queue, key: LightmapKey, image: &Image) -> Result<usize, ImageRefusal> {
        rewrite_pages(queue, &self.page_textures(key), image)
    }

    /// Rewrite gel `datum`'s texture with `image` (image 0 of the gel's
    /// bitmap, as the light set uploaded it). Returns how many were
    /// written: none when the world has no light set or no such gel.
    pub fn rewrite_gel(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, datum: u32, image: &Image) -> Result<usize, ImageRefusal> {
        self.lights.as_mut().map_or(Ok(0), |l| l.rewrite_gel(device, queue, datum, image))
    }

    /// Pin the immutable index buffer, the current program vertices and the
    /// light's textures. A subsequent edit publishes a new vertex allocation.
    pub fn retain_light(
        &mut self,
        device: &wgpu::Device,
        gel: Option<u32>,
    ) -> Option<(LightSet, wgpu::Buffer, wgpu::Buffer)> {
        let set = self.lights.as_ref()?.retain(gel);
        self.light_mesh_device = Some(device.clone());
        Some((set, self.program_vertices.clone(), self.indices.clone()))
    }

    fn write_run(&mut self, queue: &wgpu::Queue, run: crate::world::SectionRun) {
        // The local lights' faces drawn over the old vertices are drawn again.
        crate::sun_world::world_edited();
        let range = run.first_vertex as usize..(run.first_vertex + run.vertex_count) as usize;
        let offset = (run.first_vertex as usize * std::mem::size_of::<WorldVertex>()) as u64;
        let separate = self.world.program_vertices.len() == self.world.vertices.len()
            && !self.world.program_vertices.is_empty();
        if let Some(device) = self.light_mesh_device.take() {
            let vertices = if separate { &self.world.program_vertices } else { &self.world.vertices };
            self.program_vertices = gfx::churn::create_buffer_init(&device, &wgpu::util::BufferInitDescriptor {
                label: Some("edited light vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
            if !separate {
                self.vertices = self.program_vertices.clone();
            } else {
                queue.write_buffer(&self.vertices, offset, bytemuck::cast_slice(&self.world.vertices[range]));
            }
            return;
        }
        queue.write_buffer(&self.vertices, offset, bytemuck::cast_slice(&self.world.vertices[range.clone()]));
        if separate {
            queue.write_buffer(
                &self.program_vertices,
                offset,
                bytemuck::cast_slice(&self.world.program_vertices[range]),
            );
        }
    }

    /// Draws the world's layer-16 passes of `set`'s materials from now on.
    pub fn set_fog(&mut self, set: FogSet) {
        self.fog = Some(set);
    }

    /// The fog materials, when they are uploaded.
    pub fn fog(&self) -> Option<&FogSet> {
        self.fog.as_ref()
    }

    /// Draws `layer`'s passes of `set`'s materials from now on.
    pub fn set_layer(&mut self, layer: u8, set: FogSet) {
        self.layers.insert(layer, set);
    }

    /// Include or omit blended passes in direct draws of this layer.
    /// Opaque and alpha-tested replacement passes in the same set still draw.
    pub fn set_layer_blending(&mut self, layer: u8, show: bool) {
        if let Some(set) = self.layers.get_mut(&layer) {
            set.draw_blended = show;
        }
    }

    /// `layer`'s materials, when they are uploaded.
    pub fn layer(&self, layer: u8) -> Option<&FogSet> {
        self.layers.get(&layer)
    }

    /// One view's draws of `layer`'s selected parts as packets for the
    /// D3D pass already open on these attachments, the uniforms as writes
    /// ahead of them ([`FogSet::draws_stencil`]; `fogs` the fog unit the
    /// passes hold and `stencil` the stencil state, both the device's at
    /// the layer). `samples` holds the registers the planner evaluates at
    /// the layer call.
    pub fn layer_draws(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        selected: &[(Owner, u32)],
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        stencil: &gfx::state::StencilState,
        samples: &crate::fog_gpu::LayerSamples,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let mut cull = crate::fog_gpu::RunningCull::layer_start();
        self.layer_draws_from(layer, device, color_format, depth_format, target_size, selected, view, fogs, stencil, samples, &HashMap::new(), &mut cull)
    }

    /// [`GpuWorld::layer_draws`] for one run of a layer drawn in several,
    /// with `sampled`, the frame graph's view of each engine texture the
    /// passes sample by id ([`FogSet::supply`]): `cull` is the device's cull before the run, and after it as the
    /// run leaves it (`fog_gpu::RunningCull`), for the next run.
    #[allow(clippy::too_many_arguments)]
    pub fn layer_draws_from(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        selected: &[(Owner, u32)],
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        stencil: &gfx::state::StencilState,
        samples: &crate::fog_gpu::LayerSamples,
        sampled: &HashMap<u8, wgpu::TextureView>,
        cull: &mut crate::fog_gpu::RunningCull,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let Self { layers, packet_pipelines, program_vertices, indices, .. } = self;
        let set = layers.get_mut(&layer).ok_or("layer materials unavailable")?;
        set.supply(device, sampled, selected)?;
        let pipeline_stencil = crate::fog_gpu::layer_stencil(stencil, depth_format);
        set.prepare_pipelines_stencil(device, color_format, depth_format, &pipeline_stencil, PipelineUse::Direct);
        if packet_pipelines.len() > 4096 {
            packet_pipelines.clear();
        }
        set.draws_stencil(packet_pipelines, program_vertices, indices, color_format, depth_format, target_size, gfx::ScissorRect::full(target_size.0, target_size.1), selected, view, fogs, stencil, samples, None, cull)
    }

    /// [`GpuWorld::layer_draws`] for a later layer's structure runs, culled
    /// on the GPU (docs/engine/native-render/world/native-world.md, "Cull"): each run's
    /// packets draw their parts' slots of the layer cull, which
    /// [`GuestDispatch::record`] writes from `Frustum::sides` of `camera`
    /// over every run's parts. With `occlusion` (the depth target, the
    /// copy's lens and rectangle, and the game view's token) an item every
    /// pass of which draws nothing where hidden (`hidden_draws_nothing`)
    /// is also tested against the pyramid that game view's layer 3 built
    /// on this target ([`GpuWorld::culled_selection_draws`] with the same
    /// token, screen and depth model); without one the frustum alone
    /// culls (`OcclusionSkips::layer_view`). The caller records `record`,
    /// then the runs' packets, in one encoder.
    #[allow(clippy::too_many_arguments)]
    pub fn culled_layer_draws(
        &mut self, layer: u8, uploads: &gfx::ring::SubmissionUploads, device: &wgpu::Device, queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        runs: &[&[(Owner, u32)]], view: &ViewInputs, fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        stencil: &gfx::state::StencilState, samples: &crate::fog_gpu::LayerSamples, camera: &RenderCamera,
        occlusion: Option<(&wgpu::Texture, &RenderCamera, PassViewport, u64)>,
        sampled: &HashMap<u8, wgpu::TextureView>,
    ) -> Result<(Vec<gfx::external::ExternalDraws>, GuestDispatch), &'static str> {
        // A multiview run draws both eyes (docs/engine/native-render/stereo-single-pass.md):
        // its cull keeps what either shows, and no eye's pyramid is read.
        let stereo = crate::program::drawing_multiview();
        let covered = if stereo { crate::immersive::stereo_cull_camera(*camera) } else { *camera };
        let camera = &covered;
        let occlusion = occlusion.filter(|_| !stereo);
        let Self { layers, packet_pipelines, program_vertices, indices, part_slots, layer_cull, guest_cull, world, .. } = self;
        let set = layers.get_mut(&layer).ok_or("layer materials unavailable")?;
        for selected in runs {
            set.supply(device, sampled, selected)?;
        }
        let pipeline_stencil = crate::fog_gpu::layer_stencil(stencil, depth_format);
        set.prepare_pipelines_stencil(device, color_format, depth_format, &pipeline_stencil, PipelineUse::Direct);
        if packet_pipelines.len() > 4096 {
            packet_pipelines.clear();
        }
        let mut start = vec![0u32; world.draws.len()];
        let mut out = Vec::with_capacity(runs.len());
        // One layer: its runs carry the cull from one to the next
        // (`fog_gpu::RunningCull`).
        let mut cull = crate::fog_gpu::RunningCull::layer_start();
        for selected in runs {
            let slots = crate::fog_gpu::LayerSlots { early: &layer_cull.early, slots: &*part_slots, start: &mut start[..] };
            out.push(set.draws_stencil(packet_pipelines, program_vertices, indices, color_format, depth_format, target_size,
                gfx::ScissorRect::full(target_size.0, target_size.1), selected, view, fogs, stencil, samples, Some(slots), &mut cull)?);
        }
        let vp = camera.view_projection();
        // The game view's pyramid, as its layer 3 tested it.
        let scale = target_size.0 as f32 / view.guest_size.0.max(1) as f32;
        let occlusion = occlusion.and_then(|(depth, lens, viewport, token)| {
            let map = ScreenMap::viewport(&lens.view_projection(), viewport).with_margin(2.0 + scale);
            let model = DepthModel::program(view);
            let served = guest_cull.served_pyramid(depth, token, &map, &model)?;
            Some((model, map, served))
        });
        let dispatch = layer_cull.layer_dispatch(device, queue, uploads, &vp, &Frustum::sides(&crate::immersive::cull_camera_for(*camera).view_projection()), &start, occlusion);
        Ok((out, dispatch))
    }

    /// Draws the water edge blend of `set`'s materials from now on.
    pub fn set_water(&mut self, set: crate::water_gpu::WaterSet) {
        self.water = Some(set);
    }

    /// The water materials, when they are uploaded.
    pub fn water(&self) -> Option<&crate::water_gpu::WaterSet> {
        self.water.as_ref()
    }

    /// The water uniforms for one view ([`WaterSet::prepare`]), through
    /// the submission's upload arena.
    pub fn prepare_water(
        &mut self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    ) {
        if let Some(set) = self.water.as_ref() {
            set.prepare(uploads, view, fogs);
        }
    }

    /// Records one view's water edge blend (layer 6) in reservation
    /// order, each selected part with every pass
    /// of its material's layer-6 set, blended into the target over the
    /// depth (loaded and kept). The view copy for the stages that sample
    /// the scene is made first ([`WaterSet::make_copy`]); `sampled` are
    /// the render targets' views in the set's `targets` order. Returns
    /// how many parts were drawn.
    pub fn encode_water(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        viewport: [f32; 4],
        target_copy: gfx::external::TargetCopy,
        selected: &[(Owner, u32)],
        sampled: &[Option<wgpu::TextureView>],
    ) -> usize {
        let Some([x, y, w, h]) = viewport_scissor(viewport, target_size) else { return 0 };
        let Some(set) = self.water.as_mut() else { return 0 };
        set.pipelines(device, color_format, depth_format);
        let copy = set
            .samples_view
            .then(|| set.make_copy(device, encoder, color, target_copy));
        let set = &*set;
        let has_stencil = depth_format.has_stencil_aspect();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native water"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: has_stencil.then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native water").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // The programs carry the game's viewport in their constants: the
        // pass covers the whole target, as the world's programs do.
        pass.set_viewport(0.0, 0.0, target_size.0 as f32, target_size.1 as f32, 0.0, 1.0);
        pass.set_scissor_rect(x, y, w, h);
        pass.set_vertex_buffer(0, self.program_vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        set.draw(device, &mut pass, color_format, depth_format, copy.as_ref(), selected, sampled)
    }

    /// [`GpuWorld::encode_water`] as packets for the D3D pass already open
    /// on these attachments, for a set that does not sample the view's own
    /// target: one packet per selected part per pass, the render targets'
    /// views `sampled` in the set's `targets` order, and the uniforms
    /// ([`WaterSet::prepare`]'s bytes for the selected materials) as writes
    /// ahead of them.
    pub fn water_draws(
        &mut self,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        viewport: [f32; 4],
        selected: &[(Owner, u32)],
        sampled: &[Option<wgpu::TextureView>],
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let [x, y, width, height] = viewport_scissor(viewport, target_size).ok_or("empty layer viewport")?;
        let scissor = gfx::ScissorRect { x, y, width, height };
        let Self { water, packet_pipelines, program_vertices, indices, .. } = self;
        let set = water.as_mut().ok_or("water materials unavailable")?;
        if set.samples_view {
            return Err("the water samples the view's own target");
        }
        set.pipelines(device, color_format, depth_format);
        if packet_pipelines.len() > 4096 {
            packet_pipelines.clear();
        }
        let items = set.items(device, color_format, depth_format, None, selected, sampled)?;
        let packets = crate::water_gpu::item_packets(&items, packet_pipelines, program_vertices, indices, target_size, scissor)?;
        let writes = set.writes(view, fogs, selected)?;
        // Conservative: the programs' alpha tests and kill sources discard.
        Ok(gfx::external::ExternalDraws { ranges: selected.len(), packets, discards: true, writes })
    }

    /// [`GpuWorld::prepare_water`] and [`GpuWorld::encode_water`] as
    /// commands for the frame's open encoder (`Stage::record`): the uniforms staged now and copied into their
    /// buffers by the commands, the view copy's scratch texture made now
    /// and filled by them, then the pass. The commands only record, so
    /// they run any number of times.
    pub fn water_encoded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        viewport: [f32; 4],
        target_copy: gfx::external::TargetCopy,
        selected: &[(Owner, u32)],
        sampled: &[Option<wgpu::TextureView>],
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
    ) -> Result<gfx::external::ExternalEncoded, &'static str> {
        let [x, y, w, h] = viewport_scissor(viewport, target_size).ok_or("empty water viewport")?;
        let Self { water, program_vertices, indices, .. } = self;
        let set = water.as_mut().ok_or("water materials unavailable")?;
        set.pipelines(device, color_format, depth_format);
        let scene = set.samples_view.then(|| set.scene_copy(device, color, target_copy));
        // The view copy is a layered peek (`fog_gpu::peeked_stages`): its
        // `D2Array` view, both eyes' layers in a stereo run, whose
        // two-layer colour [`WaterSet::scene_copy`] copies whole.
        let items = set.items(device, color_format, depth_format, scene.as_ref().map(|s| &s.layers), selected, sampled)?;
        if items.iter().any(|it| (u64::from(it.first) + u64::from(it.count)) * 4 > indices.size()) {
            return Err("a selected water part reaches past the indices");
        }
        let copies: Vec<(wgpu::Buffer, u64, wgpu::Buffer, u64, u64)> = set
            .writes(view, fogs, selected)?
            .into_iter()
            .map(|(dst, offset, bytes)| {
                let (src, at) = uploads.stage(device, queue, &bytes);
                (src, at, dst, offset, bytes.len() as u64)
            })
            .collect();
        let (color, depth) = (color.clone(), depth.clone());
        let (vertices, indices) = (program_vertices.clone(), indices.clone());
        let has_stencil = depth_format.has_stencil_aspect();
        // Both eyes in one multiview pass: the commands run after the
        // stage's record, so the scope's answer is taken now.
        let multiview = crate::program::drawing_multiview().then_some(crate::stereo::single_pass::MULTIVIEW_MASK);
        let ranges = selected.len();
        let draws = items.len();
        let commands = move |encoder: &mut wgpu::CommandEncoder| {
            for (src, at, dst, offset, len) in &copies {
                encoder.copy_buffer_to_buffer(src, *at, dst, *offset, *len);
            }
            if let Some(scene) = &scene {
                scene.record(encoder);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("native water"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: has_stencil
                        .then_some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: gfx::timing::pass_stamps("native water").render(),
                occlusion_query_set: None,
                multiview_mask: multiview,
            });
            pass.set_viewport(0.0, 0.0, target_size.0 as f32, target_size.1 as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for it in &items {
                pass.set_pipeline(&it.pipeline);
                pass.set_bind_group(0, &it.uniforms, it.offset.as_slice());
                pass.set_bind_group(1, &it.textures, &[]);
                if let Some(march) = &it.march {
                    pass.set_bind_group(shaders::psh::ssr::GROUP, march, &[]);
                }
                pass.set_blend_constant(it.blend);
                pass.draw_indexed(it.first..it.first + it.count, 0, 0..1);
            }
        };
        Ok(gfx::external::ExternalEncoded { ranges, draws, passes: 1, commands: Box::new(commands) })
    }

    /// The fog uniforms for one view ([`FogSet::prepare`]), through the
    /// submission's upload arena (the reservation records into an
    /// isolated encoder, where a queue write would escape cancellation).
    pub fn prepare_fog(
        &mut self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        samples: &crate::fog_gpu::LayerSamples,
    ) {
        if let Some(set) = self.fog.as_ref() {
            set.prepare_layer(uploads, view, fogs, samples, None);
        }
    }

    /// Records one view's planar fog (layer 16) in reservation order,
    /// each selected part with
    /// every pass of its material's layer-16 set, blended into the target
    /// over the depth (loaded and kept). The uniforms are
    /// [`GpuWorld::prepare_fog`]'s. Returns how many parts were drawn.
    pub fn encode_fog(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        viewport: [f32; 4],
        selected: &[(Owner, u32)],
    ) -> usize {
        let Self { fog, program_vertices, indices, .. } = self;
        let Some(set) = fog.as_mut() else { return 0 };
        encode_set(set, "native fog", program_vertices, indices, device, encoder, color, color_format, depth, depth_format, target_size, viewport, selected, &crate::fog_gpu::LayerSamples::new(), &PassStencil::default())
    }

    /// The uniforms of `layer`'s set for one view ([`FogSet::prepare`];
    /// `fogs` the fog unit each material draws with) and the material
    /// constants at the preview time, through the submission's upload arena.
    pub fn prepare_layer(
        &mut self,
        layer: u8,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        samples: &crate::fog_gpu::LayerSamples,
    ) {
        self.prepare_layer_with_accumulation(layer, uploads, view, fogs, samples, None);
    }

    /// Prepare a layer with target 1's guest extent for texel coordinates and
    /// texture-size constants, even when the host scales the attachment.
    pub fn prepare_layer_with_accumulation(
        &mut self,
        layer: u8,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        samples: &crate::fog_gpu::LayerSamples,
        texaccum_guest_size: Option<(u32, u32)>,
    ) {
        if let Some(set) = self.layers.get(&layer) {
            set.prepare_layer(uploads, view, fogs, samples, texaccum_guest_size);
        }
    }

    /// Records one view's draws of `layer`'s selected parts in a pass of
    /// their own over the target and its depth (loaded and kept), as
    /// [`GpuWorld::encode_fog`] does layer 16's: for a host that owns its
    /// passes (the editor). The uniforms are [`GpuWorld::prepare_layer`]'s,
    /// and `samples` the same samples, whose animated frames choose the
    /// images a pass binds. Returns how many parts were drawn.
    pub fn encode_layer(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        selected: &[(Owner, u32)],
        samples: &crate::fog_gpu::LayerSamples,
    ) -> usize {
        self.encode_layer_stencil(layer, device, encoder, color, color_format, depth, depth_format,
            target_size, selected, samples, &PassStencil::default())
    }

    /// Draws a layer under the view's stencil state with the reference
    /// of each selected section (retail structure prologue 0x0004d6b5).
    pub fn encode_layer_stencil(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        selected: &[(Owner, u32)],
        samples: &crate::fog_gpu::LayerSamples,
        stencil: &PassStencil,
    ) -> usize {
        let Self { layers, program_vertices, indices, .. } = self;
        let Some(set) = layers.get_mut(&layer) else { return 0 };
        encode_set(set, "native layer", program_vertices, indices, device, encoder, color, color_format, depth, depth_format, target_size, [0.0, 0.0, target_size.0 as f32, target_size.1 as f32], selected, samples, stencil)
    }

    /// Makes `layer`'s texture groups of the passes `selected` draws that
    /// sample engine textures, from `sampled` (by engine texture id; 16, 18
    /// and 27 bind the set's default texture without one), before
    /// [`GpuWorld::encode_layer`]: [`FogSet::supply`] for a host that owns
    /// its passes. Refused as `supply` refuses; a layer with no set
    /// supplies nothing.
    pub fn supply_layer(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        sampled: &HashMap<u8, wgpu::TextureView>,
        selected: &[(Owner, u32)],
    ) -> Result<(), &'static str> {
        match self.layers.get_mut(&layer) {
            Some(set) => set.supply(device, sampled, selected),
            None => Ok(()),
        }
    }

    /// The parts of `selected` that [`GpuWorld::encode_layer`] skips, by
    /// part with its material and cause ([`FogSet::refused`]); every part
    /// when the layer has no set.
    pub fn layer_refused(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        selected: &[(Owner, u32)],
        samples: &crate::fog_gpu::LayerSamples,
    ) -> Vec<((Owner, u32), Option<u16>, &'static str)> {
        self.layer_refused_stencil(layer, device, color_format, depth_format, selected, samples, &PassStencil::default())
    }

    /// The parts skipped by a draw using [`GpuWorld::encode_layer_stencil`].
    pub fn layer_refused_stencil(
        &mut self,
        layer: u8,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        selected: &[(Owner, u32)],
        samples: &crate::fog_gpu::LayerSamples,
        stencil: &PassStencil,
    ) -> Vec<((Owner, u32), Option<u16>, &'static str)> {
        let Some(set) = self.layers.get_mut(&layer) else {
            return selected.iter().map(|&k| (k, None, "the layer has no set")).collect();
        };
        set.prepare_pipelines_stencil(device, color_format, depth_format, &stencil.state, PipelineUse::Direct);
        set.refused_stencil(color_format, depth_format, selected, samples, &stencil.state)
    }
    /// [`GpuWorld::prepare_fog`] and [`GpuWorld::encode_fog`] as packets for
    /// the D3D pass already open on these attachments, the uniforms as
    /// writes ahead of them ([`FogSet::draws`]).
    pub fn fog_draws(
        &mut self,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        viewport: [f32; 4],
        selected: &[(Owner, u32)],
        view: &ViewInputs,
        fogs: &HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])>,
        samples: &crate::fog_gpu::LayerSamples,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let [x, y, width, height] = viewport_scissor(viewport, target_size).ok_or("empty layer viewport")?;
        let scissor = gfx::ScissorRect { x, y, width, height };
        let Self { fog, packet_pipelines, program_vertices, indices, .. } = self;
        let set = fog.as_mut().ok_or("fog materials unavailable")?;
        set.pipelines(device, color_format, depth_format);
        if packet_pipelines.len() > 4096 {
            packet_pipelines.clear();
        }
        set.draws(packet_pipelines, program_vertices, indices, color_format, depth_format, target_size, scissor, selected, view, fogs, samples)
    }

    /// Draws lights with `set` from now on.
    pub fn set_lights(&mut self, set: LightSet) {
        self.lights = Some(set);
    }

    /// The light passes, when the engine's light textures are uploaded.
    pub fn lights(&self) -> Option<&LightSet> {
        self.lights.as_ref()
    }

    /// One run of lights' draws over the world's parts (each draw's index
    /// ranges from the active gathered cluster items) as packets for the
    /// D3D pass open on `target`, added over its depth, in order, within
    /// `scissor` ([`LightSet::draws`]). Refused without
    /// [`Self::set_lights`].
    pub fn prepare_lights(
        &mut self,
        target: &LightTarget<'_>,
        scissor: [u32; 4],
        view: &ViewInputs,
        draws: &[LightDraw<'_>],
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        self.lights.as_mut().ok_or("light passes unavailable")?.draws(
            target, &self.program_vertices, &self.indices, view, scissor, draws,
        )
    }

    /// The stencil the material programs draw with from the next pass
    /// ([`PassStencil::from_device`]).
    pub fn set_stencil(&mut self, stencil: PassStencil) {
        self.stencil = stencil;
    }

    /// The cull the material programs whose pass does not set `CULLMODE`
    /// draw with from the next pass
    /// ([`crate::program::InheritedCull`]).
    pub fn set_inherited_cull(&mut self, cull: crate::program::InheritedCull) {
        self.inherited_cull = cull;
        if let Some(p) = &mut self.programs {
            p.set_cull(cull);
        }
    }

    /// Draws `programs`' materials with their own programs from now on.
    pub fn set_programs(&mut self, mut programs: ProgramSet) {
        programs.set_cull(self.inherited_cull);
        self.programs = Some(programs);
    }

    /// Whether material programs are set: the world then draws only with
    /// them, never with stage 1's program.
    pub fn has_programs(&self) -> bool {
        self.programs.is_some()
    }

    /// How many materials draw with their own programs.
    pub fn program_count(&self) -> usize {
        self.programs.as_ref().map_or(0, ProgramSet::len)
    }

    /// The frame's view for the programs' uniforms (the device's view
    /// constants, the target's sizes and depth scale).
    pub fn prepare_programs(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs) {
        if let Some(p) = &self.programs {
            p.prepare(uploads, view);
        }
    }

    /// Enqueue the selected programs for the live target. A false result leaves
    /// every selected draw to the guest until a later admission check succeeds.
    pub fn prewarm_world(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, selection: &WorldSelection,
    ) -> bool {
        self.selection_ready(device, color, depth, selection, PipelineUse::Preflight)
    }

    /// Enqueue this BSP's fog, water, or translated scene-layer materials for the bound formats.
    pub fn prewarm_fog(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> bool {
        self.fog.as_mut().is_some_and(|set| set.prepare_pipelines(device, color, depth, PipelineUse::Preflight))
    }

    pub fn prewarm_water(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> bool {
        self.water.as_mut().is_some_and(|set| set.prepare_pipelines(device, color, depth, PipelineUse::Preflight))
    }

    pub fn prewarm_layer(
        &mut self, layer: u8, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        stencil: &gfx::state::StencilState,
    ) -> bool {
        let stencil = crate::fog_gpu::layer_stencil(stencil, depth);
        self.layers.get_mut(&layer).is_some_and(|set| set.prepare_pipelines_stencil(device, color, depth, &stencil, PipelineUse::Preflight))
    }

    /// Resolve all geometry and program bindings the guest's selected parts need
    /// on this attachment pair, including the per-placement uniform offset.
    pub fn prepare_parts(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        parts: &[(Owner, u32)], camera: &RenderCamera,
    ) -> bool {
        self.select_parts(parts, camera).is_some_and(|selection| self.prepare_selection(device, color, depth, &selection))
    }

    /// Resolve this guest list against the current BSP and camera, once for all target copies.
    pub fn select_parts(&self, parts: &[(Owner, u32)], camera: &RenderCamera) -> Option<WorldSelection> {
        let frustum = Self::cull_frustum(camera, self.has_programs());
        let selection = self.select_unculled(parts)?;
        selection.spans.iter().flat_map(|&(_, first, end)| first..end)
            .all(|slot| frustum.may_see(&self.world.draws[slot].bounds))
            .then_some(selection)
    }

    /// The guest's list as it is, every part kept whatever the camera sees:
    /// for a game view the GPU culls ([`GpuWorld::culled_selection_draws`]).
    /// `None` for a part the world does not hold or one with no triangles.
    pub fn select_unculled(&self, parts: &[(Owner, u32)]) -> Option<WorldSelection> {
        self.select_unculled_at(parts, &HashMap::new())
    }

    /// [`Self::select_unculled`] with each part of `levels` drawn at its
    /// shader level, through its batch's level batch: that level's layer-3
    /// program, as the guest's item for it selects
    /// (`frame_scene::FrameScene::structure_levels`). `None` too for a
    /// part at a level its material has no level batch for
    /// ([`Self::has_level`]).
    pub fn select_unculled_at(&self, parts: &[(Owner, u32)], levels: &HashMap<(Owner, u32), u8>) -> Option<WorldSelection> {
        let mut selection = WorldSelection::default();
        for part in parts {
            let &slot = self.part_slots.get(part)?;
            let draw = &self.world.draws[slot];
            if draw.index_count == 0 {
                return None;
            }
            let family = self.programs.as_ref().and_then(|p| p.families().find(|f| f.has(draw.material)));
            if !selection.live_probe {
                selection.live_probe = family.is_some_and(|f| f.live_probe(draw.material));
            }
            let family = family.is_some();
            match levels.get(part).copied().unwrap_or(0) {
                0 => selection.push(slot, draw, family),
                level => {
                    let &batch = self.level_batches.get(&(draw.batch as usize, level))?;
                    selection.push_in(slot, draw, batch, self.world.batches[batch].material, family);
                }
            }
        }
        Some(selection)
    }

    /// The material part `part` draws with at level 0; `None` for a part
    /// the world does not hold.
    pub fn part_material(&self, part: (Owner, u32)) -> Option<u16> {
        self.part_slots.get(&part).map(|&slot| self.world.draws[slot].material)
    }

    /// Whether material `material`'s parts can draw at shader level
    /// `level`: level 0, or a level batch of it was added
    /// ([`World::add_level_batches`]).
    pub fn has_level(&self, material: u16, level: u8) -> bool {
        level == 0 || crate::world::level_material(material, level)
            .is_some_and(|m| self.level_batches.values().any(|&b| self.world.batches[b].material == m))
    }

    /// Fades the selection's placements: `fades` maps a placement to the
    /// pattern of the engine's stipple table its fade selects
    /// (`engine::render_loop::opaque_material::stipple_table`), `table` the
    /// table's 17 patterns of 32 rows. A placement with no rigid program is
    /// not in the selection to fade; one the selection does not hold is
    /// ignored. A placement left out draws solid, as before.
    pub fn set_fades(
        &self, selection: &mut WorldSelection, fades: &HashMap<u32, u8>,
        table: &[[u32; 32]; crate::program::STIPPLE_LEVELS],
    ) {
        selection.fades.clear();
        for usage in selection.materials.values_mut() {
            usage.stippled = false;
        }
        for &(material, instance) in &selection.vertices {
            let Some(&level) = instance.and_then(|n| fades.get(&n)) else { continue };
            assert!(
                usize::from(level) < crate::program::STIPPLE_LEVELS,
                "native world: stipple pattern {level} is past the table"
            );
            selection.fades.insert(instance.expect("matched above"), level);
            if let Some(usage) = selection.materials.get_mut(&material) {
                usage.stippled = true;
            }
        }
        selection.stipple = (!selection.fades.is_empty()).then(|| Box::new(*table));
    }

    /// The display-only parts this world can draw whole: every part of an
    /// owner (a cluster or a placement) must be loaded and read no texture
    /// accumulation target, or none of its parts is kept. A display-only
    /// stage has no layer 1 of its own, so the accumulation target holds
    /// nothing for those pixels, and a section drawn without some of its
    /// parts is drawn half.
    pub fn display_complete_parts(&self, parts: &[(Owner, u32)]) -> Vec<(Owner, u32)> {
        complete_owners(parts, |part| {
            let &slot = self.part_slots.get(part)?;
            let material = self.world.draws[slot].material;
            Some(!self.programs.as_ref().is_some_and(|p| p.program(material).is_some_and(|p| p.needs_texaccum())))
        })
    }

    /// Bind the live target descriptor only for selections whose sampled stages or
    /// vertex constants use it. A missing descriptor prevents their reservation.
    pub fn select_texaccum(&self, selection: &mut WorldSelection, target: Option<crate::world_layers::Texaccum>) -> bool {
        self.select_accumulation_size(selection, target.map(|target| target.size))
    }

    /// Whether any of this world's draws reads the texture accumulation
    /// target: a reflection (a mirror, a probe face) chooses its own parts
    /// from all of them, so the world stage asks for the target for it
    /// before its first replay.
    pub fn any_texaccum(&self) -> bool {
        self.programs.as_ref().is_some_and(|p| {
            self.world.draws.iter().any(|d| p.program(d.material).is_some_and(|p| p.needs_texaccum()))
        })
    }

    /// Screen-space material inputs use the target's logical extent at every render scale.
    pub fn select_accumulation_size(&self, selection: &mut WorldSelection, size: Option<(u32, u32)>) -> bool {
        let needed = self.programs.as_ref().is_some_and(|p| selection.materials.keys()
            .any(|&m| p.program(m).is_some_and(|p| p.needs_texaccum())));
        selection.texaccum = size.filter(|_| needed);
        !needed || selection.texaccum.is_some()
    }

    /// Check bindings on this attachment pair before the guest parts can be suppressed.
    pub fn prepare_selection(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, selection: &WorldSelection,
    ) -> bool {
        self.selection_ready(device, color, depth, selection, PipelineUse::Direct)
    }

    fn selection_ready(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        selection: &WorldSelection, usage: PipelineUse,
    ) -> bool {
        self.selection_refusal(device, color, depth, selection, usage).is_none()
    }

    /// What [`Self::prepare_selection`] refused, for its caller's panic:
    /// `None` when the selection's bindings are all there.
    pub fn prepare_refusal(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, selection: &WorldSelection,
    ) -> Option<String> {
        self.selection_refusal(device, color, depth, selection, PipelineUse::Direct)
    }

    /// The selection's materials that cannot draw on this attachment pair
    /// and stencil, each with why (a program that did not upload, a
    /// pipeline the device refused), in material order: what
    /// [`Self::without_materials`] leaves out so the rest of the world
    /// draws. Empty for a world with no material programs.
    pub fn unready_materials(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, selection: &WorldSelection,
    ) -> Vec<(u16, String)> {
        let Some(p) = &mut self.programs else { return Vec::new() };
        p.refilter(device);
        p.selected_pipelines(device, color, depth, &self.stencil.state, &selection.materials, PipelineUse::Direct)
    }

    /// `parts` without those drawn with one of `materials` (at level 0,
    /// [`Self::part_material`]), in order.
    pub fn without_materials(&self, parts: &[(Owner, u32)], materials: &[(u16, String)]) -> Vec<(Owner, u32)> {
        parts
            .iter()
            .copied()
            .filter(|&part| self.part_material(part).is_none_or(|m| !materials.iter().any(|(r, _)| *r == m)))
            .collect()
    }

    fn selection_refusal(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        selection: &WorldSelection, usage: PipelineUse,
    ) -> Option<String> {
        if self.draws_debug_view() {
            // Compiled beside the programs; until it is, the view draws them.
            self.prepare_fixed(device, color, depth);
        }
        let Some(p) = &mut self.programs else {
            return (!self.fixed.prepare(device, color, depth, None, None, &wgpu::StencilState::default(), usage))
                .then(|| "the fixed stage's pipelines".to_owned());
        };
        // A change of the Texture Filtering row binds the groups again.
        p.refilter(device);
        let state = &self.stencil.state;
        let refused = p.selected_pipelines(device, color, depth, state, &selection.materials, usage);
        if let Some((material, why)) = refused.first() {
            let more = match refused.len() - 1 {
                0 => String::new(),
                n => format!(" (and {n} more)"),
            };
            return Some(format!("material {material}'s pipeline: {why}{more}"));
        }
        if !p.family_pipelines(device, color, depth, state) {
            return Some("the halo 1 and halo 3 pipelines".to_owned());
        }
        if !selection.spans.iter().all(|&(batch, _, _)| p.has_family_batch(batch) || p.lit_batch_binding(batch, crate::lighting::Lighting::Retail).is_some()) {
            return Some("a lightmap batch's binding".to_owned());
        }
        if selection.texaccum.is_none() && selection.materials.keys().any(|&m| p.program(m).is_some_and(|p| p.needs_texaccum())) {
            return Some("the texaccum target".to_owned());
        }
        let vertices = selection.vertices.iter().all(|&(material, instance)| match instance {
            Some(n) => p.rigid(material, n, color, depth, state).is_some(),
            None => p.cluster(material, color, depth, state).is_some(),
        });
        (!vertices).then(|| "a part's vertex binding".to_owned())
    }

    /// Samples the selection's animated layer-3 materials at `time` (the
    /// render clock, [`crate::layer_pass::render_time`]) into it: its
    /// writes then upload their registers at that clock
    /// ([`crate::program::MaterialProgram::animation`]). An error is how
    /// many refused (the clock did not read); the view is then the D3D
    /// path's.
    pub fn animate_selection(&self, selection: &mut WorldSelection, time: Option<f64>) -> Result<(), usize> {
        self.programs.as_ref().map_or(Ok(()), |p| p.animate(selection, time))
    }

    /// Both arms have bindings for all sampled layer-3 pages.
    pub fn has_relight(&self) -> bool {
        self.programs.as_ref().is_some_and(ProgramSet::has_relight)
    }

    /// Selected draws sampling a reconstructed page whose two arms differ.
    pub fn relit_lightmap_ranges(&self, selection: &WorldSelection) -> usize {
        let Some(programs) = self.programs.as_ref() else { return 0 };
        selection.spans.iter().filter(|(batch, _, _)| programs.changed_lightmap_batch(*batch))
            .map(|(_, first, last)| last - first).sum()
    }

    /// A live change to the geometry, lightmap or materials invalidates an offline bake.
    pub fn discard_relight(&mut self) -> bool {
        self.programs.as_mut().is_some_and(ProgramSet::discard_relight)
    }

    /// Stage one target copy of a selection admitted by `prepare_selection` on this world.
    pub fn write_selection(
        &self, uploads: &mut gfx::ring::EncoderUploads<'_>, selection: &WorldSelection, view: Option<&ViewInputs>,
        camera: &RenderCamera, depth: DepthRule,
    ) -> bool {
        if let Some(p) = &self.programs {
            let Some(view) = view else { return false };
            p.write_selected(uploads, view, selection);
        } else {
            self.write_frame(uploads, camera, depth);
        }
        true
    }

    fn prepare_pipelines(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        if let Some(p) = &mut self.programs {
            p.refilter(device);
            p.pipelines(device, color, depth, &self.stencil.state, self.inherited_cull);
        } else {
            self.prepare_fixed(device, color, depth);
        }
        if debug_mode::current().replaces_programs() {
            self.prepare_fixed(device, color, depth);
        }
    }

    /// The fixed pass's pipeline for the view's debug mode.
    fn prepare_fixed(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        let stencil = wgpu::StencilState::default();
        if debug_mode::current() == DebugMode::Overdraw {
            let state = overdraw_state();
            self.fixed_overdraw.prepare(device, color, depth, Some(&state), None, &stencil, PipelineUse::Direct);
        } else {
            self.fixed.prepare(device, color, depth, None, None, &stencil, PipelineUse::Direct);
        }
    }

    /// The same visibility test for guest admission and indirect arguments.
    /// Material programs supply the depth range. The fixed stage uses the camera's range.
    pub fn cull_frustum(camera: &RenderCamera, programs: bool) -> Frustum {
        Self::draw_frustum(&crate::immersive::cull_camera_for(*camera).view_projection(), programs)
    }

    /// [`GpuWorld::cull_frustum`] of a view projection already made.
    pub fn draw_frustum(vp: &crate::camera::Mat4, programs: bool) -> Frustum {
        if programs { Frustum::sides(vp) } else { Frustum::from_view_projection(vp) }
    }

    /// The frame's view for the whole-world pass ([`GpuWorld::encode`],
    /// next in the same encoder, with the same `viewport`): writes the
    /// uniform and the view the GPU culls against, and records the early
    /// cull ([`crate::cull_gpu`]). The fixed stage's views take the depth
    /// pyramid; a world with material programs culls by the frustum alone
    /// (counted, [`GpuWorld::occlusion_skips`]).
    pub fn prepare(
        &mut self, uploads: &mut gfx::ring::EncoderUploads<'_>, camera: &RenderCamera, viewport: PassViewport,
        depth: DepthRule,
    ) {
        let vp = camera.view_projection();
        let frustum = Self::cull_frustum(camera, self.has_programs());
        self.write_frame(uploads, camera, depth);
        let occlusion = !self.has_programs();
        self.cull.early(uploads, &vp, &frustum, depth, camera.far, viewport, occlusion);
    }

    /// The last view's cull counts, read back from the GPU (blocking; for
    /// tests and tools).
    pub fn read_cull_stats(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> CullStats {
        self.cull.read_stats(device, queue)
    }

    /// Whether each draw ([`World::draws`]) was drawn in the last view,
    /// read back from the GPU (blocking; for tests and tools).
    pub fn read_drawn(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<bool> {
        self.cull.read_drawn(device, queue)
    }

    /// Views whose late cull ran without the depth pyramid, by why.
    pub fn occlusion_skips(&self) -> OcclusionSkips {
        self.cull.skips()
    }

    fn write_frame(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, camera: &RenderCamera, depth: DepthRule) {
        let u = FrameUniform {
            view_proj: camera.view_projection(),
            depth: [depth.full_scale, 1.0 / camera.far, f32::from(u8::from(depth.floor)), debug_mode::current().code()],
            clock: [shimmer_clock(), 0.0, 0.0, 0.0],
            clip: [0.0; 4],
        };
        uploads.write(&self.frame, 0, bytemuck::bytes_of(&u));
    }

    /// Records the pass: loads and keeps the target and depth, draws every
    /// batch with its slot range. `target_size` is the colour target's in
    /// texels: a batch drawn with its own program covers it all (the
    /// game's viewport is in its vertex program's constants).
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView,
        depth_format: wgpu::TextureFormat,
        viewport: PassViewport,
        target_size: (u32, u32),
    ) {
        // A level batch draws only the parts a game view puts at its level.
        let spans: Vec<_> = self.world.batches.iter().enumerate().filter(|&(i, _)| !self.world.is_level_batch(i)).map(|(i, b)| {
            let first = b.first_draw as usize;
            (i, first, first + b.draw_count as usize)
        }).collect();
        self.prepare_pipelines(device, color_format, depth_format);
        self.record_spans(encoder, color, color_format, depth, depth_format, viewport, target_size, &spans, Slots::Early, crate::lighting::Lighting::Retail);
        if self.cull.late(device, encoder, depth, viewport) {
            self.record_spans(encoder, color, color_format, depth, depth_format, viewport, target_size, &spans, Slots::Late, crate::lighting::Lighting::Retail);
        }
    }

    /// All selected draws passed the owner and frustum checks before admission.
    /// Their index ranges are immutable and can be issued directly.
    pub fn encode_selection(
        &mut self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView, color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView, depth_format: wgpu::TextureFormat, viewport: PassViewport, target_size: (u32, u32),
        selection: &WorldSelection,
    ) -> usize {
        self.encode_selection_lit(encoder, color, color_format, depth, depth_format, viewport, target_size,
            selection, crate::lighting::Lighting::Retail)
    }

    pub fn encode_selection_lit(
        &mut self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView, color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView, depth_format: wgpu::TextureFormat, viewport: PassViewport, target_size: (u32, u32),
        selection: &WorldSelection, lighting: crate::lighting::Lighting,
    ) -> usize {
        self.record_spans(encoder, color, color_format, depth, depth_format, viewport, target_size, &selection.spans, Slots::Selected, lighting)
    }

    /// [`GpuWorld::write_selection`] and [`GpuWorld::encode_selection`] as
    /// packets for the D3D pass already open on these attachments: the
    /// view's rows written ahead of them, the same pipelines, groups,
    /// stencil references and index ranges, adjacent triangle lists under
    /// one binding joined as there. Material programs only (the fixed stage
    /// reads its frame and indirect buffers in draw order). Refused, rather
    /// than leaving batches out, when a program cannot be bound.
    pub fn selection_draws(
        &mut self, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        self.selection_draws_lit(color_format, depth_format, target_size, selection, view, crate::lighting::Lighting::Retail)
    }

    pub fn selection_draws_lit(
        &mut self, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs, lighting: crate::lighting::Lighting,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        self.selection_draws_bound(color_format, depth_format, target_size, selection, view, lighting, None)
    }

    pub fn selection_draws_bound(
        &mut self, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs, lighting: crate::lighting::Lighting,
        accumulation: Option<(&wgpu::Device, &wgpu::TextureView)>,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        self.selection_packets(color_format, depth_format, target_size, selection, view, lighting, accumulation, None)
            .map(|(draws, ..)| draws)
    }

    /// A game view's selected parts culled on the GPU (docs/graphics/
    /// native-world.md, "Cull"): the packets draw the selection's slots of
    /// the guest cull's indirect buffers, one `multi_draw_indexed_indirect`
    /// per run of consecutive slots under one binding, in the selection's
    /// order. [`GuestDispatch::record`] writes the early slots from the
    /// frustum of `camera` (`Frustum::sides`) and the selection as the
    /// start set. With `occlusion` (the depth target the draws test, which
    /// the pyramid must read, and the copy's lens and rectangle) the early
    /// set is what the last view kept, and [`GuestDispatch::record_late`]
    /// tests the rest against the pyramid of the early run's depth (the
    /// programs' [`DepthModel`], the lens's [`ScreenMap`]) for the late
    /// packets. A binding whose order matters
    /// ([`keeps_order`]) has no late packets: the frustum alone culls it,
    /// in the early run. The caller records `record`, the early packets,
    /// `record_late`, then the late packets, in one encoder.
    #[allow(clippy::too_many_arguments)]
    pub fn culled_selection_draws(
        &mut self, uploads: &gfx::ring::SubmissionUploads, device: &wgpu::Device, queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs, camera: &RenderCamera, lighting: crate::lighting::Lighting,
        accumulation: Option<(&wgpu::Device, &wgpu::TextureView)>,
        occlusion: Option<(&wgpu::Texture, &RenderCamera, PassViewport, u64)>,
    ) -> Result<CulledSelection, &'static str> {
        let slots = (self.guest_cull.early.clone(), self.guest_cull.late.clone());
        let (draws, late, start) = self.selection_packets(color_format, depth_format, target_size, selection, view,
            lighting, accumulation, Some(slots))?;
        let vp = camera.view_projection();
        // The copy's lens into its rectangle; a scaled copy's sample shift
        // within one guest pixel of the margin.
        let scale = target_size.0 as f32 / view.guest_size.0.max(1) as f32;
        let occlusion = occlusion.map(|(t, lens, viewport, token)| {
            let map = ScreenMap::viewport(&lens.view_projection(), viewport).with_margin(2.0 + scale);
            (DepthModel::program(view), map, t, token)
        });
        let dispatch = self.guest_cull.guest_dispatch(device, queue, uploads, &vp, &Self::cull_frustum(camera, true), &start, occlusion);
        let late = if dispatch.has_late() { late } else { Vec::new() };
        Ok(CulledSelection { draws, late, dispatch })
    }

    /// Views of a game whose guest cull ran without the pyramid, by why.
    pub fn guest_occlusion_skips(&self) -> OcclusionSkips {
        self.guest_cull.skips()
    }

    /// A view's decorators culled on the GPU (docs/graphics/
    /// native-decorators.md, "Cull"): each instance by its placement
    /// group's sphere against `Frustum::sides` of `camera` and, for a
    /// batch whose pipeline draws nothing where hidden (`occludable`,
    /// [`depth_hides`]), against the pyramid this view's layer 3 built on
    /// the target (`occlusion`: the depth target, the copy's lens and
    /// rectangle and the view's token, as [`GpuWorld::culled_layer_draws`]
    /// reads it). The caller records the dispatch, then draws each batch
    /// from its slot over the compacted instances.
    #[allow(clippy::too_many_arguments)]
    pub fn culled_decorators(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, uploads: &gfx::ring::SubmissionUploads,
        plan: &crate::decorators::Plan, occludable: &[bool], camera: &RenderCamera, view: &ViewInputs,
        target_size: (u32, u32), occlusion: Option<(&wgpu::Texture, &RenderCamera, PassViewport, u64)>,
    ) -> crate::cull_gpu::DecoratorDispatch {
        let scale = target_size.0 as f32 / view.guest_size.0.max(1) as f32;
        let occlusion = occlusion.and_then(|(depth, lens, viewport, token)| {
            let map = ScreenMap::viewport(&lens.view_projection(), viewport).with_margin(2.0 + scale);
            let model = DepthModel::program(view);
            let served = self.guest_cull.served_pyramid(depth, token, &map, &model)?;
            Some((model, map, served))
        });
        let vp = camera.view_projection();
        let cull = self.decorator_cull.get_or_insert_with(|| crate::cull_gpu::DecoratorCull::new(device));
        cull.dispatch(device, queue, uploads, plan, occludable, &vp, &Self::cull_frustum(camera, true), occlusion)
    }

    /// What the decorators' cull could not test, counted.
    pub fn decorator_skips(&self) -> crate::cull_gpu::DecoratorSkips {
        self.decorator_cull.as_ref().map(|c| c.skips).unwrap_or_default()
    }

    /// Later layers' views culled without a game view's pyramid
    /// (`layer_view`).
    pub fn layer_occlusion_skips(&self) -> OcclusionSkips {
        self.layer_cull.skips()
    }

    /// The last later layer's cull counts, read back (blocking): for tests
    /// and tools.
    pub fn read_layer_cull_stats(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> CullStats {
        self.layer_cull.read_stats(device, queue)
    }

    /// Whether each draw was drawn by the last later layer's cull.
    pub fn read_layer_drawn(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<bool> {
        self.layer_cull.read_drawn(device, queue)
    }

    /// The last game view's guest cull counts (`visible` is what its
    /// frustum kept of the selection), read back (blocking): for tests and
    /// tools.
    pub fn read_guest_cull_stats(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> CullStats {
        self.guest_cull.read_stats(device, queue)
    }

    /// Whether each draw was drawn by the last game view's guest cull.
    pub fn read_guest_drawn(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<bool> {
        self.guest_cull.read_drawn(device, queue)
    }

    #[allow(clippy::too_many_arguments)]
    fn selection_packets(
        &mut self, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs, lighting: crate::lighting::Lighting,
        accumulation: Option<(&wgpu::Device, &wgpu::TextureView)>, culled: Option<(wgpu::Buffer, wgpu::Buffer)>,
    ) -> Result<(gfx::external::ExternalDraws, Vec<gfx::RecordedDraw>, Vec<u32>), &'static str> {
        use crate::program::BatchTextures;
        use gfx::{BoundGroup, RecordedDraw, ScissorRect};
        if let Some(frame) = self.debug_frame.take()
            && let Some(debug) = self.debug_packets(color_format, depth_format, target_size, selection, view, &culled, &frame)
        {
            return debug;
        }
        let Self { programs, packet_pipelines, world, stencil, program_vertices, indices, .. } = self;
        let p = programs.as_ref().ok_or("world programs unavailable")?;
        let has_stencil = depth_format.has_stencil_aspect();
        let scissor = ScissorRect::full(target_size.0, target_size.1);
        // Retired programs' pipelines (a map change) leave with the world;
        // bound what a long session of program swaps could hold.
        if packet_pipelines.len() > 4096 {
            packet_pipelines.clear();
        }
        struct Bound {
            key: gfx::pipeline::PipelineKey,
            pipeline: std::sync::Arc<gfx::compile::PendingPipeline>,
            groups: Vec<BoundGroup>,
            state: gfx::state::RenderState,
            ordered: bool,
        }
        let mut packets = Vec::new();
        let mut late = Vec::new();
        let mut start = vec![0u32; if culled.is_some() { world.draws.len() } else { 0 }];
        let mut ranges = 0;
        let mut bound: Option<((u16, wgpu::BindGroup, Option<u32>, u32, Option<u8>), Bound)> = None;
        #[expect(clippy::mutable_key_type, reason = "wgpu resource handles hash and compare immutable identity; backend locks do not change this complete binding key.")]
        let mut live_groups = HashMap::new();
        let mut pending: Option<std::ops::Range<u32>> = None;
        // `range`: indices, or with `culled` the slots of a run.
        let emit = |packets: &mut Vec<RecordedDraw>, late: &mut Vec<RecordedDraw>, b: &Bound, range: std::ops::Range<u32>| {
            let count = range.end - range.start;
            let indexed = |at: u64, len: u64, n: u32| RecordedDraw::prepared_indexed(
                &b.key,
                b.pipeline.clone(),
                vec![(program_vertices.clone(), 0, program_vertices.size())],
                (indices.clone(), at, len),
                n,
                b.groups.clone(),
                &b.state,
                target_size,
                scissor,
            );
            match &culled {
                None => packets.push(indexed(u64::from(range.start) * 4, u64::from(count) * 4, count)),
                Some((early, late_slots)) => {
                    let at = u64::from(range.start) * SLOT_SIZE;
                    packets.push(indexed(0, indices.size(), 0).with_indirect(early.clone(), at, count));
                    if !b.ordered {
                        late.push(indexed(0, indices.size(), 0).with_indirect(late_slots.clone(), at, count));
                    }
                }
            }
        };
        for &(i, first, last) in &selection.spans {
            let batch = &world.batches[i];
            if p.has_family_batch(i) {
                // A Halo 1 or Halo 3 batch: the look's pipeline, the view
                // block and its own group, as `record_spans` draws it. Its
                // clusters' parts draw; placements of it stay on the guest.
                let Some((pipeline, frame, group)) = p.family_batch(i, batch.material, color_format, depth_format, &stencil.state) else {
                    logging::gap!((), "native world: a halo 1 or halo 3 batch has no pipeline for this pass; its parts are not drawn");
                    continue;
                };
                let key = p.family_described(i, batch.material, color_format, depth_format, &stencil.state)
                    .ok_or("world family batch undescribed")?;
                let pipeline = packet_pipelines.entry(pipeline.clone())
                    .or_insert_with(|| gfx::compile::Pending::ready(Some(pipeline.clone())))
                    .clone();
                let ordered = keeps_order(&key);
                let draws = &world.draws[first..last];
                let mut k = 0;
                while k < draws.len() {
                    let reference = stencil.reference_of(draws[k].owner);
                    let end = k + draws[k..].iter().take_while(|d| matches!(d.owner, Owner::Cluster(_))
                        && stencil.reference_of(d.owner) == reference).count();
                    if end == k {
                        k += 1;
                        continue;
                    }
                    let binding = (batch.material, group.clone(), None, reference, None);
                    if bound.as_ref().is_none_or(|(at, _)| *at != binding) {
                        if let (Some(range), Some((_, b))) = (pending.take(), &bound) {
                            emit(&mut packets, &mut late, b, range);
                        }
                        let mut state = gfx::state::RenderState::default();
                        state.stencil.reference = if has_stencil { reference as u8 } else { 0 };
                        bound = Some((binding, Bound {
                            ordered,
                            key: key.clone(),
                            pipeline: pipeline.clone(),
                            groups: vec![BoundGroup::new(0, frame.clone()), BoundGroup::new(1, group.clone())],
                            state,
                        }));
                    }
                    for (j, d) in draws[k..end].iter().enumerate() {
                        let joined = if culled.is_some() {
                            let slot = (first + k + j) as u32;
                            let value = if ordered { crate::cull_gpu::ORDERED } else { crate::cull_gpu::OCCLUDABLE };
                            start[slot as usize] = start[slot as usize].max(value);
                            append_slot(&mut pending, slot..slot + 1)
                        } else {
                            append_triangles(&mut pending, d.first_index..d.first_index + d.index_count)
                        };
                        if let Some(previous) = joined {
                            emit(&mut packets, &mut late, &bound.as_ref().expect("bound before its draws").1, previous);
                        }
                    }
                    ranges += end - k;
                    k = end;
                }
                continue;
            }
            let (binding, source) = p.lit_batch_pick(i, lighting).ok_or("world batch textures unavailable")?;
            if batch.lightmap.is_some() {
                crate::bundle_world::DRAWN.count(source, last - first);
            }
            let textures: &wgpu::BindGroup = match binding {
                BatchTextures::Resident(group) => group,
                BatchTextures::Accumulation { page, direct, layers } => {
                    let (device, target) = accumulation.ok_or("world accumulation target unavailable")?;
                    // Keyed by the whole binding, not the material and
                    // page: Dynamic's groups differ by the batch's cluster
                    // (its draw block), so two clusters' batches of one
                    // material and page must not share the first's light.
                    match live_groups.entry(accumulation_key(batch.material, binding)) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                            p.accumulation_group(device, batch.material, page.as_ref(), direct.as_ref(), layers.as_ref(), target)
                                .ok_or("world accumulation binding unavailable")?),
                    }
                }
            };
            // A frame's images: under Dynamic's sky groups the sky's group
            // of the choice, so the frame keeps the live light.
            let textures = match selection.frames.get(&batch.material) {
                Some(&choice) => match source {
                    crate::bundle_world::LightmapSource::Sky => p.sky_frame_group(i, batch.material, batch.lightmap, choice),
                    _ => p.frame_group(batch.material, batch.lightmap, choice),
                }
                .ok_or("world frame group unavailable")?,
                None => textures,
            };
            let draws = &world.draws[first..last];
            let mut k = 0;
            while k < draws.len() {
                let owner = draws[k].owner;
                let reference = stencil.reference_of(owner);
                let same = |d: &WorldDraw| match owner {
                    Owner::Cluster(_) => matches!(d.owner, Owner::Cluster(_)) && stencil.reference_of(d.owner) == reference,
                    Owner::Instance(_) => d.owner == owner,
                };
                let end = k + draws[k..].iter().take_while(|d| same(d)).count();
                let instance = match owner {
                    Owner::Cluster(_) => None,
                    Owner::Instance(n) => Some(n),
                };
                // A faded placement draws with its program's stipple variant.
                let level = instance.and_then(|n| selection.fade_level(n));
                let binding = (batch.material, textures.clone(), instance, reference, level);
                if bound.as_ref().is_none_or(|(at, _)| *at != binding) {
                    if let (Some(range), Some((_, b))) = (pending.take(), &bound) {
                        emit(&mut packets, &mut late, b, range);
                    }
                    let (pipeline, uniforms, offsets) = match instance {
                        None => {
                            let (pipeline, uniforms) = p.cluster(batch.material, color_format, depth_format, &stencil.state)
                                .ok_or("world program unbound")?;
                            (pipeline, uniforms, Vec::new())
                        }
                        Some(n) => match level {
                            None => {
                                let (pipeline, slots, offset) = p.rigid(batch.material, n, color_format, depth_format, &stencil.state)
                                    .ok_or("world rigid program unbound")?;
                                (pipeline, slots, vec![offset])
                            }
                            Some(level) => {
                                let (pipeline, slots, offsets) = p.rigid_stipple(batch.material, n, level, color_format, depth_format, &stencil.state)
                                    .ok_or("world rigid stipple program unbound")?;
                                (pipeline, slots, offsets.to_vec())
                            }
                        },
                    };
                    let key = p.described(batch.material, instance.is_some(), color_format, depth_format, &stencil.state)
                        .ok_or("world program unbound")?;
                    let pipeline = packet_pipelines.entry(pipeline.clone())
                        .or_insert_with(|| gfx::compile::Pending::ready(Some(pipeline.clone())))
                        .clone();
                    let mut state = gfx::state::RenderState::default();
                    // Set only with a stencil aspect, as the pass sets it.
                    state.stencil.reference = if has_stencil { reference as u8 } else { 0 };
                    let ordered = keeps_order(&key) || p.offsets_depth(batch.material);
                    bound = Some((binding, Bound {
                        ordered,
                        key,
                        pipeline,
                        groups: vec![
                            BoundGroup { index: 0, group: uniforms.clone(), offsets },
                            BoundGroup::new(1, textures.clone()),
                        ],
                        state,
                    }));
                }
                for (j, d) in draws[k..end].iter().enumerate() {
                    let joined = if culled.is_some() {
                        let slot = (first + k + j) as u32;
                        let ordered = bound.as_ref().is_some_and(|(_, b)| b.ordered);
                        let value = if ordered { crate::cull_gpu::ORDERED } else { crate::cull_gpu::OCCLUDABLE };
                        start[slot as usize] = start[slot as usize].max(value);
                        append_slot(&mut pending, slot..slot + 1)
                    } else {
                        append_triangles(&mut pending, d.first_index..d.first_index + d.index_count)
                    };
                    if let Some(previous) = joined {
                        emit(&mut packets, &mut late, &bound.as_ref().expect("bound before its draws").1, previous);
                    }
                }
                ranges += end - k;
                k = end;
            }
        }
        if let (Some(range), Some((_, b))) = (pending, &bound) {
            emit(&mut packets, &mut late, b, range);
        }
        if packets.is_empty() {
            return Err("world selection draws nothing");
        }
        // Conservative: the programs' alpha tests and kill sources discard.
        let writes = p.selected_writes(view, selection);
        Ok((gfx::external::ExternalDraws { ranges, packets, discards: true, writes }, late, start))
    }

    /// [`Self::selection_packets`] for a debug view: every selected batch
    /// with the fixed pass (its pipeline, the world's own vertices, the frame
    /// block [`Self::write_debug_frame`] aimed and the batch's base map and
    /// lightmap page), as [`Self::record_spans`] draws it. Every run is
    /// culled by the frustum alone (no late packets). `None` while the fixed
    /// pipeline is compiling: the programs draw this frame.
    #[allow(clippy::type_complexity)]
    fn debug_packets(
        &mut self, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, target_size: (u32, u32),
        selection: &WorldSelection, view: &ViewInputs, culled: &Option<(wgpu::Buffer, wgpu::Buffer)>,
        frame: &FrameUniform,
    ) -> Option<Result<(gfx::external::ExternalDraws, Vec<gfx::RecordedDraw>, Vec<u32>), &'static str>> {
        use gfx::{BoundGroup, RecordedDraw, ScissorRect};
        let overdraw = debug_mode::current() == DebugMode::Overdraw;
        let state = overdraw.then(overdraw_state);
        let stencil = wgpu::StencilState::default();
        let fixed = if overdraw { &self.fixed_overdraw } else { &self.fixed };
        let pipeline = fixed.get(color_format, depth_format, &stencil, None, state.as_ref())?.clone();
        let key = fixed.described(color_format, depth_format, state.as_ref(), None, &stencil);
        let pipeline = self.packet_pipelines.entry(pipeline.clone())
            .or_insert_with(|| gfx::compile::Pending::ready(Some(pipeline)))
            .clone();
        let scissor = ScissorRect::full(target_size.0, target_size.1);
        let render_state = gfx::state::RenderState::default();
        let vertices = &self.vertices;
        let indices = &self.indices;
        let mut packets = Vec::new();
        let mut start = vec![0u32; if culled.is_some() { self.world.draws.len() } else { 0 }];
        let mut ranges = 0;
        for &(i, first, last) in &selection.spans {
            let Some(group) = self.batch_groups.get(i) else { continue };
            let groups = vec![BoundGroup::new(0, self.frame_group.clone()), BoundGroup::new(1, group.clone())];
            let emit = |packets: &mut Vec<RecordedDraw>, range: std::ops::Range<u32>| {
                let count = range.end - range.start;
                let indexed = |at: u64, len: u64, n: u32| RecordedDraw::prepared_indexed(
                    &key, pipeline.clone(), vec![(vertices.clone(), 0, vertices.size())], (indices.clone(), at, len),
                    n, groups.clone(), &render_state, target_size, scissor,
                );
                match culled {
                    None => packets.push(indexed(u64::from(range.start) * 4, u64::from(count) * 4, count)),
                    Some((early, _)) => {
                        packets.push(indexed(0, indices.size(), 0).with_indirect(early.clone(), u64::from(range.start) * SLOT_SIZE, count));
                    }
                }
            };
            let mut pending: Option<std::ops::Range<u32>> = None;
            for (j, d) in self.world.draws[first..last].iter().enumerate() {
                let joined = if culled.is_some() {
                    let slot = (first + j) as u32;
                    start[slot as usize] = start[slot as usize].max(crate::cull_gpu::ORDERED);
                    append_slot(&mut pending, slot..slot + 1)
                } else {
                    append_triangles(&mut pending, d.first_index..d.first_index + d.index_count)
                };
                if let Some(previous) = joined {
                    emit(&mut packets, previous);
                }
            }
            if let Some(range) = pending {
                emit(&mut packets, range);
            }
            ranges += last - first;
        }
        if packets.is_empty() {
            return Some(Err("world selection draws nothing"));
        }
        let mut writes = self.programs.as_ref().map_or_else(Default::default, |p| p.selected_writes(view, selection));
        writes.push((self.frame.clone(), 0, bytemuck::bytes_of(frame).to_vec()));
        Some(Ok((gfx::external::ExternalDraws { ranges, packets, discards: true, writes }, Vec::new(), start)))
    }

    fn record_spans(
        &mut self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView, color_format: wgpu::TextureFormat,
        depth: &wgpu::TextureView, depth_format: wgpu::TextureFormat, viewport: PassViewport, target_size: (u32, u32),
        spans: &[(usize, usize, usize)], slots: Slots, lighting: crate::lighting::Lighting,
    ) -> usize {
        let has_stencil = depth_format.has_stencil_aspect();
        let mode = debug_mode::current();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native world"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    // A count starts from nothing at the first pass.
                    load: if mode.clears() && matches!(slots, Slots::Early) {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: has_stencil.then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native world").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if self.world.draws.is_empty() {
            return 0;
        }
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        // Which pipeline is bound: None before the first batch, Some(false)
        // stage 1's, Some(true) a material program's (its groups are set
        // per run).
        let mut own: Option<bool> = None;
        let mut unbound = 0u64;
        let mut recorded = 0;
        let mut bound_program = None;
        let mut pending_indices = None;
        let issue = |pass: &mut wgpu::RenderPass<'_>, pending: &mut Option<std::ops::Range<u32>>, first: usize, end: usize| {
            let indirect = match slots {
                Slots::Early => &self.cull.early,
                Slots::Late => &self.cull.late,
                Slots::Selected => {
                    for d in &self.world.draws[first..end] {
                        let next = d.first_index..d.first_index + d.index_count;
                        if let Some(previous) = append_triangles(pending, next) {
                            pass.draw_indexed(previous, 0, 0..1);
                        }
                    }
                    return;
                }
            };
            pass.multi_draw_indexed_indirect(indirect, first as u64 * SLOT_SIZE, (end - first) as u32);
        };
        for &(i, first, last) in spans {
            let b = &self.world.batches[i];
            if let Some(p) = self.programs.as_ref().filter(|_| !mode.replaces_programs()) {
                if p.has_family_batch(i) {
                    // A Halo 1 batch: the look's pipeline, the view block and
                    // its own group. Placements of it stay on the guest.
                    let Some((pipeline, frame, group)) = p.family_batch(i, b.material, color_format, depth_format, &self.stencil.state) else {
                        unbound += 1;
                        continue;
                    };
                    if own != Some(true) {
                        pass.set_viewport(0.0, 0.0, target_size.0 as f32, target_size.1 as f32, 0.0, 1.0);
                        pass.set_vertex_buffer(0, self.program_vertices.slice(..));
                    }
                    own = Some(true);
                    if let Some(previous) = pending_indices.take() {
                        pass.draw_indexed(previous, 0, 0..1);
                    }
                    bound_program = None;
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, frame, &[]);
                    pass.set_bind_group(1, group, &[]);
                    let draws = &self.world.draws[first..last];
                    let mut k = 0;
                    while k < draws.len() {
                        let reference = self.stencil.reference_of(draws[k].owner);
                        let end = k + draws[k..].iter().take_while(|d| matches!(d.owner, Owner::Cluster(_))
                            && self.stencil.reference_of(d.owner) == reference).count();
                        if end == k {
                            unbound += 1;
                            k += 1;
                            continue;
                        }
                        if has_stencil {
                            pass.set_stencil_reference(reference);
                        }
                        issue(&mut pass, &mut pending_indices, first + k, first + end);
                        recorded += end - k;
                        k = end;
                    }
                    continue;
                }
                let Some((textures, source)) = p.lit_batch_pick(i, lighting).and_then(|(b, s)| Some((b.resident()?, s))) else {
                    unbound += 1;
                    continue;
                };
                // The late pass draws what the early one held back: one count.
                if b.lightmap.is_some() && !matches!(slots, Slots::Late) {
                    crate::bundle_world::DRAWN.count(source, last - first);
                }
                if own != Some(true) {
                    pass.set_viewport(0.0, 0.0, target_size.0 as f32, target_size.1 as f32, 0.0, 1.0);
                    pass.set_vertex_buffer(0, self.program_vertices.slice(..));
                }
                own = Some(true);
                // A batch's draws sort by owner: its clusters first, then
                // each placement's parts together. The clusters draw with
                // the world program; a placement's with the rigid one, its
                // rows at its slot's offset, as the structure draw uploads
                // them before each of its draws (`0x0004d830`). A section
                // the game draws in stencil mode 2 is a run of its own, with
                // that reference.
                let draws = &self.world.draws[first..last];
                let mut k = 0;
                while k < draws.len() {
                    let owner = draws[k].owner;
                    let reference = self.stencil.reference_of(owner);
                    let same = |d: &WorldDraw| match owner {
                        Owner::Cluster(_) => {
                            matches!(d.owner, Owner::Cluster(_)) && self.stencil.reference_of(d.owner) == reference
                        }
                        Owner::Instance(_) => d.owner == owner,
                    };
                    let end = k + draws[k..].iter().take_while(|d| same(d)).count();
                    let instance = match owner {
                        Owner::Cluster(_) => None,
                        Owner::Instance(n) => Some(n),
                    };
                    // Formats and pipeline state are fixed for the pass. The
                    // actual texture group also covers per-page lightmap bindings.
                    let binding = (b.material, textures, instance, reference);
                    if bound_program != Some(binding) {
                        if let Some(previous) = pending_indices.take() {
                            pass.draw_indexed(previous, 0, 0..1);
                        }
                        match owner {
                            Owner::Cluster(_) => {
                                let Some((program, uniforms)) = p.cluster(b.material, color_format, depth_format, &self.stencil.state) else {
                                    unbound += 1;
                                    k = end;
                                    continue;
                                };
                                pass.set_pipeline(program);
                                pass.set_bind_group(0, uniforms, &[]);
                            }
                            Owner::Instance(n) => {
                                let Some((rigid, slots, offset)) = p.rigid(b.material, n, color_format, depth_format, &self.stencil.state) else {
                                    // The loader keeps a placement's parts only
                                    // with a rigid program and its rows.
                                    unbound += 1;
                                    k = end;
                                    continue;
                                };
                                pass.set_pipeline(rigid);
                                pass.set_bind_group(0, slots, &[offset]);
                            }
                        }
                        pass.set_bind_group(1, textures, &[]);
                        if has_stencil {
                            pass.set_stencil_reference(reference);
                        }
                        bound_program = Some(binding);
                    }
                    issue(&mut pass, &mut pending_indices, first + k, first + end);
                    recorded += end - k;
                    k = end;
                }
                continue;
            } else {
                if own != Some(false) {
                    pass.set_viewport(viewport.x, viewport.y, viewport.width, viewport.height, 0.0, 1.0);
                    pass.set_vertex_buffer(0, self.vertices.slice(..));
                    let fixed = if mode == DebugMode::Overdraw { &self.fixed_overdraw } else { &self.fixed };
                    let state = (mode == DebugMode::Overdraw).then(overdraw_state);
                    let Some(pipeline) = fixed.get(color_format, depth_format, &wgpu::StencilState::default(), None, state.as_ref()) else {
                        return 0;
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &self.frame_group, &[]);
                }
                // A program world made without the fixed pass's groups
                // draws no batch here (`has_debug_maps`): counted, not drawn.
                let Some(group) = self.batch_groups.get(i) else {
                    unbound += 1;
                    continue;
                };
                own = Some(false);
                if let Some(previous) = pending_indices.take() {
                    pass.draw_indexed(previous, 0, 0..1);
                }
                pass.set_bind_group(1, group, &[]);
            }
            issue(&mut pass, &mut pending_indices, first, last);
            recorded += last - first;
        }
        if let Some(previous) = pending_indices {
            pass.draw_indexed(previous, 0, 0..1);
        }
        drop(pass);
        self.unbound_batches += unbound;
        recorded
    }
}

/// One view's draws of `set`'s selected parts in a pass of their own over
/// `color` and `depth` (loaded and kept): [`GpuWorld::encode_fog`] and
/// [`GpuWorld::encode_layer`].
fn encode_set(
    set: &mut FogSet,
    label: &str,
    program_vertices: &wgpu::Buffer,
    indices: &wgpu::Buffer,
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    color_format: wgpu::TextureFormat,
    depth: &wgpu::TextureView,
    depth_format: wgpu::TextureFormat,
    target_size: (u32, u32),
    viewport: [f32; 4],
    selected: &[(Owner, u32)],
    samples: &crate::fog_gpu::LayerSamples,
    stencil: &PassStencil,
) -> usize {
    let Some([x, y, w, h]) = viewport_scissor(viewport, target_size) else { return 0 };
    set.prepare_pipelines_stencil(device, color_format, depth_format, &stencil.state, PipelineUse::Direct);
    let set = &*set;
    let has_stencil = depth_format.has_stencil_aspect();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: has_stencil.then_some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: gfx::timing::pass_stamps("native world set").render(),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    // The programs carry the game's viewport in their constants: the
    // pass covers the whole target, as the world's programs do. The
    // buffer is the program vertices (the layer-3 programs' own):
    // clusters' are their placed world positions, and a placement's
    // unplaced local coordinates, which its rigid program places with
    // its rows.
    pass.set_viewport(0.0, 0.0, target_size.0 as f32, target_size.1 as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, w, h);
    pass.set_vertex_buffer(0, program_vertices.slice(..));
    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
    set.draw_stencil(&mut pass, color_format, depth_format, selected, samples, stencil)
}


/// A game view's culled selection ([`GpuWorld::culled_selection_draws`]).
pub struct CulledSelection {
    /// The early run's packets, the view rows written ahead of them.
    pub draws: gfx::external::ExternalDraws,
    /// The late run's packets: every binding's but those that keep their
    /// order; empty when the pyramid does not run.
    pub late: Vec<gfx::RecordedDraw>,
    pub dispatch: GuestDispatch,
}

/// Whether a binding's draws must keep their place in the guest's order,
/// so the frustum alone culls them in the early run: one that blends,
/// writes no depth, tests depth other than less or equal (equal
/// included), or writes stencil when the depth test fails (a culled draw
/// would not).
pub fn keeps_order(key: &gfx::pipeline::PipelineKey) -> bool {
    use wgpu::{CompareFunction as C, StencilOperation as S};
    let Some(ds) = &key.depth_stencil else { return true };
    key.color_target.blend.is_some()
        || ds.depth_write_enabled != Some(true)
        || !matches!(ds.depth_compare, Some(C::Less | C::LessEqual))
        || ds.stencil.write_mask != 0
            && [ds.stencil.front, ds.stencil.back].iter().any(|f| f.depth_fail_op != S::Keep)
}

/// Whether a draw under this pipeline draws nothing at a fragment its
/// depth test hides: a `Less`, `LessEqual` or `Equal` test (blending or
/// not), and no stencil write when the test fails. A later layer's item
/// every pass of which holds this may be culled by a game view's pyramid
/// ([`GpuWorld::culled_layer_draws`]).
pub fn hidden_draws_nothing(key: &gfx::pipeline::PipelineKey) -> bool {
    let Some(ds) = &key.depth_stencil else { return false };
    ds.depth_compare.is_some_and(|compare| depth_hides(compare, &ds.stencil))
}

/// [`hidden_draws_nothing`] of a depth test and stencil state.
pub fn depth_hides(compare: wgpu::CompareFunction, stencil: &wgpu::StencilState) -> bool {
    use wgpu::{CompareFunction as C, StencilOperation as S};
    matches!(compare, C::Less | C::LessEqual | C::Equal)
        && !(stencil.write_mask != 0 && [stencil.front, stencil.back].iter().any(|f| f.depth_fail_op != S::Keep))
}

/// The frame's cache key of an accumulating batch's group: its material
/// and the batch's whole binding (page, direct page and layers, the
/// layers' Dynamic draw block among them). Two batches share a group only
/// when they bind the same resources, so a cluster's batch never draws
/// with another cluster's draw block
/// (docs/engine/native-render/lighting/dynamic-cluster-light.md).
pub(crate) fn accumulation_key(material: u16, binding: &crate::program::BatchTextures) -> (u16, crate::program::BatchTextures) {
    (material, binding.clone())
}

/// [`append_triangles`] for runs of slots: `next` joins a run it follows.
fn append_slot(pending: &mut Option<std::ops::Range<u32>>, next: std::ops::Range<u32>) -> Option<std::ops::Range<u32>> {
    if let Some(previous) = pending && previous.end == next.start {
        previous.end = next.end;
        return None;
    }
    pending.replace(next)
}

/// Join adjacent complete triangle lists only while their render state is bound.
fn append_triangles(
    pending: &mut Option<std::ops::Range<u32>>, next: std::ops::Range<u32>,
) -> Option<std::ops::Range<u32>> {
    if let Some(previous) = pending
        && previous.end == next.start && (previous.end - previous.start).is_multiple_of(3)
    {
        previous.end = next.end;
        return None;
    }
    pending.replace(next)
}

#[cfg(test)]
mod tests {
    use super::{Blocks, Image, PassStencil, SurfaceLook, append_triangles, block_bytes, shadow_map_draws};

    #[test]
    fn family_sun_dims_at_dusk_without_sky_batches() {
        use crate::atmosphere::{Look, model, sky_tint};
        use crate::day_cycle::{Light, World};
        use crate::sun_world::SunBlock;

        let pitch = 40_f32.to_radians();
        let tag = [pitch.cos(), 0.0, pitch.sin()];
        let (sun, _) = World::default().sun_at(tag, 17.0 + 49.0 / 60.0);
        let light = Light::sun(sun);
        let look = Look::default();
        let tables = model::Tables::new(model::Air::of(&look));
        let sky = sky_tint(&tables, sun, tag, look.repaint, [0.0; 3]);
        let tint = super::direct_tint(&light, true, Some(&sky), None);
        let b = SunBlock::default().tinted(tint);
        let rgb = [b.info[1][2], b.info[1][3], b.info[2][2]].map(|v| 1.0 + v);
        assert!((0..3).all(|c| (rgb[c] - sky.light[c]).abs() < 1e-6));
        assert!(1.0 > rgb[0] && rgb[0] > rgb[1] && rgb[1] > rgb[2]);
        assert_eq!(super::direct_tint(&light, false, Some(&sky), None), None);
        assert_eq!(super::direct_tint(&Light::sun(tag), true, None, None), None);

        let moon = Light { moon: Some([0.4, 0.6, 0.9]), ..light };
        for family in [false, true] {
            assert_eq!(super::direct_tint(&moon, family, Some(&sky), None), moon.moon);
        }
    }

    /// A surface whose base map is not resident selects the materialising
    /// branch of the world shader, never a flat colour; a missing lightmap
    /// page alone keeps the textured look.
    #[test]
    fn an_unresident_surface_selects_the_materialise_branch() {
        assert_eq!(SurfaceLook::of(false), SurfaceLook::Materialising);
        assert_eq!(SurfaceLook::Materialising.flag(), 1.0, "batch.flags.y");
        assert_eq!(SurfaceLook::of(true), SurfaceLook::Material);
        assert_eq!(SurfaceLook::Material.flag(), 0.0);
        let shader = include_str!("world.wgsl");
        assert!(shader.contains("if (batch.flags.y != 0.0) {\n        color = materialise(v, batch.tint.rgb);"));
    }

    /// A two-eye draw draws its cascades and local faces on the first
    /// eye's walk only: the second eye and a scope ring record none.
    #[test]
    fn a_later_walk_of_a_two_eye_draw_draws_no_shadow_maps() {
        let plan = crate::sun_world::SunPlan::whole([crate::sun_world::Cascade::disabled(); crate::sun_world::MAPS]);
        // The first walk: the world once into the static map, the 2 casters
        // once into the moving map, and the world and casters per face.
        assert_eq!(shadow_map_draws(1, 2, 6, &plan, false, false), 1 + 2 + 6 * 3);
        assert_eq!(shadow_map_draws(1, 2, 6, &plan, false, true), 0, "a later walk: none, the faces included");
        // A kept static map draws its casters only.
        let kept = crate::sun_world::SunPlan { build: None, ..plan };
        assert_eq!(shadow_map_draws(1, 2, 0, &kept, false, false), 2);
        // Night draws no map; the faces are drawn.
        assert_eq!(shadow_map_draws(1, 2, 0, &crate::sun_world::SunPlan::night(), true, false), 0);
        assert_eq!(shadow_map_draws(1, 2, 1, &plan, true, false), 3, "the sun off: faces only");
    }

    #[test]
    fn consecutive_triangles_merge_without_losing_repeated_or_disjoint_draws() {
        let mut pending = None;
        assert_eq!(append_triangles(&mut pending, 6..9), None);
        assert_eq!(append_triangles(&mut pending, 9..15), None);
        assert_eq!(append_triangles(&mut pending, 9..15), Some(6..15));
        assert_eq!(append_triangles(&mut pending, 18..20), Some(9..15));
        // An incomplete primitive at a draw boundary must remain incomplete.
        assert_eq!(append_triangles(&mut pending, 20..23), Some(18..20));
        assert_eq!(pending, Some(20..23));
    }

    #[test]
    fn selection_preserves_guest_order_and_repeats_but_updates_each_destination_once() {
        use super::*;
        let cluster = WorldDraw {
            owner: Owner::Cluster(3), part: 1, material: 2, batch: 4, lightmap: None, inputs: 0,
            first_index: 3, index_count: 3, bounds: crate::world::Aabb::EMPTY,
        };
        let placement = WorldDraw { owner: Owner::Instance(5), ..cluster };
        let other = WorldDraw { batch: 1, material: 9, ..placement };
        let mut selection = WorldSelection::default();
        for (slot, draw) in [(7, &cluster), (8, &placement), (2, &other), (8, &placement), (8, &placement)] {
            selection.push(slot, draw, false);
        }
        assert_eq!(selection.spans, [(4, 7, 9), (1, 2, 3), (4, 8, 9), (4, 8, 9)]);
        assert_eq!(selection.materials[&2], MaterialUse { cluster: true, rigid: true, stippled: false });
        assert_eq!(selection.materials[&9], MaterialUse { cluster: false, rigid: true, stippled: false });
        assert_eq!(selection.vertices, [(2, None), (2, Some(5)), (9, Some(5))].into());
    }

    #[test]
    fn the_pass_takes_the_devices_stencil_as_the_d3d_path_does() {
        use gfx::state::{CompareFunc, StencilOp, StencilState};
        // The structure draw's mode 1: ALWAYS, reference 0, REPLACE.
        let mode1 = StencilState {
            enable: true,
            func: CompareFunc::Always,
            reference: 0,
            read_mask: 0xff,
            write_mask: 0xff,
            fail: StencilOp::Keep,
            depth_fail: StencilOp::Keep,
            pass: StencilOp::Replace,
        };
        let s = PassStencil::from_device(&mode1, wgpu::TextureFormat::Depth24PlusStencil8);
        assert!(s.marked.is_empty());
        assert_eq!(s.state.front.compare, wgpu::CompareFunction::Always);
        assert_eq!(s.state.front.pass_op, wgpu::StencilOperation::Replace);
        assert_eq!(s.state.back, s.state.front);
        assert_eq!((s.state.write_mask, s.reference), (0xff, 0));
        let other = gfx::translate::depth_stencil_state(
            &gfx::state::RenderState { stencil: mode1, ..Default::default() },
            Some(wgpu::TextureFormat::Depth24PlusStencil8),
            wgpu::PrimitiveTopology::TriangleList,
        )
        .unwrap();
        assert_eq!(s.state, other.stencil, "what the D3D path's pipeline takes");
        assert_eq!(PassStencil::from_device(&mode1, wgpu::TextureFormat::Depth32Float), PassStencil::default());
        let off = StencilState { enable: false, ..mode1 };
        assert_eq!(PassStencil::from_device(&off, wgpu::TextureFormat::Depth24PlusStencil8), PassStencil::default());
        // Mode 1 is what a switching item leaves; anything else is not.
        assert!(PassStencil::is_structure_mode(&mode1));
        assert!(!PassStencil::is_structure_mode(&off));
        assert!(!PassStencil::is_structure_mode(&StencilState { reference: 0xff, ..mode1 }));
        assert!(!PassStencil::is_structure_mode(&StencilState { write_mask: 0x0f, ..mode1 }));
        assert!(!PassStencil::is_structure_mode(&StencilState { depth_fail: StencilOp::Replace, ..mode1 }));
        // A marked section draws with mode 2's reference, the rest with
        // the device's.
        use crate::world::Owner;
        let s = PassStencil { marked: vec![Owner::Cluster(3), Owner::Instance(1)], ..s };
        assert_eq!(s.reference_of(Owner::Cluster(3)), 0xff);
        assert_eq!(s.reference_of(Owner::Instance(1)), 0xff);
        assert_eq!(s.reference_of(Owner::Cluster(1)), 0);
    }

    fn level(w: u32, h: u32) -> (u32, u32, Vec<u8>) {
        (w, h, vec![0; (w * h * 4) as usize])
    }

    #[test]
    fn a_mip_chain_keeps_the_levels_that_halve() {
        let i = Image::from_levels(vec![level(4, 2), level(2, 1), level(1, 1)]).unwrap();
        assert_eq!(i.mips.len(), 2);
        let i = Image::from_levels(vec![level(4, 2), level(2, 2), level(1, 1)]).unwrap();
        assert!(i.mips.is_empty(), "stops at the first level that does not halve");
        let i = Image::from_levels(vec![level(1, 1), level(1, 1)]).unwrap();
        assert!(i.mips.is_empty(), "nothing below 1x1");
        assert_eq!(Image::from_levels(vec![(2, 2, vec![0; 3])]), None);
        assert_eq!(Image::level(1, 1, vec![9; 4]).unwrap().rgba, vec![9; 4]);
    }

    /// A DXT image keeps its blocks only where the D3D path would pass them
    /// through: a BC format, a base size in whole blocks, and one level
    /// of blocks of the right size per level (a level under 4x4 takes a
    /// whole block).
    #[test]
    fn an_image_keeps_its_blocks_only_where_they_fit() {
        use wgpu::TextureFormat as F;
        let chain = || Image::from_levels(vec![level(8, 4), level(4, 2), level(2, 1), level(1, 1)]).unwrap();
        // BC1: 8 bytes a block; 8x4 is two blocks, every smaller level one.
        let blocks = vec![vec![1; 16], vec![2; 8], vec![3; 8], vec![4; 8]];
        let i = chain().with_blocks(F::Bc1RgbaUnorm, blocks.clone());
        assert_eq!(i.blocks, Some(Blocks { format: F::Bc1RgbaUnorm, levels: blocks.clone() }));
        assert_eq!(i.rgba, chain().rgba, "the decoded texels stay");
        assert_eq!(chain().with_blocks(F::Bc3RgbaUnorm, blocks.clone()).blocks, None, "BC3 blocks are 16 bytes");
        assert_eq!(chain().with_blocks(F::Rgba8Unorm, blocks.clone()).blocks, None, "not a BC format");
        assert_eq!(chain().with_blocks(F::Bc1RgbaUnorm, blocks[..3].to_vec()).blocks, None, "a level short");
        let small = Image::from_levels(vec![level(2, 8)]).unwrap();
        assert_eq!(small.with_blocks(F::Bc1RgbaUnorm, vec![vec![0; 16]]).blocks, None, "2x8: not whole blocks");
        assert_eq!(block_bytes(F::Bc2RgbaUnorm), Some(16));
    }
}


/// The parts of every owner whose parts all pass `drawable` (`None`: not
/// loaded), in their given order.
fn complete_owners(parts: &[(Owner, u32)], drawable: impl Fn(&(Owner, u32)) -> Option<bool>) -> Vec<(Owner, u32)> {
    let refused: HashSet<Owner> = parts.iter()
        .filter(|part| drawable(part) != Some(true))
        .map(|&(owner, _)| owner)
        .collect();
    parts.iter().copied().filter(|(owner, _)| !refused.contains(owner)).collect()
}

#[cfg(test)]
mod rect_clip_tests {
    use super::{clip_of_rows, rect_clip};
    use crate::camera::transform;

    /// A mirror's debug frame from its clip rows lands a point where the
    /// camera those rows came from does, inside the depth range.
    #[test]
    fn a_views_clip_rows_land_points_where_its_camera_does() {
        let camera = crate::camera::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [0.6, 0.8, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 640, 480],
            near: 0.0625,
            far: 1024.0,
        };
        let vp = camera.view_projection();
        let row = |r: usize| std::array::from_fn(|c| vp[c][r]);
        let m = clip_of_rows([row(0), row(1), row(3)]);
        for p in [[10.0, 12.0, 4.0, 1.0], [4.0, 20.0, -2.0, 1.0]] {
            let (a, b) = (transform(&vp, p), transform(&m, p));
            for k in [0, 1] {
                assert!((a[k] / a[3] - b[k] / b[3]).abs() < 1e-5, "{p:?}: {a:?} {b:?}");
            }
            assert_eq!(b[2] / b[3], 0.5, "z mid-range");
        }
    }

    /// A split-screen view's debug frame lands in its own rectangle: the
    /// whole target is no change, and the top-right quarter takes the clip
    /// square's corners to that quarter's.
    #[test]
    fn a_views_rectangle_scales_and_moves_the_clip_square_onto_it() {
        let whole = rect_clip([0.0, 0.0, 640.0, 480.0], (640, 480));
        assert_eq!(transform(&whole, [0.3, -0.7, 0.5, 1.0]), [0.3, -0.7, 0.5, 1.0]);
        let quarter = rect_clip([320.0, 0.0, 320.0, 240.0], (640, 480));
        assert_eq!(transform(&quarter, [-1.0, -1.0, 0.5, 1.0]), [0.0, 0.0, 0.5, 1.0]);
        assert_eq!(transform(&quarter, [1.0, 1.0, 0.5, 1.0]), [1.0, 1.0, 0.5, 1.0]);
        // Clip w carries through: a point's NDC lands the same at any depth.
        assert_eq!(transform(&quarter, [-2.0, -2.0, 1.0, 2.0]), [0.0, 0.0, 1.0, 2.0]);
    }
}

#[cfg(test)]
mod display_parts_tests {
    use super::*;

    #[test]
    fn a_display_owner_with_a_part_it_cannot_draw_is_left_out_whole() {
        let (a, b, c) = (Owner::Cluster(4), Owner::Instance(9), Owner::Cluster(6));
        let parts = [(a, 0), (b, 0), (a, 1), (b, 2), (c, 3)];
        let kept = complete_owners(&parts, |&(owner, part)| match (owner, part) {
            (o, 2) if o == b => Some(false), // samples the accumulation target
            (o, _) if o == c => None,        // not loaded
            _ => Some(true),
        });
        assert_eq!(kept, [(a, 0), (a, 1)]);
        assert!(complete_owners(&[], |_| Some(true)).is_empty());
    }
}

#[cfg(test)]
mod image_storage_tests {
    use super::*;

    #[test]
    fn image_clones_share_accounted_storage_until_edited() {
        let image = Image::solid([10, 20, 30, 255]);
        let original = Arc::downgrade(&image.pixels);
        let mut biased = image.clone();
        assert!(Arc::ptr_eq(&image.pixels, &biased.pixels));
        assert_eq!(image.pixels.bytes.get(), 4);

        biased.edit_rgba(|rgba, _| rgba[0] = 32);
        assert_eq!(image.rgba[0], 10);
        assert_eq!(biased.rgba[0], 32);
        assert_eq!(biased.pixels.bytes.get(), 4);
        drop(image);
        assert!(original.upgrade().is_none());
    }
}

#[cfg(test)]
mod cull_cover_tests {
    use super::*;
    use crate::immersive::{self, ImmersivePose};

    /// The world's frustum test of an eye's camera is the draw's cull cover
    /// in an immersive two-eye draw, and the eye's own otherwise.
    #[test]
    fn the_world_culls_an_eyes_camera_by_the_cover_in_a_headset_draw() {
        let _g = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        frame_types::world_scale::set(1.0);
        let q = [0.0, 0.0, 0.0, 1.0];
        let fov = [-0.7, 0.7, 0.6, -0.6];
        let pose = ImmersivePose {
            epoch: 0,
            id: 1,
            time: 0,
            head: (q, [0.0; 3]),
            eyes: [(q, [-0.032, 0.0, 0.0], fov), (q, [0.032, 0.0, 0.0], fov)],
        };
        let retail = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 100, 100],
            near: 0.1,
            far: 100.0,
        };
        let pair = immersive::eyes(&retail, &pose);
        let own = Frustum::sides(&pair[0].view_projection());
        immersive::begin_eye_draw(pair, false);
        assert_eq!(GpuWorld::cull_frustum(&pair[0], true).planes, own.planes, "a stereo draw: the eye's own");
        immersive::end_eye_draw();
        immersive::begin_eye_draw(pair, true);
        let cover = immersive::walk_eyes().and_then(|w| w.cull).unwrap();
        let cull = Frustum::sides(&cover.view_projection());
        for eye in pair {
            assert_eq!(GpuWorld::cull_frustum(&eye, true).planes, cull.planes, "a headset draw: the cover");
        }
        assert_ne!(cull.planes, own.planes);
        immersive::end_eye_draw();
    }
}
