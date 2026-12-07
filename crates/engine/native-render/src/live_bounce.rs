//! The live sun's bounce on the GPU (docs/engine/native-render/lighting/live-bounce.md,
//! "The live sun's bounce"): under Lighting Dynamic, the bundle's first
//! sun's bounce follows the live sun (`sun_live`, which `render.sun`,
//! `sun.*`, Studio's Sun strip and scripts write) with no rebake.
//!
//! [`LiveBounce`] holds a BSP's `.h2lb` on the GPU and one live `ambient`
//! texture per page, which the bundle's Dynamic group binds in place of the
//! baked one ([`crate::program::ProgramSet::install_bundle`]). The view's
//! sun frame ([`crate::gpu::GpuWorld::sun_frame`]) plans one frame's work
//! ([`LiveBounce::plan`], once a frame whatever the views) and records it
//! before the cascades ([`LiveBounce::record`]):
//!
//! | Step | Where |
//! |---|---|
//! | The order, the same as the CPU reference's | `level_packs::live_bounce::Schedule` |
//! | The sun's depth map of the static world, when the sun moved | [`crate::sun_world::SunDepth::record_faces`] |
//! | Relight, bounce, keep, receive | `live_bounce.wgsl` |
//! | Each received page's words into its live `ambient` | a buffer-to-texture copy |
//!
//! The `gi.bounce` param switches it off (the pages go back to the bundle's
//! `ambient`) and `gi.bounce.view` 1 draws the live bounce alone in
//! `ambient`'s place ([`mode`]).
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use level_packs::live_bounce::{self as file, Mode, Schedule, Work};

use crate::sun_world::SunGeometry;

/// The sun map's edge in texels.
pub const MAP_EDGE: u32 = 2048;
/// The sun map's format.
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Words a row of a page's output is padded to: 256 bytes, the copy's
/// row alignment.
const ROW_WORDS: u32 = 64;
/// The 1D passes' workgroup.
const GROUP: u32 = 64;
/// The receive pass's workgroup edge.
const TILE: u32 = 8;
/// The params block's bytes (`Params` in `live_bounce.wgsl`).
const PARAMS_BYTES: u64 = 112;
/// A page block's bytes (`Page`).
const PAGE_BYTES: u64 = 64;

const WGSL: &str = include_str!("live_bounce.wgsl");

/// `gi.bounce`: 1 on (the default), 0 off.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// `gi.bounce.view`: 0 drawn, 1 the live bounce alone.
static VIEW: AtomicU32 = AtomicU32::new(0);
/// The display frames walked ([`note_frame`]).
static FRAME: AtomicU64 = AtomicU64::new(0);

/// `gi.bounce`: 0 or less off, anything else on.
pub fn set_enabled(v: f32) {
    ENABLED.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `gi.bounce.view`: 1 (from 0.5) the live bounce alone; else drawn.
pub fn set_view(v: f32) {
    VIEW.store(u32::from(v >= 0.5), Ordering::Relaxed);
}

pub fn view() -> f32 {
    VIEW.load(Ordering::Relaxed) as f32
}

/// What the passes write, from the two params.
pub fn mode() -> Mode {
    if !enabled() {
        Mode::Off
    } else if VIEW.load(Ordering::Relaxed) == 1 {
        Mode::Alone
    } else {
        Mode::Drawn
    }
}

/// A frame starts its walk (`frame_graph`): the passes run at most once
/// in it, whatever the views.
pub fn note_frame() {
    FRAME.fetch_add(1, Ordering::Relaxed);
}

/// What `lighting.state` says of the live bounce.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    pub surfels: usize,
    pub links: usize,
    pub pages: usize,
    /// The reference is solved.
    pub live: bool,
    /// The passes have stopped for a still sun.
    pub settled: bool,
    pub mode: Mode,
    /// Sun maps drawn since the install.
    pub maps: u64,
}

