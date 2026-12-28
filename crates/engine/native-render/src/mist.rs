//! Mist: a level's fog as volumes in front of the camera, lit by the sun or
//! the moon, the level's lamps and the sky
//! (docs/engine/native-render/post/mist.md). The shader is `mist.wgsl`.
//!
//! Whoever loads a level puts its mists here ([`set`]), in this module's own
//! words, so the engine knows no file format. With none put, and always under
//! Retail, nothing is drawn and nothing is made ([`drawn_with`]).
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use frame_scene::SceneId;
use frame_types::{Mat4, RenderCamera};

use crate::clouds::Clouds;
use crate::clouds::shade::Shade;
use crate::frame_graph::targets::COLOUR_FORMAT;

/// The file that takes the place of `mist.wgsl` in the running game
/// ([`crate::native_reload`]).
pub const FILE: &str = "mist.wgsl";
/// The most mists drawn: the whole level's and [`PLANS`] placed ones.
pub const MISTS: usize = 33;
/// The most placed mists, each with a layer of the plans.
pub const PLANS: usize = 32;
/// The most lamps that light the mist: those that matter most at the eye.
pub const LAMPS: usize = 16;
/// Cells a side of a placed mist's plan and ground.
pub const SIDE: usize = 64;
/// The plan's byte that is all of a mist.
pub const WHOLE: f32 = 128.0;
/// View depth the volume reaches, world units.
pub const REACH: f32 = 300.0;
/// The most [`Volume::towards`] counts for: over it the glow round the sun
/// is narrower than a cell.
pub const FORWARD_MAX: f32 = 0.9;
/// Scene texels a cell spans a side, and the cells deep.
pub const CELL: u32 = 16;
pub const SLICES: u32 = 64;
/// The same where the mist is drawn the cheaper way ([`Mists::fast`]).
pub const FAST_CELL: u32 = 24;
pub const FAST_SLICES: u32 = 48;
/// The stored depth from which a pixel is sky.
const SKY_DEPTH: f32 = 0.999;
/// The sky's light on a mist before the hour's tint, the clouds' `ambient`,
/// and the share of it the ground sends back up.
const SKY: [f32; 3] = [0.45, 0.5, 0.6];
const GROUND: f32 = 0.35;

/// Passes a frame records for a view: the sun's share, the light, the
/// gathering and the draw over the scene.
pub const PASSES: u64 = 4;

const CELLS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const PLANS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// One mist at one hour. At a place in it a world unit takes
/// `thick * plan * min(1, (ceiling - z) / soft)`, before its patches tear it,
/// from its floor to its ceiling.
#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// Where it lies seen from above; `None` is the whole level.
    pub over: Option<Over>,
    /// Heights of the world, or over [`Over::ground`] at each place.
    pub floor: f32,
    pub ceiling: f32,
    /// It thins out over so much under its ceiling; 0 is not at all.
    pub soft: f32,
    pub thick: f32,
    /// The share of the light on it that it gives back, linear.
    pub colour: [f32; 3],
    /// Its own light where one cannot see through it, linear.
    pub gives: [f32; 3],
    /// Whether the sun's shadows show in it.
    pub shafts: bool,
    /// How torn into patches: 0 even, 1 with clear air between them; how
    /// large one is, in world units; and which ones.
    pub torn: f32,
    pub size: f32,
    pub seed: u32,
    /// World units a second the patches move along x and y.
    pub blown: [f32; 2],
    /// How much brighter it is towards the light, 0 (the same all round) to
    /// 1: the phase's eccentricity, [`FORWARD_MAX`] at most.
    pub towards: f32,
    /// It thins the others and gives no light: `thick` is the share of them
    /// it keeps out, 0 to 1.
    pub keeps_out: bool,
}

/// The box a placed mist lies in. A place `(x, y)` from its middle is at the
/// share `((x c + y s) / size.0 + 0.5, (y c - x s) / size.1 + 0.5)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// The cosine and the sine of its turn.
    pub turn: [f32; 2],
    /// [`SIDE`] squared bytes, x first: [`WHOLE`] is all of the mist.
    pub plan: Arc<[u8]>,
    /// The ground's height in the world at the same cells.
    pub ground: Option<Arc<[f32]>>,
}

impl Volume {
    /// Whether it can be drawn as it is: finite, thick and with whole plans.
    fn usable(&self) -> bool {
        let over = self.over.as_ref().is_none_or(|o| {
            o.size.iter().all(|v| v.is_finite() && *v > 0.0)
                && o.at.iter().chain(&o.turn).all(|v| v.is_finite())
                && o.plan.len() == SIDE * SIDE
                && o.ground.as_ref().is_none_or(|g| g.len() == SIDE * SIDE && g.iter().all(|v| v.is_finite()))
        });
        let numbers = [self.floor, self.ceiling, self.soft, self.torn, self.size, self.towards, self.blown[0], self.blown[1]];
        over && self.thick.is_finite()
            && self.thick > 0.0
            && self.ceiling > self.floor
            && numbers.iter().chain(&self.colour).chain(&self.gives).all(|v| v.is_finite())
    }
}

/// A lamp of the level that lights the mist about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: [f32; 3],
    /// Its light is gone so far off.
    pub reach: f32,
    /// Linear.
    pub colour: [f32; 3],
    /// The way it points and the cosines its cone is whole and gone at;
    /// `None` shines all round.
    pub cone: Option<([f32; 3], [f32; 2])>,
}

