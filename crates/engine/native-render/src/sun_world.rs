//! The live sun on the world (docs/engine/native-render/lighting/dynamic-lighting.md, "The
//! frame"): the cascades the layer-3 passes read, and the block that tells
//! a pass where a fragment is.
//!
//! The Lighting row's Dynamic value takes the sun out of the baked
//! lightmap. The offline split ([`crate::lighting`], `h2 lighting split`)
//! gives two pages per lightmap page: the indirect `I` and the unshadowed
//! direct `D`. The world's layer-3 programs are translated with
//! `shaders::psh::PixelOptions::sun_stage`, which fetches `I + D * S`,
//! `S` the lit fraction this module's cascades give at the fragment.
//!
//! | Piece | Where |
//! |---|---|
//! | Cascade fit: three spheres over the view's frustum slices, snapped to their texel grids | [`fit`] |
//! | The block the programs read (fragment to world, splits, rows) | [`SunBlock`] |
//! | The depth array, the comparison sampler, the block's buffer | [`SunShared`] |
//! | The depth pass: the static world, then the scene's casters | [`SunDepth`] |
//!
//! The block is rebuilt for each view from that view's own constants
//! ([`SunBlock::new`]), so the reconstruction agrees with whatever the
//! vertex programs computed. Everything is a pure function of the camera
//! and the view: at `alpha = 1` of the display-rate blend the frame is the
//! 30 fps frame of that tick.

use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::camera::RenderCamera;
use crate::program::ViewInputs;
use crate::sun_tiles_gpu::SunMesh;
use crate::world::WorldVertex;

/// The cascades of the shader's lookup.
pub const CASCADES: usize = shaders::psh::SUN_CASCADES;
/// Each cascade's edge in texels.
pub const EDGE: u32 = 2048;
/// The cascades' texel format.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How far from the eye the sun's shadow reaches, in world units.
pub const DISTANCE: f32 = 150.0;
/// The weight of the logarithmic split in the practical split scheme.
const SPLIT_LAMBDA: f32 = 0.7;
/// The caster side of a cascade's depth, in world units, when the world's
/// own extent is unknown.
pub const DEFAULT_REACH: f32 = 400.0;

/// One cascade: the world to its (x, y, depth, 1) rows and what the
/// lookup needs of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// Rows, x and y in `[-1, 1]` and depth in `[0, 1]` over the cascade.
    pub rows: [[f32; 4]; 4],
    /// World size of one texel.
    pub texel: f32,
    /// One texel as depth.
    pub bias: f32,
    /// The view depth, in world units, at which the cascade ends.
    pub end: f32,
}

