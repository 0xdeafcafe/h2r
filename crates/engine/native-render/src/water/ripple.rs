//! The water's ripples (docs/engine/native-render/water.md, "Ripples"): a
//! game-neutral port of Halo 3's ripple pass
//! (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md).
//!
//! A [`Stamp`] (a place, a radius, a strength and a pattern slice) becomes a
//! particle that ages out. Each frame the live particles are drawn as quads
//! into a height buffer (the stamp pass, `ripple_stamp.wgsl`), summed by
//! additive blend; a full-screen pass (`ripple_step.wgsl`) turns that into
//! the buffer the water reads: biased height, two slopes, a window weight.
//! The window follows the camera ([`Window`]), with a square-root distance warp
//! ([`WARP_WGSL`]). With no live particle the water draws as it does with
//! none (`water.wgsl` reads the window's `w`).
//!
//! Nothing here names a game: a game's adapter turns its events into
//! stamps ([`Ripples::spawn`]); the engine offers the visual effects it made
//! as [`Contact`]s ([`note_contact`]), which the adapter reads
//! ([`take_contacts`]).
//!
//! Retail spawns and ages particles by memexport into a GPU ring buffer;
//! wgpu has no memexport, so the ring is [`Particles`] on the CPU and the
//! live ones are uploaded each frame (**S**). Constants marked **S** are
//! values the disc evidence does not give; they live here and nowhere else.

use std::sync::Mutex;
use timeline::host_clock::Instant;

use wgpu::util::DeviceExt as _;

/// The height and slope buffers' side, in texels (**S**; the buffer is an
/// engine render target, not a tag).
pub const BUFFER_SIZE: u32 = 256;
/// The window's radius, in world units: a point this far from the eye is at
/// the buffer's edge (**S**), on water with no waves.
pub const WINDOW_RADIUS: f32 = 24.0;
/// The window's radius on water with waves, and how far ahead of the eye it
/// is shifted, in half-widths of the buffer (Halo 3's executable, both).
pub const WAVED_RADIUS: f32 = 10.0;
pub const WINDOW_SHIFT: f32 = 0.95;
/// The most live particles; a new one past it drops the oldest (Halo 3's
/// `k_vs_maximum_ripple_particle_number`, `0x820589d8` in its default.xex).
pub const MAX_PARTICLES: usize = 2048;
/// The pattern array's slices (`water_ripples`).
pub const PATTERN_SLICES: u32 = 3;
/// What the water multiplies a slope texel's bias by (**V**, the pixel
/// shader's 6).
pub const SLOPE_GAIN: f32 = 6.0;
/// The most the vertex moves along its normal for a unit height (**V**).
pub const DISPLACEMENT: f32 = 0.1;
/// The step pass's edge mask: 1 inside, 0 at the edge, over `1 / BORDER_GAIN`
/// of the width from `BORDER_EDGE` of the half-width (**V**).
pub const BORDER_EDGE: f32 = 0.497;
pub const BORDER_GAIN: f32 = 100.0;
/// How fast a ring's phase advances, radians a second (**S**).
pub const RING_SPEED: f32 = 8.0;
/// Ring cycles across a quad's half-width (**S**).
pub const RING_CYCLES: f32 = 2.0;
/// The stamp window's outer radius and falloff width, in quad units (**S**).
pub const WINDOW_OUTER: f32 = 1.0;
pub const WINDOW_FALLOFF: f32 = 0.5;
/// The longest frame time a particle ages by (**S**).
pub const MAX_FRAME_DT: f32 = 0.1;
/// The contacts held between two draws (as many as Halo 3 starts in a
/// frame, `0x8244a9e8`).
pub const MAX_CONTACTS: usize = 128;
/// The buffers' format: signed, additive-blendable, filterable.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The window's warp in WGSL, shared by the stamp pass and the water:
/// a world point to the buffer's coordinates. The CPU copy is
/// [`Window::uv`].
pub const WARP_WGSL: &str = r#"
struct RippleWindow {
    // x, y the eye; z 1 over the radius; w 1 while a ripple is live.
    eye: vec4<f32>,
    // x, y where the eye is in the buffer, in half-widths from its middle.
    centre: vec4<f32>,
};