impl Lamp {
    /// How much it matters to a mist seen from `eye`.
    pub(crate) fn weight(&self, eye: [f32; 3]) -> f32 {
        let off: f32 = (0..3).map(|i| (self.at[i] - eye[i]).powi(2)).sum::<f32>().sqrt();
        let light = 0.2126 * self.colour[0] + 0.7152 * self.colour[1] + 0.0722 * self.colour[2];
        light * self.reach / (1.0 + (off - self.reach).max(0.0))
    }

    pub(crate) fn usable(&self) -> bool {
        self.reach > 0.0 && self.at.iter().chain(&self.colour).chain([&self.reach]).all(|v| v.is_finite())
    }
}

/// What a view draws: a level's mists at one hour and the lamps in them. A
/// view of its own (an editor's) makes one; the game's is [`set`].
#[derive(Clone, Debug, Default)]
pub struct Level {
    volumes: Arc<[Volume]>,
    lamps: Arc<[Lamp]>,
    /// The frame of the game it is drawn in, whose own lights shine in it too
    /// ([`shine`]). An editor's has none.
    frame: Option<SceneId>,
}

impl Level {
    /// `volumes`, the whole level's first, lit by `lamps`. Those that cannot
    /// be drawn are left out, and those past what the pass holds.
    pub fn new(volumes: impl IntoIterator<Item = Volume>, lamps: impl IntoIterator<Item = Lamp>) -> Self {
        let mut placed = 0;
        let volumes = volumes
            .into_iter()
            .filter(Volume::usable)
            .filter(|v| {
                placed += usize::from(v.over.is_some());
                v.over.is_none() || placed <= PLANS
            })
            .take(MISTS)
            .collect();
        Self { volumes, lamps: lamps.into_iter().filter(Lamp::usable).collect(), frame: None }
    }

    pub fn volumes(&self) -> &[Volume] {
        &self.volumes
    }

    fn placed(&self) -> impl Iterator<Item = &Over> {
        self.volumes.iter().filter_map(|v| v.over.as_ref())
    }
}

static LEVEL: Mutex<Option<Level>> = Mutex::new(None);

/// Puts the game's level in force; `None` at a map change, until the next
/// level's are put.
pub fn set(level: Option<Level>) {
    *LEVEL.lock().unwrap_or_else(|e| e.into_inner()) = level;
}

/// The lights the game itself has in one view of one frame.
struct Shone {
    frame: SceneId,
    view: u8,
    lamps: Arc<[Lamp]>,
}

/// The views whose lamps are kept. A frame is drawn some time after it was
/// made, and more than once: four views of four frames.
const SHONE: usize = 16;

static LAMPS_SHONE: Mutex<VecDeque<Shone>> = Mutex::new(VecDeque::new());

/// The lights that move and switch with the game (muzzle flashes, blasts, a
/// torch) in game view `view` of `frame`, as they are in it. They shine in the
/// mist beside the level's own.
pub fn shine(frame: SceneId, view: u8, lamps: impl IntoIterator<Item = Lamp>) {
    let lamps = lamps.into_iter().filter(Lamp::usable).collect();
    let mut all = LAMPS_SHONE.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| (s.frame, s.view) != (frame, view));
    all.push_back(Shone { frame, view, lamps });
    while all.len() > SHONE {
        all.pop_front();
    }
}

/// What [`shine`] was given for view `view` of `frame`.
pub(crate) fn shone(frame: SceneId, view: u8) -> Arc<[Lamp]> {
    let all = LAMPS_SHONE.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|s| (s.frame, s.view) == (frame, view)).map(|s| s.lamps.clone()).unwrap_or_default()
}

/// The game's mists for `frame` drawn with `options`: `None` when it has
/// none, and always under Retail, which draws the game's own fog alone.
pub fn drawn_with(options: &crate::RenderOptions, frame: SceneId) -> Option<Level> {
    let level = drawn(options, LEVEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref())?;
    Some(Level { frame: Some(frame), ..level })
}

fn drawn(options: &crate::RenderOptions, level: Option<&Level>) -> Option<Level> {
    level.filter(|l| options.lighting != crate::lighting::Lighting::Retail && !l.volumes.is_empty()).cloned()
}

/// The light on the mist, linear.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    /// Towards the sun or the moon, whichever casts.
    pub to_light: [f32; 3],
    pub light: [f32; 3],
    /// The sky's from above and the ground's from below.
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    /// What a strike of lightning adds to the two's mean.
    pub flash: [f32; 3],
    /// How much of it, the flash apart, is shown by the curve the level's own
    /// sky is drawn by: 1 by day under such a sky, 0 at night and under the
    /// hour's light (`air_shown.wgsl`, [`crate::own_light::by_day`]).
    pub day: f32,
}

impl Light {
    /// The light of the frame's noted sun or moon through the air and of the
    /// sky at that hour, as the clouds take them; an even sky with none noted.
    /// Under a sky of the level's own, that sky's.
    pub fn noted() -> Self {
        if let Some(own) = crate::own_light::now() {
            let to_light = crate::sun_live::noted_light().map_or([0.0, 0.0, 1.0], |l| l.to_light);
            return Self {
                to_light,
                light: crate::own_light::in_mist(&own),
                sky: own.above,
                ground: own.below,
                flash: [0.0; 3],
                day: crate::own_light::by_day(&own),
            };
        }
        let tint = crate::atmosphere::noted_tint();
        Self::of(crate::sun_live::noted_light().as_ref(), tint.as_ref(), crate::sun_live::scale())
    }

    /// The same with the light of a strike of lightning in the sky.
    pub(crate) fn struck(self, flash: [f32; 3]) -> Self {
        // All round as the sky is, and the ground gives its share of it back.
        Self { flash: flash.map(|v| 0.5 * (1.0 + GROUND) * v), ..self }
    }

