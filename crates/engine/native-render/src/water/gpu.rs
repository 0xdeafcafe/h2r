//! The water's GPU side (docs/engine/native-render/water.md, "Drawing"):
//! each surface tessellated into its own buffers, each look's maps made
//! textures (arrays and the cube split out of their stacked pack
//! textures), and a view's draw: the scene's colour and depth copied for
//! the refraction, then every surface drawn over the view's colour,
//! depth tested and written.
//!
//! | Group | Bindings |
//! |---|---|
//! | 0 | the view block (`family::frame_bytes`), then the adapter's view block at [`VIEW_BINDING`] (its dynamic lights, written each draw), then the ripples from [`RIPPLE_BINDING`] (window block, slope buffer, sampler) and optional sun block, depth array and comparison sampler |
//! | 1 | the look block ([`super::look_block`]), the seven maps, the wrap and clamp samplers, then the adapter's light from [`LIGHT_BINDING`] |
//! | 2 | the frame's reflections (`shaders::psh::ssr::GROUP`, `frame_graph::reflections::group_for`) |
//! | 3 | the scene's colour and depth copies |

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use level_packs::texture_pack::{Pack as TexturePack, Texture};
use level_packs::water_pack::{Layout, MapRef, Pack, map};
use gfx::external::ExternalAttachments;
use wgpu::util::DeviceExt as _;

use super::{GpuVertex, LOOK_FLOATS, Light, edges, tessellate};
use crate::world::{Aabb, WaterPlane};

/// The first binding of group 1 the adapter's light takes.
pub const LIGHT_BINDING: u32 = 10;

/// The binding of group 0 the adapter's view block takes ([`Light::view_bytes`]).
pub const VIEW_BINDING: u32 = 1;

/// The first of group 0's three ripple bindings: the window block, the
/// slope and height buffer, its sampler.
pub const RIPPLE_BINDING: u32 = 2;

/// Optional shared sun resources after the ripple sampler.
pub const SUN_BINDING: u32 = RIPPLE_BINDING + 3;

fn sun_entries(sun: super::Sun) -> [wgpu::BindGroupLayoutEntry; 3] {
    let mut entries = crate::sun_world::SunShared::receive_layout_entries();
    for (i, entry) in entries.iter_mut().enumerate() {
        entry.binding = SUN_BINDING + i as u32;
        // The fragment always reads the block for the live direction.
        entry.visibility = match (sun.per_vertex, i) {
            (true, 0) => wgpu::ShaderStages::VERTEX_FRAGMENT,
            (true, _) => wgpu::ShaderStages::VERTEX,
            _ => wgpu::ShaderStages::FRAGMENT,
        };
    }
    entries
}

/// What a light binding holds.
pub enum LightResource {
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Buffer(wgpu::Buffer),
}

/// A surface's tessellated triangles on the GPU.
struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

impl Mesh {
    fn new(device: &wgpu::Device, v: &[GpuVertex], i: &[u32]) -> Self {
        Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water vertices"), contents: bytemuck::cast_slice(v), usage: wgpu::BufferUsages::VERTEX }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water indices"), contents: bytemuck::cast_slice(i), usage: wgpu::BufferUsages::INDEX }),
            count: i.len() as u32,
        }
    }
}

struct Surface {
    /// Remade as the eye moves ([`Water::retessellate`]).
    mesh: Mutex<Mesh>,
    group: wgpu::BindGroup,
    bounds: Aabb,
    /// The surface's look, an index into `looks`.
    look: usize,
}

struct LookState {
    look: level_packs::water_pack::Look,
    uniform: wgpu::Buffer,
    /// The colour map's and the foam maps' curves (0 linear, 1 gamma 2,
    /// 2 sRGB).
    curves: [f32; 2],
}

struct Copies {
    size: wgpu::Extent3d,
    formats: (wgpu::TextureFormat, wgpu::TextureFormat),
    colour: wgpu::Texture,
    depth: wgpu::Texture,
    group: wgpu::BindGroup,
}