/// The last planned frame's status; `None` with no live bounce drawn.
static STATUS: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Option<Status> {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears [`status`]: the BSP that held it went.
pub fn retire() {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A page's live `ambient`: `Rgb9e5Ufloat`, one mip, the bundle page's
/// size, made holding the bundle's level 0. Bound by the Dynamic group in
/// place of the baked layer.
pub fn live_ambient(device: &wgpu::Device, queue: &wgpu::Queue, page: &level_packs::lightmap_bundle::Page) -> Option<(wgpu::Texture, wgpu::TextureView)> {
    let level = page.mips.first()?;
    let (width, height) = (page.width.max(1), page.height.max(1));
    if level.ambient.len() != (width * height) as usize {
        return None;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("live bounce ambient"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgb9e5Ufloat,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = level.ambient.iter().flat_map(|w| w.to_le_bytes()).collect();
    gfx::churn::upload_bytes(bytes.len());
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Some((texture, view))
}

/// One page the passes write: its texels' gathers, the bundle page's baked
/// `ambient` (read), its live one (written) and the bundle page's size.
pub struct PageInput<'a> {
    pub page: &'a file::Page,
    pub baked: wgpu::TextureView,
    pub live: wgpu::Texture,
    pub size: [u32; 2],
}

/// The bundle texels a page's crop covers, `[x, y, w, h]`: the crop's
/// grid rectangle scaled to the bundle page.
pub fn bundle_rect(page: &file::Page, size: [u32; 2]) -> [u32; 4] {
    let [cx, cy, cw, ch] = page.crop;
    let lo = |c: u32, n: u32, g: u32| ((u64::from(c) * u64::from(n)) / u64::from(g.max(1))) as u32;
    let hi = |c: u32, n: u32, g: u32| (((u64::from(c) * u64::from(n)) + u64::from(g.max(1)) - 1) / u64::from(g.max(1))).min(u64::from(n)) as u32;
    let (x0, y0) = (lo(cx, size[0], page.grid[0]), lo(cy, size[1], page.grid[1]));
    let (x1, y1) = (hi(cx + cw, size[0], page.grid[0]), hi(cy + ch, size[1], page.grid[1]));
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

/// The rows of a depth map along a sun towards `to_sun` over the sphere
/// at `centre` of `radius`: x and y in -1..1 across, depth 0 (nearest the
/// sun) to 1, the fourth row `(0, 0, 0, 1)`.
pub fn map_rows(to_sun: [f32; 3], centre: [f32; 3], radius: f32) -> [[f32; 4]; 4] {
    let (u, v, w) = crate::sun_world::light_axes(to_sun);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let r = radius.max(1e-3);
    let row = |a: [f32; 3], s: f32, o: f32| [a[0] * s, a[1] * s, a[2] * s, o];
    [
        row(u, 1.0 / r, -dot(u, centre) / r),
        row(v, 1.0 / r, -dot(v, centre) / r),
        row(w, 0.5 / r, (r - dot(w, centre)) * 0.5 / r),
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The params block's bytes.
fn params_bytes(work: &Work, k: [f32; 3], rows: &[[f32; 4]; 4], radius: f32, surfels: u32) -> Vec<u8> {
    let texel = 2.0 * radius / MAP_EDGE as f32;
    let (stride, slice) = if work.full_passes > 0 { (1, 0) } else { work.bounce.unwrap_or((1, 0)) };
    let s = work.scale;
    let f: [[f32; 4]; 6] = [
        [work.to_sun[0], work.to_sun[1], work.to_sun[2], 0.0],
        [k[0] * s, k[1] * s, k[2] * s, 0.0],
        rows[0],
        rows[1],
        rows[2],
        [MAP_EDGE as f32, 1.5 * texel, 1.0 / MAP_EDGE as f32, 0.0],
    ];
    let mut out: Vec<u8> = f.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
    for c in [surfels, stride, slice, work.mode.word()] {
        out.extend_from_slice(&c.to_le_bytes());
    }
    debug_assert_eq!(out.len() as u64, PARAMS_BYTES);
    out
}

/// One frame's planned work ([`LiveBounce::plan`]).
pub struct Planned {
    work: Work,
    rows: [[f32; 4]; 4],
}

struct GpuPage {
    group: wgpu::BindGroup,
    live: wgpu::Texture,
    rect: [u32; 4],
    /// The page's first word in the output.
    first: u32,
    /// Words a row.
    row: u32,
}

struct State {
    schedule: Schedule,
    /// The frame last planned ([`FRAME`]).
    planned: Option<u64>,
    /// Where the sun map was last drawn towards.
    map: Option<[f32; 3]>,
    maps: u64,
}

/// A BSP's live bounce on the GPU.
pub struct LiveBounce {
    device: wgpu::Device,
    to_sun: [f32; 3],
    k: [f32; 3],
    surfels: u32,
    links: usize,
    centre: [f32; 3],
    radius: f32,
    state: Mutex<State>,
    params: wgpu::Buffer,
    shared: wgpu::BindGroup,
    words: wgpu::Buffer,
    pages: Vec<GpuPage>,
    relight: wgpu::ComputePipeline,
    bounce: wgpu::ComputePipeline,
    keep: wgpu::ComputePipeline,
    receive: wgpu::ComputePipeline,
    map: wgpu::TextureView,
    depth: crate::sun_world::SunDepth,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn uniform(binding: u32, size: u64) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: std::num::NonZeroU64::new(size) },
        count: None,
    }
}

fn texture(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn buffer(device: &wgpu::Device, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    // A storage binding may not be empty.
    let padded;
    let contents = if bytes.len() < 16 {
        padded = [bytes, &[0u8; 16][..16 - bytes.len()]].concat();
        &padded[..]
    } else {
        bytes
    };
    gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
}

impl LiveBounce {
    /// `lb` on the GPU over `pages` (each with its texels' gathers, its
    /// bundle page's baked and live `ambient`). Refused when it has no
    /// surfel or no page, or a buffer is over the device's storage binding.
    pub fn new(device: &wgpu::Device, lb: &file::LiveBounce, pages: Vec<PageInput<'_>>) -> Result<Self, String> {
        let n = lb.surfels.len();
        if n == 0 || pages.is_empty() {
            return Err("the live bounce has no surfel or no page the bundle draws".into());
        }
        let [lo, hi] = lb.bounds().ok_or("no surfel")?;
        let centre = std::array::from_fn(|i| 0.5 * (lo[i] + hi[i]));
        let radius = 0.5 * (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt() + 1.0;
        let surfel_bytes: Vec<u8> = lb
            .surfels
            .iter()
            .flat_map(|s| {
                let w = if s.lit { 1.0f32 } else { 0.0 };
                [s.position[0], s.position[1], s.position[2], w, s.normal[0], s.normal[1], s.normal[2], 0.0, s.rho[0], s.rho[1], s.rho[2], 0.0]
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        let graph: Vec<u8> = lb.offsets.iter().chain(&lb.links).flat_map(|w| w.to_le_bytes()).collect();
        let read = wgpu::BufferUsages::STORAGE;
        let surfels = buffer(device, "live bounce surfels", &surfel_bytes, read);
        let graph = buffer(device, "live bounce links", &graph, read);
        let radiance = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce radiance"),
            size: 16 * n as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let indirect = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce indirect"),
            size: 32 * n as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        // The gathers' rows and words, then every page's texels one after
        // another, and each page's words' place in the output.
        let first_word = lb.gathers.len() as u32;
        let mut gather_words: Vec<u32> = lb.gathers.iter().chain(&lb.gather_words).copied().collect();
        let mut placed = Vec::with_capacity(pages.len());
        let mut words = 0u32;
        for p in &pages {
            let first_texel = gather_words.len() as u32;
            gather_words.extend_from_slice(&p.page.texels);
            let rect = bundle_rect(p.page, p.size);
            let row = rect[2].div_ceil(ROW_WORDS) * ROW_WORDS;
            placed.push((first_texel, words, row, rect));
            words += row * rect[3];
        }
        let gather_bytes: Vec<u8> = gather_words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let limit = u64::from(device.limits().max_storage_buffer_binding_size);
        if gather_bytes.len() as u64 > limit || graph.size() > limit {
            return Err(format!("the live bounce's gathers or links are over the device's {limit} byte storage binding"));
        }
        let gather_buffer = buffer(device, "live bounce gathers", &gather_bytes, read);
        let words_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce words"),
            size: 4 * u64::from(words.max(4)),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce params"),
            size: PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let map_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("live bounce sun map"),
            size: wgpu::Extent3d { width: MAP_EDGE, height: MAP_EDGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MAP_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let map = map_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shared_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("live bounce"),
            entries: &[
                uniform(0, PARAMS_BYTES),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(4, false),
                storage(5, true),
                storage(6, false),
                texture(7, wgpu::TextureSampleType::Depth),
            ],
        });
        let page_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("live bounce page"),
            entries: &[uniform(0, PAGE_BYTES), texture(1, wgpu::TextureSampleType::Float { filterable: true })],
        });
        let shared = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("live bounce"),
            layout: &shared_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: surfels.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: graph.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: radiance.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: indirect.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: gather_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: words_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&map) },
            ],
        });
        let gpu_pages = pages
            .into_iter()
            .zip(placed)
            .map(|(p, (first_texel, first, row, rect))| {
                let c = p.page.crop;
                let block: [u32; 16] = [
                    rect[0], rect[1], rect[2], rect[3],
                    p.size[0], p.size[1], p.page.grid[0], p.page.grid[1],
                    c[0], c[1], c[2], c[3],
                    first_texel, first, row, first_word,
                ];
                let bytes: Vec<u8> = block.iter().flat_map(|w| w.to_le_bytes()).collect();
                let ubo = buffer(device, "live bounce page", &bytes, wgpu::BufferUsages::UNIFORM);
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("live bounce page"),
                    layout: &page_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: ubo.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&p.baked) },
                    ],
                });
                GpuPage { group, live: p.live, rect, first, row }
            })
            .collect();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("live bounce"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let one = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("live bounce"),
            bind_group_layouts: &[Some(&shared_layout)],
            immediate_size: 0,
        });
        let two = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("live bounce receive"),
            bind_group_layouts: &[Some(&shared_layout), Some(&page_layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &'static str, layout: &wgpu::PipelineLayout| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Ok(Self {
            device: device.clone(),
            to_sun: lb.to_sun,
            k: lb.k,
            surfels: n as u32,
            links: lb.links.len(),
            centre,
            radius,
            state: Mutex::new(State { schedule: Schedule::new(), planned: None, map: None, maps: 0 }),
            params,
            shared,
            words: words_buffer,
            pages: gpu_pages,
            relight: pipeline("cs_relight", &one),
            bounce: pipeline("cs_bounce", &one),
            keep: pipeline("cs_keep", &one),
            receive: pipeline("cs_receive", &two),
            map,
            depth: crate::sun_world::SunDepth::new(device),
        })
    }

    /// This frame's work for the live sun `to_sun` at strength `scale`,
    /// with the params write to run ahead of [`Self::record`]: `None` when
    /// the frame was planned already (a second view) or has nothing to do.
    pub fn plan(&self, to_sun: [f32; 3], scale: f32) -> Option<(Planned, (wgpu::Buffer, u64, Vec<u8>))> {
        let frame = FRAME.load(Ordering::Relaxed);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.planned == Some(frame) {
            return None;
        }
        state.planned = Some(frame);
        let mode = mode();
        let work = state.schedule.next(self.to_sun, to_sun, scale, mode);
        if let Some(dir) = work.sun_map {
            state.map = Some(dir);
            state.maps += 1;
        }
        *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Status {
            surfels: self.surfels as usize,
            links: self.links,
            pages: self.pages.len(),
            live: state.schedule.live(),
            settled: state.schedule.settled(),
            mode,
            maps: state.maps,
        });
        if work.is_idle() {
            return None;
        }
        let rows = map_rows(state.map.unwrap_or(work.to_sun), self.centre, self.radius);
        let bytes = params_bytes(&work, self.k, &rows, self.radius, self.surfels);
        Some((Planned { work, rows }, (self.params.clone(), 0, bytes)))
    }

    /// Records `planned`: the sun map of the static `world` when the sun
    /// moved, the passes, then each received page's copy into its live
    /// `ambient`.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, planned: &Planned, world: &SunGeometry) {
        let w = &planned.work;
        if w.sun_map.is_some() {
            self.depth.record_faces(&self.device, encoder, &[(&self.map, planned.rows)], world, &[]);
        }
        let received: Vec<&GpuPage> = match w.receive {
            Some((stride, slice)) => self.pages.iter().skip(slice as usize).step_by(stride.max(1) as usize).filter(|p| p.rect[2] > 0 && p.rect[3] > 0).collect(),
            None => Vec::new(),
        };
        let all = self.surfels.div_ceil(GROUP);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("live bounce"),
                timestamp_writes: gfx::timing::pass_stamps("live bounce").compute(),
            });
            let mut run = |pipeline: &wgpu::ComputePipeline, groups: u32| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.shared, &[]);
                pass.dispatch_workgroups(groups, 1, 1);
            };
            for _ in 0..w.full_passes {
                run(&self.relight, all);
                run(&self.bounce, all);
            }
            if w.keep_reference {
                run(&self.keep, all);
            }
            if let Some((stride, _)) = w.bounce {
                run(&self.relight, all);
                run(&self.bounce, self.surfels.div_ceil(stride.max(1)).div_ceil(GROUP));
            }
            for p in &received {
                pass.set_pipeline(&self.receive);
                pass.set_bind_group(0, &self.shared, &[]);
                pass.set_bind_group(1, &p.group, &[]);
                pass.dispatch_workgroups(p.rect[2].div_ceil(TILE), p.rect[3].div_ceil(TILE), 1);
            }
        }
        for p in &received {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.words,
                    layout: wgpu::TexelCopyBufferLayout { offset: 4 * u64::from(p.first), bytes_per_row: Some(4 * p.row), rows_per_image: Some(p.rect[3]) },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &p.live,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: p.rect[0], y: p.rect[1], z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: p.rect[2], height: p.rect[3], depth_or_array_layers: 1 },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_passes_validate() {
        shaders::validate(WGSL).expect("live bounce WGSL");
    }

    #[test]
    fn a_crop_scales_to_the_bundle_page() {
        let page = file::Page { page: 0, grid: [8, 4], crop: [1, 1, 3, 2], texels: vec![file::NO_GATHER; 6] };
        assert_eq!(bundle_rect(&page, [8, 4]), [1, 1, 3, 2]);
        assert_eq!(bundle_rect(&page, [16, 8]), [2, 2, 6, 4], "a 2x bundle doubles it");
        assert_eq!(bundle_rect(&page, [4, 2]), [0, 0, 2, 2], "a smaller page covers every texel it touches");
    }

    #[test]
    fn the_sun_map_holds_the_sphere_with_the_sun_at_depth_0() {
        let (centre, radius) = ([10.0, -4.0, 2.0], 50.0);
        let to_sun = [0.3, -0.2, 0.93f32];
        let l = (to_sun.iter().map(|x| x * x).sum::<f32>()).sqrt();
        let to_sun = to_sun.map(|x| x / l);
        let rows = map_rows(to_sun, centre, radius);
        let at = |p: [f32; 3]| rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
        let c = at(centre);
        assert!(c[0].abs() < 1e-5 && c[1].abs() < 1e-5 && (c[2] - 0.5).abs() < 1e-5);
        let sunward = at(std::array::from_fn(|i| centre[i] + to_sun[i] * radius));
        assert!(sunward[2].abs() < 1e-4, "nearest the sun is depth 0: {sunward:?}");
        let away = at(std::array::from_fn(|i| centre[i] - to_sun[i] * radius));
        assert!((away[2] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_params_block_is_the_shaders_size_and_reads_the_slice() {
        let work = Work { to_sun: [0.0, 0.0, 1.0], scale: 0.5, bounce: Some((4, 3)), mode: Mode::Alone, ..Work::default() };
        let rows = map_rows([0.0, 0.0, 1.0], [0.0; 3], 10.0);
        let b = params_bytes(&work, [2.0, 4.0, 6.0], &rows, 10.0, 99);
        assert_eq!(b.len() as u64, PARAMS_BYTES);
        let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        let u = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([f(4), f(5), f(6)], [1.0, 2.0, 3.0], "k times the strength");
        assert_eq!([u(24), u(25), u(26), u(27)], [99, 4, 3, 1]);
        let reference = Work { full_passes: 4, bounce: Some((4, 3)), ..work };
        let b = params_bytes(&reference, [1.0; 3], &rows, 10.0, 99);
        let u = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([u(25), u(26)], [1, 0], "the reference's passes bounce every surfel");
    }

    #[test]
    fn the_params_pick_the_mode() {
        set_enabled(1.0);
        set_view(0.0);
        assert_eq!(mode(), Mode::Drawn);
        set_view(1.0);
        assert_eq!(mode(), Mode::Alone);
        set_enabled(0.0);
        assert_eq!(mode(), Mode::Off, "off wins over the view");
        set_enabled(1.0);
        set_view(0.0);
    }
}