    fn of(light: Option<&crate::day_cycle::Light>, tint: Option<&crate::atmosphere::SkyTint>, scale: f32) -> Self {
        let mean = tint.map_or([1.0; 3], crate::atmosphere::SkyTint::mean);
        let sky: [f32; 3] = std::array::from_fn(|c| SKY[c] * mean[c]);
        let (to_light, colour) = light.map_or(([0.0, 0.0, 1.0], [0.0; 3]), |l| {
            let through = l.moon.unwrap_or_else(|| tint.map_or([1.0; 3], |t| t.light));
            (l.to_light, through.map(|v| v * l.weight * scale))
        });
        Self { to_light, light: colour, sky, ground: sky.map(|v| v * GROUND), flash: [0.0; 3], day: 0.0 }
    }
}

/// A mist as the shader reads it (`mist.wgsl`, `Mist`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct MistRow {
    place: [f32; 4],
    turn: [f32; 4],
    height: [f32; 4],
    colour: [f32; 4],
    gives: [f32; 4],
    patches: [f32; 4],
    more: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct LampRow {
    at: [f32; 4],
    colour: [f32; 4],
    along: [f32; 4],
}

/// The block the shader reads (`mist.wgsl`, `MistParams`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Params {
    eye: [f32; 4],
    ray0: [f32; 4],
    ray_x: [f32; 4],
    ray_y: [f32; 4],
    rect: [f32; 4],
    sun: [f32; 4],
    light: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    flash: [f32; 4],
    prev: Mat4,
    shade: Shade,
    mists: [MistRow; MISTS],
    lamps: [LampRow; LAMPS],
}

fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

fn lowest(ground: &[f32]) -> f32 {
    ground.iter().copied().fold(f32::INFINITY, f32::min)
}

impl MistRow {
    /// `volume`, its plan in `layer`, `seconds` into the level.
    fn of(volume: &Volume, layer: Option<usize>, seconds: f32) -> Self {
        let blown = volume.blown.map(|v| (f64::from(v) * f64::from(seconds)) as f32);
        // Each seed reads the noise elsewhere, by the golden ratio.
        let turn = (f64::from(volume.seed) * 0.618_033_988_75).fract() as f32;
        let over = volume.over.as_ref().zip(layer);
        Self {
            place: over.map_or([0.0; 4], |(o, _)| [o.at[0], o.at[1], 1.0 / o.size[0], 1.0 / o.size[1]]),
            turn: over.map_or([1.0, 0.0, -1.0, 0.0], |(o, layer)| {
                [o.turn[0], o.turn[1], layer as f32, o.ground.as_ref().map_or(0.0, |g| lowest(g))]
            }),
            height: [volume.floor, volume.ceiling, volume.soft.max(0.0), volume.thick],
            colour: v4(volume.colour, if volume.shafts { 1.0 } else { 0.0 }),
            gives: v4(volume.gives, volume.torn.clamp(0.0, 1.0)),
            patches: [blown[0], blown[1], 1.0 / volume.size.max(0.01), turn],
            more: [volume.towards.clamp(0.0, FORWARD_MAX), if volume.keeps_out { 1.0 } else { 0.0 }, 0.0, 0.0],
        }
    }
}

impl LampRow {
    fn of(lamp: &Lamp) -> Self {
        // Gone at a cosine of -1 is all round.
        let (along, [whole, gone]) = lamp.cone.unwrap_or(([0.0, 0.0, 1.0], [-1.0, -1.0]));
        Self { at: v4(lamp.at, 1.0 / lamp.reach), colour: v4(lamp.colour, gone), along: v4(along, whole) }
    }
}

/// What a frame's block is made of besides the level and its light.
struct Seen<'a> {
    camera: &'a RenderCamera,
    rect: [f32; 4],
    frame: u32,
    seconds: f32,
    prev: Option<Mat4>,
    cascades: bool,
    shade: Shade,
    /// The game's own lights ([`shine`]).
    moving: &'a [Lamp],
}

impl Params {
    fn new(level: &Level, light: &Light, seen: &Seen<'_>) -> Self {
        let camera = seen.camera;
        let [r0, rx, ry] = crate::clouds::rays(camera);
        let mut mists = [MistRow::default(); MISTS];
        let mut layer = 0;
        let mut count = 0;
        for (row, volume) in mists.iter_mut().zip(level.volumes.iter()) {
            let own = volume.over.is_some().then_some(layer);
            layer += usize::from(own.is_some());
            *row = MistRow::of(volume, own, seen.seconds);
            count += 1;
        }
        let mut near: Vec<&Lamp> = level.lamps.iter().chain(seen.moving).collect();
        near.sort_by(|a, b| b.weight(camera.position).total_cmp(&a.weight(camera.position)));
        near.truncate(LAMPS);
        let mut lamps = [LampRow::default(); LAMPS];
        for (row, lamp) in lamps.iter_mut().zip(&near) {
            *row = LampRow::of(lamp);
        }
        Self {
            eye: v4(camera.position, camera.far),
            ray0: v4(r0, REACH.min(camera.far)),
            ray_x: v4(rx, (seen.frame % 4096) as f32),
            ray_y: v4(ry, if seen.prev.is_some() { 1.0 } else { 0.0 }),
            rect: seen.rect,
            sun: v4(light.to_light, SKY_DEPTH),
            light: v4(light.light, count as f32),
            sky: v4(light.sky, near.len() as f32),
            ground: v4(light.ground, if seen.cascades { 1.0 } else { 0.0 }),
            flash: v4(light.flash, light.day),
            prev: seen.prev.unwrap_or_default(),
            shade: seen.shade,
            mists,
            lamps,
        }
    }
}