/// A level's water, bound.
pub struct Water {
    surfaces: Vec<Surface>,
    looks: Vec<LookState>,
    frame_layout: wgpu::BindGroupLayout,
    look_layout: wgpu::BindGroupLayout,
    scene_layout: wgpu::BindGroupLayout,
    frame: wgpu::Buffer,
    /// The ripple buffers and passes (`super::ripple`); their window block,
    /// slope buffer and sampler are group 0's bindings
    /// [`RIPPLE_BINDING`] to `RIPPLE_BINDING + 2`.
    ripples: Arc<super::ripple::Ripples>,
    /// The pack's ripple definitions, for the adapter's stamps.
    ripple_data: Option<level_packs::water_pack::Ripples>,
    /// The adapter's view block ([`Light::view_bytes`]), group 0.
    view_block: wgpu::Buffer,
    frame_group: Mutex<crate::sun_world::Keyed<wgpu::BindGroup>>,
    sun: Option<super::Sun>,
    source: String,
    pipelines: Mutex<HashMap<(wgpu::TextureFormat, wgpu::TextureFormat), Arc<wgpu::RenderPipeline>>>,
    copies: Mutex<Option<Copies>>,
    planes: Vec<WaterPlane>,
    mirror_bounds: Vec<Aabb>,
    /// The pack's surfaces, in `surfaces`' order, for [`Self::retessellate`].
    sources: Vec<level_packs::water_pack::Surface>,
    /// The eye the surfaces were last tessellated for; none: every edge
    /// is unsplit.
    eye: Mutex<Option<[f32; 3]>>,
    /// The level's underwater settings ([`super::under::select`]).
    underwater: Vec<level_packs::water_pack::Underwater>,
    /// The full-screen underwater stage.
    under: super::under::Pass,
}

fn curve_of(c: level_packs::texture_pack::Curve) -> f32 {
    use level_packs::texture_pack::Curve;
    match c {
        Curve::Linear => 0.0,
        Curve::Gamma2 => 1.0,
        Curve::Srgb => 2.0,
    }
}

/// A texture of `layers` slices from `t`'s levels (each level's slices
/// stacked down it), RGBA8, every level the pack holds.
fn layered(device: &wgpu::Device, queue: &wgpu::Queue, t: &Texture, layers: u32, label: &str) -> wgpu::Texture {
    let side = t.width;
    let levels = t.rgba_levels();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side, height: t.height / layers, depth_or_array_layers: layers },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (m, data) in levels.iter().enumerate() {
        let (w, h) = t.level_size(m);
        let slice_h = (h / layers).max(1);
        for k in 0..layers {
            let start = (k * slice_h * w * 4) as usize;
            let len = (slice_h * w * 4) as usize;
            let Some(bytes) = data.get(start..start + len) else { break };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: m as u32, origin: wgpu::Origin3d { x: 0, y: 0, z: k }, aspect: wgpu::TextureAspect::All },
                bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(slice_h) },
                wgpu::Extent3d { width: w, height: slice_h, depth_or_array_layers: 1 },
            );
        }
    }
    tex
}

/// A one-texel texture of `layers` slices holding `texel`.
fn solid(device: &wgpu::Device, queue: &wgpu::Queue, texel: [u8; 4], layers: u32, label: &str) -> wgpu::Texture {
    let t = Texture { key: 0, width: 1, height: layers, format: level_packs::texture_pack::Format::Rgba8, curve: level_packs::texture_pack::Curve::Linear, levels: vec![texel.repeat(layers as usize)] };
    layered(device, queue, &t, layers, label)
}