fn ripple_uv(p: vec2<f32>, w: RippleWindow) -> vec2<f32> {
    let d = (p - w.eye.xy) * w.eye.z;
    let l = length(d);
    var k = vec2<f32>(0.0, 0.0);
    if (l > 0.000001) {
        k = d / sqrt(l);
    }
    return clamp(0.5 * (k + w.centre.xy) + vec2<f32>(0.5, 0.5), vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
}
"#;

/// The stamp pass's shader: [`WARP_WGSL`], then `ripple_stamp.wgsl`.
pub fn stamp_source() -> String {
    format!("{WARP_WGSL}\n{}", include_str!("ripple_stamp.wgsl"))
}

/// The step pass's shader.
pub const STEP_WGSL: &str = include_str!("ripple_step.wgsl");

/// A ripple to start: the game-neutral input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// Where, in the water's plane (world x, y).
    pub position: [f32; 2],
    /// The quad's half-width at birth, world units.
    pub radius: f32,
    /// The pattern's amplitude at birth.
    pub strength: f32,
    /// The pattern array's slice.
    pub pattern: u32,
    /// Ring cycles across the quad's half-width; 0 for none.
    pub rings: f32,
    /// Seconds it lives.
    pub life: f32,
    /// The radius at death over the radius at birth (1: it does not grow).
    pub spread: f32,
}

impl Stamp {
    /// The default life of a stamp, seconds (**S**).
    pub const LIFE: f32 = 1.0;

    /// A stamp with no ring, living [`Stamp::LIFE`], not growing.
    pub fn new(position: [f32; 2], radius: f32, strength: f32) -> Self {
        Self { position, radius, strength, pattern: 0, rings: 0.0, life: Self::LIFE, spread: 1.0 }
    }
}

/// An effect the engine made at a place: the adapter decides whether it
/// touches water and what ripple it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub position: [f32; 3],
    /// The effect's scale.
    pub scale: f32,
}

static CONTACTS: Mutex<Vec<Contact>> = Mutex::new(Vec::new());

/// Notes a visual effect the engine made; the newest [`MAX_CONTACTS`] are
/// held until [`take_contacts`].
pub fn note_contact(c: Contact) {
    let mut all = CONTACTS.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() >= MAX_CONTACTS {
        all.remove(0);
    }
    all.push(c);
}