/// The cells of a view of `size` texels, fewer where it is drawn `fast`.
pub fn cells_of(size: (u32, u32), fast: bool) -> (u32, u32, u32) {
    let (cell, slices) = if fast { (FAST_CELL, FAST_SLICES) } else { (CELL, SLICES) };
    (size.0.max(1).div_ceil(cell), size.1.max(1).div_ceil(cell), slices)
}

/// The passes [`Mists::apply`] records, in order, as `render.frame` lists
/// them: each one's label, and the colour it draws where it draws one (the
/// scene's).
pub const LABELS: [&str; PASSES as usize] = ["Mist sun", "Mist light", "Mist gather", COMPOSITE];
pub const COMPOSITE: &str = "Mist composite";

/// The module: the shared noise, the sun's lookup, the clouds' shadow and the
/// air's curve, then `text` for `mist.wgsl`, the build's with none.
fn module_of(text: Option<&str>) -> String {
    let own = text.unwrap_or(include_str!("mist.wgsl"));
    [include_str!("clouds_noise.wgsl"), shaders::psh::SUN_WGSL, include_str!("clouds_over.wgsl"), crate::air_shown::WGSL, own].join("\n")
}

/// The module the build carries.
pub fn source() -> String {
    module_of(None)
}

struct Pipes {
    sun: wgpu::ComputePipeline,
    light: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    composite: wgpu::RenderPipeline,
}

struct Layouts {
    cells: wgpu::BindGroupLayout,
    sun: wgpu::BindGroupLayout,
    scene: wgpu::BindGroupLayout,
}

fn entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

fn sampled(view_dimension: wgpu::TextureViewDimension) -> wgpu::BindingType {
    let sample_type = wgpu::TextureSampleType::Float { filterable: true };
    wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false }
}

/// The sun's block, cascades and their sampler where [`shaders::psh::SUN_WGSL`]
/// has them, without the direct page that comes first there. The programs' own
/// layout is the fragment stage's.
fn sun_layout() -> [wgpu::BindGroupLayoutEntry; 3] {
    let [_, sun @ ..] = crate::sun_world::SunShared::layout_entries();
    sun.map(|e| wgpu::BindGroupLayoutEntry { visibility: wgpu::ShaderStages::COMPUTE, ..e })
}

impl Layouts {
    fn new(device: &wgpu::Device) -> Self {
        use wgpu::{BindingType as T, TextureViewDimension as D};
        let (c, f) = (wgpu::ShaderStages::COMPUTE, wgpu::ShaderStages::FRAGMENT);
        let block = T::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let filtering = T::Sampler(wgpu::SamplerBindingType::Filtering);
        let depth = T::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: D::D2, multisampled: false };
        let into = T::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: CELLS_FORMAT, view_dimension: D::D3 };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        Self {
            cells: layout(
                "Mist cells",
                &[
                    entry(0, c, block),
                    entry(1, c, filtering),
                    entry(2, c, filtering),
                    entry(3, c, sampled(D::D2Array)),
                    entry(4, c, sampled(D::D3)),
                    entry(6, c, sampled(D::D3)),
                    entry(7, c, into),
                    entry(8, c, sampled(D::D2)),
                ],
            ),
            sun: layout("Mist sun", &sun_layout()),
            scene: layout("Mist scene", &[entry(0, f, block), entry(1, f, filtering), entry(5, f, depth), entry(6, f, sampled(D::D3))]),
        }
    }
}

impl Pipes {
    fn new(device: &wgpu::Device, layouts: &Layouts, source: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Mist"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = |label: &str, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 })
        };
        let compute = |label: &str, layout: &wgpu::PipelineLayout, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let cells = layout("Mist cells", &[Some(&layouts.cells)]);
        // Over the scene, as the clouds' composite: scene * a + rgb, the
        // scene's own alpha kept.
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        Self {
            sun: compute(LABELS[0], &layout("Mist sun", &[Some(&layouts.cells), Some(&layouts.sun)]), "cs_shade"),
            light: compute(LABELS[1], &cells, "cs_light"),
            gather: compute(LABELS[2], &cells, "cs_gather"),
            composite: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(LABELS[3]),
                layout: Some(&layout("Mist composite", &[Some(&layouts.scene)])),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_mist"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: COLOUR_FORMAT, blend: Some(over), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            }),
        }
    }
}

/// One game view's cells and its history: another view's is not this one's.
struct View {
    view: u8,
    size: (u32, u32, u32),
    gathered: wgpu::TextureView,
    /// By the sun share a frame writes: its groups for the share and the
    /// light. The other is the last frame's.
    turns: [[wgpu::BindGroup; 2]; 2],
    gather: wgpu::BindGroup,
    next: usize,
    /// The world-to-clip of the last frame, whose share is held.
    prev: Option<Mat4>,
}

/// Depths a composite's group is kept for.
const SCENE_GROUPS: usize = 4;

