//! The volumetrics' passes on the GPU (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts"; the CPU side is [`crate::volumes`]): the grid's
//! textures and pipelines, kept across frames a device, and one view's
//! commands ([`Volumes::encode`]).
//!
//! | Texture | Format | Size |
//! |---|---|---|
//! | Scattering, two (this frame's and last frame's, the history) | `Rgba16Float`, rgb in-scatter, a extinction | the grid |
//! | Integrated | `Rgba16Float`, rgb in-scatter to the slice's far side, a transmittance | the grid |
//!
//! A flat view builds its grid every frame. In a two-eye draw the first
//! eye's walk builds one grid over both eyes' cover and the second reads
//! it ([`crate::immersive::WalkEyes::draw`]); each eye's apply pass reads
//! the grid through its own lens.

use std::sync::{Arc, Mutex};

use wgpu::util::DeviceExt;

use crate::volumes::{self, ApplyBlock, GridBlock, GridCamera, Inputs, Status, VolLight};

const WGSL: &str = include_str!("volumes.wgsl");
/// The group the local lights' shadows sit in, at bindings 0 to 3.
const LOCAL_GROUP: u32 = 1;
/// The inject and integrate passes' workgroup edge.
const TILE: u32 = 8;

/// The module's source: `volumes.wgsl` and the local lights' lookup
/// (`shaders::psh::LOCAL_SHADOW_WGSL`) in [`LOCAL_GROUP`].
pub fn source() -> String {
    format!("{WGSL}\n{}", shaders::psh::local_shadow_wgsl_at(LOCAL_GROUP, [0, 1, 2, 3]))
}

/// The commands of one view's grid and apply pass.
pub type Commands = Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>;

struct Textures {
    size: [u32; 3],
    scatter: [wgpu::TextureView; 2],
    integrated: wgpu::TextureView,
}

impl Textures {
    fn new(device: &wgpu::Device, size: [u32; 3]) -> Self {
        let make = |label| {
            gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: volumes::FORMAT,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            size,
            scatter: [make("volumes scattering a"), make("volumes scattering b")],
            integrated: make("volumes integrated"),
        }
    }

    fn bytes(&self) -> u64 {
        3 * u64::from(self.size[0]) * u64::from(self.size[1]) * u64::from(self.size[2]) * 8
    }
}

/// One view's grid, kept for its history.
struct Grid {
    textures: Textures,
    /// The scattering texture the last build wrote.
    current: usize,
    /// Builds so far: the jitter's count.
    builds: u64,
    /// The lens of the last build.
    camera: Option<GridCamera>,
    /// The grid's block, rewritten in place by each build; a second eye's
    /// apply pass reads the last build's.
    block: wgpu::Buffer,
    /// The apply pass's block, rewritten in place ahead of each apply.
    apply: wgpu::Buffer,
    /// The two-eye draw the last build was for.
    draw: Option<u64>,
    /// The groups made over the kept textures and blocks, by what else
    /// they bind; dropped with the textures ([`Groups`]).
    groups: Groups,
}

/// Inject groups by the scattering texture read and the sun's, the far
/// map's and the cloud map's bindings.
type InjectKey = (usize, Option<(wgpu::Buffer, wgpu::TextureView)>, Option<wgpu::TextureView>, Option<wgpu::TextureView>);

/// A grid's bind groups, kept across frames: each is made once for what it
/// binds, so a settled view makes no group a frame
/// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
#[derive(Default)]
struct Groups {
    inject: Vec<(InjectKey, wgpu::BindGroup)>,
    /// By the local lights' publication ([`crate::local_shadows::Published::generation`]).
    local: Vec<(Option<u64>, wgpu::BindGroup)>,
    /// By the scattering texture written.
    integrate: [Option<wgpu::BindGroup>; 2],
    /// By the apply pipeline's format, the depth texture and the aerial
    /// LUT, with the depth view made for them.
    apply: Vec<((wgpu::TextureFormat, wgpu::Texture, Option<wgpu::TextureView>), (wgpu::TextureView, wgpu::BindGroup))>,
}