impl Water {
    /// Binds `pack`'s surfaces and looks: maps from `textures` (a map it
    /// lacks reads a neutral default, logged once), each surface lit by
    /// `light` with the resources `light_for` gives its page.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pack: &Pack,
        textures: Option<&TexturePack>,
        light: &Light,
        light_for: &mut dyn FnMut(i32) -> Vec<LightResource>,
    ) -> Option<Self> {
        if pack.surfaces.is_empty() {
            return None;
        }
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let texture = |binding, dim, stages| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stages,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: dim, multisampled: false },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: vf, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        use wgpu::TextureViewDimension as D;
        let fs = wgpu::ShaderStages::FRAGMENT;
        let mut entries = vec![
            uniform(0, vf),
            texture(1, D::D2Array, vf),
            texture(2, D::D2Array, fs),
            texture(3, D::D2, vf),
            texture(4, D::D2, fs),
            texture(5, D::Cube, fs),
            texture(6, D::D2, fs),
            texture(7, D::D2, fs),
            sampler(8),
            sampler(9),
        ];
        entries.extend(light.entries.iter().cloned());
        let look_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("water look"), entries: &entries });
        let view_entry = wgpu::BindGroupLayoutEntry {
            binding: VIEW_BINDING,
            visibility: vf,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let mut frame_entries = vec![
            uniform(0, vf), view_entry, uniform(RIPPLE_BINDING, vf),
            texture(RIPPLE_BINDING + 1, D::D2, vf), sampler(RIPPLE_BINDING + 2),
        ];
        if let Some(sun) = light.sun {
            frame_entries.extend(sun_entries(sun));
        }
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water view"),
            entries: &frame_entries,
        });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water scene"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: D::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: fs,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: D::D2, multisampled: false },
                    count: None,
                },
            ],
        });
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water view"),
            size: (crate::family::FRAME_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_block = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water view block"),
            size: light.view_bytes.max(16),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The ripple pattern (`water_ripples`) from the texture pack; with
        // none the buffers exist (the water binds them) but no ripple starts.
        let pattern = pack.ripples.as_ref().and_then(|r| {
            let t = textures.and_then(|p| p.get(r.pattern.key));
            if t.is_none() {
                logging::warn_once!(target: "native_render", "water ripples: the pattern map {:#x} is not in the texture pack; the water draws no ripples", r.pattern.key);
            }
            t
        });
        let array_view = |t: wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(D::D2Array), ..Default::default() });
        let (pattern_view, ripples_on) = match pattern {
            Some(t) => (array_view(layered(device, queue, t, (t.height / t.width.max(1)).max(1), "water ripple pattern")), true),
            None => (array_view(solid(device, queue, [128, 255, 255, 255], super::ripple::PATTERN_SLICES, "water ripple stand-in")), false),
        };
        let ripples = Arc::new(super::ripple::Ripples::new(device, &pattern_view, ripples_on));
        let wrap = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // A missing map's stand-in: no displacement (the range's middle),
        // no slope (0.5 stored biased: 128 + 63.5), white flat maps, a
        // black cube. A missing shape leaves waves unscaled and paints no foam.
        let missing = |slot: usize| -> ([u8; 4], u32) {
            match slot {
                map::DISPLACEMENT => ([128, 128, 128, 255], 1),
                map::SLOPE => ([191, 191, 128, 255], 1),
                map::SHAPE => ([255, 255, 0, 255], 1),
                map::ENVIRONMENT => ([0, 0, 0, 0], 6),
                _ => ([255, 255, 255, 255], 1),
            }
        };
        let mut made: HashMap<(u64, usize), (wgpu::TextureView, f32)> = HashMap::new();
        let mut view_of = |slot: usize, m: &MapRef, look: &str| -> (wgpu::TextureView, f32) {
            let dim = match slot {
                map::DISPLACEMENT | map::SLOPE => D::D2Array,
                map::ENVIRONMENT => D::Cube,
                _ => D::D2,
            };
            made.entry((m.key, slot))
                .or_insert_with(|| {
                    let found = (m.layout != Layout::None).then(|| textures.and_then(|p| p.get(m.key))).flatten();
                    let (tex, curve) = match found {
                        Some(t) => {
                            let layers = match dim {
                                D::Cube => 6,
                                D::D2Array if m.layout == Layout::Flat => 1,
                                D::D2Array => (t.height / t.width.max(1)).max(1),
                                _ => 1,
                            };
                            (layered(device, queue, t, layers, "water map"), curve_of(t.curve))
                        }
                        None => {
                            if m.layout != Layout::None {
                                logging::warn_once!(target: "native_render", "water look {look}: map {:#x} is not in the texture pack; drawn with a neutral stand-in", m.key);
                            }
                            let (texel, layers) = if m.layout == Layout::Flat && matches!(slot, map::DISPLACEMENT | map::SLOPE) {
                                ([128, 128, 0, 255], 1)
                            } else {
                                missing(slot)
                            };
                            (solid(device, queue, texel, layers, "water stand-in"), 0.0)
                        }
                    };
                    (tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(dim), ..Default::default() }), curve)
                })
                .clone()
        };
        let looks: Vec<LookState> = pack
            .looks
            .iter()
            .map(|l| LookState {
                look: l.clone(),
                uniform: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("water look"),
                    size: (LOOK_FLOATS * 4) as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                curves: [0.0; 2],
            })
            .collect();
        let mut looks = looks;
        let mut surfaces = Vec::with_capacity(pack.surfaces.len());
        for s in &pack.surfaces {
            let li = usize::from(s.look);
            let look = &pack.looks[li];
            let views: Vec<(wgpu::TextureView, f32)> = (0..level_packs::water_pack::MAPS).map(|k| view_of(k, &look.maps[k], &look.name)).collect();
            looks[li].curves = [views[map::WATERCOLOR].1, views[map::FOAM].1];
            let mut entries: Vec<wgpu::BindGroupEntry> = vec![wgpu::BindGroupEntry { binding: 0, resource: looks[li].uniform.as_entire_binding() }];
            for (k, (v, _)) in views.iter().enumerate() {
                entries.push(wgpu::BindGroupEntry { binding: 1 + k as u32, resource: wgpu::BindingResource::TextureView(v) });
            }
            entries.push(wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::Sampler(&wrap) });
            entries.push(wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::Sampler(&clamp) });
            let lights = light_for(s.page);
            for (k, r) in lights.iter().enumerate() {
                let resource = match r {
                    LightResource::Texture(v) => wgpu::BindingResource::TextureView(v),
                    LightResource::Sampler(x) => wgpu::BindingResource::Sampler(x),
                    LightResource::Buffer(b) => b.as_entire_binding(),
                };
                entries.push(wgpu::BindGroupEntry { binding: LIGHT_BINDING + k as u32, resource });
            }
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("water surface"), layout: &look_layout, entries: &entries });
            // Unsplit until the first eye ([`Self::retessellate`]).
            let (v, i) = tessellate(s, 1);
            let mut bounds = Aabb { min: [f32::MAX; 3], max: [f32::MIN; 3] };
            for p in v.iter().map(|v| v.position) {
                for a in 0..3 {
                    bounds.min[a] = bounds.min[a].min(p[a]);
                    bounds.max[a] = bounds.max[a].max(p[a]);
                }
            }
            surfaces.push(Surface { mesh: Mutex::new(Mesh::new(device, &v, &i)), group, bounds, look: li });
        }
        let source = super::source(light);
        Some(Self {
            surfaces,
            looks,
            frame_layout,
            look_layout,
            scene_layout,
            frame,
            ripples,
            ripple_data: pack.ripples.clone(),
            view_block,
            frame_group: Mutex::default(),
            sun: light.sun,
            source,
            pipelines: Mutex::new(HashMap::new()),
            copies: Mutex::new(None),
            planes: super::planes(pack),
            mirror_bounds: super::mirror::bounds(pack),
            sources: pack.surfaces.clone(),
            eye: Mutex::new(None),
            underwater: pack.underwater.clone(),
            under: super::under::Pass::new(device),
        })
    }

    pub fn sun_irradiance(&self) -> Option<[f32; 3]> {
        self.sun.and_then(|sun| sun.irradiance)
    }

    // Retail may have loaded a one-texel placeholder. Rebind the actual
    // depth array when switching lighting modes without reloading the BSP.
    fn frame_group(&self, t: &ExternalAttachments) -> wgpu::BindGroup {
        let sun = self.sun.map(|_| crate::sun_world::shared(&t.device, &t.queue));
        let generation = sun.as_ref().map_or(0, |s| s.generation);
        let mut cache = self.frame_group.lock().unwrap_or_else(|e| e.into_inner());
        cache.get(generation, || {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: self.frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: VIEW_BINDING, resource: self.view_block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: RIPPLE_BINDING, resource: self.ripples.window_buffer().as_entire_binding() },
                wgpu::BindGroupEntry { binding: RIPPLE_BINDING + 1, resource: wgpu::BindingResource::TextureView(self.ripples.slope_view()) },
                wgpu::BindGroupEntry { binding: RIPPLE_BINDING + 2, resource: wgpu::BindingResource::Sampler(self.ripples.sampler()) },
            ];
            if let Some(shared) = &sun {
                for (i, mut entry) in shared.receive_entries().into_iter().enumerate() {
                    entry.binding = SUN_BINDING + i as u32;
                    entries.push(entry);
                }
            }
            t.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("water view"), layout: &self.frame_layout, entries: &entries })
        }).clone()
    }

    /// The horizontal planes of its surfaces, for the lake mirrors
    /// ([`super::planes`]).
    pub fn planes(&self) -> &[WaterPlane] {
        &self.planes
    }

    /// The filtered water shader's sample footprint in mirror pixels.
    pub fn mirror_scissor(&self, camera: &frame_scene::RenderCamera, height: f32, size: (u32, u32)) -> Option<gfx::ScissorRect> {
        super::mirror::scissor(&self.mirror_bounds, camera, height, size)
    }

    /// The level's underwater settings, in the sky's order.
    pub fn underwater(&self) -> &[level_packs::water_pack::Underwater] {
        &self.underwater
    }

    /// The full-screen underwater stage ([`super::under::Pass`]).
    pub fn under_pass(&self) -> &super::under::Pass {
        &self.under
    }

    /// What the pack held of the ripples: the pattern and the definitions
    /// the adapter makes its stamps from.
    pub fn ripple_data(&self) -> Option<&level_packs::water_pack::Ripples> {
        self.ripple_data.as_ref()
    }

    /// The ripples: start one with [`super::ripple::Ripples::spawn`].
    pub fn ripples(&self) -> &super::ripple::Ripples {
        &self.ripples
    }

    /// The triangles it draws, tessellated for the eye it was last made for.
    pub fn triangles(&self) -> usize {
        self.surfaces.iter().map(|s| s.mesh.lock().unwrap_or_else(|e| e.into_inner()).count as usize / 3).sum()
    }

    /// Splits each edge by its distance from `eye` ([`edges`]), keeping the
    /// level under [`super::TRIANGLE_BUDGET`] triangles. Does nothing until
    /// the eye has moved [`edges::REBUILD_DISTANCE`] from the last call's;
    /// then remakes the surfaces within [`edges::REACH`] of the new eye or
    /// the old (the rest are unsplit either way).
    pub fn retessellate(&self, device: &wgpu::Device, eye: [f32; 3]) {
        let mut last = self.eye.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|p| (0..3).map(|a| (p[a] - eye[a]).powi(2)).sum::<f32>() < edges::REBUILD_DISTANCE * edges::REBUILD_DISTANCE) {
            return;
        }
        let gain = |s: &level_packs::water_pack::Surface| self.looks.get(usize::from(s.look)).map_or(1.0, |l| edges::gain(&l.look));
        let detail = edges::detail_for(&self.sources, &gain, eye);
        for (s, src) in self.surfaces.iter().zip(&self.sources) {
            let (lo, hi) = (s.bounds.min, s.bounds.max);
            if !(edges::near(lo, hi, eye) || last.is_some_and(|p| edges::near(lo, hi, p))) {
                continue;
            }
            let (v, i) = edges::tessellate_for(src, eye, detail * gain(src));
            *s.mesh.lock().unwrap_or_else(|e| e.into_inner()) = Mesh::new(device, &v, &i);
        }
        *last = Some(eye);
    }

    /// The bounds of the surfaces `visible` passes whose look takes the
    /// dynamic lights (`no_dynamic_lights` 0): where the view's lights can
    /// matter to this frame's water. Empty when none does.
    pub fn lit_bounds(&self, visible: &dyn Fn(&Aabb) -> bool) -> Vec<Aabb> {
        self.surfaces
            .iter()
            .filter(|s| !self.looks[s.look].look.options.no_dynamic_lights && visible(&s.bounds))
            .map(|s| s.bounds)
            .collect()
    }

    /// Whether any of its surfaces has an array of waves.
    fn waved(&self) -> bool {
        self.surfaces.iter().any(|s| self.looks[s.look].look.has_waves())
    }

    /// The looks, in the pack's order ([`super::look_block`]'s input).
    pub fn looks(&self) -> impl Iterator<Item = (&level_packs::water_pack::Look, [f32; 2])> {
        self.looks.iter().map(|l| (&l.look, l.curves))
    }

    fn pipeline(&self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Arc<wgpu::RenderPipeline> {
        let mut all = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        all.entry((color, depth))
            .or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("water"), source: wgpu::ShaderSource::Wgsl(self.source.as_str().into()) });
                let ssr = crate::frame_graph::reflections::layout(device);
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("water"),
                    bind_group_layouts: &[Some(&self.frame_layout), Some(&self.look_layout), Some(&ssr), Some(&self.scene_layout)],
                    immediate_size: 0,
                });
                let at = |format, offset: usize, shader_location| wgpu::VertexAttribute { format, offset: offset as u64, shader_location };
                use std::mem::offset_of;
                use wgpu::VertexFormat as F;
                let attributes = [
                    at(F::Float32x3, offset_of!(GpuVertex, position), 0),
                    at(F::Float32x2, offset_of!(GpuVertex, uv), 1),
                    at(F::Float32x3, offset_of!(GpuVertex, normal), 2),
                    at(F::Float32x3, offset_of!(GpuVertex, tangent), 3),
                    at(F::Float32x3, offset_of!(GpuVertex, binormal), 4),
                    at(F::Float32x2, offset_of!(GpuVertex, lightmap), 5),
                    at(F::Float32x4, offset_of!(GpuVertex, water), 6),
                ];
                Arc::new(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("water"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<GpuVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
                    },
                    primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState { format: color, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .clone()
    }

    /// The scene copies for `t`'s attachments, made again when their size
    /// or formats change.
    fn copies(&self, t: &ExternalAttachments) -> (wgpu::Texture, wgpu::Texture, wgpu::BindGroup) {
        let (colour, depth) = (t.color.texture(), t.depth.texture());
        let size = colour.size();
        let formats = (colour.format(), depth.format());
        let mut held = self.copies.lock().unwrap_or_else(|e| e.into_inner());
        if !held.as_ref().is_some_and(|c| c.size == size && c.formats == formats) {
            let make = |format, label| {
                t.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            };
            let c = make(formats.0, "water scene colour");
            let d = make(formats.1, "water scene depth");
            let cv = c.create_view(&Default::default());
            let dv = d.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
            let group = t.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("water scene"),
                layout: &self.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cv) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&dv) },
                ],
            });
            *held = Some(Copies { size, formats, colour: c, depth: d, group });
        }
        let c = held.as_ref().expect("made");
        (c.colour.clone(), c.depth.clone(), c.group.clone())
    }

    /// The commands that draw the surfaces whose bounds `visible` passes
    /// on `t`: the scene's colour and depth copied for the refraction, the
    /// view block (`frame`), the adapter's (`view`, at most
    /// [`Light::view_bytes`] bytes; the rest of the block is left as it
    /// was) and each look's block (`blocks`, in the
    /// pack's order, [`super::look_block`]) written, the ripple passes
    /// recorded for `eye`, in Halo 3's window where a surface has waves
    /// ([`super::ripple::Window`]), then the surfaces
    /// drawn with the frame's reflections. `None` when nothing is
    /// visible.
    pub fn encode(
        &self,
        t: &ExternalAttachments,
        frame: Vec<u8>,
        view: Vec<u8>,
        blocks: Vec<[f32; LOOK_FLOATS]>,
        eye: super::ripple::Eye,
        visible: &dyn Fn(&Aabb) -> bool,
    ) -> Option<(usize, Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>)> {
        let drawn: Vec<usize> = (0..self.surfaces.len()).filter(|&k| visible(&self.surfaces[k].bounds)).collect();
        if drawn.is_empty() {
            return None;
        }
        let device = &t.device;
        let pipeline = self.pipeline(device, t.color_format, t.depth_format);
        let (colour_copy, depth_copy, scene) = self.copies(t);
        let ssr = crate::frame_graph::reflections::group_for(t);
        let frame_staged = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water view"), contents: &frame, usage: wgpu::BufferUsages::COPY_SRC });
        let frame_size = frame.len() as u64;
        let view_size = (view.len() as u64).min(self.view_block.size()) & !3;
        let view_staged = (view_size > 0).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water view block"), contents: &view[..view_size as usize], usage: wgpu::BufferUsages::COPY_SRC })
        });
        let view_block = self.view_block.clone();
        let looks: Vec<(wgpu::Buffer, wgpu::Buffer)> = blocks
            .iter()
            .zip(&self.looks)
            .map(|(b, l)| (device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("water look"), contents: bytemuck::cast_slice(b), usage: wgpu::BufferUsages::COPY_SRC }), l.uniform.clone()))
            .collect();
        let draws: Vec<(wgpu::Buffer, wgpu::Buffer, u32, wgpu::BindGroup)> = drawn
            .iter()
            .map(|&k| {
                let s = &self.surfaces[k];
                let m = s.mesh.lock().unwrap_or_else(|e| e.into_inner());
                (m.vertices.clone(), m.indices.clone(), m.count, s.group.clone())
            })
            .collect();
        let (color, depth) = (t.color.clone(), t.depth.clone());
        let window = t.window;
        let (colour_src, depth_src) = (t.color.texture().clone(), t.depth.texture().clone());
        let stencil = t.depth_format.has_stencil_aspect();
        let (frame_buffer, frame_group) = (self.frame.clone(), self.frame_group(t));
        let ripples = Arc::clone(&self.ripples);
        let ripple_window = if self.waved() { super::ripple::Window::ahead(eye) } else { super::ripple::Window::around(eye.at) };
        let ripple_frame = ripples.frame(&ripple_window);
        let ripple_device = device.clone();
        let count = draws.len();
        Some((
            count,
            Box::new(move |encoder: &mut wgpu::CommandEncoder| {
                let extent = colour_src.size();
                encoder.copy_texture_to_texture(colour_src.as_image_copy(), colour_copy.as_image_copy(), extent);
                encoder.copy_texture_to_texture(depth_src.as_image_copy(), depth_copy.as_image_copy(), extent);
                encoder.copy_buffer_to_buffer(&frame_staged, 0, &frame_buffer, 0, frame_size);
                if let Some(staged) = &view_staged {
                    encoder.copy_buffer_to_buffer(staged, 0, &view_block, 0, view_size);
                }
                for (staged, uniform) in &looks {
                    encoder.copy_buffer_to_buffer(staged, 0, uniform, 0, (LOOK_FLOATS * 4) as u64);
                }
                // The ripple passes before the water's (`ripple::Ripples::record`).
                ripples.record(&ripple_device, encoder, &ripple_frame);
                fn keep<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("water"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, depth_slice: None, resolve_target: None, ops: keep() })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: Some(keep()), stencil_ops: stencil.then(keep) }),
                    timestamp_writes: gfx::timing::pass_stamps("water").render(),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                gfx::external::clip_to_window(&mut pass, window);
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &frame_group, &[]);
                pass.set_bind_group(2, &ssr, &[]);
                pass.set_bind_group(3, &scene, &[]);
                for (v, i, n, g) in &draws {
                    pass.set_bind_group(1, g, &[]);
                    pass.set_vertex_buffer(0, v.slice(..));
                    pass.set_index_buffer(i.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*n, 0, 0..1);
                }
            }),
        ))
    }
}

#[cfg(test)]
mod sun_tests {
    use super::*;

    #[test]
    fn cascade_texture_and_comparison_sampler_use_one_stage() {
        use wgpu::ShaderStages as S;
        for (limit, block, receiver) in [(16, S::VERTEX_FRAGMENT, S::VERTEX), (17, S::FRAGMENT, S::FRAGMENT)] {
            let entries = sun_entries(super::super::Sun::new(Some([1.0; 3]), limit));
            assert_eq!(entries.each_ref().map(|e| e.binding), [5, 6, 7]);
            assert_eq!(entries.map(|e| e.visibility), [block, receiver, receiver]);
        }
    }
}