/// The plans sent, each with its ground: one is the same while its `Arc` is.
struct Plans {
    sent: Vec<(Arc<[u8]>, Option<Arc<[f32]>>)>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Plans {
    fn holds(&self, level: &Level) -> bool {
        let same = |((plan, ground), o): (&(Arc<[u8]>, Option<Arc<[f32]>>), &Over)| {
            Arc::ptr_eq(plan, &o.plan)
                && match (ground, &o.ground) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        };
        self.sent.len() == level.placed().count() && self.sent.iter().zip(level.placed()).all(same)
    }
}

/// The pipelines, the plans of the level drawn and each view's cells.
pub struct Mists {
    layouts: Layouts,
    pipes: Pipes,
    watched: crate::native_reload::Watched,
    edge: wgpu::Sampler,
    tile: wgpu::Sampler,
    params: wgpu::Buffer,
    plans: Option<Plans>,
    views: Vec<View>,
    scenes: Vec<((wgpu::Texture, wgpu::TextureView), wgpu::BindGroup)>,
    sun: crate::sun_world::Keyed<wgpu::BindGroup>,
    frame: u32,
    /// Drawn the cheaper way ([`Self::fast`]).
    fast: bool,
}

impl Mists {
    pub fn new(device: &wgpu::Device) -> Self {
        let layouts = Layouts::new(device);
        let sampler = |label: &str, mode: wgpu::AddressMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        Self {
            pipes: Pipes::new(device, &layouts, &source()),
            layouts,
            watched: crate::native_reload::Watched::new(FILE),
            edge: sampler("Mist edge", wgpu::AddressMode::ClampToEdge),
            tile: sampler("Mist tile", wgpu::AddressMode::Repeat),
            params: gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some("Mist params"),
                size: size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            plans: None,
            views: Vec::new(),
            scenes: Vec::new(),
            sun: Default::default(),
            frame: 0,
            fast: false,
        }
    }

    /// Draws with fewer, larger cells from the next draw while `on`.
    pub fn fast(&mut self, on: bool) -> &mut Self {
        self.fast = on;
        self
    }

    /// Forgets every view's history (a cut, a map load).
    pub fn forget(&mut self) {
        for v in &mut self.views {
            v.prev = None;
        }
    }

    /// The bytes of the views' cells.
    pub(crate) fn bytes(&self) -> u64 {
        // The two sun shares, the light and the gathered cells.
        self.views.iter().map(|v| 4 * 8 * u64::from(v.size.0) * u64::from(v.size.1) * u64::from(v.size.2)).sum()
    }

    /// What the cells of game view `view` hold: the light of the mist up to
    /// each and what is left of what is behind it. This frame's only where
    /// [`Self::apply`] drew the view.
    pub(crate) fn gathered(&self, view: u8) -> Option<&wgpu::TextureView> {
        self.views.iter().find(|v| v.view == view).map(|v| &v.gathered)
    }