/// The contacts noted since the last call.
pub fn take_contacts() -> Vec<Contact> {
    std::mem::take(&mut *CONTACTS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A particle as the stamp pass reads it: three `float4` (**S**: retail's
/// is eight, for fields the memexport passes move).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticle {
    /// The centre x, y, the radius now, the amplitude now.
    pub a: [f32; 4],
    /// The ring's phase (below -0.01: no ring), its frequency (radians per
    /// quad unit), the window's fade, its outer radius.
    pub b: [f32; 4],
    /// The pattern slice, the window's falloff width.
    pub c: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Live {
    stamp: Stamp,
    age: f32,
}

impl Live {
    fn gpu(&self) -> GpuParticle {
        let s = &self.stamp;
        let t = (self.age / s.life).clamp(0.0, 1.0);
        let fade = 1.0 - t;
        let phase = if s.rings > 0.0 { self.age * RING_SPEED } else { -1.0 };
        GpuParticle {
            a: [s.position[0], s.position[1], s.radius * (1.0 + (s.spread - 1.0) * t), s.strength * fade],
            b: [phase, s.rings * std::f32::consts::TAU, fade, WINDOW_OUTER],
            c: [s.pattern as f32, WINDOW_FALLOFF, 0.0, 0.0],
        }
    }
}

/// The live particles: a ring that drops its oldest past [`MAX_PARTICLES`].
#[derive(Clone, Debug, Default)]
pub struct Particles {
    live: Vec<Live>,
}

impl Particles {
    pub fn spawn(&mut self, mut stamp: Stamp) {
        stamp.life = stamp.life.max(1e-3);
        stamp.pattern = stamp.pattern.min(PATTERN_SLICES - 1);
        if self.live.len() >= MAX_PARTICLES {
            self.live.remove(0);
        }
        self.live.push(Live { stamp, age: 0.0 });
    }

    /// Ages every particle by `dt` seconds; those past their life are gone.
    pub fn advance(&mut self, dt: f32) {
        for l in &mut self.live {
            l.age += dt;
        }
        self.live.retain(|l| l.age < l.stamp.life);
    }

    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// The live particles as the stamp pass reads them.
    pub fn gpu(&self) -> Vec<GpuParticle> {
        self.live.iter().map(Live::gpu).collect()
    }
}

/// An eye as the ripple window needs it, in the water's plane.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Eye {
    pub at: [f32; 2],
    /// How far the window goes the way it looks: [`WINDOW_SHIFT`] for a view
    /// along the water, less for one that looks down on it.
    pub ahead: [f32; 2],
}

impl Eye {
    /// The eye of a view's constants (`program::ViewInputs::constants`):
    /// `c[0]`, `c[1]` and `c[3]` its clip x, y and w rows, `c[7]` its place.
    pub fn of(constants: &[[f32; 4]]) -> Self {
        let long = |row: [f32; 4]| (row[0] * row[0] + row[1] * row[1] + row[2] * row[2]).sqrt();
        let (x, y, w) = (constants[0], constants[1], constants[3]);
        let at = [constants[7][0], constants[7][1]];
        let (across, up, forward) = (long(x), long(y), long(w));
        if across <= 0.0 || up <= 0.0 || forward <= 0.0 {
            return Self { at, ahead: [0.0; 2] };
        }
        // The sine of the half-angle to the view's corner.
        let corner = (forward / across).hypot(forward / up);
        let sine = corner / (1.0 + corner * corner).sqrt();
        let along = [w[0] / forward, w[1] / forward];
        let level = along[0].hypot(along[1]);
        if level <= 1e-6 {
            return Self { at, ahead: [0.0; 2] };
        }
        let reach = WINDOW_SHIFT * (level / sine).min(1.0) / level;
        Self { at, ahead: along.map(|v| v * reach) }
    }
}

/// The part of the water the buffers cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub eye: [f32; 2],
    pub radius: f32,
    /// Where the eye is in the buffer, in half-widths from its middle.
    pub centre: [f32; 2],
}

impl Window {
    /// The eye in the middle, [`WINDOW_RADIUS`] to every side.
    pub fn around(eye: [f32; 2]) -> Self {
        Self { eye, radius: WINDOW_RADIUS, centre: [0.0; 2] }
    }

    /// Halo 3's: most of it ahead of the eye, about 38 units with the view
    /// along the water.
    pub fn ahead(eye: Eye) -> Self {
        Self { eye: eye.at, radius: WAVED_RADIUS, centre: eye.ahead.map(|v| -v) }
    }

    /// A world point's buffer coordinates (`ripple_uv`).
    pub fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        let d = [(p[0] - self.eye[0]) / self.radius, (p[1] - self.eye[1]) / self.radius];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let k = if l > 1e-6 { 1.0 / l.sqrt() } else { 0.0 };
        std::array::from_fn(|i| (0.5 * (d[i] * k + self.centre[i]) + 0.5).clamp(0.0, 1.0))
    }

    /// The shader's block (`RippleWindow`).
    fn block(&self, on: bool) -> [[f32; 4]; 2] {
        [[self.eye[0], self.eye[1], 1.0 / self.radius, if on { 1.0 } else { 0.0 }], [self.centre[0], self.centre[1], 0.0, 0.0]]
    }
}