/// Where the cascades end along the view depth: the practical split of
/// `near` to the shorter of `far` and [`DISTANCE`] past it.
pub fn split_ends(near: f32, far: f32) -> [f32; CASCADES] {
    let far = far.min(near + DISTANCE).max(near * 1.01);
    std::array::from_fn(|k| {
        let t = (k + 1) as f32 / CASCADES as f32;
        let log = near * (far / near).powf(t);
        let linear = near + (far - near) * t;
        SPLIT_LAMBDA * log + (1.0 - SPLIT_LAMBDA) * linear
    })
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// The four corners of the view's frustum at view depth `d`.
fn corners(camera: &RenderCamera, d: f32) -> [[f32; 3]; 4] {
    let (p, v) = (camera.projection(), camera.view());
    let (xs, ys, dx, dy) = (p[0][0], p[1][1], p[2][0], p[2][1]);
    let right = [v[0][0], v[1][0], v[2][0]];
    let up = [v[0][1], v[1][1], v[2][1]];
    let forward = [-v[0][2], -v[1][2], -v[2][2]];
    let at = |nx: f32, ny: f32| {
        let (x, y) = (d * (nx + dx) / xs, d * (ny + dy) / ys);
        std::array::from_fn(|i| camera.position[i] + right[i] * x + up[i] * y + forward[i] * d)
    };
    [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]
}

/// The light's axes: `u` and `v` across the map, `w` away from the sun.
pub(crate) fn light_axes(to_sun: [f32; 3]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let w = unit([-to_sun[0], -to_sun[1], -to_sun[2]]).unwrap_or([0.0, 0.0, -1.0]);
    let reference = if w[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u = unit(cross(reference, w)).unwrap_or([1.0, 0.0, 0.0]);
    (u, cross(w, u), w)
}

/// The cascades over `camera`'s frustum for a sun towards `to_sun`. Each is
/// the bounding sphere of its slice (so the fit does not change as the
/// camera turns), its centre snapped to the texel grid across the map (so
/// edges do not crawl as the camera moves). `reach` is how far towards the
/// sun a caster can be and still shadow the slice.
pub fn fit(camera: &RenderCamera, to_sun: [f32; 3], reach: f32) -> [Cascade; CASCADES] {
    let (u, v, w) = light_axes(to_sun);
    let ends = split_ends(camera.near, camera.far);
    std::array::from_fn(|k| {
        let near = if k == 0 { camera.near } else { ends[k - 1] };
        let pts: Vec<[f32; 3]> = corners(camera, near).into_iter().chain(corners(camera, ends[k])).collect();
        let n = pts.len() as f32;
        let centre = std::array::from_fn(|i| pts.iter().map(|p| p[i]).sum::<f32>() / n);
        let radius = pts
            .iter()
            .map(|p| dot(std::array::from_fn(|i| p[i] - centre[i]), std::array::from_fn(|i| p[i] - centre[i])).sqrt())
            .fold(0.0, f32::max);
        // Steps of a sixteenth of a unit: a sphere that grows a little
        // does not move every texel.
        let radius = ((radius * 16.0).ceil() / 16.0).max(0.5);
        let texel = 2.0 * radius / EDGE as f32;
        let snap = |a: [f32; 3]| (dot(a, centre) / texel).round() * texel;
        let (cu, cv) = (snap(u), snap(v));
        let depth = reach + radius;
        let row = |a: [f32; 3], scale: f32, offset: f32| [a[0] * scale, a[1] * scale, a[2] * scale, offset];
        Cascade {
            rows: [
                row(u, 1.0 / radius, -cu / radius),
                row(v, 1.0 / radius, -cv / radius),
                row(w, 1.0 / depth, (reach - dot(w, centre)) / depth),
                [0.0, 0.0, 0.0, 1.0],
            ],
            texel,
            bias: texel / depth,
            end: ends[k],
        }
    })
}

/// The block the programs read (`shaders::psh::SUN_WGSL`, `XpsSun`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SunBlock {
    /// Rows of the inverse of the 3 by 3 part of the view's clip x, y and w.
    pub inverse: [[f32; 4]; 3],
    /// Their translation terms, and 1 in `w` when the sun term is live.
    pub offset: [f32; 4],
    /// Clip x, y over w from the host's pixels: `position.xy * pix.xy + pix.zw`.
    pub pixel: [f32; 4],
    /// The clip w (the W-buffer's scale) at which each cascade ends; `w` is
    /// the live sun's strength less 1 (0 is retail's block), its own scalar
    /// apart from the Glamour boost in `light.w`.
    pub split: [f32; 4],
    /// The unit vector towards the sun.
    pub light: [f32; 4],
    /// Per cascade: the texel's world size, and its depth bias.
    pub info: [[f32; 4]; CASCADES],
    /// Per cascade, its four rows.
    pub cascade: [[f32; 4]; 4 * CASCADES],
    /// The second eye's `inverse`, `offset` and `pixel` in a multiview
    /// pass ([`SunBlock::with_right`]); zero otherwise.
    pub right_inverse: [[f32; 4]; 3],
    pub right_offset: [f32; 4],
    pub right_pixel: [f32; 4],
}

/// The inverse of a 3 by 3 matrix by rows, `None` when it has none.
fn invert3(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let c = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let det = dot(m[0], c[0]);
    if !det.is_finite() || det.abs() < 1e-30 {
        return None;
    }
    // The inverse's columns are the cofactor rows over the determinant.
    Some(std::array::from_fn(|r| std::array::from_fn(|k| c[k][r] / det)))
}

impl SunBlock {
    /// The block for `view` (the constants its vertex programs read and the
    /// target it draws), `camera` the lens the cascades were fitted to
    /// ([`fit`]) and the sun towards `to_sun`. `None` when the view's clip
    /// rows cannot be inverted: the sun is then not drawn for it.
    pub fn new(view: &ViewInputs, camera: &RenderCamera, cascades: &[Cascade; CASCADES], to_sun: [f32; 3]) -> Option<Self> {
        let c = &view.constants;
        let (r0, r1, r3) = (c[0], c[1], c[3]);
        let inv = invert3([[r0[0], r0[1], r0[2]], [r1[0], r1[1], r1[2]], [r3[0], r3[1], r3[2]]])?;
        let ([sx, sy, ..], [cx, cy, ..]) = (c[10], c[11]);
        if sx == 0.0 || sy == 0.0 || view.guest_size.0 == 0 || view.guest_size.1 == 0 {
            return None;
        }
        // Host pixels to guest pixels, then the viewport's map back to clip.
        let scale = [view.size.0 as f32 / view.guest_size.0 as f32, view.size.1 as f32 / view.guest_size.1 as f32];
        let to_w = view.z_scale / camera.far;
        let mut b = Self {
            inverse: inv.map(|r| [r[0], r[1], r[2], 0.0]),
            offset: [r0[3], r1[3], r3[3], 1.0],
            pixel: [1.0 / (scale[0] * sx), 1.0 / (scale[1] * sy), -cx / sx, -cy / sy],
            split: [cascades[0].end * to_w, cascades[1].end * to_w, cascades[2].end * to_w, 0.0],
            light: [to_sun[0], to_sun[1], to_sun[2], 0.0],
            ..Default::default()
        };
        for (k, cascade) in cascades.iter().enumerate() {
            b.info[k] = [cascade.texel, cascade.bias, 0.0, 0.0];
            b.cascade[4 * k..4 * k + 4].copy_from_slice(&cascade.rows);
        }
        Some(b)
    }

    /// The block with Glamour's sun boost `boost` (`light.w`; 0 is retail's
    /// block): the programs scale and warm the direct light by it
    /// (`shaders::psh::SUN_WGSL`, `xps_sun_boost`).
    pub fn boosted(mut self, boost: f32) -> Self {
        self.light[3] = boost.max(0.0);
        self
    }

    /// The block with the live sun's strength `scale`
    /// ([`crate::sun_live::scale`]) in its own word (`split.w`, the scale
    /// less 1): the programs multiply the direct light by it and leave the
    /// Glamour boost's strength and warmth (`light.w`) alone. 1 is the block
    /// itself, bit for bit; 0 is no direct light.
    pub fn scaled(mut self, scale: f32) -> Self {
        if scale != 1.0 && scale.is_finite() {
            self.split[3] = scale.max(0.0) - 1.0;
        }
        self
    }

    /// The block with Bright Dynamic's exposure and shoulder
    /// (docs/engine/native-render/lighting/dynamic-live-gi.md, "Staying
    /// bright"): `info[0].z` the exposure less 1, `info[0].w` the shoulder's
    /// knee, which the bundle arm's live light reads
    /// (`shaders::psh` `xps_lm_expose`). `None` is the block itself: the
    /// arm's light unchanged.
    pub fn exposed(mut self, exposure: Option<(f32, f32)>) -> Self {
        if let Some((x, knee)) = exposure.filter(|(x, k)| x.is_finite() && k.is_finite()) {
            self.info[0][2] = x.max(0.0) - 1.0;
            self.info[0][3] = knee.max(0.0);
        }
        self
    }

    /// The block with the live sun's colour through the atmosphere over the
    /// fitted one (`k' / k`, docs/engine/native-render/lighting/dynamic-live-gi.md,
    /// "Sky light"): `info[1].z`, `info[1].w` and `info[2].z`, each less 1,
    /// which the bundle arm's live sun reads (`shaders::psh`
    /// `xps_lm_sun_tint`). `None` is the block itself: the fitted colour.
    pub fn tinted(mut self, tint: Option<[f32; 3]>) -> Self {
        if let Some(t) = tint.filter(|t| t.iter().all(|v| v.is_finite())) {
            self.info[1][2] = t[0].max(0.0) - 1.0;
            self.info[1][3] = t[1].max(0.0) - 1.0;
            self.info[2][2] = t[2].max(0.0) - 1.0;
        }
        self
    }

    /// The block for a multiview pass: this block's eye is view 0, `right`'s
    /// (made for the other eye from the same cascades) view 1. The
    /// cascades, splits and light are this block's.
    pub fn with_right(mut self, right: &SunBlock) -> Self {
        self.right_inverse = right.inverse;
        self.right_offset = right.offset;
        self.right_pixel = right.pixel;
        self
    }

    /// The block with the sun term off: a view drawn without it.
    pub fn off() -> Self {
        Self::default()
    }

    /// The world position of the fragment at host pixel `pixel` whose
    /// clip w is `w` (the shader's `xps_sun_world`).
    pub fn world(&self, pixel: [f32; 2], w: f32) -> [f32; 3] {
        let ndc = [pixel[0] * self.pixel[0] + self.pixel[2], pixel[1] * self.pixel[1] + self.pixel[3]];
        let r = [ndc[0] * w - self.offset[0], ndc[1] * w - self.offset[1], w - self.offset[2]];
        std::array::from_fn(|i| dot([self.inverse[i][0], self.inverse[i][1], self.inverse[i][2]], r))
    }
}

/// The depth array, the comparison sampler and the block's buffer, shared by
/// every program the sun draws through.
#[derive(Clone)]
pub struct SunShared {
    /// The block ([`SunBlock`]); written ahead of each view's passes.
    pub block: wgpu::Buffer,
    /// The cascades as a depth array, for the programs.
    pub map: wgpu::TextureView,
    layers: Arc<Vec<wgpu::TextureView>>,
    /// Compares a depth with a cascade's, `LessEqual`, linear (2 by 2).
    pub compare: wgpu::Sampler,
    /// A black page: the direct page of a batch the sun does not light,
    /// and of every batch while the row is not Dynamic.
    pub black: wgpu::TextureView,
}

impl SunShared {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun cascades"),
            size: wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: CASCADES as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let map = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("sun cascades"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = (0..CASCADES as u32)
            .map(|k| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("sun cascade"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: k,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let block = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun block"),
            size: std::mem::size_of::<SunBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        queue.write_buffer(&block, 0, bytemuck::bytes_of(&SunBlock::off()));
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sun compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let black = crate::gpu::texture(
            device,
            queue,
            &crate::gpu::Image::from_levels(vec![(1, 1, vec![0; 4])]).expect("one black texel"),
            "sun black page",
        );
        Self { block, map, layers: Arc::new(layers), compare, black }
    }

    /// The layout entries a program with a sun stage adds to its texture
    /// group ([`shaders::psh::SUN_BINDINGS`], from the second: the first is
    /// the direct page, whose type is the page's).
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
        let [d, block, map, compare] = shaders::psh::SUN_BINDINGS;
        [
            wgpu::BindGroupLayoutEntry {
                binding: d,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: block,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<SunBlock>() as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: map,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: compare,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ]
    }

    /// The bind group entries for a texture group: `direct` the direct
    /// page the batch's lightmap pairs with (`None`: [`Self::black`]).
    pub fn entries<'a>(&'a self, direct: Option<&'a wgpu::TextureView>) -> [wgpu::BindGroupEntry<'a>; 4] {
        let [d, block, map, compare] = shaders::psh::SUN_BINDINGS;
        [
            wgpu::BindGroupEntry { binding: d, resource: wgpu::BindingResource::TextureView(direct.unwrap_or(&self.black)) },
            wgpu::BindGroupEntry { binding: block, resource: self.block.as_entire_binding() },
            wgpu::BindGroupEntry { binding: map, resource: wgpu::BindingResource::TextureView(&self.map) },
            wgpu::BindGroupEntry { binding: compare, resource: wgpu::BindingResource::Sampler(&self.compare) },
        ]
    }
}

impl SunShared {
    /// The layout of the group a program with
    /// `shaders::psh::PixelOptions::sun_receive` binds at
    /// [`shaders::psh::SUN_RECEIVE_GROUP`]: the block, the cascades and the
    /// comparison sampler of [`Self::layout_entries`], at
    /// [`shaders::psh::SUN_RECEIVE_BINDINGS`].
    pub fn receive_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
        let [_, block, map, compare] = Self::layout_entries();
        let [b, m, c] = shaders::psh::SUN_RECEIVE_BINDINGS;
        [
            wgpu::BindGroupLayoutEntry { binding: b, ..block },
            wgpu::BindGroupLayoutEntry { binding: m, ..map },
            wgpu::BindGroupLayoutEntry { binding: c, ..compare },
        ]
    }

    /// The entries of [`Self::receive_layout_entries`]'s group.
    pub fn receive_entries(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        let [_, block, map, compare] = self.entries(None);
        let [b, m, c] = shaders::psh::SUN_RECEIVE_BINDINGS;
        [
            wgpu::BindGroupEntry { binding: b, ..block },
            wgpu::BindGroupEntry { binding: m, ..map },
            wgpu::BindGroupEntry { binding: c, ..compare },
        ]
    }
}

static CASCADES_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records whether the last Dynamic world stage drew the sun's cascades:
/// false for a level with no sun bake, whose Dynamic row draws retail's
/// lightmaps (`native_world_glue`), and on a map retire.
pub fn set_cascades_live(on: bool) {
    CASCADES_LIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the cascades shadow the objects, as of the last world stage
/// ([`set_cascades_live`]): the object-shadow tiles stand down only then
/// (`frame_graph::shadows::plan`), so an unbaked level under Dynamic keeps
/// its object shadows.
pub fn cascades_live() -> bool {
    CASCADES_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

static RECEIVE_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records whether the frame being built has Lighting Dynamic
/// ([`receive_enabled`]); the frame graph sets it once a frame from the
/// live options (`frame_graph`).
pub fn set_receive_live(on: bool) {
    RECEIVE_LIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the live Lighting row is Dynamic, as of the last frame built
/// ([`set_receive_live`]); the guest-light hook reads it to offer local
/// shadows. It does not gate any compile: the objects' lit passes always
/// compile with `shaders::psh::PixelOptions::sun_receive`
/// ([`crate::object_program`]) and a draw takes the shadow only while its
/// view is Dynamic ([`crate::object_program_gpu::LitObjects::set_sun_live`]),
/// so switching the row needs no recompile.
pub fn receive_enabled() -> bool {
    RECEIVE_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The share of an object's lighting record that is direct light, `0..1`:
/// what its pass's pixel shader scales the live shadow by
/// (`shaders::psh::sun_receive_wgsl`, in `PixelUniforms::eye[3]`). The
/// record's `+0x10` colour is taken as the ambient of the lit programs'
/// inputs and its `+0x30` colour as the directional light's
/// (`object_lighting`: vectors 24 and 23, scalar 23 their summed luma; the
/// roles are not yet read from the programs, so this is a reading, not a
/// proof), and the share is the directional luma over the sum of both. `None` lighting,
/// a black record or a non-finite word is 0: no shadow, retail's colour.
pub fn direct_share(lighting: Option<&frame_scene::Lighting>) -> f32 {
    let Some(l) = lighting else { return 0.0 };
    let luma = |first: usize| {
        // A word that is not finite poisons the sum (`max` would drop a NaN).
        let c = |i: usize| {
            let v = f32::from_bits(l.words[first + i]);
            if v.is_finite() { v.max(0.0) } else { f32::NAN }
        };
        0.299 * c(0) + 0.587 * c(1) + 0.114 * c(2)
    };
    let (ambient, direct) = (luma(4), luma(12));
    let total = ambient + direct;
    if !total.is_finite() || total <= 1e-6 {
        return 0.0;
    }
    (direct / total).clamp(0.0, 1.0)
}

/// Each device's [`SunShared`], made when a world with a sun bake loads
/// and read where a sun program's texture groups are made.
static SHARED: std::sync::Mutex<Vec<(wgpu::Device, SunShared)>> = std::sync::Mutex::new(Vec::new());

/// `device`'s sun resources, made at the first call.
pub fn shared(device: &wgpu::Device, queue: &wgpu::Queue) -> SunShared {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = all.iter().find(|(d, _)| d == device) {
        return s.clone();
    }
    let made = SunShared::new(device, queue);
    all.push((device.clone(), made.clone()));
    made
}

/// `device`'s sun resources, when [`shared`] made them.
pub fn registered(device: &wgpu::Device) -> Option<SunShared> {
    let all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(d, _)| d == device).map(|(_, s)| s.clone())
}

const DEPTH_WGSL: &str = r#"
struct Rows { m: array<vec4f, 4> };
@group(0) @binding(0) var<uniform> rows: Rows;

@vertex
fn vs_main(@location(0) p: vec3f) -> @builtin(position) vec4f {
    let q = vec4f(p, 1.0);
    // The sun's cascades are orthographic, their fourth row (0, 0, 0, 1); a
    // local light's face is a perspective, its fourth row the depth.
    return vec4f(dot(rows.m[0], q), dot(rows.m[1], q), dot(rows.m[2], q), dot(rows.m[3], q));
}
"#;

/// The cascades' alpha-tested vertex stage: [`DEPTH_WGSL`]'s rows, and
/// the texture coordinate through the cutout's transform, for the shared
/// `fs_cut` (`sun_tiles_gpu::cut_wgsl`).
const CUT_DEPTH_WGSL: &str = r#"
struct Rows { m: array<vec4f, 4> };
@group(0) @binding(0) var<uniform> rows: Rows;

@vertex
fn vs_cut(@location(0) p: vec3f, @location(2) uv: vec2f) -> CutIn {
    let q = vec4f(p, 1.0);
    var o: CutIn;
    o.pos = vec4f(dot(rows.m[0], q), dot(rows.m[1], q), dot(rows.m[2], q), dot(rows.m[3], q));
    o.uv = uv * cut.transform.xy + cut.transform.zw;
    return o;
}
"#;

/// The cascades' depth pass: one pipeline over the world's vertices, one
/// over a caster's mesh (positions and normals, [`SunMesh`]), and each
/// again for alpha-tested parts, which discard the fragments whose alpha
/// fails the material's test (docs/engine/native-render/lighting/native-shadows.md,
/// "Cutout casters").
pub struct SunDepth {
    world: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    world_cut: wgpu::RenderPipeline,
    mesh_cut: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    rows: Vec<wgpu::Buffer>,
    groups: Vec<wgpu::BindGroup>,
    /// The per-face uniforms and groups [`Self::record_faces`] made, by face
    /// index, with the rows each holds: a face whose rows are the last
    /// frame's (a light that has not moved) keeps its buffer and group.
    faces: std::sync::Mutex<Vec<([[f32; 4]; 4], wgpu::BindGroup)>>,
}

impl SunDepth {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun cascade depth"),
            source: wgpu::ShaderSource::Wgsl(DEPTH_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun cascade rows"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(64),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun cascade depth"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label, stride: u64| {
            let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    // The slope term keeps a surface from shadowing itself
                    // at a grazing angle; the lookup's normal offset does
                    // the rest.
                    bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
        };
        let world = pipeline("sun cascade world", std::mem::size_of::<WorldVertex>() as u64);
        let mesh = pipeline("sun cascade caster", 24);
        let cut_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun cascade cutout"),
            source: wgpu::ShaderSource::Wgsl(crate::sun_tiles_gpu::cut_wgsl(CUT_DEPTH_WGSL).into()),
        });
        let cut_layout = crate::sun_tiles_gpu::cut_layout(device);
        let cut_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun cascade cutout"),
            bind_group_layouts: &[Some(&layout), Some(&cut_layout)],
            immediate_size: 0,
        });
        // The world's vertex: the position, then the base-map coordinate.
        let world_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: std::mem::offset_of!(WorldVertex, uv) as u64,
                shader_location: 2,
            },
        ];
        let world_cut = cut_depth_pipeline(
            device,
            &cut_pipeline_layout,
            &cut_module,
            "sun cascade world cutout",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &world_attributes,
            })],
        );
        let position = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
        let uv = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 2 }];
        let mesh_cut = cut_depth_pipeline(
            device,
            &cut_pipeline_layout,
            &cut_module,
            "sun cascade caster cutout",
            &[
                Some(wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Vertex, attributes: &position }),
                Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &uv }),
            ],
        );
        let rows: Vec<wgpu::Buffer> = (0..CASCADES)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("sun cascade rows"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            })
            .collect();
        let groups = rows
            .iter()
            .map(|buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("sun cascade rows"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
                })
            })
            .collect();
        Self { world, mesh, world_cut, mesh_cut, layout, rows, groups, faces: Default::default() }
    }

    /// The writes that put `cascades`' rows where the pass reads them, to
    /// run ahead of it in the same submission.
    pub fn writes(&self, cascades: &[Cascade; CASCADES]) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        self.rows
            .iter()
            .zip(cascades)
            .map(|(buffer, c)| (buffer.clone(), 0, bytemuck::bytes_of(&c.rows).to_vec()))
            .collect()
    }

    /// Draws every cascade: the world's `ranges` of `indices`, then each of
    /// `casters`. The depth array is cleared first.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        shared: &SunShared,
        world: &SunGeometry,
        casters: &[SunMesh],
    ) {
        for (k, layer) in shared.layers.iter().enumerate() {
            self.draw_layer(encoder, layer, &self.groups[k], world, casters);
        }
    }

    /// Draws the depth of `faces` (a view of one depth layer and the rows
    /// of its clip x, y, depth and w) with the world and `casters`, the
    /// pass the cascades use with a perspective's fourth row. Each face
    /// gets a uniform of its own, so any number of faces may be recorded in
    /// one submission; a face whose rows are the last record's keeps its
    /// uniform and group, as a light that has not moved (docs/engine/native-render/lighting/dynamic-lighting.md,
    /// slice 6).
    pub fn record_faces(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        faces: &[(&wgpu::TextureView, [[f32; 4]; 4])],
        world: &SunGeometry,
        casters: &[SunMesh],
    ) {
        let mut cache = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        cache.truncate(faces.len());
        for (i, (view, rows)) in faces.iter().enumerate() {
            let fresh = cache.get(i).is_none_or(|(held, _)| held != rows);
            if fresh {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("local shadow face rows"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM,
                    mapped_at_creation: true,
                });
                buffer.slice(..).get_mapped_range_mut().expect("mapped at creation").copy_from_slice(bytemuck::bytes_of(rows));
                buffer.unmap();
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("local shadow face rows"),
                    layout: &self.layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
                });
                if i < cache.len() {
                    cache[i] = (*rows, group);
                } else {
                    cache.push((*rows, group));
                }
            }
            self.draw_layer(encoder, view, &cache[i].1, world, casters);
        }
    }

    fn draw_layer(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: &wgpu::TextureView,
        group: &wgpu::BindGroup,
        world: &SunGeometry,
        casters: &[SunMesh],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun cascade"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: layer,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: gfx::timing::pass_stamps("sun cascade").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, group, &[]);
        if !world.ranges.is_empty() {
            pass.set_pipeline(&self.world);
            pass.set_vertex_buffer(0, world.vertices.slice(..));
            pass.set_index_buffer(world.indices.slice(..), wgpu::IndexFormat::Uint32);
            for range in world.ranges.iter() {
                // Indices are absolute: the vertex offset is zero.
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }
        if !world.cutouts.is_empty() {
            pass.set_pipeline(&self.world_cut);
            pass.set_vertex_buffer(0, world.vertices.slice(..));
            pass.set_index_buffer(world.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (range, group) in world.cutouts.iter() {
                pass.set_bind_group(1, group, &[]);
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }
        if !casters.is_empty() {
            pass.set_pipeline(&self.mesh);
            for mesh in casters.iter().filter(|m| m.solid > 0) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.solid, 0, 0..1);
            }
            let mut cut = false;
            for mesh in casters {
                let Some(uvs) = mesh.uvs.as_ref().filter(|_| !mesh.cut_groups.is_empty()) else { continue };
                if !cut {
                    pass.set_pipeline(&self.mesh_cut);
                    cut = true;
                }
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(1, uvs.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                for (run, group) in mesh.cutouts.iter().zip(&mesh.cut_groups) {
                    pass.set_bind_group(1, group, &[]);
                    pass.draw_indexed(run.first..run.first + run.count, 0, 0..1);
                }
            }
        }
    }
}

/// A cascade depth pipeline over `buffers` with `module`'s `vs_cut` and
/// `fs_cut` ([`CUT_DEPTH_WGSL`]), under the depth pipelines' state.
fn cut_depth_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    label: &str,
    buffers: &[Option<wgpu::VertexBufferLayout>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_cut"),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_cut"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The scene's casters as the cascades draw them: each object of `casters`
/// (a view's `FrameScene::nearby_casters`) above retail's draw threshold,
/// skinned by the nodes the scene's caster holds (in a blended display
/// scene, `frame_scene::Blended::apply` poses a caster that is an instance
/// of its view with the instance's blended nodes, so a shadow moves with
/// the object it falls from), in world space. An object whose model has not loaded for map `map_epoch`,
/// whose nodes are not finite or that has no triangle is left out, as the
/// object shadows' casters are ([`crate::sun_casters::gather`]).
pub fn caster_meshes<'a>(
    device: &wgpu::Device,
    map_epoch: u64,
    casters: impl IntoIterator<Item = &'a frame_scene::NearbyCaster>,
) -> Vec<SunMesh> {
    let Some(models) = crate::sun_casters::models_for(map_epoch) else {
        return Vec::new();
    };
    casters
        .into_iter()
        .filter(|c| c.strength > crate::sun_casters::DRAW_THRESHOLD)
        .filter(|c| !c.nodes.is_empty() && c.nodes.iter().all(frame_scene::NodeMatrix::is_finite))
        .filter_map(|c| {
            // A triangle reaching past the caster's sphere is left out, as
            // in the tiles; an alpha-tested material's triangles keep its
            // holes, as in the tiles.
            let skinned = crate::sun_casters::skin_cut(
                models.model(c.definition)?,
                models.cutouts(c.definition),
                &c.nodes,
                Some(c.sphere),
            );
            crate::sun_casters::report_skin(c.definition, &skinned);
            let mesh = skinned.mesh;
            SunMesh::new(device, &mesh.positions, &mesh.normals, &mesh.indices)
                .and_then(|m| m.with_cutouts(device, &mesh.uvs, &mesh.cutouts))
                .ok()
        })
        .collect()
}

/// The static world as the depth pass draws it: the placed vertices, the
/// indices and the index ranges of every opaque part, adjacent parts
/// joined ([`coalesce`]); an alpha-tested part's range is in `cutouts`
/// instead, with its cutout's group (`sun_tiles_gpu::cut_group`).
#[derive(Clone)]
pub struct SunGeometry {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub ranges: Arc<Vec<Range<u32>>>,
    pub cutouts: Arc<Vec<(Range<u32>, wgpu::BindGroup)>>,
}

/// `parts` (first index, count) as the fewest ranges that draw the same
/// indices: sorted, empty parts dropped, touching ones joined.
pub fn coalesce(parts: impl IntoIterator<Item = (u32, u32)>) -> Vec<Range<u32>> {
    let mut all: Vec<Range<u32>> = parts
        .into_iter()
        .filter(|&(_, n)| n > 0)
        .map(|(first, n)| first..first + n)
        .collect();
    all.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<u32>> = Vec::with_capacity(all.len());
    for r in all {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cascade_cutout_program_validates() {
        shaders::validate(&crate::sun_tiles_gpu::cut_wgsl(CUT_DEPTH_WGSL)).expect("sun cascade cutout WGSL");
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [3.0, -7.0, 2.0],
            forward: [0.6, 0.8, -0.1],
            up: [0.0, 0.0, 1.0],
            fov: 1.1,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.2,
            far: 500.0,
        }
    }

    const SUN: [f32; 3] = [0.3, -0.2, 0.93];

    #[test]
    fn the_boost_rides_the_light_vectors_spare_word_and_zero_is_retails_block() {
        let b = SunBlock { light: [0.0, 0.0, 1.0, 0.0], ..Default::default() };
        assert_eq!(b.boosted(0.0), b, "no boost changes nothing");
        let on = b.boosted(0.35);
        assert_eq!((on.light[..3].to_vec(), on.light[3]), (vec![0.0, 0.0, 1.0], 0.35));
        assert_eq!(b.boosted(-1.0).light[3], 0.0, "never a dimmer sun");
    }

    #[test]
    fn the_live_scale_has_its_own_word_and_leaves_the_glamour_boost_alone() {
        let b = SunBlock { light: [0.0, 0.0, 1.0, 0.0], ..Default::default() }.boosted(0.35);
        assert_eq!(b.scaled(1.0), b);
        let twice = b.scaled(2.0);
        assert_eq!(twice.split[3], 1.0, "the word is the scale less 1");
        assert_eq!(twice.light, b.light, "the boost (strength and warmth) is the same");
        assert_eq!(b.scaled(0.0).split[3], -1.0, "a factor of 0 is no direct light");
        assert_eq!(b.scaled(0.0).light, b.light);
        assert_eq!(b.scaled(f32::NAN), b);
        // The scale does not move the boost the other way round either.
        assert_eq!(SunBlock::default().boosted(0.5).split[3], 0.0);
    }

    #[test]
    fn the_splits_rise_and_stop_at_the_shadow_distance() {
        let e = split_ends(0.2, 500.0);
        assert!(0.2 < e[0] && e[0] < e[1] && e[1] < e[2]);
        assert!((e[2] - (0.2 + DISTANCE)).abs() < 1.0, "{e:?}");
        let near = split_ends(0.2, 40.0);
        assert!((near[2] - 40.0).abs() < 1e-3, "{near:?}");
    }

    #[test]
    fn each_cascade_holds_its_slice_in_its_texture_and_depth_range() {
        let cam = camera();
        let cascades = fit(&cam, SUN, 300.0);
        for (k, c) in cascades.iter().enumerate() {
            let near = if k == 0 { cam.near } else { cascades[k - 1].end };
            for d in [near, c.end] {
                for p in corners(&cam, d) {
                    let at = |row: [f32; 4]| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3];
                    let (x, y, z) = (at(c.rows[0]), at(c.rows[1]), at(c.rows[2]));
                    assert!(x.abs() <= 1.0 + 1e-4 && y.abs() <= 1.0 + 1e-4, "cascade {k} depth {d}: {x} {y}");
                    assert!((0.0..=1.0).contains(&z), "cascade {k}: depth {z}");
                }
            }
            assert!(c.texel > 0.0 && c.bias > 0.0);
        }
    }

    #[test]
    fn a_caster_towards_the_sun_is_in_front_of_the_receiver_in_depth() {
        let cam = camera();
        let c = fit(&cam, SUN, 300.0)[0];
        let receiver = [3.5, -6.0, 2.0];
        let caster = [receiver[0] + SUN[0] * 40.0, receiver[1] + SUN[1] * 40.0, receiver[2] + SUN[2] * 40.0];
        let z = |p: [f32; 3]| c.rows[2][0] * p[0] + c.rows[2][1] * p[1] + c.rows[2][2] * p[2] + c.rows[2][3];
        assert!(z(caster) < z(receiver), "a point nearer the sun has the smaller depth");
        assert!(z(caster) > 0.0, "and is inside the cascade's reach");
    }

    #[test]
    fn a_camera_that_moves_less_than_a_texel_keeps_the_cascade_still() {
        let mut cam = camera();
        let a = fit(&cam, SUN, 300.0)[1];
        let (u, ..) = light_axes(SUN);
        // A thousandth of a texel along the map's axis.
        let step = a.texel * 0.001;
        for i in 0..3 {
            cam.position[i] += u[i] * step;
        }
        let b = fit(&cam, SUN, 300.0)[1];
        assert_eq!(a.rows[0][3], b.rows[0][3], "the snapped centre holds");
        assert_eq!(a.rows[0][0], b.rows[0][0]);
    }

    #[test]
    fn the_programs_rebuild_a_world_point_from_its_pixel_and_depth() {
        let cam = camera();
        for size in [(640u32, 480u32), (1280, 960)] {
            let view = ViewInputs::from_camera(&cam, (640, 480));
            let view = ViewInputs { size, ..view };
            let block = SunBlock::new(&view, &cam, &fit(&cam, SUN, 300.0), SUN).unwrap();
            for p in [[8.0f32, -2.0, 1.0], [5.0, -1.5, 3.0], [20.0, 10.0, -4.0]] {
                let c = &view.constants;
                let at = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
                let (cx, cy, cw) = (at(c[0]), at(c[1]), at(c[3]));
                assert!(cw > 0.0);
                let guest = [cx / cw * c[10][0] + c[11][0], cy / cw * c[10][1] + c[11][1]];
                let host = [guest[0] * size.0 as f32 / 640.0, guest[1] * size.1 as f32 / 480.0];
                let q = block.world(host, cw);
                for i in 0..3 {
                    assert!((q[i] - p[i]).abs() < 1e-2, "{size:?} {p:?} came back as {q:?}");
                }
            }
        }
    }

    #[test]
    fn the_programs_find_the_eye_at_clip_w_zero() {
        // The lightmap arm's live facing takes the normal's side from
        // `xps_sun_world(p, 0)`, the eye.
        let cam = camera();
        let view = ViewInputs::from_camera(&cam, (640, 480));
        let block = SunBlock::new(&view, &cam, &fit(&cam, SUN, 300.0), SUN).unwrap();
        for pixel in [[0.0, 0.0], [320.0, 240.0], [600.0, 17.0]] {
            let eye = block.world(pixel, 0.0);
            for i in 0..3 {
                assert!((eye[i] - cam.position[i]).abs() < 1e-3, "{pixel:?}: {eye:?}");
            }
        }
    }

    #[test]
    fn the_live_sun_param_turns_the_cascades_and_the_block() {
        // `render.sun` / `sun.yaw`, `sun.pitch` (sun_live) steer the
        // direction `GpuWorld::sun_frame` fits the cascades to and writes
        // into the block the lightmap arm lights with.
        let cam = camera();
        let view = ViewInputs::from_camera(&cam, (640, 480));
        let drawn = |yaw: f32, pitch: f32| {
            let mut live = crate::sun_live::Live::new();
            live.set_yaw(Some(yaw.to_radians()));
            live.set_pitch(Some(pitch.to_radians()));
            let to_sun = live.direction_at(SUN, 0);
            let cascades = fit(&cam, to_sun, 300.0);
            (to_sun, cascades, SunBlock::new(&view, &cam, &cascades, to_sun).unwrap())
        };
        let (front, front_cascades, front_block) = drawn(-150.0, 30.0);
        let (back, back_cascades, back_block) = drawn(30.0, 30.0);
        assert!(front[0] * back[0] + front[1] * back[1] + front[2] * back[2] < 0.0, "{front:?} {back:?}");
        for (to_sun, cascades, block) in [(front, front_cascades, front_block), (back, back_cascades, back_block)] {
            assert_eq!(block.light[..3], to_sun[..], "the block lights with the live sun");
            for c in &cascades {
                // The depth row runs away from the sun.
                let depth = unit([c.rows[2][0], c.rows[2][1], c.rows[2][2]]).unwrap();
                for i in 0..3 {
                    assert!((depth[i] + to_sun[i]).abs() < 1e-5, "{depth:?} against {to_sun:?}");
                }
            }
        }
        assert_ne!(front_cascades[0].rows, back_cascades[0].rows);
        // No override: the tag's sun.
        assert_eq!(crate::sun_live::Live::new().direction_at(SUN, 0), SUN);
    }

    #[test]
    fn a_singular_view_draws_no_sun() {
        let cam = camera();
        let mut view = ViewInputs::from_camera(&cam, (640, 480));
        view.constants[0] = [0.0; 4];
        assert!(SunBlock::new(&view, &cam, &fit(&cam, SUN, 300.0), SUN).is_none());
    }

    #[test]
    fn the_block_is_the_size_the_shader_declares() {
        // inv 3, off, pix, split, light, info 3, cascade 12 vectors.
        assert_eq!(std::mem::size_of::<SunBlock>(), 16 * (3 + 4 + 3 + 12 + 5));
    }

    #[test]
    fn touching_parts_make_one_range() {
        assert_eq!(coalesce([(10, 5), (0, 3), (15, 5), (3, 2), (40, 0), (30, 3)]), vec![0..5, 10..20, 30..33]);
        assert_eq!(coalesce([(4, 4), (6, 4)]), vec![4..10]);
        assert!(coalesce([(0, 0)]).is_empty());
    }

    fn lighting(ambient: [f32; 3], direct: [f32; 3]) -> frame_scene::Lighting {
        let mut words = [0u32; frame_scene::LIGHTING_WORDS];
        for k in 0..3 {
            words[4 + k] = ambient[k].to_bits();
            words[12 + k] = direct[k].to_bits();
        }
        frame_scene::Lighting { words, root: None, functions: Default::default() }
    }

    #[test]
    fn the_direct_share_is_the_directional_luma_over_the_sum() {
        // Equal colours: half of the record is direct light.
        let l = lighting([0.5, 0.25, 0.125], [0.5, 0.25, 0.125]);
        assert!((direct_share(Some(&l)) - 0.5).abs() < 1e-6);
        // No ambient: all of it; no direct light: none.
        assert_eq!(direct_share(Some(&lighting([0.0; 3], [0.4, 0.4, 0.4]))), 1.0);
        assert_eq!(direct_share(Some(&lighting([0.4, 0.4, 0.4], [0.0; 3]))), 0.0);
        // Three times the luma gives three quarters.
        let l = lighting([0.1, 0.1, 0.1], [0.3, 0.3, 0.3]);
        assert!((direct_share(Some(&l)) - 0.75).abs() < 1e-6);
    }

    #[test]
    fn no_lighting_a_black_record_or_a_bad_word_has_no_share() {
        assert_eq!(direct_share(None), 0.0);
        assert_eq!(direct_share(Some(&lighting([0.0; 3], [0.0; 3]))), 0.0);
        assert_eq!(direct_share(Some(&lighting([f32::NAN; 3], [0.5; 3]))), 0.0);
        assert_eq!(direct_share(Some(&lighting([-1.0; 3], [0.5; 3]))), 1.0, "a negative ambient counts as none");
    }

    #[test]
    fn the_receive_group_holds_the_blocks_three_resources() {
        let entries = SunShared::receive_layout_entries();
        let bindings: Vec<u32> = entries.iter().map(|e| e.binding).collect();
        assert_eq!(bindings, shaders::psh::SUN_RECEIVE_BINDINGS);
    }
}