    /// Sends the level's plans when they changed.
    fn plan(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, level: &Level) {
        if self.plans.as_ref().is_some_and(|p| p.holds(level)) {
            return;
        }
        let sent: Vec<_> = level.placed().map(|o| (o.plan.clone(), o.ground.clone())).collect();
        let side = SIDE as u32;
        let size = wgpu::Extent3d { width: side, height: side, depth_or_array_layers: sent.len().max(1) as u32 };
        // A brush's stroke changes a plan every frame: the same texture then.
        let same = self.plans.take().filter(|p| p.sent.len() == sent.len());
        let (texture, view) = match same {
            Some(p) => (p.texture, p.view),
            None => {
                let texture = gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
                    label: Some("mist plans"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: PLANS_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                });
                // The views' groups hold the old texture.
                self.views.clear();
                self.scenes.clear();
                (texture, view)
            }
        };
        if !sent.is_empty() {
            let bytes: Vec<u8> = level.placed().flat_map(plan_texels).collect();
            queue.write_texture(
                texture.as_image_copy(),
                &bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * side), rows_per_image: Some(side) },
                size,
            );
        }
        self.plans = Some(Plans { sent, texture, view });
    }

    /// The cells of game view `view` at `size`, made again when it changes.
    fn view(&mut self, device: &wgpu::Device, view: u8, size: (u32, u32, u32), clouds: &Clouds) -> usize {
        if let Some(at) = self.views.iter().position(|v| v.view == view) {
            if self.views[at].size == size {
                return at;
            }
            self.views.remove(at);
            self.scenes.clear();
        }
        let cells = |label: &str| {
            gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: size.2 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: CELLS_FORMAT,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        let share = [cells("mist sun"), cells("mist sun")];
        let (lit, gathered) = (cells("mist light"), cells("mist gathered"));
        let plans = &self.plans.as_ref().expect("planned first").view;
        let group = |label: &str, held: &wgpu::TextureView, into: &wgpu::TextureView| {
            use wgpu::BindingResource as R;
            let at = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.layouts.cells,
                entries: &[
                    at(0, self.params.as_entire_binding()),
                    at(1, R::Sampler(&self.edge)),
                    at(2, R::Sampler(&self.tile)),
                    at(3, R::TextureView(plans)),
                    at(4, R::TextureView(clouds.shape_view())),
                    at(6, R::TextureView(held)),
                    at(7, R::TextureView(into)),
                    at(8, R::TextureView(clouds.shade().1)),
                ],
            })
        };
        let turns = [0, 1].map(|n| [group("Mist sun", &share[1 - n], &share[n]), group("Mist light", &share[n], &lit)]);
        let gather = group("Mist gather", &lit, &gathered);
        self.views.push(View { view, size, gathered, turns, gather, next: 0, prev: None });
        self.views.len() - 1
    }

    /// Takes the shader saved in the overrides folder since the last frame.
    fn reload(&mut self, device: &wgpu::Device) {
        let layouts = &self.layouts;
        let pipes = self.watched.take(hot_render::global(), module_of, |source| {
            gfx::program::validated_resource(device, || Pipes::new(device, layouts, source))
        });
        if let Some(pipes) = pipes {
            self.pipes = pipes;
            self.forget();
        }
    }

    /// Records the mist over `scene` (the scene's colour, `scene_size`
    /// texels), reading `depth` (its W-buffer depth), for game view `view`'s
    /// `camera` drawing the texels `rect`: `level`'s mists under `light`,
    /// torn by the shape volume of `clouds` and in their shadow, `seconds`
    /// into the game.
    /// Returns the passes recorded.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        scene: &wgpu::TextureView,
        scene_size: (u32, u32),
        depth: &wgpu::Texture,
        view: u8,
        rect: [f32; 4],
        camera: &RenderCamera,
        level: &Level,
        light: &Light,
        clouds: &Clouds,
        seconds: f32,
    ) -> u64 {
        if level.volumes.is_empty() || !depth.format().has_depth_aspect() {
            return 0;
        }
        let x0 = (rect[0].floor().max(0.0) as u32).min(scene_size.0);
        let y0 = (rect[1].floor().max(0.0) as u32).min(scene_size.1);
        let x1 = ((rect[0] + rect[2]).ceil().max(0.0) as u32).min(scene_size.0);
        let y1 = ((rect[1] + rect[3]).ceil().max(0.0) as u32).min(scene_size.1);
        if x1 <= x0 || y1 <= y0 {
            return 0;
        }
        let (device, queue) = (uploads.device, uploads.queue);
        self.reload(device);
        self.plan(device, queue, level);
        let size = cells_of((x1 - x0, y1 - y0), self.fast);
        let at = self.view(device, view, size, clouds);
        self.frame = self.frame.wrapping_add(1);
        let moving = level.frame.map(|frame| shone(frame, view)).unwrap_or_default();
        let seen = Seen {
            camera,
            rect,
            frame: self.frame,
            seconds,
            prev: self.views[at].prev,
            cascades: crate::sun_world::cascades_live(),
            shade: clouds.shade().0,
            moving: &moving,
        };
        uploads.write(&self.params, 0, bytemuck::bytes_of(&Params::new(level, light, &seen)));

        let sun = crate::sun_world::shared(device, queue);
        let layout = &self.layouts.sun;
        let sun_group = self.sun.get(sun.generation, || {
            let entries = &sun.entries(None)[1..];
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("Mist sun"), layout, entries })
        });
        let held = &mut self.views[at];
        let [share, lit] = &held.turns[held.next];
        let encoder = &mut *uploads.encoder;
        let cube = [size.0.div_ceil(4), size.1.div_ceil(4), size.2.div_ceil(4)];
        let column = [size.0.div_ceil(8), size.1.div_ceil(8), 1];
        let passes = [
            (LABELS[0], &self.pipes.sun, share, cube),
            (LABELS[1], &self.pipes.light, lit, cube),
            (LABELS[2], &self.pipes.gather, &held.gather, column),
        ];
        for (n, (label, pipeline, group, [x, y, z])) in passes.into_iter().enumerate() {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(label),
                timestamp_writes: gfx::timing::pass_stamps(label).compute(),
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            if n == 0 {
                pass.set_bind_group(1, sun_group, &[]);
            }
            pass.dispatch_workgroups(x, y, z);
        }

        let key = (depth.clone(), held.gathered.clone());
        let scene_group = match self.scenes.iter().find(|(k, _)| *k == key) {
            Some((_, group)) => group.clone(),
            None => {
                let depth_only = depth.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("mist depth"),
                    aspect: wgpu::TextureAspect::DepthOnly,
                    ..Default::default()
                });
                let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("Mist scene"),
                    layout: &self.layouts.scene,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.edge) },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&depth_only) },
                        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&held.gathered) },
                    ],
                });
                if self.scenes.len() == SCENE_GROUPS {
                    self.scenes.remove(0);
                }
                self.scenes.push((key, group.clone()));
                group
            }
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABELS[3]),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: gfx::timing::pass_stamps(LABELS[3]).render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipes.composite);
        pass.set_bind_group(0, &scene_group, &[]);
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.draw(0..3, 0..1);
        drop(pass);
        held.prev = Some(camera.view_projection());
        held.next = 1 - held.next;
        PASSES
    }
}