/// A ring's factor at quad distance `d`: the cosine of `phase - d * freq`,
/// wrapped as the stamp pass wraps it.
pub fn ring(phase: f32, d: f32, freq: f32) -> f32 {
    let t = (phase - d * freq) / std::f32::consts::TAU + 0.5;
    ((t - t.floor()) * std::f32::consts::TAU - std::f32::consts::PI).cos()
}

/// The stamp pass's texel (`fs_stamp`) for particle `p` at quad
/// coordinates `uv` (0 to 1) over a pattern texel `pattern` (red, alpha):
/// the signed height impulse and the window weight.
pub fn stamp_texel(pattern: [f32; 2], uv: [f32; 2], p: &GpuParticle) -> [f32; 2] {
    let d = ((2.0 * uv[0] - 1.0).powi(2) + (2.0 * uv[1] - 1.0).powi(2)).sqrt();
    let mut x = (pattern[0] - 0.5) * p.a[3];
    if p.b[0] > -0.01 {
        x *= ring(p.b[0], d, p.b[1]);
    }
    let mut y = 0.0;
    if p.b[2] > 0.01 {
        y = ((p.b[3] - d).max(0.0) / p.c[1].max(0.001)).min(1.0) * p.b[2] * pattern[1];
    }
    [x, y]
}

/// The step pass's texel (`fs_step`) at buffer coordinates `uv`: the
/// stamped `here` (height, weight) and the heights `right` and `down` one
/// texel over; height, slope along u, slope along v and weight, each biased
/// 0.5 (the weight, summed past 1 by overlapping stamps, is clamped to 0..1).
pub fn step_texel(here: [f32; 2], right: f32, down: f32, uv: [f32; 2]) -> [f32; 4] {
    let edge = |c: f32| (BORDER_GAIN * (BORDER_EDGE - (c - 0.5).abs())).clamp(0.0, 1.0);
    let border = edge(uv[0]).min(edge(uv[1]));
    let biased = |v: f32| (v.clamp(0.0, 1.0) - 0.5) * border + 0.5;
    let h = here[0];
    [biased(0.5 * (1.0 + h)), biased(0.5 * (right - h) + 0.5), biased(0.5 * (down - h) + 0.5), border * here[1].clamp(0.0, 1.0)]
}

/// The shader's `RippleWindow`, in bytes.
const WINDOW_BYTES: u64 = std::mem::size_of::<[[f32; 4]; 2]>() as u64;

/// What a frame records: the window block and the live particles.
#[derive(Clone, Debug)]
pub struct Frame {
    /// The shader's `RippleWindow`.
    pub window: [[f32; 4]; 2],
    pub particles: Vec<GpuParticle>,
}

struct State {
    particles: Particles,
    last: Option<Instant>,
}

/// The ripple buffers and passes.
pub struct Ripples {
    enabled: bool,
    state: Mutex<State>,
    window: wgpu::Buffer,
    instances: wgpu::Buffer,
    height: wgpu::TextureView,
    slope: wgpu::TextureView,
    sampler: wgpu::Sampler,
    stamp_pipeline: wgpu::RenderPipeline,
    step_pipeline: wgpu::RenderPipeline,
    stamp_group: wgpu::BindGroup,
    step_group: wgpu::BindGroup,
}