/// Entries a keyed group list keeps (the oldest goes first).
const KEPT_GROUPS: usize = 4;

/// The group of `list` made for `key`, made by `make` when there is none.
fn kept<K: PartialEq, V: Clone>(list: &mut Vec<(K, V)>, key: K, make: impl FnOnce() -> V) -> V {
    if let Some((_, v)) = list.iter().find(|(k, _)| *k == key) {
        return v.clone();
    }
    let v = make();
    if list.len() == KEPT_GROUPS {
        list.remove(0);
    }
    list.push((key, v.clone()));
    v
}

impl Grid {
    fn new(device: &wgpu::Device, size: [u32; 3]) -> Self {
        let uniform = |label, size: usize| {
            gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Grid {
            textures: Textures::new(device, size),
            current: 0,
            builds: 0,
            camera: None,
            block: uniform("volumes grid", std::mem::size_of::<GridBlock>()),
            apply: uniform("volumes apply", std::mem::size_of::<ApplyBlock>()),
            draw: None,
            groups: Groups::default(),
        }
    }
}

/// Stand-ins for what a frame may not have: neutral where read.
struct Fallbacks {
    sun_block: wgpu::Buffer,
    depth: wgpu::TextureView,
    depth_array: wgpu::TextureView,
    cloud: wgpu::TextureView,
    aerial: wgpu::TextureView,
    local_lights: wgpu::Buffer,
    local_faces: wgpu::Buffer,
}

impl Fallbacks {
    fn new(device: &wgpu::Device) -> Self {
        let texture = |label, format, dimension, view: Option<wgpu::TextureViewDimension>| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor { dimension: view, ..Default::default() })
        };
        let zeros = |label, size: u64, usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: &vec![0u8; size as usize], usage })
        };
        use wgpu::{TextureDimension as D, TextureFormat as F};
        Self {
            sun_block: zeros("volumes no sun", std::mem::size_of::<crate::sun_world::SunBlock>() as u64, wgpu::BufferUsages::UNIFORM),
            depth: texture("volumes no map", F::Depth32Float, D::D2, None),
            depth_array: texture("volumes no cascades", F::Depth32Float, D::D2, Some(wgpu::TextureViewDimension::D2Array)),
            // Zero optical depth: the sun unclouded.
            cloud: texture("volumes no cloud map", F::R16Float, D::D2, None),
            // Zero in-scatter, zero opacity: clear air.
            aerial: texture("volumes no aerial LUT", volumes::FORMAT, D::D3, None),
            local_lights: zeros("volumes no local lights", 32, wgpu::BufferUsages::STORAGE),
            local_faces: zeros("volumes no local faces", 80, wgpu::BufferUsages::STORAGE),
        }
    }
}

/// A device's pipelines, samplers, stand-ins and grids.
pub struct Volumes {
    inject: wgpu::ComputePipeline,
    integrate: wgpu::ComputePipeline,
    module: wgpu::ShaderModule,
    applies: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    fallbacks: Fallbacks,
    grids: Vec<(u8, Grid)>,
}

/// Each device's [`Volumes`], made at first use.
static SHARED: Mutex<Vec<(wgpu::Device, Arc<Mutex<Volumes>>)>> = Mutex::new(Vec::new());

pub(crate) fn shared_for(device: &wgpu::Device) -> Arc<Mutex<Volumes>> {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(v);
    }
    let made = Arc::new(Mutex::new(Volumes::new(device)));
    all.push((device.clone(), Arc::clone(&made)));
    made
}

/// The grids' bytes on every device, for `render.stats`' budget.
pub fn bytes() -> u64 {
    let all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .map(|(_, v)| v.lock().unwrap_or_else(|e| e.into_inner()).grids.iter().map(|(_, g)| g.textures.bytes()).sum::<u64>())
        .sum()
}