/// A placed mist's layer of the plans: how much there is of it, 1 for all,
/// and the ground's height over its lowest, as half floats.
fn plan_texels(over: &Over) -> impl Iterator<Item = u8> + '_ {
    let low = over.ground.as_ref().map_or(0.0, |g| lowest(g));
    over.plan.iter().enumerate().flat_map(move |(i, amount)| {
        let up = over.ground.as_ref().map_or(0.0, |g| g[i] - low);
        let [a, g] = [f32::from(*amount) / WHOLE, up].map(|v| crate::level_world::gi_volume::f16_bits(v).to_le_bytes());
        [a[0], a[1], g[0], g[1]]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighting::Lighting;

    fn whole(thick: f32) -> Volume {
        Volume {
            over: None,
            floor: -100.0,
            ceiling: 10.0,
            soft: 4.0,
            thick,
            colour: [0.5; 3],
            gives: [0.0; 3],
            shafts: true,
            torn: 0.3,
            size: 12.0,
            seed: 1,
            blown: [2.0, -1.0],
            towards: 0.5,
            keeps_out: false,
        }
    }

    fn placed() -> Volume {
        let ground = (0..SIDE * SIDE).map(|i| 5.0 + (i / SIDE) as f32 * 0.25).collect();
        let over = Over { at: [10.0, 20.0], size: [40.0, 8.0], turn: [0.0, 1.0], plan: vec![128; SIDE * SIDE].into(), ground: Some(ground) };
        Volume { over: Some(over), ..whole(0.2) }
    }

    fn level_of(volumes: Vec<Volume>) -> Level {
        Level::new(volumes, [])
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 2000.0,
        }
    }

    fn seen(camera: &RenderCamera) -> Seen<'_> {
        Seen { camera, rect: [0.0, 0.0, 640.0, 480.0], frame: 5, seconds: 10.0, prev: None, cascades: false, shade: Shade::default(), moving: &[] }
    }

    #[test]
    fn the_module_validates() {
        let text = source();
        let module = wgpu::naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
        wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn a_fast_mist_has_a_third_of_the_cells() {
        assert_eq!(cells_of((2560, 1440), false), (160, 90, 64));
        assert_eq!(cells_of((2560, 1440), true), (107, 60, 48));
    }

    /// The sun's group has what the module reads there.
    #[test]
    fn the_suns_group_is_the_modules() {
        let module = wgpu::naga::front::wgsl::parse_str(&source()).unwrap();
        let bound = module.global_variables.iter().filter_map(|(_, g)| g.binding.as_ref());
        let mut read: Vec<u32> = bound.filter(|b| b.group == 1).map(|b| b.binding).collect();
        read.sort_unstable();
        assert_eq!(read, sun_layout().map(|e| e.binding));
    }

    /// The shader's constants for a lamp's light, `mist.wgsl`.
    const LAMP_NEAR: f32 = 2.5;
    const LAMP_CORE: f32 = 0.2;
    const LAMP_LOST: f32 = 0.5;
    const LAMP_MOST: f32 = 1.5;

    /// The shader's `lamp_left`.
    fn lamp_left(far: f32, through: f32) -> f32 {
        let edge = (1.0 - far * far).max(0.0);
        let off = far / LAMP_CORE;
        LAMP_NEAR * edge * edge / (1.0 + off * off) * (-LAMP_LOST * through).exp()
    }

    /// The shader's `lamps_held`.
    fn lamps_held(x: [f32; 3]) -> [f32; 3] {
        let most = x.into_iter().fold(0.0, f32::max);
        x.map(|v| v / (1.0 + most / LAMP_MOST))
    }

    #[test]
    fn the_lamp_constants_are_the_shaders() {
        let text = include_str!("mist.wgsl");
        for (name, value) in [("LAMP_NEAR", LAMP_NEAR), ("LAMP_CORE", LAMP_CORE), ("LAMP_LOST", LAMP_LOST), ("LAMP_MOST", LAMP_MOST)] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(text.contains(&line), "{line}");
        }
    }

    /// Along a beam ten units long in mist that takes a tenth a unit.
    #[test]
    fn a_beam_falls_all_its_way_and_is_gone_at_its_reach() {
        let along: Vec<f32> = (0..=20).map(|i| i as f32 * 0.5).map(|d| lamp_left(d / 10.0, d * 0.1)).collect();
        assert_eq!((along[0], along[20]), (LAMP_NEAR, 0.0));
        assert!(along.windows(2).all(|w| w[1] < w[0]), "{along:?}");
        assert!(along[4] < along[0] * 0.5 && along[10] < along[0] * 0.1, "most of it is near the lamp: {along:?}");
        assert!(lamp_left(0.3, 2.0) < lamp_left(0.3, 0.5), "thicker mist takes more on the way");
        assert_eq!(lamp_left(1.5, 0.0), 0.0);
    }

    #[test]
    fn lamps_together_have_a_ceiling_and_keep_their_hue() {
        let faint = lamps_held([0.02, 0.01, 0.0]);
        assert!((faint[0] - 0.02).abs() < 5e-4, "a faint one is left as it is: {faint:?}");
        for bright in [1.0, 10.0, 1000.0] {
            let held = lamps_held([bright, bright * 0.5, bright * 0.25]);
            assert!(held[0] < LAMP_MOST, "{held:?}");
            assert!((held[1] / held[0] - 0.5).abs() < 1e-4 && (held[2] / held[0] - 0.25).abs() < 1e-4, "{held:?}");
        }
        assert!(lamps_held([10.0; 3])[0] > lamps_held([5.0; 3])[0]);
    }

    /// The block is the shader's, and its counts the shader's constants.
    #[test]
    fn the_block_is_the_shaders() {
        assert_eq!(size_of::<Params>(), 16 * (10 + 4 + 2 + 7 * MISTS + 3 * LAMPS));
        let text = include_str!("mist.wgsl");
        assert!(text.contains(&format!("const MISTS: u32 = {MISTS}u;")) && text.contains(&format!("const LAMPS: u32 = {LAMPS}u;")));
        let module = wgpu::naga::front::wgsl::parse_str(&source()).unwrap();
        let (_, block) = module.global_variables.iter().find(|(_, g)| g.name.as_deref() == Some("mp")).unwrap();
        assert_eq!(module.types[block.ty].inner.size(module.to_ctx()) as usize, size_of::<Params>());
    }

    #[test]
    fn only_the_placed_mists_take_a_layer_and_their_box_and_ground_go_with_them() {
        let cam = camera();
        let p = Params::new(&level_of(vec![whole(0.1), placed(), placed()]), &Light::default(), &seen(&cam));
        assert_eq!([p.mists[0].turn[2], p.mists[1].turn[2], p.mists[2].turn[2]], [-1.0, 0.0, 1.0]);
        assert_eq!(p.light[3], 3.0);
        assert_eq!(p.mists[1].place, [10.0, 20.0, 1.0 / 40.0, 1.0 / 8.0]);
        assert_eq!((p.mists[1].turn[0], p.mists[1].turn[1], p.mists[1].turn[3]), (0.0, 1.0, 5.0), "the ground's lowest");
        assert_eq!(p.mists[1].patches[..2], [20.0, -10.0], "blown for ten seconds");
        assert_eq!((p.ray0[3], p.eye[3]), (REACH, 2000.0));
        assert_eq!((p.ray_y[3], p.ground[3]), (0.0, 0.0), "no history, no cascades");
    }

    #[test]
    fn a_plan_is_all_of_a_mist_at_128_and_its_ground_is_over_its_lowest() {
        let v = placed();
        let texels: Vec<u8> = plan_texels(v.over.as_ref().unwrap()).collect();
        assert_eq!(texels.len(), 4 * SIDE * SIDE);
        let half = |v: f32| crate::level_world::gi_volume::f16_bits(v).to_le_bytes();
        assert_eq!(texels[..2], half(1.0));
        assert_eq!(texels[2..4], half(0.0));
        assert_eq!(texels[4 * SIDE + 2..4 * SIDE + 4], half(0.25), "the next row's ground");
    }

    #[test]
    fn the_lamps_that_matter_at_the_eye_are_the_ones_kept() {
        let cam = camera();
        let lamp = |x: f32, light: f32| Lamp { at: [x, 2.0, 3.0], reach: 5.0, colour: [light; 3], cone: None };
        let mut level = level_of(vec![whole(0.1)]);
        level.lamps = (0..40).map(|i| lamp(1.0 + 30.0 * i as f32, 1.0)).chain([lamp(5.0, 0.0)]).collect();
        let p = Params::new(&level, &Light::default(), &seen(&cam));
        assert_eq!(p.sky[3], LAMPS as f32);
        assert_eq!(p.lamps[0].at, [1.0, 2.0, 3.0, 0.2]);
        assert!(p.lamps.iter().all(|l| l.at[0] < 1.0 + 30.0 * LAMPS as f32 && l.colour[0] > 0.0), "none far off, none dark");
        assert_eq!(p.lamps[0].colour[3], -1.0, "all round");
        let flash = lamp(3.0, 9.0);
        let p = Params::new(&level, &Light::default(), &Seen { moving: &[flash], ..seen(&cam) });
        assert_eq!((p.lamps[0].at[0], p.lamps[1].at[0]), (3.0, 1.0), "a muzzle flash at the eye is before the level's own");
        assert_eq!(p.sky[3], LAMPS as f32);
    }

    /// A frame that is drawn late, or twice, has the lights it was made with.
    #[test]
    fn each_view_of_each_frame_has_its_own_lights() {
        let id = |frame: u64| SceneId { map_epoch: 77, frame, tick: 0 };
        let lamp = |x: f32| Lamp { at: [x, 0.0, 0.0], reach: 5.0, colour: [1.0; 3], cone: None };
        shine(id(1), 0, [lamp(1.0), Lamp { reach: 0.0, ..lamp(9.0) }]);
        shine(id(1), 1, [lamp(2.0)]);
        shine(id(2), 0, []);
        assert_eq!(*shone(id(1), 0), [lamp(1.0)], "one that lights nothing is left out");
        assert_eq!(*shone(id(1), 1), [lamp(2.0)]);
        assert!(shone(id(2), 0).is_empty() && shone(id(2), 1).is_empty(), "a flash is gone in the next");
        for frame in 3..3 + SHONE as u64 {
            shine(id(frame), 0, []);
        }
        assert!(shone(id(1), 0).is_empty(), "and it is not kept for ever");
    }

    #[test]
    fn the_light_is_the_moons_at_night_and_the_suns_by_day() {
        let day = crate::day_cycle::Light { to_light: [0.0, 0.6, 0.8], to_sun: [0.0, 0.6, 0.8], weight: 0.5, moon: None, seen: 1.0, ringshine: [0.0; 3] };
        let tint = crate::atmosphere::SkyTint { light: [1.0, 0.8, 0.4], ..crate::atmosphere::SkyTint::NONE };
        let by_day = Light::of(Some(&day), Some(&tint), 2.0);
        assert_eq!((by_day.to_light, by_day.light), ([0.0, 0.6, 0.8], [1.0, 0.8, 0.4]));
        let night = crate::day_cycle::Light { moon: Some([0.2, 0.3, 0.5]), weight: 1.0, ..day };
        assert_eq!(Light::of(Some(&night), Some(&tint), 1.0).light, [0.2, 0.3, 0.5]);
        assert_eq!(Light::of(None, None, 1.0).light, [0.0; 3], "no sun noted");
        assert!(Light::of(None, None, 1.0).sky[2] > 0.0, "and still a sky");
    }

    #[test]
    fn retail_and_a_level_with_none_draw_no_mist() {
        let with = |lighting, level: &Level| drawn(&crate::RenderOptions { lighting, ..Default::default() }, Some(level));
        let some = level_of(vec![whole(0.1), whole(0.0), Volume { ceiling: f32::NAN, ..whole(0.1) }]);
        assert_eq!(with(Lighting::Dynamic, &some).map(|l| l.volumes.len()), Some(1), "the ones that can be drawn");
        assert!(with(Lighting::Retail, &some).is_none());
        assert!(with(Lighting::Dynamic, &Level::default()).is_none());
    }

    #[test]
    fn a_mist_past_the_plans_is_left_out_and_one_that_keeps_others_out_says_so() {
        let many = level_of((0..PLANS + 5).map(|_| placed()).chain([whole(0.1)]).collect());
        assert_eq!((many.placed().count(), many.volumes().len()), (PLANS, MISTS));
        let row = MistRow::of(&Volume { keeps_out: true, towards: 2.0, ..placed() }, Some(3), 0.0);
        assert_eq!(row.more, [FORWARD_MAX, 1.0, 0.0, 0.0]);
    }
}