impl Ripples {
    /// The buffers and passes over `pattern` (the `water_ripples` array's
    /// view). With `enabled` false ([`Ripples::spawn`] ignores stamps) the
    /// water reads a window that is always off.
    pub fn new(device: &wgpu::Device, pattern: &wgpu::TextureView, enabled: bool) -> Self {
        let target = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: BUFFER_SIZE, height: BUFFER_SIZE, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let height = target("water ripple height");
        let slope = target("water ripple slope");
        let window = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water ripple window"),
            size: WINDOW_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water ripple particles"),
            size: (MAX_PARTICLES * std::mem::size_of::<GpuParticle>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water ripple"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let stamp_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water ripple stamp"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(2, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let step_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water ripple step"),
            entries: &[entry(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )],
        });
        let stamp_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water ripple stamp"),
            layout: &stamp_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: window.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(pattern) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let step_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water ripple step"),
            layout: &step_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&height) }],
        });
        let stamp_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("water ripple stamp"), source: wgpu::ShaderSource::Wgsl(stamp_source().into()) });
        let step_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("water ripple step"), source: wgpu::ShaderSource::Wgsl(STEP_WGSL.into()) });
        let layout = |label, l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(l)], immediate_size: 0 })
        };
        let additive = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 2 },
        ];
        let stamp_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water ripple stamp"),
            layout: Some(&layout("water ripple stamp", &stamp_layout)),
            vertex: wgpu::VertexState {
                module: &stamp_module,
                entry_point: Some("vs_stamp"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuParticle>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &stamp_module,
                entry_point: Some("fs_stamp"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: Some(wgpu::BlendState { color: additive, alpha: additive }), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let step_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water ripple step"),
            layout: Some(&layout("water ripple step", &step_layout)),
            vertex: wgpu::VertexState { module: &step_module, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &step_module,
                entry_point: Some("fs_step"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            enabled,
            state: Mutex::new(State { particles: Particles::default(), last: None }),
            window,
            instances,
            height,
            slope,
            sampler,
            stamp_pipeline,
            step_pipeline,
            stamp_group,
            step_group,
        }
    }

    /// The window block's buffer, for the water's group 0.
    pub fn window_buffer(&self) -> &wgpu::Buffer {
        &self.window
    }

    /// The slope and height buffer the water reads.
    pub fn slope_view(&self) -> &wgpu::TextureView {
        &self.slope
    }

    /// The sampler the water reads it with.
    pub fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    /// Starts `stamp` (ignored when ripples are not enabled).
    pub fn spawn(&self, stamp: Stamp) {
        if self.enabled {
            self.state.lock().unwrap_or_else(|e| e.into_inner()).particles.spawn(stamp);
        }
    }

    /// The frame to record in `window`: the particles aged by the real time
    /// since the last call ([`MAX_FRAME_DT`] at most).
    pub fn frame(&self, window: &Window) -> Frame {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let dt = s.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(MAX_FRAME_DT));
        s.particles.advance(dt);
        let particles = s.particles.gpu();
        Frame { window: window.block(!particles.is_empty()), particles }
    }

    /// Records `frame`'s passes on `encoder`: the window block and the
    /// particles uploaded, the stamp pass into the height buffer, the step
    /// pass into the slope buffer. Nothing when no particle is live (the
    /// window block is still written, off).
    pub fn record(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, frame: &Frame) {
        let staged = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water ripple window"), contents: bytemuck::bytes_of(&frame.window), usage: wgpu::BufferUsages::COPY_SRC });
        encoder.copy_buffer_to_buffer(&staged, 0, &self.window, 0, WINDOW_BYTES);
        if frame.particles.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&frame.particles);
        let staged = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water ripple particles"), contents: bytes, usage: wgpu::BufferUsages::COPY_SRC });
        encoder.copy_buffer_to_buffer(&staged, 0, &self.instances, 0, bytes.len() as u64);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water ripple stamp"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.height,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("water ripple stamp").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.stamp_pipeline);
            pass.set_bind_group(0, &self.stamp_group, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..bytes.len() as u64));
            pass.draw(0..6, 0..frame.particles.len() as u32);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("water ripple step"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.slope,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 0.0 }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: gfx::timing::pass_stamps("water ripple step").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.step_pipeline);
        pass.set_bind_group(0, &self.step_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "ripple_tests.rs"]
mod tests;
