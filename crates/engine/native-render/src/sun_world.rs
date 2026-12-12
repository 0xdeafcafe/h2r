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
/// How many steps of the depth anchor a world's `reach` is (`fit`).
const ANCHOR_STEPS: f32 = 4.0;
/// The weight of the logarithmic split in the practical split scheme.
const SPLIT_LAMBDA: f32 = 0.7;
/// The caster side of a cascade's depth, in world units, when the world's
/// own extent is unknown.
pub const DEFAULT_REACH: f32 = 400.0;

/// One cascade: the world to its (x, y, depth, 1) rows and what the
/// lookup needs of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cascade {
    /// Rows, x and y in `[-1, 1]` and depth in `[0, 1]` over the cascade.
    pub rows: [[f32; 4]; 4],
    /// World size of one texel.
    pub texel: f32,
    /// One texel as depth.
    pub bias: f32,
    /// The view depth, in world units, at which the cascade ends.
    pub end: f32,
    /// The whole texels the rows' centre is snapped to across and down the
    /// light's `u` and `v`: the depth the cascade draws moves by the
    /// difference of two frames' cells and changes in no other way
    /// ([`RowsKey`], [`scroll`]).
    pub cell: [i64; 2],
}

/// The bundle arm's live direct strength for `light` at the live scale
/// `scale` (`sun_live::scale`): the light's weight (the sun's disc fade,
/// or the moon's share of the sun) times the scale. The arm lights with
/// the bundle's fitted sun in the light's colour ([`SunBlock::tinted`]),
/// so without it the moon lit the world as brightly as the noon sun
/// (docs/engine/native-render/lighting/day-night.md, "The moon"). The tag's
/// sun at the default scale is exactly 1. The clouds' cover is not in it:
/// the arm reads the cloud shadow map by place.
pub fn live_arm_strength(light: &crate::day_cycle::Light, scale: f32) -> f32 {
    scale * light.weight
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
        let cell = |a: [f32; 3]| (dot(a, centre) / texel).round();
        let (nu, nv) = (cell(u), cell(v));
        let (cu, cv) = (nu * texel, nv * texel);
        // The depth range is anchored to the world, not to the centre: its
        // origin steps down to a multiple of a quarter of `reach` along the
        // light, so while the centre stays inside one step the depth of a
        // point does not change as the centre moves, and a move is a shift
        // of whole texels across the layer. The range grows by the step so
        // it still holds the slice and `reach` of casters towards the sun
        // ([`ANCHOR_STEPS`]).
        let step = (reach / ANCHOR_STEPS).max(1.0);
        let anchor = (dot(w, centre) / step).floor() * step;
        let depth = reach + radius + step;
        let row = |a: [f32; 3], scale: f32, offset: f32| [a[0] * scale, a[1] * scale, a[2] * scale, offset];
        Cascade {
            rows: [
                row(u, 1.0 / radius, -cu / radius),
                row(v, 1.0 / radius, -cv / radius),
                row(w, 1.0 / depth, (reach - anchor) / depth),
                [0.0, 0.0, 0.0, 1.0],
            ],
            texel,
            bias: texel / depth,
            end: ends[k],
            cell: [nu as i64, nv as i64],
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

    /// The block with the live arm's direct strength `k` (`info[2].w`, `k`
    /// less 1; [`live_arm_strength`]): the bundle arm's live sun
    /// (`shaders::psh` `xps_lm_live_strength`) multiplies its fitted sun by
    /// it, so the moon lights at its own share of the sun and a set sun at
    /// none. 1 is the block itself, bit for bit.
    pub fn live_strength(mut self, k: f32) -> Self {
        if k != 1.0 && k.is_finite() {
            self.info[2][3] = k.max(0.0) - 1.0;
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
    /// The array `layers` are of: the copy's destination.
    texture: wgpu::Texture,
    /// The static world's depth by cascade, kept across frames
    /// ([`SunDepth::record`], docs/engine/native-render/lighting/dynamic-lighting.md,
    /// "The frame"): a second array of the same shape (48 MiB), never sampled.
    cache: wgpu::Texture,
    cache_layers: Arc<Vec<wgpu::TextureView>>,
    /// The cache as an array, for the scroll's copy ([`SunDepth::record`]).
    cache_map: wgpu::TextureView,
    /// Compares a depth with a cascade's, `LessEqual`, linear (2 by 2).
    pub compare: wgpu::Sampler,
    /// A black page: the direct page of a batch the sun does not light,
    /// and of every batch while the row is not Dynamic.
    pub black: wgpu::TextureView,
    /// The cascade generation ([`cascade_generation`]) this array was made
    /// at: a holder of a group over [`Self::map`] makes it again when the
    /// generation changes ([`Keyed`]).
    pub generation: u64,
    /// Whether [`Self::map`] is the full cascade array (false: the
    /// one-texel placeholder a mode that draws no cascades binds).
    pub built: bool,
}

impl SunShared {
    /// The full cascade array (3 layers of `EDGE` squared, 48 MiB, and the
    /// same again for the static cache), at the
    /// current generation.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::make(device, queue, EDGE, None, cascade_generation(), true)
    }

    /// The same resources with a one-texel cascade array: what a holder
    /// binds until [`sync_cascades`] builds the real one.
    fn placeholder(device: &wgpu::Device, queue: &wgpu::Queue, generation: u64) -> Self {
        Self::make(device, queue, 1, None, generation, false)
    }

    /// `kept`'s block, sampler and black page with a new cascade array.
    fn make(device: &wgpu::Device, queue: &wgpu::Queue, edge: u32, kept: Option<&SunShared>, generation: u64, built: bool) -> Self {
        let make_array = |label: &'static str, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: edge, height: edge, depth_or_array_layers: CASCADES as u32 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let layers_of = |texture: &wgpu::Texture| {
            Arc::new(
                (0..CASCADES as u32)
                    .map(|k| {
                        texture.create_view(&wgpu::TextureViewDescriptor {
                            label: Some("sun cascade"),
                            dimension: Some(wgpu::TextureViewDimension::D2),
                            base_array_layer: k,
                            array_layer_count: Some(1),
                            ..Default::default()
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let texture = make_array(
            "sun cascades",
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
        );
        let map = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("sun cascades"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = layers_of(&texture);
        let cache = make_array(
            "sun cascades static",
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let cache_layers = layers_of(&cache);
        let cache_map = cache.create_view(&wgpu::TextureViewDescriptor {
            label: Some("sun cascades static"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        if let Some(k) = kept {
            return Self { block: k.block.clone(), map, layers, texture, cache, cache_layers, cache_map, compare: k.compare.clone(), black: k.black.clone(), generation, built };
        }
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
        Self { block, map, layers, texture, cache, cache_layers, cache_map, compare, black, generation, built }
    }

    /// The cascade array's texture (a test reads its layers back).
    pub fn cascade_texture(&self) -> &wgpu::Texture {
        &self.texture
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
/// false for a level with no sun at all (no bundle and none in its sky:
/// Dynamic's row draws the live sky term alone, `native_world_glue`), and
/// on a map retire.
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

/// Each device's [`SunShared`]: made with a placeholder cascade array when a
/// world with a sun bake loads and read where a sun program's texture groups
/// are made; the real array is built by [`sync_cascades`].
static SHARED: std::sync::Mutex<Vec<(wgpu::Device, SunShared)>> = std::sync::Mutex::new(Vec::new());

static CASCADE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts the builds and frees of the cascade array ([`sync_cascades`]). A
/// group over [`SunShared::map`] is stale when its generation differs.
pub fn cascade_generation() -> u64 {
    CASCADE_GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether a Lighting value draws the sun's cascades: Dynamic's world stage
/// does ([`crate::gpu::GpuWorld::sun_frame`]); Retail and Evolved read none
/// (Evolved's bounce frame draws no cascade).
pub const fn cascades_needed(dynamic: bool) -> bool {
    dynamic
}

/// What a mode switch does to the cascade array: `Some(true)` builds it,
/// `Some(false)` frees it, `None` leaves it (`built` already is `want`).
pub const fn cascade_step(built: bool, dynamic: bool) -> Option<bool> {
    if built == cascades_needed(dynamic) { None } else { Some(cascades_needed(dynamic)) }
}

/// Builds the cascade array on the first frame of a mode that draws it and
/// frees it on a switch away, bumping [`cascade_generation`] both times.
/// Nothing happens (no allocation, no bump) while the mode is unchanged.
/// Returns whether it changed the array.
pub fn sync_cascades(device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    let Some((_, held)) = all.iter_mut().find(|(d, _)| d == device) else { return false };
    let Some(build) = cascade_step(held.built, receive_enabled()) else { return false };
    let generation = CASCADE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    *held = if build {
        SunShared::make(device, queue, EDGE, Some(held), generation, true)
    } else {
        SunShared::make(device, queue, 1, Some(held), generation, false)
    };
    true
}

/// `held`, or `device`'s resources when their cascades were made again
/// since `held` was taken ([`cascade_generation`]).
pub fn current(device: &wgpu::Device, held: &SunShared) -> SunShared {
    match registered(device) {
        Some(now) if now.generation != held.generation => now,
        _ => held.clone(),
    }
}

/// A value made from the cascades, made again when [`cascade_generation`]
/// has changed since it was.
pub struct Keyed<T> {
    generation: u64,
    value: Option<T>,
}

impl<T> Default for Keyed<T> {
    fn default() -> Self {
        Self { generation: 0, value: None }
    }
}

impl<T> Keyed<T> {
    /// The value made at `generation`; `make` runs on the first call and
    /// whenever `generation` is not the one the value was made at.
    pub fn get(&mut self, generation: u64, make: impl FnOnce() -> T) -> &T {
        if self.value.is_none() || self.generation != generation {
            self.value = Some(make());
            self.generation = generation;
        }
        self.value.as_ref().expect("made above")
    }
}

/// `device`'s sun resources, made at the first call (with the placeholder
/// cascades, until [`sync_cascades`]).
pub fn shared(device: &wgpu::Device, queue: &wgpu::Queue) -> SunShared {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = all.iter().find(|(d, _)| d == device) {
        return s.clone();
    }
    let mut made = SunShared::placeholder(device, queue, cascade_generation());
    // A first call in a mode that draws cascades builds them at once.
    if cascades_needed(receive_enabled()) {
        let generation = CASCADE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        made = SunShared::make(device, queue, EDGE, Some(&made), generation, true);
    }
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

/// The scroll's copy of depth: one triangle over the layer whose fragments
/// write the depth the cache array holds `(dx, -dy)` texels away. The
/// instance index carries the layer and the shift (a copy of part of a
/// depth texture is not allowed, a draw is): layer in bits 24 and up, then
/// `dy + 2048` and `dx + 2048` in 12 bits each ([`blit_instance`]).
const BLIT_WGSL: &str = r#"
@group(0) @binding(0) var cache: texture_depth_2d_array;

struct Out {
    @builtin(position) p: vec4f,
    @location(0) @interpolate(flat) at: vec3i,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32, @builtin(instance_index) n: u32) -> Out {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: Out;
    o.p = vec4f(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    o.at = vec3i(i32(n & 0xfffu) - 2048, i32((n >> 12u) & 0xfffu) - 2048, i32(n >> 24u));
    return o;
}

struct Depth { @builtin(frag_depth) d: f32 };

@fragment
fn fs_main(o: Out) -> Depth {
    let c = vec2i(o.p.xy) + vec2i(o.at.x, -o.at.y);
    return Depth(textureLoad(cache, c, o.at.z, 0));
}
"#;

/// The instance the scroll's draw is given for `layer` and a shift `d`
/// (`d` under 2048 in each axis, [`scroll`] for an edge of 2048).
pub(crate) fn blit_instance(layer: u32, d: [i64; 2]) -> u32 {
    ((layer & 0xff) << 24) | (((d[1] + 2048) as u32 & 0xfff) << 12) | ((d[0] + 2048) as u32 & 0xfff)
}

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
    /// The local lights' face slots ([`Self::face_writes`],
    /// [`Self::record_faces`]).
    faces: std::sync::Mutex<Faces>,
    /// What each cascade's cached static depth holds
    /// ([`SunShared`]'s `cache`, [`Self::record`]).
    kept: std::sync::Mutex<StaticCache>,
    /// Moves a layer's depth to its neighbouring cell ([`BLIT_WGSL`]).
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    /// The blit's group over the cache array it was made for.
    blit_group: std::sync::Mutex<Option<(wgpu::TextureView, wgpu::BindGroup)>>,
    device: wgpu::Device,
}

/// The part of a cascade's rows the static depth depends on: all of them
/// but the two offsets that follow the snapped centre (the `u` and `v`
/// rows' fourth entries). The depth range is anchored ([`fit`]), so the rest
/// changes with the sun's direction, the view's lens (the radius) and the
/// anchor's step only. Compared bit for bit: a NaN equals itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowsKey([u32; 16]);

impl RowsKey {
    pub(crate) fn of(rows: &[[f32; 4]; 4]) -> Self {
        let mut r = *rows;
        r[0][3] = 0.0;
        r[1][3] = 0.0;
        Self(bytemuck::cast(r))
    }
}

/// What a cascade's cached static depth was drawn with, bar where on the
/// map it is centred: the cascade's [`RowsKey`] and the world (its
/// vertices, ranges, cutouts and the edits made to it so far). The same
/// again holds the same depth, shifted by the cells' difference.
#[derive(Clone)]
struct StaticDrawn {
    layer: wgpu::TextureView,
    rows: RowsKey,
    world: wgpu::Buffer,
    ranges: Arc<Vec<Range<u32>>>,
    cutouts: Arc<Vec<(Range<u32>, wgpu::BindGroup)>>,
    edits: u64,
}

impl PartialEq for StaticDrawn {
    fn eq(&self, o: &Self) -> bool {
        self.layer == o.layer
            && self.rows == o.rows
            && self.world == o.world
            && Arc::ptr_eq(&self.ranges, &o.ranges)
            && Arc::ptr_eq(&self.cutouts, &o.cutouts)
            && self.edits == o.edits
    }
}

/// What a frame does to a cascade's cached layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// It holds the depth for this centre.
    Keep,
    /// It holds the depth for a centre `[dx, dy]` cells away (`dx` along
    /// `u`, `dy` along `v`), less than the layer's edge: the overlap is
    /// moved and the strips that came into view drawn ([`scroll`]).
    Scroll([i64; 2]),
    /// Drawn whole.
    Redraw,
}

/// What each cascade's cached layer holds: a key and the cell it is
/// centred on.
pub(crate) struct CascadeCache<K> {
    held: [Option<(K, [i64; 2])>; CASCADES],
    /// [`lost_count`] when the layers were last trusted.
    lost: u64,
}

impl<K> Default for CascadeCache<K> {
    fn default() -> Self {
        Self { held: std::array::from_fn(|_| None), lost: 0 }
    }
}

impl<K: PartialEq> CascadeCache<K> {
    /// What cascade `k`'s layer, `edge` texels across, needs for `key` and
    /// `cell`; it then holds them. A key that differs, or a shift of an
    /// edge or more along either axis, redraws it whole. `lost` is the
    /// frame's [`lost_count`]: a frame's writes and passes that never ran
    /// leave every layer unknown.
    pub(crate) fn plan(&mut self, k: usize, key: K, cell: [i64; 2], edge: u32, lost: u64) -> Refresh {
        if self.lost != lost {
            self.held = std::array::from_fn(|_| None);
            self.lost = lost;
        }
        let refresh = match &self.held[k] {
            Some((held, at)) if *held == key => {
                let d = [cell[0] - at[0], cell[1] - at[1]];
                if d == [0, 0] {
                    Refresh::Keep
                } else if d.iter().all(|n| n.unsigned_abs() < u64::from(edge)) {
                    Refresh::Scroll(d)
                } else {
                    Refresh::Redraw
                }
            }
            _ => Refresh::Redraw,
        };
        self.held[k] = Some((key, cell));
        refresh
    }
}

type StaticCache = CascadeCache<StaticDrawn>;

/// A rectangle of texels: x, y, width and height.
pub(crate) type Rect = [u32; 4];

/// The moves that carry a layer's depth to a centre `d = [dx, dy]` cells
/// away: what the new layer shares with the old, and the strips that were
/// not in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scroll {
    /// The overlap in the new layer, and where it was in the old: the new
    /// layer's `(x, y)` is the old one's `(x + dx, y - dy)` (the layer's
    /// rows run down while `v` runs up).
    pub overlap: Rect,
    pub from: [u32; 2],
    /// The rest of the new layer, in at most two rectangles that do not
    /// meet: the full-height column the shift in `u` exposed, then the
    /// rows the shift in `v` exposed beside the overlap.
    pub strips: Vec<Rect>,
}

/// [`Scroll`] for a shift of `d` in a layer `edge` across, or `None` where
/// nothing is shared (a shift of the edge or more in either axis).
pub(crate) fn scroll(d: [i64; 2], edge: u32) -> Option<Scroll> {
    let e = i64::from(edge);
    if d[0].abs() >= e || d[1].abs() >= e {
        return None;
    }
    let (dx, dy) = (d[0], d[1]);
    let (w, h) = (e - dx.abs(), e - dy.abs());
    // New columns that came from the old layer: x from max(0, -dx).
    let (ox, oy) = (0.max(-dx), 0.max(dy));
    let from = [0.max(dx) as u32, 0.max(-dy) as u32];
    let mut strips = Vec::new();
    if dx != 0 {
        let x = if dx > 0 { e - dx } else { 0 };
        strips.push([x as u32, 0, dx.unsigned_abs() as u32, edge]);
    }
    if dy != 0 {
        let y = if dy > 0 { 0 } else { e + dy };
        strips.push([ox as u32, y as u32, w as u32, dy.unsigned_abs() as u32]);
    }
    Some(Scroll { overlap: [ox as u32, oy as u32, w as u32, h as u32], from, strips })
}

/// The indices of `spheres` that meet the clip volume of `rows`; a mesh
/// with no sphere meets every cascade. A cascade draws only these.
pub(crate) fn meeting(rows: &[[f32; 4]; 4], spheres: impl IntoIterator<Item = Option<([f32; 3], f32)>>) -> Vec<usize> {
    spheres
        .into_iter()
        .enumerate()
        .filter(|(_, s)| s.is_none_or(|s| sphere_meets(rows, s)))
        .map(|(i, _)| i)
        .collect()
}

/// One local-light face's uniform and group, kept and rewritten in place,
/// with the rows written into it.
struct FaceSlot {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    rows: [[f32; 4]; 4],
}

/// Whether a slot's rows are `rows`, bit for bit: rows holding a NaN
/// match themselves, so they do not make a slot every frame.
fn same_rows(held: &[[f32; 4]; 4], rows: &[[f32; 4]; 4]) -> bool {
    bytemuck::bytes_of(held) == bytemuck::bytes_of(rows)
}

/// What a face layer was last drawn with: the layer, its rows, the
/// world (its vertices, its ranges and the edits made to it so far) and
/// the revisions of the casters that met it ([`SunMesh::revision`]). The
/// same again draws the same depth, so the layer is not drawn.
struct FaceDrawn {
    layer: wgpu::TextureView,
    rows: [[f32; 4]; 4],
    world: wgpu::Buffer,
    ranges: Arc<Vec<Range<u32>>>,
    edits: u64,
    casters: Vec<u64>,
}

impl PartialEq for FaceDrawn {
    fn eq(&self, o: &Self) -> bool {
        self.layer == o.layer
            && self.rows == o.rows
            && self.world == o.world
            && Arc::ptr_eq(&self.ranges, &o.ranges)
            && self.edits == o.edits
            && self.casters == o.casters
    }
}

/// Edits made to a world's vertices in place (`GpuWorld::write_run`).
static WORLD_EDITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Says a world's vertices were rewritten in place: every local light's
/// face is drawn again.
pub fn world_edited() {
    WORLD_EDITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Default)]
struct Faces {
    slots: Vec<FaceSlot>,
    /// What each layer the last call named holds, by layer.
    drawn: Vec<FaceDrawn>,
    /// [`writes_lost`]'s count when the slots' rows were last trusted.
    lost: u64,
}

/// Frames whose writes ([`crate::gpu::SunFrame::writes`]) were made and
/// then not run: the stage that carried them drew nothing.
static WRITES_LOST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Says a sun frame's writes were not run (its stage drew nothing): the
/// kept caster meshes and face rows they would have filled are written
/// again in full by the next frame.
pub fn writes_lost() {
    WRITES_LOST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn lost_count() -> u64 {
    WRITES_LOST.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the sphere `(centre, radius)` meets the clip volume of `rows`
/// (clip x, y, depth and w; inside is `-w <= x, y <= w`, `0 <= depth <= w`).
/// A degenerate plane rules nothing out.
pub fn sphere_meets(rows: &[[f32; 4]; 4], (centre, radius): ([f32; 3], f32)) -> bool {
    let [x, y, z, w] = *rows;
    let add = |a: [f32; 4], b: [f32; 4], s: f32| std::array::from_fn::<f32, 4, _>(|i| a[i] + s * b[i]);
    let planes = [add(w, x, 1.0), add(w, x, -1.0), add(w, y, 1.0), add(w, y, -1.0), z, add(w, z, -1.0)];
    planes.iter().all(|p| {
        let n = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        if !n.is_finite() || n <= 1e-12 {
            return true;
        }
        let d = (p[0] * centre[0] + p[1] * centre[1] + p[2] * centre[2] + p[3]) / n;
        // A distance that is not a number rules nothing out either.
        d.is_nan() || d >= -radius
    })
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
        let blit_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sun cascade scroll"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sun cascade scroll"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sun cascade scroll"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sun cascade scroll"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState { module: &blit_module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &blit_module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            multiview_mask: None,
            cache: None,
        });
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
        Self { world, mesh, world_cut, mesh_cut, layout, rows, groups,
            faces: Default::default(),
            kept: Default::default(),
            blit,
            blit_layout,
            blit_group: Default::default(),
            device: device.clone(),
        }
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

    /// Draws every cascade. Each keeps its static world's depth in the
    /// cache array (`SunShared::cache`) and the cell its centre was snapped
    /// to ([`Cascade::cell`]): the same rows and world keep the layer, a
    /// centre a few cells away scrolls it ([`scroll`]: the overlap is
    /// drawn from the cache by [`BLIT_WGSL`] and only the strips that came
    /// into view are drawn from the world, then the layer is copied back
    /// to the cache), and anything else draws it whole. Every frame the
    /// cache layer is copied over the live layer and only the `casters`
    /// meeting the cascade are drawn on top, with depth `Less` over the
    /// copy: the layer holds what drawing the world and the casters
    /// together would.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        shared: &SunShared,
        cascades: &[Cascade; CASCADES],
        world: &SunGeometry,
        casters: &[SunMesh],
    ) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let lost = lost_count();
        let edits = WORLD_EDITS.load(std::sync::atomic::Ordering::Relaxed);
        let edge = shared.texture.width();
        let size = wgpu::Extent3d { width: edge, height: shared.texture.height(), depth_or_array_layers: 1 };
        fn layer_of(texture: &wgpu::Texture, z: u32) -> wgpu::TexelCopyTextureInfo<'_> {
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z },
                aspect: wgpu::TextureAspect::All,
            }
        }
        for (k, layer) in shared.layers.iter().enumerate() {
            let cache = &shared.cache_layers[k];
            let key = StaticDrawn {
                layer: cache.clone(),
                rows: RowsKey::of(&cascades[k].rows),
                world: world.vertices.clone(),
                ranges: Arc::clone(&world.ranges),
                cutouts: Arc::clone(&world.cutouts),
                edits,
            };
            let refresh = kept.plan(k, key, cascades[k].cell, edge, lost);
            let (cache_to_live, live_to_cache) = (
                (layer_of(&shared.cache, k as u32), layer_of(&shared.texture, k as u32)),
                (layer_of(&shared.texture, k as u32), layer_of(&shared.cache, k as u32)),
            );
            match (refresh, if let Refresh::Scroll(d) = refresh { scroll(d, edge).map(|s| (d, s)) } else { None }) {
                (Refresh::Keep, _) => encoder.copy_texture_to_texture(cache_to_live.0, cache_to_live.1, size),
                (Refresh::Scroll(_), Some((d, moves))) => {
                    let group = self.blit_group_for(&shared.cache_map);
                    self.scroll_pass(encoder, layer, &self.groups[k], world, &group, blit_instance(k as u32, d), &moves);
                    encoder.copy_texture_to_texture(live_to_cache.0, live_to_cache.1, size);
                }
                _ => {
                    self.draw_pass(encoder, cache, &self.groups[k], Some(world), std::iter::empty::<&SunMesh>(), wgpu::LoadOp::Clear(1.0));
                    encoder.copy_texture_to_texture(cache_to_live.0, cache_to_live.1, size);
                }
            }
            let mine = meeting(&cascades[k].rows, casters.iter().map(|m| m.sphere));
            if !mine.is_empty() {
                self.draw_pass(encoder, layer, &self.groups[k], None, mine.iter().map(|&i| &casters[i]), wgpu::LoadOp::Load);
            }
        }
    }

    /// The scroll's group over `cache`, kept while it is the same array.
    fn blit_group_for(&self, cache: &wgpu::TextureView) -> wgpu::BindGroup {
        let mut held = self.blit_group.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((view, group)) = held.as_ref()
            && view == cache
        {
            return group.clone();
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sun cascade scroll"),
            layout: &self.blit_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(cache) }],
        });
        *held = Some((cache.clone(), group.clone()));
        group
    }

    /// One pass over a live `layer` that holds the static depth of the
    /// centre `moves` leads to: cleared, the overlap read back from the
    /// cache array (one draw of `instance`, scissored to the overlap), and
    /// the world drawn into each of the strips.
    #[allow(clippy::too_many_arguments)]
    fn scroll_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: &wgpu::TextureView,
        rows: &wgpu::BindGroup,
        world: &SunGeometry,
        cache: &wgpu::BindGroup,
        instance: u32,
        moves: &Scroll,
    ) {
        let mut pass = self.begin(encoder, layer, wgpu::LoadOp::Clear(1.0));
        let [x, y, w, h] = moves.overlap;
        if w > 0 && h > 0 {
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, cache, &[]);
            pass.set_scissor_rect(x, y, w, h);
            pass.draw(0..3, instance..instance + 1);
        }
        pass.set_bind_group(0, rows, &[]);
        for &[x, y, w, h] in &moves.strips {
            pass.set_scissor_rect(x, y, w, h);
            self.draw_world(&mut pass, world);
        }
    }

    /// A face slot holding `rows`: its uniform and group, made with them.
    fn face_slot(&self, device: &wgpu::Device, rows: &[[f32; 4]; 4]) -> FaceSlot {
        let buffer = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("local shadow face rows"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        buffer.slice(..).get_mapped_range_mut().expect("mapped at creation").copy_from_slice(bytemuck::bytes_of(rows));
        buffer.unmap();
        let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
            label: Some("local shadow face rows"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        FaceSlot { buffer, group, rows: *rows }
    }

    /// Puts `rows` (each face's clip x, y, depth and w, by face index) in
    /// the face slots [`Self::record_faces`] draws with: a slot made where
    /// there are more faces than ever before, and a write pushed to
    /// `writes` (run ahead of the faces in their submission) for each slot
    /// whose rows differ from the last written. The slots are kept, so a
    /// view's lights make no buffer or group once there are slots for
    /// them, and a light that has not moved writes nothing
    /// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    pub fn face_writes(&self, device: &wgpu::Device, rows: &[[[f32; 4]; 4]], writes: &mut Vec<crate::sun_tiles_gpu::BufferWrite>) {
        let mut faces = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        let lost = lost_count();
        if faces.lost != lost {
            // The last writes may not have run: write every slot again.
            for slot in &mut faces.slots {
                slot.rows = [[f32::NAN; 4]; 4];
            }
            faces.drawn.clear();
            faces.lost = lost;
        }
        for (i, r) in rows.iter().enumerate() {
            match faces.slots.get_mut(i) {
                Some(slot) if same_rows(&slot.rows, r) => {}
                Some(slot) => {
                    writes.push((slot.buffer.clone(), 0, bytemuck::bytes_of(r).to_vec()));
                    slot.rows = *r;
                }
                None => {
                    let slot = self.face_slot(device, r);
                    faces.slots.push(slot);
                }
            }
        }
    }

    /// Draws the depth of `faces` (a view of one depth layer and the rows
    /// of its clip x, y, depth and w) with the world and `casters`, the
    /// pass the cascades use with a perspective's fourth row. Each face
    /// reads its slot's uniform, which [`Self::face_writes`] filled ahead
    /// of the pass; a face whose slot does not hold its rows (a caller that
    /// wrote none) gets a new slot made with them. A face whose layer
    /// already holds the same rows drawn over the same world and the same
    /// casters (those whose sphere meets it, by revision) is not drawn
    /// again: a still light over still casters costs nothing
    /// (docs/engine/native-render/lighting/dynamic-lighting.md, slice 6).
    pub fn record_faces(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        faces: &[(&wgpu::TextureView, [[f32; 4]; 4])],
        world: &SunGeometry,
        casters: &[SunMesh],
    ) -> usize {
        let mut held = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        let held = &mut *held;
        // What each layer of this call holds after it; a layer this call
        // does not name is let go (with the array a resize replaced), and
        // is drawn again when named.
        let mut records = Vec::with_capacity(faces.len());
        let mut drawn = 0;
        for (i, (view, rows)) in faces.iter().enumerate() {
            if held.slots.get(i).is_none_or(|s| !same_rows(&s.rows, rows)) {
                let slot = self.face_slot(device, rows);
                if i < held.slots.len() {
                    held.slots[i] = slot;
                } else {
                    held.slots.push(slot);
                }
            }
            let mut meeting: Vec<u64> = casters
                .iter()
                .filter(|m| m.sphere.is_none_or(|s| sphere_meets(rows, s)))
                .map(|m| m.revision)
                .collect();
            meeting.sort_unstable();
            let now = FaceDrawn {
                layer: (*view).clone(),
                rows: *rows,
                world: world.vertices.clone(),
                ranges: Arc::clone(&world.ranges),
                edits: WORLD_EDITS.load(std::sync::atomic::Ordering::Relaxed),
                casters: meeting,
            };
            let holds = held.drawn.iter().find(|d| d.layer == now.layer).is_some_and(|d| *d == now);
            if !holds {
                self.draw_layer(encoder, view, &held.slots[i].group, world, casters);
                drawn += 1;
            }
            records.push(now);
        }
        held.drawn = records;
        drawn
    }

    fn draw_layer(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: &wgpu::TextureView,
        group: &wgpu::BindGroup,
        world: &SunGeometry,
        casters: &[SunMesh],
    ) {
        self.draw_pass(encoder, layer, group, Some(world), casters.iter(), wgpu::LoadOp::Clear(1.0));
    }

    /// One depth pass over `layer`: `world`'s parts where given, then the
    /// `casters`, over what `load` leaves in the layer.
    fn draw_pass<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: &wgpu::TextureView,
        group: &wgpu::BindGroup,
        world: Option<&SunGeometry>,
        casters: impl Iterator<Item = &'a SunMesh> + Clone,
        load: wgpu::LoadOp<f32>,
    ) {
        let mut pass = self.begin(encoder, layer, load);
        pass.set_bind_group(0, group, &[]);
        if let Some(world) = world {
            self.draw_world(&mut pass, world);
        }
        if casters.clone().next().is_some() {
            pass.set_pipeline(&self.mesh);
            for mesh in casters.clone().filter(|m| m.solid > 0) {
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

    /// A pass over `layer`'s depth, which `load` clears or keeps.
    fn begin(&self, encoder: &mut wgpu::CommandEncoder, layer: &wgpu::TextureView, load: wgpu::LoadOp<f32>) -> wgpu::RenderPass<'static> {
        encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sun cascade"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations { load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: gfx::timing::pass_stamps("sun cascade").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime()
    }

    /// The world's solid parts, then its cutouts, in the pass's scissor,
    /// with the rows group bound at 0.
    fn draw_world(&self, pass: &mut wgpu::RenderPass<'_>, world: &SunGeometry) {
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
///
/// Each caster's mesh is kept by game view `view` and object handle
/// (`HeldCasters`): a caster whose definition, nodes and sphere are the
/// last frame's is neither skinned nor uploaded again, and one that moved
/// is skinned into its kept buffers, the bytes pushed to `writes` (run
/// ahead of the cascades in their submission), so a settled scene makes
/// no buffer a frame (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
pub fn caster_meshes<'a>(
    device: &wgpu::Device,
    map_epoch: u64,
    view: u8,
    casters: impl IntoIterator<Item = &'a frame_scene::NearbyCaster>,
    writes: &mut Vec<crate::sun_tiles_gpu::BufferWrite>,
) -> Vec<SunMesh> {
    let Some(models) = crate::sun_casters::models_for(map_epoch) else {
        return Vec::new();
    };
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.begin(device, map_epoch, lost_count());
    let out = casters
        .into_iter()
        .filter(|c| c.strength > crate::sun_casters::DRAW_THRESHOLD)
        .filter(|c| !c.nodes.is_empty() && c.nodes.iter().all(frame_scene::NodeMatrix::is_finite))
        .filter_map(|c| {
            let key = (view, c.handle);
            if let Some(kept) = held.still(key, c) {
                return Some(kept);
            }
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
            let sphere = crate::sun_casters::tight_sphere(&mesh);
            let made = SunMesh::refill(
                held.mesh(key),
                device,
                &mesh.positions,
                &mesh.normals,
                &mesh.indices,
                &mesh.uvs,
                &mesh.cutouts,
                sphere,
                writes,
            )
            .ok()?;
            held.keep(key, c, made.clone());
            Some(made)
        })
        .collect();
    held.end();
    out
}

/// Calls of [`caster_meshes`] a caster may miss before its kept mesh goes:
/// a few frames of every view.
const KEEP_CALLS: u64 = 32;

/// One caster's kept mesh and the pose it was skinned at.
struct HeldCaster {
    definition: u32,
    nodes: Vec<frame_scene::NodeMatrix>,
    sphere: ([f32; 3], f32),
    mesh: SunMesh,
    /// The [`HeldCasters::call`] that last used it.
    used: u64,
}

/// The cascades' caster meshes, kept by (game view, object handle) for
/// one device and map: each view has its own, so two views posing one
/// object apart never share bytes within a submission.
#[derive(Default)]
struct HeldCasters {
    device: Option<wgpu::Device>,
    epoch: u64,
    lost: u64,
    call: u64,
    by: std::collections::HashMap<(u8, u32), HeldCaster>,
    gauge: Option<mem_watch::Gauge>,
}

impl HeldCasters {
    /// Starts a call: everything goes for another device or map, and every
    /// mesh is written again in full after lost writes.
    fn begin(&mut self, device: &wgpu::Device, epoch: u64, lost: u64) {
        if self.device.as_ref() != Some(device) || self.epoch != epoch {
            self.by.clear();
            self.device = Some(device.clone());
            self.epoch = epoch;
        }
        if self.lost != lost {
            // Keep the buffers; forget the poses, so each is refilled.
            for h in self.by.values_mut() {
                h.nodes.clear();
            }
            self.lost = lost;
        }
        self.call += 1;
    }

    /// The kept mesh of `key` when `c` is posed as it was skinned.
    fn still(&mut self, key: (u8, u32), c: &frame_scene::NearbyCaster) -> Option<SunMesh> {
        let call = self.call;
        let h = self.by.get_mut(&key)?;
        if h.definition != c.definition || h.sphere != c.sphere || h.nodes != c.nodes {
            return None;
        }
        h.used = call;
        Some(h.mesh.clone())
    }

    /// The kept mesh of `key` whose buffers a new pose is written into.
    fn mesh(&self, key: (u8, u32)) -> Option<&SunMesh> {
        self.by.get(&key).map(|h| &h.mesh)
    }

    fn keep(&mut self, key: (u8, u32), c: &frame_scene::NearbyCaster, mesh: SunMesh) {
        let used = self.call;
        self.by.insert(key, HeldCaster { definition: c.definition, nodes: c.nodes.clone(), sphere: c.sphere, mesh, used });
    }

    /// Drops what has not been used for [`KEEP_CALLS`] calls, and
    /// publishes the kept bytes (`native.sun_caster_mesh_bytes`).
    fn end(&mut self) {
        let call = self.call;
        self.by.retain(|_, h| h.used + KEEP_CALLS >= call);
        let bytes = self
            .by
            .values()
            .map(|h| h.mesh.vertices.size() + h.mesh.indices.size() + h.mesh.uvs.as_ref().map_or(0, wgpu::Buffer::size))
            .sum();
        self.gauge.get_or_insert_with(|| MESH_BYTES.track(0)).set(bytes);
    }
}

static MESH_BYTES: mem_watch::Counter = mem_watch::Counter::new("native.sun_caster_mesh_bytes");

static HELD: std::sync::LazyLock<std::sync::Mutex<HeldCasters>> = std::sync::LazyLock::new(Default::default);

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
    /// Only Dynamic draws the cascades; a switch builds or frees them once.
    #[test]
    fn cascades_follow_the_mode() {
        assert!(cascades_needed(true) && !cascades_needed(false));
        assert_eq!(cascade_step(false, true), Some(true), "Dynamic builds them");
        assert_eq!(cascade_step(true, false), Some(false), "a switch away frees them");
        assert_eq!(cascade_step(true, true), None);
        assert_eq!(cascade_step(false, false), None);
    }

    /// A holder's value is made again when the generation changes, and only then.
    #[test]
    fn a_keyed_value_follows_the_generation() {
        let mut made = 0;
        let mut held: Keyed<u32> = Keyed::default();
        assert_eq!(*held.get(1, || { made += 1; 10 }), 10);
        assert_eq!(*held.get(1, || { made += 1; 11 }), 10, "the same generation keeps it");
        assert_eq!(*held.get(2, || { made += 1; 12 }), 12, "a new generation makes it again");
        assert_eq!(made, 2);
    }

    use super::*;

    /// A face's clip volume: a sphere inside or straddling a plane meets
    /// it, one wholly past any plane does not, and rows with no plane rule
    /// nothing out.
    #[test]
    fn a_sphere_meets_a_faces_clip_volume_unless_wholly_past_a_plane() {
        // x and y in [-1, 1], depth in [0, 1], w = 1.
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        assert!(sphere_meets(&rows, ([0.0, 0.0, 0.5], 0.1)), "inside");
        assert!(!sphere_meets(&rows, ([5.0, 0.0, 0.5], 1.0)), "past x = 1 by 4, radius 1");
        assert!(sphere_meets(&rows, ([5.0, 0.0, 0.5], 4.5)), "reaches back over x = 1");
        assert!(!sphere_meets(&rows, ([0.0, 0.0, -2.0], 1.0)), "behind the near plane");
        assert!(!sphere_meets(&rows, ([0.0, 0.0, 3.0], 1.0)), "past the far plane");
        assert!(sphere_meets(&[[0.0; 4]; 4], ([1e6, 0.0, 0.0], 1.0)), "degenerate rows rule nothing out");
        assert!(sphere_meets(&rows, ([f32::NAN, 0.0, 0.0], 1.0)), "a centre that is not a number is drawn");
    }

    /// A face slot matches its rows bit for bit: rows with a NaN match
    /// themselves (no new slot each frame) and a lost slot's NaN rows
    /// match no real ones (written again).
    #[test]
    fn face_rows_match_bit_for_bit() {
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let mut odd = rows;
        odd[2][3] = f32::NAN;
        assert!(same_rows(&rows, &rows));
        assert!(same_rows(&odd, &odd), "NaN rows are the same rows");
        assert!(!same_rows(&[[f32::NAN; 4]; 4], &rows));
        let mut moved = rows;
        moved[0][3] = f32::from_bits(moved[0][3].to_bits() + 1);
        assert!(!same_rows(&rows, &moved));
    }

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

    fn keys(camera: &RenderCamera, to_sun: [f32; 3]) -> [(RowsKey, [i64; 2]); CASCADES] {
        let cascades = fit(camera, to_sun, 400.0);
        std::array::from_fn(|k| (RowsKey::of(&cascades[k].rows), cascades[k].cell))
    }

    /// The key does not follow the snapped centre: a small move of the
    /// camera changes the cascade's cell and the rows' offsets, and
    /// nothing the static depth depends on.
    #[test]
    fn the_key_is_independent_of_the_centre() {
        let cam = camera();
        let mut moved = cam;
        moved.position = [3.5, -7.0, 2.2];
        let (a, b) = (keys(&cam, SUN), keys(&moved, SUN));
        assert_ne!(a[0].1, b[0].1, "the near cascade's cell follows the camera");
        for k in 0..CASCADES {
            assert_eq!(a[k].0, b[k].0, "cascade {k}: the same key at another centre");
        }
        // Turning in place moves the centres and keeps the lens.
        let mut turned = cam;
        turned.forward = [0.8, 0.6, -0.1];
        let c = keys(&turned, SUN);
        assert_ne!(a[0].1, c[0].1);
        assert_eq!(a[0].0, c[0].0, "a turn is a shift too");
    }

    /// The depth range is anchored: a point in the world keeps its depth
    /// when the centre moves inside an anchor step.
    #[test]
    fn the_depth_is_anchored_to_the_world() {
        let cam = camera();
        let mut moved = cam;
        moved.position = [3.5, -7.0, 2.2];
        let (a, b) = (fit(&cam, SUN, 400.0), fit(&moved, SUN, 400.0));
        let depth = |rows: &[[f32; 4]; 4], p: [f32; 3]| dot([rows[2][0], rows[2][1], rows[2][2]], p) + rows[2][3];
        for k in 0..CASCADES {
            assert_eq!(a[k].rows[2], b[k].rows[2], "cascade {k}: the same depth row");
            let p = [10.0, 5.0, 1.0];
            assert_eq!(depth(&a[k].rows, p), depth(&b[k].rows, p));
        }
    }

    /// The cache keeps a layer for the same key and cell, scrolls it for
    /// a cell a few away, and draws it whole for another key, the edge's
    /// distance, a new world or a lost frame.
    #[test]
    fn the_cache_keeps_scrolls_or_redraws() {
        let cam = camera();
        let mut cache: CascadeCache<(RowsKey, u32)> = CascadeCache::default();
        let first = keys(&cam, SUN);
        for k in 0..CASCADES {
            assert_eq!(cache.plan(k, (first[k].0, 1), first[k].1, EDGE, 0), Refresh::Redraw, "cascade {k}: the first frame draws");
            assert_eq!(cache.plan(k, (first[k].0, 1), first[k].1, EDGE, 0), Refresh::Keep, "cascade {k}: the same fit keeps its layer");
        }
        let mut moved = cam;
        moved.position = [3.5, -7.0, 2.2];
        let now = keys(&moved, SUN);
        let d = [now[0].1[0] - first[0].1[0], now[0].1[1] - first[0].1[1]];
        assert_eq!(cache.plan(0, (now[0].0, 1), now[0].1, EDGE, 0), Refresh::Scroll(d), "a move of the camera is a scroll");
        assert_eq!(cache.plan(0, (now[0].0, 1), now[0].1, EDGE, 0), Refresh::Keep);
        // A sun that moved: every cascade's rows change.
        let sun = keys(&cam, [0.31, -0.2, 0.93]);
        for k in 0..CASCADES {
            assert_ne!(sun[k].0, first[k].0, "cascade {k}: a new sun is a new key");
        }
        assert_eq!(cache.plan(1, (sun[1].0, 1), sun[1].1, EDGE, 0), Refresh::Redraw);
        // Another world, the same fit.
        assert_eq!(cache.plan(2, (first[2].0, 2), first[2].1, EDGE, 0), Refresh::Redraw, "another world draws again");
        // A shift of the edge or more shares nothing; less shares a column.
        let far = [first[2].1[0] + i64::from(EDGE), first[2].1[1]];
        assert_eq!(cache.plan(2, (first[2].0, 2), far, EDGE, 0), Refresh::Redraw);
        assert_eq!(cache.plan(2, (first[2].0, 2), [far[0] - 1, far[1]], EDGE, 0), Refresh::Scroll([-1, 0]));
        let wide = [far[0] - 1 + i64::from(EDGE) - 1, far[1]];
        assert_eq!(cache.plan(2, (first[2].0, 2), wide, EDGE, 0), Refresh::Scroll([i64::from(EDGE) - 1, 0]));
    }

    /// A frame whose writes never ran leaves no layer trusted.
    #[test]
    fn lost_writes_draw_every_cached_layer_again() {
        let mut cache: CascadeCache<u32> = CascadeCache::default();
        assert_eq!(cache.plan(0, 7, [0, 0], EDGE, 0), Refresh::Redraw);
        assert_eq!(cache.plan(0, 7, [0, 0], EDGE, 0), Refresh::Keep);
        assert_eq!(cache.plan(0, 7, [0, 0], EDGE, 1), Refresh::Redraw, "a lost frame forgets the layer");
        assert_eq!(cache.plan(0, 7, [0, 0], EDGE, 1), Refresh::Keep);
    }

    /// The rows key matches bit for bit and leaves out the two offsets that
    /// follow the centre: a NaN row equals itself, one ulp in the depth
    /// row differs.
    #[test]
    fn the_rows_key_is_bitwise_bar_the_centre() {
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let mut odd = rows;
        odd[2][3] = f32::NAN;
        assert_eq!(RowsKey::of(&odd), RowsKey::of(&odd));
        let mut shifted = rows;
        shifted[0][3] = 0.25;
        shifted[1][3] = -3.0;
        assert_eq!(RowsKey::of(&rows), RowsKey::of(&shifted), "the centre's offsets are not in the key");
        let mut moved = rows;
        moved[2][3] = f32::from_bits(moved[2][3].to_bits() + 1);
        assert_ne!(RowsKey::of(&rows), RowsKey::of(&moved));
    }

    /// A shift moves the overlap and exposes strips that, with it, tile the
    /// layer exactly once.
    #[test]
    fn a_scroll_is_an_overlap_and_the_strips_beside_it() {
        // 8 texels across, the centre moved 3 along u and 2 along v.
        let s = scroll([3, 2], 8).unwrap();
        // The new layer's (x, y) was the old one's (x + 3, y - 2): the
        // overlap starts at x 0, y 2 in the new and x 3, y 0 in the old.
        assert_eq!(s.overlap, [0, 2, 5, 6]);
        assert_eq!(s.from, [3, 0]);
        assert_eq!(s.strips, vec![[5, 0, 3, 8], [0, 0, 5, 2]]);
        // The other way: the column on the left, the rows at the bottom.
        let s = scroll([-3, -2], 8).unwrap();
        assert_eq!(s.overlap, [3, 0, 5, 6]);
        assert_eq!(s.from, [0, 2]);
        assert_eq!(s.strips, vec![[0, 0, 3, 8], [3, 6, 5, 2]]);
        // A shift in one axis only is one strip.
        let s = scroll([0, -1], 8).unwrap();
        assert_eq!((s.overlap, s.from, s.strips), ([0, 0, 8, 7], [0, 1], vec![[0, 7, 8, 1]]));
        // Nothing shared at the edge.
        assert!(scroll([8, 0], 8).is_none() && scroll([0, -9], 8).is_none());
        // Whatever the shift, the overlap and the strips cover the layer once.
        for dx in -7..8 {
            for dy in -7..8 {
                let s = scroll([dx, dy], 8).unwrap();
                let mut seen = [[0u8; 8]; 8];
                for [x, y, w, h] in std::iter::once(s.overlap).chain(s.strips.iter().copied()) {
                    for j in y..y + h {
                        for i in x..x + w {
                            seen[j as usize][i as usize] += 1;
                        }
                    }
                }
                assert!(seen.iter().flatten().all(|&n| n == 1), "shift {dx},{dy}: {seen:?}");
                // The overlap reads where the old layer held those points.
                let [x, y, ..] = s.overlap;
                assert_eq!([i64::from(s.from[0]), i64::from(s.from[1])], [i64::from(x) + dx, i64::from(y) - dy]);
            }
        }
    }

    /// Where a world point lands in a cascade's layer, in texels (x across,
    /// y down the rows): the rows' clip x and y, then the layer's own
    /// orientation (clip y up, rows down).
    fn texel_of(c: &Cascade, p: [f32; 3]) -> [f32; 2] {
        let at = |r: [f32; 4]| dot([r[0], r[1], r[2]], p) + r[3];
        [(at(c.rows[0]) + 1.0) * 0.5 * EDGE as f32, (1.0 - at(c.rows[1])) * 0.5 * EDGE as f32]
    }

    /// The convention `scroll` and the blit rely on: when the cell moves by
    /// `(dx, dy)`, a world point's texel moves by `(-dx, +dy)` (the layer's
    /// x grows with `u`, its rows run against `v`), so the overlap's new
    /// `(x, y)` was the old `(x + dx, y - dy)`, and a cell move of +1 in `u`
    /// exposes the last column and of +1 in `v` the first row.
    #[test]
    fn a_cell_move_moves_texels_the_other_way() {
        let cam = camera();
        let p = [12.0, -5.0, 3.0];
        for da in [[0.05f32, 0.03], [-0.07, 0.11], [0.0, 0.0]] {
            let mut moved = cam;
            moved.position = [cam.position[0] + da[0], cam.position[1] + da[1], cam.position[2]];
            let (a, b) = (fit(&cam, SUN, 400.0), fit(&moved, SUN, 400.0));
            for k in 0..CASCADES {
                let d = [b[k].cell[0] - a[k].cell[0], b[k].cell[1] - a[k].cell[1]];
                let (t0, t1) = (texel_of(&a[k], p), texel_of(&b[k], p));
                assert!(
                    (t1[0] - (t0[0] - d[0] as f32)).abs() < 0.05 && (t1[1] - (t0[1] + d[1] as f32)).abs() < 0.05,
                    "cascade {k}: cells {d:?} moved the point from {t0:?} to {t1:?}"
                );
                if let Some(s) = scroll(d, EDGE) {
                    // The overlap's texel (x, y) of the new layer is the old
                    // layer's (x + dx, y - dy): the point's old texel is there.
                    let [ox, oy, w, h] = s.overlap;
                    let (x, y) = (t1[0].floor() as i64, t1[1].floor() as i64);
                    let inside = x >= i64::from(ox) && x < i64::from(ox + w) && y >= i64::from(oy) && y < i64::from(oy + h);
                    if inside {
                        assert_eq!([x + d[0], y - d[1]], [t0[0].floor() as i64, t0[1].floor() as i64], "cascade {k}");
                    }
                }
            }
        }
        // +1 along u exposes the last column; +1 along v the first row.
        assert_eq!(scroll([1, 0], 8).unwrap().strips, vec![[7, 0, 1, 8]]);
        assert_eq!(scroll([0, 1], 8).unwrap().strips, vec![[0, 0, 8, 1]]);
        assert_eq!(scroll([-1, 0], 8).unwrap().strips, vec![[0, 0, 1, 8]]);
        assert_eq!(scroll([0, -1], 8).unwrap().strips, vec![[0, 7, 8, 1]]);
    }

    /// The scroll's draw carries its layer and shift in the instance.
    #[test]
    fn the_blit_instance_carries_the_layer_and_the_shift() {
        let n = blit_instance(2, [-3, 5]);
        assert_eq!((n >> 24, (n >> 12) & 0xfff, n & 0xfff), (2, 5 + 2048, 2048 - 3));
        assert_eq!(blit_instance(0, [2047, -2047]) & 0xfff, 4095);
    }

    #[test]
    fn the_scroll_program_validates() {
        shaders::validate(BLIT_WGSL).expect("sun cascade scroll WGSL");
    }

    /// Each cascade draws only the casters that meet its own volume: a
    /// caster at the eye is in the near cascade, one far down the view is
    /// in the far cascade and not the near, one far to the side is in none,
    /// and one with no bound is in all.
    #[test]
    fn each_cascade_culls_casters_to_its_own_volume() {
        let cam = camera();
        let cascades = fit(&cam, SUN, 400.0);
        let at = |d: f32| std::array::from_fn::<f32, 3, _>(|i| cam.position[i] + cam.forward[i] * d);
        let (u, _, _) = light_axes(SUN);
        let aside: [f32; 3] = std::array::from_fn(|i| cam.position[i] + u[i] * 10_000.0);
        let spheres = [Some((at(1.0), 0.3)), Some((at(100.0), 0.5)), Some((aside, 1.0)), None];
        let sets: Vec<Vec<usize>> = cascades.iter().map(|c| meeting(&c.rows, spheres)).collect();
        assert!(sets[0].contains(&0) && !sets[0].contains(&1), "near cascade: {:?}", sets[0]);
        assert!(sets[2].contains(&1), "far cascade: {:?}", sets[2]);
        assert!(sets.iter().all(|s| !s.contains(&2)), "a caster far to the side is in none");
        assert!(sets.iter().all(|s| s.contains(&3)), "an unbounded caster is in every cascade");
    }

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

    /// A darker environment gives the bundle arm's live sun a darker shade
    /// (Coagulation's far cliffs, lit at night by the moon as brightly as
    /// by the noon sun): the tag's sun is the block itself, bit for bit;
    /// a sun under its disc gives none; the moon gives its share of the
    /// sun, not the sun's.
    #[test]
    fn a_darker_environment_darkens_the_live_arms_sun() {
        use crate::day_cycle::{Kind, Light, Night, World, light_of};
        let tag = [0.6, 0.0, 0.8];
        let noon = Light::sun(tag);
        assert_eq!(live_arm_strength(&noon, 1.0), 1.0);
        let b = SunBlock { light: [0.0, 0.0, 1.0, 0.0], ..Default::default() };
        assert_eq!(b.live_strength(live_arm_strength(&noon, 1.0)), b, "the retail block, bit for bit");

        let world = World::of_kind(Kind::Ring);
        let night = Night::default();
        let strength = night.strength_on(&world);
        let mut shades = Vec::new();
        for hours in [12.0, 17.0, 18.05, 21.0, 0.0] {
            let (sun, seen) = world.sun_at(tag, hours);
            let light = light_of(sun, seen, world.moon_at(tag, hours, night.offset), &night, strength);
            let k = live_arm_strength(&light, 1.0);
            let word = b.live_strength(k).info[2][3];
            // The word is k - 1 in f32, so adding 1 back rounds k to 1's ulp.
            assert!((1.0 + word - k).abs() <= 1e-6, "{hours}: the word is the strength less 1");
            shades.push((hours, k));
        }
        assert_eq!(shades[0].1, 1.0, "noon is the tag's sun");
        for &(hours, k) in &shades[2..] {
            assert!(k <= strength + 1e-6, "{hours}: night lights at most the moon's share, {k}");
        }
        assert!(shades.iter().skip(2).all(|&(_, k)| k < shades[1].1), "after sunset is darker than the afternoon: {shades:?}");
        assert_eq!(b.live_strength(2.0).info[2][3], 1.0, "the live scale rides it too");
        assert_eq!(b.live_strength(-1.0).info[2][3], -1.0, "never below none");
        assert_eq!(b.live_strength(f32::NAN), b);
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
    fn a_vertical_post_casts_its_shadow_away_from_the_sun_at_every_hour() {
        // The live sun at a clock hour (`sun_live::Live::light_at`, on a
        // planet and on a ring) is what the cascades fit; the ground point
        // the cascade's x and y give a post's top, further from the sun in
        // depth, is its shadow, and it lies on the side away from the sun:
        // the opposite of where the sun's icon stands.
        use crate::day_cycle::{Kind, Night, World};
        let cam = camera();
        let tag = sky_light::sun::to_sun((-50.0f32).to_radians(), 35.0f32.to_radians());
        let top = [2.0, 3.0, 10.0];
        for kind in [Kind::Planet, Kind::Ring] {
            let world = World::of_kind(kind);
            for hour in [7.0f32, 8.5, 10.0, 12.0, 14.0, 16.0, 17.0] {
                if world.sun_at(tag, hour).0[2] < 0.1 {
                    continue;
                }
                let mut live = crate::sun_live::Live::new();
                live.set_time_at(Some(hour), 0);
                let light = live.light_at(tag, 0, &world, &Night::default());
                assert_eq!(light.to_light, light.to_sun, "{kind:?} {hour}: the sun casts by day");
                assert_eq!(light.to_sun, world.sun_at(tag, hour).0, "{kind:?} {hour}: the clock's sun is the world's");
                let sun = light.to_light;
                let c = fit(&cam, sun, 300.0)[0];
                let at = |row: [f32; 4], p: [f32; 3]| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3];
                let w = unit([c.rows[2][0], c.rows[2][1], c.rows[2][2]]).unwrap();
                let k = -top[2] / w[2];
                let ground: [f32; 3] = std::array::from_fn(|i| top[i] + w[i] * k);
                assert!(ground[2].abs() < 1e-3);
                assert!(k > 0.0, "{kind:?} {hour}: the ground is further from the sun than the post's top");
                for r in 0..2 {
                    assert!((at(c.rows[r], ground) - at(c.rows[r], top)).abs() < 1e-3, "{kind:?} {hour}: the shadow is in the top's texel");
                }
                assert!(at(c.rows[2], ground) > at(c.rows[2], top), "{kind:?} {hour}: and deeper");
                let away = (ground[0] - top[0]) * sun[0] + (ground[1] - top[1]) * sun[1];
                assert!(away < 0.0, "{kind:?} {hour}: the shadow falls away from the sun {sun:?}: {ground:?}");
            }
        }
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