/// What one view's stage hands [`Volumes::encode`].
pub struct ViewWork<'a> {
    pub colour: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub depth: &'a wgpu::TextureView,
    pub size: (u32, u32),
    /// The view's rectangle in the scene's texels.
    pub rect: [f32; 4],
    /// The game view, which keeps the grid.
    pub view: u8,
    /// The view's own lens and its far plane.
    pub lens: GridCamera,
    pub far: f32,
    /// The grid's lens: the view's, or a two-eye draw's cover.
    pub grid: GridCamera,
    /// The two-eye draw in progress.
    pub draw: Option<u64>,
    /// The frame is a cut: last frame's grid is not this one's history.
    pub cut: bool,
    /// The chosen lights' records and their handles (for the local shadows).
    pub lights: &'a [(u32, frame_scene::Light)],
}

impl Volumes {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volumes"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let compute = |entry: &'static str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("volumes linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("volumes compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        Self {
            inject: compute("cs_inject"),
            integrate: compute("cs_integrate"),
            module,
            applies: Vec::new(),
            linear,
            compare,
            fallbacks: Fallbacks::new(device),
            grids: Vec::new(),
        }
    }

    fn apply_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.applies.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        // scene * T + L: the source's alpha is the transmittance; the
        // scene's own alpha is kept.
        let colour = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::SrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let alpha = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("volumes apply"),
            layout: None,
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs_apply"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState { color: colour, alpha }), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.applies.push((format, pipeline.clone()));
        pipeline
    }

    /// The commands that build `w.view`'s grid (unless this two-eye draw
    /// built it already) and composite it over `w.colour`, and whether they
    /// build it. `None` when the rectangle holds no texel or the depth has
    /// no depth aspect.
    ///
    /// The grid's and the apply pass's blocks are the grid's own buffers,
    /// rewritten in place: `stage` stages their bytes (the submission's
    /// upload ring) and the commands copy them in ahead of the passes, so
    /// each view and each eye reads its own in record order. The groups
    /// are kept (`Groups`): a settled view makes no buffer and no group
    /// a frame (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        w: &ViewWork<'_>,
        stage: &dyn Fn(&[u8]) -> (wgpu::Buffer, u64),
    ) -> Option<(Commands, bool)> {
        let depth_texture = w.depth.texture();
        if !depth_texture.format().has_depth_aspect() || w.size.0 == 0 || w.size.1 == 0 {
            return None;
        }
        let x0 = w.rect[0].floor().max(0.0) as u32;
        let y0 = w.rect[1].floor().max(0.0) as u32;
        let x1 = ((w.rect[0] + w.rect[2]).ceil().max(0.0) as u32).min(w.size.0);
        let y1 = ((w.rect[1] + w.rect[3]).ceil().max(0.0) as u32).min(w.size.1);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let apply = self.apply_pipeline(device, w.format);
        let size = volumes::grid_size(&w.grid);
        let at = match self.grids.iter().position(|(v, _)| *v == w.view) {
            Some(at) => at,
            None => {
                self.grids.push((w.view, Grid::new(device, size)));
                self.grids.len() - 1
            }
        };
        let dials = volumes::dials();
        let aerial = volumes::aerial(device);
        let to_sun = crate::glamour::sun();
        // A two-eye draw's second walk reads the grid the first built.
        let built = w.draw.is_some() && self.grids[at].1.draw == w.draw && self.grids[at].1.builds > 0;
        // Staged bytes for a kept block: (source, offset, block, length).
        type Staged = (wgpu::Buffer, u64, wgpu::Buffer, u64);
        let mut build: Option<(Staged, wgpu::BindGroup, wgpu::BindGroup, wgpu::BindGroup, [u32; 3])> = None;
        let mut status = None;
        if !built {
            let grid = &mut self.grids[at].1;
            if grid.textures.size != size {
                grid.textures = Textures::new(device, size);
                grid.camera = None;
                grid.groups = Groups::default();
            }
            let prev = grid.camera.filter(|_| !w.cut && dials.history > 0.0 && grid.builds > 0);
            let sun = crate::sun_world::registered(device);
            let local = crate::local_shadows::published(device);
            let lights: Vec<VolLight> = w
                .lights
                .iter()
                .filter_map(|(handle, light)| volumes::light_of(light, local.as_ref().and_then(|p| p.slot(*handle))))
                .take(volumes::MAX_LIGHTS)
                .collect();
            let cloud = volumes::cloud_shadow(device);
            let inputs = Inputs {
                dials,
                to_sun,
                cascades: sun.is_some() && crate::sun_world::cascades_live(),
                live: volumes::live_sun(device),
                strength: crate::sun_live::scale(),
                cloud: cloud.clone(),
                local: local.is_some(),
                lights,
            };
            let block: GridBlock = volumes::grid_block(&w.grid, size, grid.builds, prev.as_ref(), &inputs);
            let bytes = bytemuck::bytes_of(&block);
            let (src, src_at) = stage(bytes);
            let copy = (src, src_at, grid.block.clone(), bytes.len() as u64);
            let (read, write) = (grid.current, 1 - grid.current);
            let far = inputs.live.as_ref().and_then(|l| l.far.as_ref()).map(|f| f.view.clone());
            let f = &self.fallbacks;
            let (inject, integrate, linear, compare) = (&self.inject, &self.integrate, &self.linear, &self.compare);
            let textures = &grid.textures;
            let buffer = &grid.block;
            let inject_key: InjectKey = (
                read,
                sun.as_ref().map(|s| (s.block.clone(), s.map.clone())),
                far.clone(),
                cloud.as_ref().map(|c| c.view.clone()),
            );
            let inject_group = kept(&mut grid.groups.inject, inject_key, || {
                gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("volumes inject"),
                    layout: &inject.get_bind_group_layout(0),
                    entries: &[
                        entry(0, buffer.as_entire_binding()),
                        entry(1, wgpu::BindingResource::TextureView(&textures.scatter[read])),
                        entry(2, wgpu::BindingResource::TextureView(&textures.scatter[write])),
                        entry(3, wgpu::BindingResource::Sampler(linear)),
                        entry(4, sun.as_ref().map_or(f.sun_block.as_entire_binding(), |s| s.block.as_entire_binding())),
                        entry(5, wgpu::BindingResource::TextureView(sun.as_ref().map_or(&f.depth_array, |s| &s.map))),
                        entry(6, wgpu::BindingResource::Sampler(compare)),
                        entry(7, wgpu::BindingResource::TextureView(far.as_ref().unwrap_or(&f.depth))),
                        entry(8, wgpu::BindingResource::TextureView(cloud.as_ref().map_or(&f.cloud, |c| &c.view))),
                    ],
                })
            });
            let local_group = kept(&mut grid.groups.local, local.as_ref().map(|p| p.generation), || {
                gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("volumes local shadows"),
                    layout: &inject.get_bind_group_layout(LOCAL_GROUP),
                    entries: &match &local {
                        Some(p) => [
                            entry(0, p.lights.as_entire_binding()),
                            entry(1, p.faces.as_entire_binding()),
                            entry(2, wgpu::BindingResource::TextureView(&p.map)),
                            entry(3, wgpu::BindingResource::Sampler(&p.compare)),
                        ],
                        None => [
                            entry(0, f.local_lights.as_entire_binding()),
                            entry(1, f.local_faces.as_entire_binding()),
                            entry(2, wgpu::BindingResource::TextureView(&f.depth_array)),
                            entry(3, wgpu::BindingResource::Sampler(compare)),
                        ],
                    },
                })
            });
            let integrate_group = grid.groups.integrate[write]
                .get_or_insert_with(|| {
                    gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                        label: Some("volumes integrate"),
                        layout: &integrate.get_bind_group_layout(0),
                        entries: &[
                            entry(0, buffer.as_entire_binding()),
                            entry(9, wgpu::BindingResource::TextureView(&textures.scatter[write])),
                            entry(10, wgpu::BindingResource::TextureView(&textures.integrated)),
                        ],
                    })
                })
                .clone();
            status = Some(Status {
                grid: size,
                grids: 0,
                lights: block.size[3],
                history: prev.is_some(),
                sun: block.sun[3] > 0.5,
                far_map: block.sun_colour[3] > 0.5,
                aerial: aerial.is_some(),
                cloud_shadow: cloud.is_some(),
                vr: w.draw.is_some(),
            });
            grid.current = write;
            grid.builds += 1;
            grid.camera = Some(w.grid);
            grid.draw = w.draw;
            build = Some((copy, inject_group, local_group, integrate_group, size));
        }
        let linear = &self.linear;
        let grid = &mut self.grids[at].1;
        let frame = grid.builds;
        let apply_block: ApplyBlock = volumes::apply_block(&w.lens, w.far, w.rect, aerial.as_ref(), to_sun, frame);
        let bytes = bytemuck::bytes_of(&apply_block);
        let (src, src_at) = stage(bytes);
        let apply_copy: Staged = (src, src_at, grid.apply.clone(), bytes.len() as u64);
        let (grid_buffer, apply_buffer, integrated) = (&grid.block, &grid.apply, &grid.textures.integrated);
        let aerial_view = aerial.as_ref().map(|a| a.view.clone());
        let fallback_aerial = &self.fallbacks.aerial;
        let apply_group = kept(&mut grid.groups.apply, (w.format, depth_texture.clone(), aerial_view.clone()), || {
            let depth_only = depth_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("volumes depth"),
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            });
            let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some("volumes apply"),
                layout: &apply.get_bind_group_layout(0),
                entries: &[
                    entry(0, grid_buffer.as_entire_binding()),
                    entry(3, wgpu::BindingResource::Sampler(linear)),
                    entry(11, apply_buffer.as_entire_binding()),
                    entry(12, wgpu::BindingResource::TextureView(&depth_only)),
                    entry(13, wgpu::BindingResource::TextureView(integrated)),
                    entry(14, wgpu::BindingResource::TextureView(aerial_view.as_ref().unwrap_or(fallback_aerial))),
                ],
            });
            (depth_only, group)
        })
        .1;
        volumes::note_drawn(w.view, status);
        let (inject, integrate, colour) = (self.inject.clone(), self.integrate.clone(), w.colour.clone());
        let builds = build.is_some();
        let commands: Commands = Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            // The blocks first, in record order: this view's (or eye's)
            // bytes land before its passes and after any earlier view's.
            if let Some(((src, from, dst, len), ..)) = &build {
                encoder.copy_buffer_to_buffer(src, *from, dst, 0, *len);
            }
            let (src, from, dst, len) = &apply_copy;
            encoder.copy_buffer_to_buffer(src, *from, dst, 0, *len);
            if let Some((_, inject_group, local_group, integrate_group, size)) = &build {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("volumes"),
                    timestamp_writes: gfx::timing::pass_stamps("volumes grid").compute(),
                });
                pass.set_pipeline(&inject);
                pass.set_bind_group(0, inject_group, &[]);
                pass.set_bind_group(LOCAL_GROUP, local_group, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(TILE), size[1].div_ceil(TILE), size[2]);
                pass.set_pipeline(&integrate);
                pass.set_bind_group(0, integrate_group, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(TILE), size[1].div_ceil(TILE), 1);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("volumes apply"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("volumes apply").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_pipeline(&apply);
            pass.set_bind_group(0, &apply_group, &[]);
            pass.draw(0..3, 0..1);
        });
        Some((commands, builds))
    }
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}
