//! The live sun on the world (docs/engine/native-render/lighting/dynamic-lighting.md, "The
//! frame"): the shadow maps the layer-3 passes read, and the block that
//! tells a pass where a fragment is.
//!
//! The Lighting row's Dynamic value takes the sun out of the baked
//! lightmap. The offline split ([`crate::lighting`], `h2 lighting split`)
//! gives two pages per lightmap page: the indirect `I` and the unshadowed
//! direct `D`. The world's layer-3 programs are translated with
//! `shaders::psh::PixelOptions::sun_stage`, which fetches `I + D * S`,
//! `S` the lit fraction this module's maps give at the fragment.
//!
//! | Piece | Where |
//! |---|---|
//! | The two maps' fit: a sphere snapped to its texel grid | [`fit_sphere`], [`fit`] |
//! | Which frame draws what: the static map's keep, staged redraw and night skip | [`Planner`], [`SunDepth::plan`] |
//! | The block the programs read (fragment to world, fade, rows) | [`SunBlock`] |
//! | The depth array, the comparison sampler, the block's buffer | [`SunShared`] |
//! | The depth passes: the static world in bands, the scene's casters | [`SunDepth`] |
//!
//! The block is rebuilt for each view from that view's own constants
//! ([`SunBlock::new`]), so the reconstruction agrees with whatever the
//! vertex programs computed.

use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};

use crate::camera::RenderCamera;
use crate::program::ViewInputs;
use crate::sun_tiles_gpu::SunMesh;
use crate::world::WorldVertex;

/// The maps the lookup takes the least of: the static world's, and the
/// moving casters'.
pub const MAPS: usize = 2;
/// The slots of the block's `cascade` and `info` arrays
/// (`shaders::psh::SUN_CASCADES`): slot 0 is the static map, slot 1 the
/// moving map and the last is empty (its rows put every point outside).
pub const CASCADES: usize = shaders::psh::SUN_CASCADES;
/// The depth array's layers: two static maps (the one the block reads and
/// the one a redraw fills, swapped when it completes) and the moving map.
pub const LAYERS: usize = 3;
/// The layer of the moving map.
pub const MOVING_LAYER: usize = 2;
/// The edge of each layer in texels; the static map fills a layer.
pub const EDGE: u32 = 1024;
/// The moving map's edge: it fills the corner of its layer
/// (`shaders::psh::SUN_MOVING_SCALE` of it).
pub const MOVING_EDGE: u32 = 512;
/// The cascades' texel format.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// How far from the eye the sun's shadow ends, in world units: it fades
/// out from [`FADE_START`] to here.
pub const DISTANCE: f32 = 100.0;
/// The view depth at which the sun's shadow starts to fade to light.
pub const FADE_START: f32 = 70.0;
/// Half the static map's width, in world units: the play space around
/// the camera it was drawn at. It is drawn again when the camera is
/// closer than [`DISTANCE`] to its edge.
pub const STATIC_HALF: f32 = 128.0;
/// Half the moving map's width, in world units, around the camera.
pub const MOVING_HALF: f32 = 24.0;
/// Live casters can extend beyond the level mesh (a start pad with
/// terrain built around it). Their depth range is independent of the BSP.
const MOVING_REACH: f32 = 64.0;
/// How many steps of the depth anchor a world's `reach` is (`fit_sphere`).
const ANCHOR_STEPS: f32 = 4.0;
/// How far the sun may turn from the static map's, in degrees, before
/// the map is drawn again (over [`STAGE_BANDS`] frames).
pub const REDRAW_ANGLE_DEG: f32 = 0.25;
/// A turn of the sun this large, in degrees (a teleport, a time skip), is
/// drawn again at once, whole.
pub const JUMP_ANGLE_DEG: f32 = 3.0;
/// The bands a staged redraw of the static map is spread over, one a frame.
pub const STAGE_BANDS: u32 = 4;
/// The caster side of a map's depth, in world units, when the world's
/// own extent is unknown.
pub const DEFAULT_REACH: f32 = 400.0;

/// One map: the world to its (x, y, depth, 1) rows and what the lookup
/// needs of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cascade {
    /// Rows, x and y in `[-1, 1]` and depth in `[0, 1]` over the map.
    pub rows: [[f32; 4]; 4],
    /// World size of one texel.
    pub texel: f32,
    /// One texel as depth.
    pub bias: f32,
    /// The view depth, in world units, at which the shadow ends.
    pub end: f32,
}

impl Cascade {
    /// Rows that put every point outside the map: its lookup reads light.
    pub fn disabled() -> Self {
        Self { rows: [[0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 0.0, 1.0]], texel: 1.0, bias: 0.0, end: 0.0 }
    }
}

/// The bundle arm's live direct strength for `light` at the live scale
/// `scale` (`sun_live::scale`): the light's weight (the sun's disc fade,
/// or the moon's share of the sun) times the scale. The arm lights with
/// the bundle's fitted sun in the light's colour ([`SunBlock::tinted`]),
/// so without it the moon lit the world as brightly as the noon sun
/// (docs/engine/native-render/lighting/day-night.md, "The moon"). The tag's
/// sun at the default scale is exactly 1.
pub fn live_arm_strength(light: &crate::day_cycle::Light, scale: f32) -> f32 {
    scale * light.weight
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

/// The angle between two directions, in degrees.
pub fn turned(a: [f32; 3], b: [f32; 3]) -> f32 {
    let c = cross(a, b);
    dot(c, c).sqrt().atan2(dot(a, b)).to_degrees()
}

/// The light's axes: `u` and `v` across the map, `w` away from the sun.
pub(crate) fn light_axes(to_sun: [f32; 3]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let w = unit([-to_sun[0], -to_sun[1], -to_sun[2]]).unwrap_or([0.0, 0.0, -1.0]);
    let reference = if w[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let u = unit(cross(reference, w)).unwrap_or([1.0, 0.0, 0.0]);
    (u, cross(w, u), w)
}

/// A map `edge` texels across over the sphere (`centre`, `radius`) for a
/// sun towards `to_sun`, its centre snapped to the texel grid across the
/// map (so edges do not crawl as the centre moves) and its shadow ending
/// at view depth `end`. `reach` is how far towards the sun a caster can
/// be and still shadow the sphere.
pub fn fit_sphere(centre: [f32; 3], radius: f32, to_sun: [f32; 3], reach: f32, edge: u32, end: f32) -> Cascade {
    let (u, v, w) = light_axes(to_sun);
    // Steps of a sixteenth of a unit: a radius that grows a little does
    // not move every texel.
    let radius = ((radius * 16.0).ceil() / 16.0).max(0.5);
    let texel = 2.0 * radius / edge as f32;
    let cell = |a: [f32; 3]| (dot(a, centre) / texel).round();
    let (cu, cv) = (cell(u) * texel, cell(v) * texel);
    // The depth range is anchored to the world, not to the centre: its
    // origin steps down to a multiple of a quarter of `reach` along the
    // light, so while the centre stays inside one step the depth of a
    // point does not change as the centre moves. The range grows by the
    // step so it still holds the sphere and `reach` of casters towards
    // the sun ([`ANCHOR_STEPS`]).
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
        end,
    }
}

/// The view depth the shadow ends at for `camera`.
fn shadow_end(camera: &RenderCamera) -> f32 {
    DISTANCE.min(camera.far)
}

/// The static map over the play space around `camera`'s eye, at
/// `to_sun`: [`STATIC_HALF`] around it.
fn static_fit(camera: [f32; 3], end: f32, to_sun: [f32; 3], reach: f32) -> Cascade {
    fit_sphere(camera, STATIC_HALF, to_sun, reach, EDGE, end)
}

/// The moving map over the camera's near space, drawn with the casters
/// only.
fn moving_fit(camera: [f32; 3], end: f32, to_sun: [f32; 3]) -> Cascade {
    fit_sphere(camera, MOVING_HALF, to_sun, MOVING_REACH, MOVING_EDGE, end)
}

/// The two maps over `camera` for a sun towards `to_sun`, drawn whole
/// from nothing: the static map, then the moving map. `reach` is how far
/// towards the sun a static caster can be and still shadow the view. A frame in
/// the game takes its maps from [`SunDepth::plan`], which keeps the static
/// one while it holds.
pub fn fit(camera: &RenderCamera, to_sun: [f32; 3], reach: f32) -> [Cascade; MAPS] {
    let end = shadow_end(camera);
    [static_fit(camera.position, end, to_sun, reach), moving_fit(camera.position, end, to_sun)]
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
    /// The clip w (the W-buffer's scale) at which the shadow starts to fade
    /// (`x`) and ends (`y`); `z` the depth-array layer the static map is
    /// in; `w` the live sun's strength less 1 (0 is retail's block), its
    /// own scalar apart from the Glamour boost in `light.w`.
    pub split: [f32; 4],
    /// The unit vector towards the sun.
    pub light: [f32; 4],
    /// Per slot: the texel's world size, and its depth bias.
    pub info: [[f32; 4]; CASCADES],
    /// Per slot, its four rows: the static map, the moving map, none.
    pub cascade: [[f32; 4]; 4 * CASCADES],
    /// The second eye's `inverse`, `offset` and `pixel` in a multiview
    /// pass ([`SunBlock::with_right`]); zero otherwise.
    pub right_inverse: [[f32; 4]; 3],
    pub right_offset: [f32; 4],
    pub right_pixel: [f32; 4],
}

/// The view depth the shadow's fade starts at, given where it ends.
pub fn fade_start(end: f32) -> f32 {
    end * (FADE_START / DISTANCE)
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
    /// The rows that locate a fragment in the world. A reflection changes
    /// these alone, using the dimensions of its own target and viewport.
    fn projection(view: &ViewInputs) -> Option<Self> {
        let c = &view.constants;
        let (r0, r1, r3) = (c[0], c[1], c[3]);
        let inv = invert3([[r0[0], r0[1], r0[2]], [r1[0], r1[1], r1[2]], [r3[0], r3[1], r3[2]]])?;
        let ([sx, sy, ..], [cx, cy, ..]) = (c[10], c[11]);
        if sx == 0.0 || sy == 0.0 || view.guest_size.0 == 0 || view.guest_size.1 == 0 || view.size.0 == 0 || view.size.1 == 0 {
            return None;
        }
        // Host pixels to guest pixels, then the viewport's map back to clip.
        let scale = [view.size.0 as f32 / view.guest_size.0 as f32, view.size.1 as f32 / view.guest_size.1 as f32];
        Some(Self {
            inverse: inv.map(|r| [r[0], r[1], r[2], 0.0]),
            offset: [r0[3], r1[3], r3[3], 1.0],
            pixel: [1.0 / (scale[0] * sx), 1.0 / (scale[1] * sy), -cx / sx, -cy / sy],
            ..Default::default()
        })
    }

    /// The block for `view` (the constants its vertex programs read and the
    /// target it draws), `camera` the lens the cascades were fitted to
    /// ([`fit`]) and the sun towards `to_sun`. `None` when the view's clip
    /// rows cannot be inverted: the sun is then not drawn for it.
    pub fn new(view: &ViewInputs, camera: &RenderCamera, cascades: &[Cascade; MAPS], to_sun: [f32; 3]) -> Option<Self> {
        let to_w = view.z_scale / camera.far;
        let mut b = Self {
            split: [fade_start(cascades[0].end) * to_w, cascades[0].end * to_w, 0.0, 0.0],
            light: [to_sun[0], to_sun[1], to_sun[2], 0.0],
            ..Self::projection(view)?
        };
        let empty = Cascade::disabled();
        for (k, cascade) in cascades.iter().chain(std::iter::once(&empty)).enumerate() {
            b.info[k] = [cascade.texel, cascade.bias, 0.0, 0.0];
            b.cascade[4 * k..4 * k + 4].copy_from_slice(&cascade.rows);
        }
        Some(b)
    }

    /// The block with the static map in layer `layer` of the depth array
    /// (`split.z`; 0 is the block itself): a staged redraw swaps layers when
    /// it completes ([`SunPlan::layer`]).
    pub fn static_layer(mut self, layer: u32) -> Self {
        self.split[2] = layer as f32;
        self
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
    /// The parent view's projection while a mirror or probe face draws.
    saved_projection: wgpu::Buffer,
    /// The maps as a depth array, for the programs: [`LAYERS`] layers of
    /// [`EDGE`] squared (12 MiB). The static map is kept in its layer across
    /// frames ([`SunDepth::plan`], docs/engine/native-render/lighting/dynamic-lighting.md,
    /// "The frame"): nothing is copied.
    pub map: wgpu::TextureView,
    layers: Arc<Vec<wgpu::TextureView>>,
    /// The array `layers` are of.
    texture: wgpu::Texture,
    /// Compares a depth with a map's, `LessEqual`, linear (2 by 2).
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
    const PROJECTION_BYTES: u64 = std::mem::offset_of!(SunBlock, split) as u64;

    /// Save the actual rows in draw order, including any stereo eye swap.
    /// The replay shares the sun, exposure, selected depth layer and maps.
    /// Leave offset.w (the sun enable) alone even on a level with no sun.
    pub(crate) fn replay_view(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs) -> bool {
        let Some(projection) = SunBlock::projection(view) else { return false };
        let bytes = bytemuck::bytes_of(&projection);
        let enabled = std::mem::offset_of!(SunBlock, offset) + 3 * size_of::<f32>();
        let pixel = std::mem::offset_of!(SunBlock, pixel);
        uploads.copy(&self.block, 0, &self.saved_projection, 0, Self::PROJECTION_BYTES);
        uploads.write(&self.block, 0, &bytes[..enabled]);
        uploads.write(&self.block, pixel as u64, &bytes[pixel..Self::PROJECTION_BYTES as usize]);
        true
    }

    pub(crate) fn restore_view(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_buffer_to_buffer(&self.saved_projection, 0, &self.block, 0, Self::PROJECTION_BYTES);
    }

    /// The full depth array ([`LAYERS`] layers of [`EDGE`] squared, 12 MiB),
    /// at the current generation.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::make(device, queue, EDGE, None, cascade_generation(), true)
    }

    /// The same resources with a one-texel array: what a holder binds until
    /// [`sync_cascades`] builds the real one.
    fn placeholder(device: &wgpu::Device, queue: &wgpu::Queue, generation: u64) -> Self {
        Self::make(device, queue, 1, None, generation, false)
    }

    /// `kept`'s block, sampler and black page with a new depth array.
    fn make(device: &wgpu::Device, queue: &wgpu::Queue, edge: u32, kept: Option<&SunShared>, generation: u64, built: bool) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun maps"),
            size: wgpu::Extent3d { width: edge, height: edge, depth_or_array_layers: LAYERS as u32 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let map = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("sun maps"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = Arc::new(
            (0..LAYERS as u32)
                .map(|k| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        label: Some("sun map"),
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: k,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect::<Vec<_>>(),
        );
        if let Some(k) = kept {
            return Self { block: k.block.clone(), saved_projection: k.saved_projection.clone(), map, layers, texture, compare: k.compare.clone(), black: k.black.clone(), generation, built };
        }
        let block = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun block"),
            size: std::mem::size_of::<SunBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        queue.write_buffer(&block, 0, bytemuck::bytes_of(&SunBlock::off()));
        let saved_projection = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sun projection before reflection"),
            size: Self::PROJECTION_BYTES,
            usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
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
        Self { block, saved_projection, map, layers, texture, compare, black, generation, built }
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
    // A frame with no sun shadow leaves no coverage behind.
    if !on {
        clear_coverage();
    }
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

/// The cascades' alpha-tested vertex stage: [`DEPTH_WGSL`]'s rows, and
/// the raw texture coordinate for both masks in the shared
/// `fs_cut` (`sun_tiles_gpu::cut_wgsl`).
const CUT_DEPTH_WGSL: &str = r#"
struct Rows { m: array<vec4f, 4> };
@group(0) @binding(0) var<uniform> rows: Rows;

@vertex
fn vs_cut(@location(0) p: vec3f, @location(2) uv: vec2f) -> CutIn {
    let q = vec4f(p, 1.0);
    var o: CutIn;
    o.pos = vec4f(dot(rows.m[0], q), dot(rows.m[1], q), dot(rows.m[2], q), dot(rows.m[3], q));
    o.uv = uv;
    return o;
}
"#;

/// The depth passes: one pipeline over the world's vertices, one over a
/// caster's mesh (positions and normals, [`SunMesh`]), and each again for
/// alpha-tested parts, which discard the fragments whose alpha fails the
/// material's test (docs/engine/native-render/lighting/native-shadows.md,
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
    /// What the static map holds and how far its redraw is ([`Self::plan`]).
    kept: std::sync::Mutex<Planner<WorldKey>>,
}

/// What the static map was drawn from: the world (its vertices, ranges,
/// cutouts and the edits made to it so far) and the cascade array it was
/// drawn into ([`cascade_generation`]: a switch to Retail and back makes a
/// new, empty array). The same again holds the same depth.
#[derive(Clone)]
pub(crate) struct WorldKey {
    world: wgpu::Buffer,
    ranges: Arc<Vec<Range<u32>>>,
    cutouts: Arc<Vec<(Range<u32>, wgpu::BindGroup)>>,
    edits: u64,
    cascades: u64,
}

impl PartialEq for WorldKey {
    fn eq(&self, o: &Self) -> bool {
        self.world == o.world && Arc::ptr_eq(&self.ranges, &o.ranges) && Arc::ptr_eq(&self.cutouts, &o.cutouts) && self.edits == o.edits && self.cascades == o.cascades
    }
}

/// A rectangle of texels: x, y, width and height.
pub(crate) type Rect = [u32; 4];

/// One pass over the static map: the band of layer `layer` the world is
/// drawn into with the fit `rows`. `clear` clears the layer first (the
/// first band of a redraw, or the whole of an immediate one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticDraw {
    pub layer: u32,
    pub rows: Cascade,
    pub band: [u32; 4],
    pub clear: bool,
}

/// What a frame draws and what its block reads ([`SunDepth::plan`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunPlan {
    /// The static map the block reads, then the moving map.
    pub maps: [Cascade; MAPS],
    /// The layer the static map is in.
    pub layer: u32,
    /// The pass over the static map this frame, if any: the whole map
    /// (a first draw, a camera out of coverage, a sun that jumped) or the
    /// next band of a staged redraw. The old map stays in `maps[0]` and
    /// `layer` until the last band is drawn.
    pub build: Option<StaticDraw>,
    /// Whether any sun shadow is drawn: not at night.
    pub casting: bool,
}

impl SunPlan {
    /// No sun shadow: the sun is down. Nothing is drawn and the block's
    /// maps put every point outside them.
    pub fn night() -> Self {
        Self { maps: [Cascade::disabled(); MAPS], layer: 0, build: None, casting: false }
    }

    /// `maps` drawn whole into layer 0 and the moving layer: what a test
    /// or a one-shot draw (no kept map) takes from [`fit`].
    pub fn whole(maps: [Cascade; MAPS]) -> Self {
        Self { maps, layer: 0, build: Some(StaticDraw { layer: 0, rows: maps[0], band: [0, 0, EDGE, EDGE], clear: true }), casting: true }
    }

    /// The render passes the frame records: the static map's band, if
    /// any, and the moving map; none at night.
    pub fn passes(&self) -> usize {
        if self.casting { 1 + usize::from(self.build.is_some()) } else { 0 }
    }
}

/// A static map the planner keeps: where and for which sun it was drawn.
#[derive(Clone, Copy, Debug)]
struct Mapped {
    layer: u32,
    cascade: Cascade,
    to_light: [f32; 3],
    centre: [f32; 3],
}

/// A redraw of the static map in progress: the bands done.
#[derive(Clone, Copy, Debug)]
struct Build {
    mapped: Mapped,
    done: u32,
}

/// What a frame asks of the planner ([`SunDepth::plan`]).
pub(crate) struct PlanInput<K> {
    /// The eye, and the view depth the shadow ends at.
    pub camera: [f32; 3],
    pub end: f32,
    /// The direction towards the light that casts, and how far towards it
    /// a caster can be and still shadow the view.
    pub to_light: [f32; 3],
    pub reach: f32,
    /// What the static map is drawn from, and the frames' lost count.
    pub key: K,
    pub lost: u64,
    /// Whether the light casts; the planner forgets its map when not.
    pub casting: bool,
    /// Whether this call advances a staged redraw (false: a later walk of
    /// a two-eye draw, which reads what the first walk planned).
    pub advance: bool,
}

/// Decides what each frame draws into the static map: nothing while it
/// holds (the sun within [`REDRAW_ANGLE_DEG`] of the map's, the camera
/// inside its coverage, the world the same), one of [`STAGE_BANDS`] bands a
/// frame once the sun has turned past it (the old map in use until the new
/// one is whole), the whole map at once for a first draw, a camera out of
/// coverage, a world that changed or a sun that jumped ([`JUMP_ANGLE_DEG`]),
/// and nothing at night.
pub(crate) struct Planner<K> {
    key: Option<K>,
    lost: u64,
    live: Option<Mapped>,
    build: Option<Build>,
}

impl<K> Default for Planner<K> {
    fn default() -> Self {
        Self { key: None, lost: 0, live: None, build: None }
    }
}

impl<K: PartialEq> Planner<K> {
    pub(crate) fn plan(&mut self, i: PlanInput<K>) -> SunPlan {
        if !i.casting {
            *self = Self { lost: i.lost, ..Self::default() };
            return SunPlan::night();
        }
        let moving = moving_fit(i.camera, i.end, i.to_light);
        if !i.advance {
            return match &self.live {
                Some(m) => SunPlan { maps: [m.cascade, moving], layer: m.layer, build: None, casting: true },
                None => SunPlan { maps: [Cascade::disabled(), moving], layer: 0, build: None, casting: true },
            };
        }
        if self.lost != i.lost || self.key.as_ref() != Some(&i.key) {
            self.live = None;
            self.build = None;
            self.key = Some(i.key);
            self.lost = i.lost;
        }
        let near = |m: &Mapped| {
            let d = [m.centre[0] - i.camera[0], m.centre[1] - i.camera[1], m.centre[2] - i.camera[2]];
            dot(d, d).sqrt() <= STATIC_HALF - i.end
        };
        let turn = self.live.as_ref().map(|m| turned(m.to_light, i.to_light));
        let other = self.live.as_ref().map_or(0, |m| 1 - m.layer);
        let fresh = |layer: u32| Mapped {
            layer,
            cascade: static_fit(i.camera, i.end, i.to_light, i.reach),
            to_light: i.to_light,
            centre: i.camera,
        };
        let at_once = match (&self.live, turn) {
            (Some(m), Some(t)) => !near(m) || t > JUMP_ANGLE_DEG,
            _ => true,
        };
        if at_once {
            let m = fresh(other);
            self.build = None;
            self.live = Some(m);
            let draw = StaticDraw { layer: m.layer, rows: m.cascade, band: [0, 0, EDGE, EDGE], clear: true };
            return SunPlan { maps: [m.cascade, moving], layer: m.layer, build: Some(draw), casting: true };
        }
        let live = self.live.expect("held: not at once");
        if self.build.is_none() && turn.is_some_and(|t| t > REDRAW_ANGLE_DEG) {
            self.build = Some(Build { mapped: fresh(other), done: 0 });
        }
        let Some(b) = self.build.as_mut() else {
            return SunPlan { maps: [live.cascade, moving], layer: live.layer, build: None, casting: true };
        };
        let h = EDGE / STAGE_BANDS;
        let draw = StaticDraw { layer: b.mapped.layer, rows: b.mapped.cascade, band: [0, b.done * h, EDGE, h], clear: b.done == 0 };
        b.done += 1;
        if b.done < STAGE_BANDS {
            return SunPlan { maps: [live.cascade, moving], layer: live.layer, build: Some(draw), casting: true };
        }
        // The last band is in this frame's pass, ahead of every draw that
        // reads the map: the new map is the one the block names.
        let done = b.mapped;
        self.build = None;
        self.live = Some(done);
        SunPlan { maps: [done.cascade, moving], layer: done.layer, build: Some(draw), casting: true }
    }

    /// Where the static map is and how far its redraw is.
    fn coverage(&self, moving: &Cascade, camera: [f32; 3]) -> Option<SunCoverage> {
        let m = self.live.as_ref()?;
        Some(SunCoverage {
            centre: m.centre,
            half: STATIC_HALF,
            texel: m.cascade.texel,
            to_light: m.to_light,
            redraw: self.build.as_ref().map(|b| Redraw { bands_done: b.done, bands: STAGE_BANDS, to_light: b.mapped.to_light }),
            moving_centre: camera,
            moving_half: MOVING_HALF,
            moving_texel: moving.texel,
            fade: [fade_start(moving.end), moving.end],
        })
    }
}

/// The sun shadow's coverage as the last frame planned it
/// ([`coverage`]): what Studio draws over the world. World units; the
/// directions are unit vectors towards the light that casts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunCoverage {
    /// The point the static map was fitted over and its half-width: the
    /// map covers this much of the world along the light's `u` and `v`.
    pub centre: [f32; 3],
    pub half: f32,
    /// World size of one static texel.
    pub texel: f32,
    /// The light the static map was drawn for (at its last completed draw).
    pub to_light: [f32; 3],
    /// A staged redraw in progress, `None` when the map is whole.
    pub redraw: Option<Redraw>,
    /// The moving-caster map: around the camera, half-width and texel.
    pub moving_centre: [f32; 3],
    pub moving_half: f32,
    pub moving_texel: f32,
    /// The view depths at which the shadow starts to fade and ends.
    pub fade: [f32; 2],
}

/// A staged redraw of the static map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Redraw {
    /// Bands drawn of `bands`.
    pub bands_done: u32,
    pub bands: u32,
    /// The light the new map is drawn for.
    pub to_light: [f32; 3],
}

impl Redraw {
    /// The share of the redraw drawn, `0..1`.
    pub fn progress(&self) -> f32 {
        self.bands_done as f32 / self.bands.max(1) as f32
    }
}

static COVERAGE: std::sync::Mutex<Option<SunCoverage>> = std::sync::Mutex::new(None);

/// Forgets the coverage: a frame that draws no sun shadow (Retail or
/// Evolved lighting, no world, a map unload) calls it, so tooling never
/// reads the last Dynamic frame's.
pub fn clear_coverage() {
    *COVERAGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The sun shadow's coverage as of the last frame that planned one, `None`
/// before the first, at night, after a frame that drew no sun shadow
/// ([`clear_coverage`]: Retail lighting, no world, unload) and under a
/// lighting that draws no sun shadow. For tooling ([`SunCoverage`]); it reads nothing back from the GPU.
pub fn coverage() -> Option<SunCoverage> {
    *COVERAGE.lock().unwrap_or_else(|e| e.into_inner())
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
        let rows: Vec<wgpu::Buffer> = (0..LAYERS)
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
        }
    }

    /// The frame's plan for the sun's maps: what the static map holds and
    /// how far its redraw is ([`Planner`]), and the moving map over
    /// `camera` for `to_light`, the light that casts. `reach` is how far
    /// towards it a caster can be and still shadow the view, `world` what
    /// the static map is drawn from and `casting` whether the light casts at
    /// all (the sun is up, or the moon is). `advance` false is a later walk
    /// of a two-eye draw, which reads the map the first walk planned and
    /// advances no redraw.
    ///
    /// Also publishes [`coverage`].
    pub fn plan(&self, camera: &RenderCamera, to_light: [f32; 3], reach: f32, world: &SunGeometry, casting: bool, advance: bool) -> SunPlan {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let key = WorldKey {
            world: world.vertices.clone(),
            ranges: Arc::clone(&world.ranges),
            cutouts: Arc::clone(&world.cutouts),
            edits: WORLD_EDITS.load(std::sync::atomic::Ordering::Relaxed),
            cascades: cascade_generation(),
        };
        let end = shadow_end(camera);
        let plan = kept.plan(PlanInput { camera: camera.position, end, to_light, reach, key, lost: lost_count(), casting, advance });
        if advance {
            *COVERAGE.lock().unwrap_or_else(|e| e.into_inner()) = if casting { kept.coverage(&plan.maps[1], camera.position) } else { None };
        }
        plan
    }

    /// The writes that put the rows of `plan`'s passes where they read
    /// them, to run ahead of the passes in the same submission: the moving
    /// map's, and the static band's.
    pub fn writes(&self, plan: &SunPlan) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        if !plan.casting {
            return Vec::new();
        }
        let mut writes = vec![(self.rows[MOVING_LAYER].clone(), 0, bytemuck::bytes_of(&plan.maps[1].rows).to_vec())];
        if let Some(d) = &plan.build {
            writes.push((self.rows[d.layer as usize].clone(), 0, bytemuck::bytes_of(&d.rows.rows).to_vec()));
        }
        writes
    }

    /// Records the frame's passes, [`SunPlan::passes`] of them (the count
    /// is returned): the world into the static map, whole or one band of a
    /// staged redraw (the layer the block does not yet read), and the
    /// `casters` meeting the moving map into the moving map's corner of its
    /// layer, over a clear. Nothing is copied: the static map is read from
    /// its own layer for as long as it holds, and the lookup takes the
    /// lesser of the two maps. At night, nothing is recorded.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, shared: &SunShared, plan: &SunPlan, world: &SunGeometry, casters: &[SunMesh]) -> usize {
        if !plan.casting {
            return 0;
        }
        if let Some(d) = &plan.build {
            let load = if d.clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load };
            self.draw_pass(encoder, &shared.layers[d.layer as usize], &self.groups[d.layer as usize], Some(world), std::iter::empty::<&SunMesh>(), load, None, Some(d.band));
        }
        let mine = meeting(&plan.maps[1].rows, casters.iter().map(|m| m.sphere));
        let corner = [0, 0, MOVING_EDGE, MOVING_EDGE];
        self.draw_pass(
            encoder,
            &shared.layers[MOVING_LAYER],
            &self.groups[MOVING_LAYER],
            None,
            mine.iter().map(|&i| &casters[i]),
            wgpu::LoadOp::Clear(1.0),
            Some(corner),
            Some(corner),
        );
        plan.passes()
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
        self.draw_pass(encoder, layer, group, Some(world), casters.iter(), wgpu::LoadOp::Clear(1.0), None, None);
    }

    /// One depth pass over `layer`: `world`'s parts where given, then the
    /// `casters`, over what `load` leaves in the layer, in `viewport` and
    /// `scissor` (the whole layer where `None`).
    #[allow(clippy::too_many_arguments)]
    fn draw_pass<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: &wgpu::TextureView,
        group: &wgpu::BindGroup,
        world: Option<&SunGeometry>,
        casters: impl Iterator<Item = &'a SunMesh> + Clone,
        load: wgpu::LoadOp<f32>,
        viewport: Option<Rect>,
        scissor: Option<Rect>,
    ) {
        let mut pass = self.begin(encoder, layer, load);
        if let Some([x, y, w, h]) = viewport {
            pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
        }
        if let Some([x, y, w, h]) = scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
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
                label: Some("sun shadow map"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations { load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: gfx::timing::pass_stamps("sun shadow map").render(),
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
    /// The coverage is gone once a frame draws no sun shadow: a switch to
    /// Retail (`set_cascades_live(false)`) or an explicit clear.
    #[test]
    fn coverage_is_forgotten_when_no_sun_shadow_is_drawn() {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let held = SunCoverage {
            centre: [0.0; 3],
            half: 10.0,
            texel: 0.1,
            to_light: [0.0, 0.0, 1.0],
            redraw: None,
            moving_centre: [0.0; 3],
            moving_half: 5.0,
            moving_texel: 0.05,
            fade: [20.0, 30.0],
        };
        *COVERAGE.lock().unwrap() = Some(held);
        assert_eq!(coverage(), Some(held));
        set_cascades_live(true);
        assert_eq!(coverage(), Some(held), "a live sun keeps it");
        set_cascades_live(false);
        assert_eq!(coverage(), None, "Retail or an unload clears it");
        *COVERAGE.lock().unwrap() = Some(held);
        clear_coverage();
        assert_eq!(coverage(), None);
    }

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

    /// The moving map draws only the casters that meet its own volume: a
    /// caster at the eye is in it, one far down the view is not (the static
    /// map's volume holds it), one far to the side is in neither, and one
    /// with no bound is in both.
    #[test]
    fn the_moving_map_culls_casters_to_its_own_volume() {
        let cam = camera();
        let maps = fit(&cam, SUN, 400.0);
        let at = |d: f32| std::array::from_fn::<f32, 3, _>(|i| cam.position[i] + cam.forward[i] * d);
        let (u, _, _) = light_axes(SUN);
        let aside: [f32; 3] = std::array::from_fn(|i| cam.position[i] + u[i] * 10_000.0);
        let spheres = [Some((at(1.0), 0.3)), Some((at(100.0), 0.5)), Some((aside, 1.0)), None];
        let sets: Vec<Vec<usize>> = maps.iter().map(|c| meeting(&c.rows, spheres)).collect();
        assert!(sets[1].contains(&0) && !sets[1].contains(&1), "moving map: {:?}", sets[1]);
        assert!(sets[0].contains(&0) && sets[0].contains(&1), "static map: {:?}", sets[0]);
        assert!(sets.iter().all(|s| !s.contains(&2)), "a caster far to the side is in neither");
        assert!(sets.iter().all(|s| s.contains(&3)), "an unbounded caster is in both");
    }

    #[test]
    fn a_small_launch_pad_does_not_clip_live_terrain_casters() {
        let cam = RenderCamera { position: [512.0, 0.0, 0.0], ..camera() };
        let up = [0.0, 0.0, 1.0];
        let [_, moving] = fit(&cam, up, 12.8_f32.hypot(12.8));
        assert!(sphere_meets(&moving.rows, ([512.0, 0.0, 48.0], 1.0)));
        assert!(!sphere_meets(&moving.rows, ([512.0, 0.0, 80.0], 1.0)));
    }

    /// The static map is the play space around the eye in 1024 texels; the
    /// moving map is a smaller one in 512, finer in the texel.
    #[test]
    fn the_maps_cover_the_play_space_and_the_near_space() {
        let cam = camera();
        let [s, m] = fit(&cam, SUN, 400.0);
        assert!((s.texel - 2.0 * STATIC_HALF / EDGE as f32).abs() < 1e-3, "{}", s.texel);
        assert!((m.texel - 2.0 * MOVING_HALF / MOVING_EDGE as f32).abs() < 1e-3, "{}", m.texel);
        assert!(m.texel < s.texel);
        // The moving map is the corner of its layer the lookup scales to.
        assert_eq!(MOVING_EDGE as f32 / EDGE as f32, shaders::psh::SUN_MOVING_SCALE);
        // A point inside the shadow distance is in the static map, one at
        // the fade's end in the moving map's space is in the moving map.
        let inside = |c: &Cascade, p: [f32; 3]| {
            let at = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
            at(c.rows[0]).abs() < 1.0 && at(c.rows[1]).abs() < 1.0
        };
        let near = std::array::from_fn::<f32, 3, _>(|i| cam.position[i] + cam.forward[i] * (DISTANCE - 1.0));
        assert!(inside(&s, near), "the shadow's reach is in the static map");
        assert!(!inside(&m, near), "and past the moving map");
        assert_eq!(s.end, DISTANCE);
    }

    fn input(camera: [f32; 3], to_light: [f32; 3]) -> PlanInput<u32> {
        PlanInput { camera, end: DISTANCE, to_light, reach: 300.0, key: 1, lost: 0, casting: true, advance: true }
    }

    /// The sun turned by `deg` degrees about a horizontal axis from `SUN`.
    fn turned_by(deg: f32) -> [f32; 3] {
        let a = deg.to_radians();
        let s = unit(SUN).unwrap();
        // About the horizontal axis perpendicular to the sun's azimuth.
        let h = unit([s[0], s[1], 0.0]).unwrap();
        let k = [-h[1], h[0], 0.0];
        let cos = a.cos();
        let sin = a.sin();
        let c = cross(k, s);
        std::array::from_fn(|i| s[i] * cos + c[i] * sin + k[i] * dot(k, s) * (1.0 - cos))
    }

    /// The angle in degrees is the angle between the directions.
    #[test]
    fn the_turn_is_measured_in_degrees() {
        let s = unit(SUN).unwrap();
        assert!(turned(s, s) < 1e-4);
        for deg in [0.01f32, 0.25, 1.0, 5.0, 90.0] {
            assert!((turned(s, turned_by(deg)) - deg).abs() < deg * 0.01 + 1e-3, "{deg}");
        }
    }

    /// The first frame draws the static map whole, ahead of anything; with
    /// the sun and the camera where they were, no later frame draws it: the
    /// frame is the moving map's pass alone.
    #[test]
    fn a_held_map_is_not_drawn_again() {
        let mut planner = Planner::<u32>::default();
        let first = planner.plan(input(camera().position, SUN));
        let draw = first.build.expect("the first frame draws the static map");
        assert!(draw.clear && draw.band == [0, 0, EDGE, EDGE]);
        assert_eq!(first.passes(), 2, "the static map and the moving map");
        // The camera walks inside the coverage; the sun stands.
        let slack = STATIC_HALF - DISTANCE;
        for step in 0..100 {
            let mut at = camera().position;
            at[0] += slack * 0.9 * (step as f32 / 99.0);
            let held = planner.plan(input(at, SUN));
            assert!(held.build.is_none(), "frame {step}: nothing to redraw");
            assert_eq!(held.passes(), 1, "frame {step}: the moving map alone");
            assert_eq!(held.maps[0], first.maps[0], "the same static map");
            assert_eq!(held.layer, first.layer);
        }
    }

    /// A camera past the coverage's slack redraws the map at once, whole,
    /// into the other layer.
    #[test]
    fn a_camera_out_of_coverage_redraws_whole() {
        let mut planner = Planner::<u32>::default();
        let first = planner.plan(input(camera().position, SUN));
        let mut away = camera().position;
        away[0] += STATIC_HALF - DISTANCE + 1.0;
        let next = planner.plan(input(away, SUN));
        let draw = next.build.expect("redrawn");
        assert_eq!(draw.band, [0, 0, EDGE, EDGE]);
        assert_ne!(draw.layer, first.layer, "into the layer the block does not read");
        assert_eq!(next.layer, draw.layer);
        assert_eq!(next.passes(), 2);
        assert_eq!(planner.plan(input(away, SUN)).passes(), 1, "and then held");
    }

    /// The sun turned past the threshold redraws the map over
    /// `STAGE_BANDS` frames, one band a frame, the old map in use until
    /// the last band is in; below the threshold nothing is drawn.
    #[test]
    fn a_slow_sun_redraws_in_bands_behind_the_old_map() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        let first = planner.plan(input(at, SUN));
        let small = turned_by(REDRAW_ANGLE_DEG * 0.9);
        for frame in 0..10 {
            assert!(planner.plan(input(at, small)).build.is_none(), "frame {frame}: under the threshold the map holds");
        }
        let big = turned_by(REDRAW_ANGLE_DEG * 1.1);
        let h = EDGE / STAGE_BANDS;
        for k in 0..STAGE_BANDS {
            let frame = planner.plan(input(at, big));
            let draw = frame.build.unwrap_or_else(|| panic!("band {k} is drawn"));
            assert_eq!(draw.band, [0, k * h, EDGE, h]);
            assert_eq!(draw.clear, k == 0, "the first band clears the layer");
            assert_ne!(draw.layer, first.layer, "the band is in the layer the block does not read");
            assert_eq!(frame.passes(), 2, "one band and the moving map");
            if k + 1 < STAGE_BANDS {
                assert_eq!(frame.layer, first.layer, "band {k}: the old map is still in use");
                assert_eq!(frame.maps[0], first.maps[0]);
            } else {
                assert_eq!(frame.layer, draw.layer, "the last band swaps the maps in");
                assert_eq!(frame.maps[0], draw.rows);
            }
        }
        let done = planner.plan(input(at, big));
        assert!(done.build.is_none(), "the new map holds for its own sun");
        assert_ne!(done.layer, first.layer);
        assert_eq!(done.passes(), 1);
    }

    /// A day's sun, a few seconds a step, redraws the map once per
    /// threshold of turn, never every frame.
    #[test]
    fn a_day_cycle_sun_redraws_once_per_threshold() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        let mut bands = 0;
        let frames = 1000;
        // A full turn in a 24-minute day at 30 frames a second is
        // 360 / (24 * 60 * 30) degrees a frame.
        let per_frame = 360.0 / (24.0 * 60.0 * 30.0);
        for f in 0..frames {
            let plan = planner.plan(input(at, turned_by(f as f32 * per_frame)));
            bands += usize::from(plan.build.is_some());
        }
        let degrees = frames as f32 * per_frame;
        let redraws = (degrees / REDRAW_ANGLE_DEG).ceil() as usize + 1;
        // The first frame and each staged redraw: STAGE_BANDS frames of bands.
        assert!(bands <= 1 + redraws * STAGE_BANDS as usize, "{bands} band draws over {degrees} degrees");
        assert!(bands < frames / 2, "far from a draw every frame: {bands}");
    }

    /// A sun that jumps (a time skip) is drawn at once, whole.
    #[test]
    fn a_sun_that_jumps_redraws_at_once() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        let first = planner.plan(input(at, SUN));
        let jumped = planner.plan(input(at, turned_by(JUMP_ANGLE_DEG * 1.5)));
        let draw = jumped.build.expect("redrawn");
        assert_eq!(draw.band, [0, 0, EDGE, EDGE]);
        assert!(draw.clear);
        assert_eq!(jumped.layer, draw.layer);
        assert_ne!(jumped.layer, first.layer);
        // Even in the middle of a staged redraw.
        let mut planner = Planner::<u32>::default();
        planner.plan(input(at, SUN));
        assert!(planner.plan(input(at, turned_by(REDRAW_ANGLE_DEG * 2.0))).build.is_some_and(|d| d.band[3] == EDGE / STAGE_BANDS));
        let skip = planner.plan(input(at, turned_by(20.0)));
        assert_eq!(skip.build.map(|d| d.band), Some([0, 0, EDGE, EDGE]));
    }

    /// When the sun is down no sun shadow pass is recorded at all, and
    /// the map is forgotten: the sun's return draws it whole.
    #[test]
    fn a_sun_below_the_horizon_draws_no_pass() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        planner.plan(input(at, SUN));
        let night = planner.plan(PlanInput { casting: false, ..input(at, SUN) });
        assert_eq!(night, SunPlan::night());
        assert_eq!(night.passes(), 0, "no static pass and no moving pass");
        assert!(night.build.is_none() && !night.casting);
        for _ in 0..5 {
            assert_eq!(planner.plan(PlanInput { casting: false, ..input(at, SUN) }).passes(), 0);
        }
        let dawn = planner.plan(input(at, SUN));
        assert_eq!(dawn.build.map(|d| d.band), Some([0, 0, EDGE, EDGE]), "the sun's return draws the map whole");
        assert_eq!(dawn.passes(), 2);
    }

    /// Passes a frame records: the moving map's alone while the static map
    /// holds, plus one more while it is drawn, none at night.
    #[test]
    fn the_shadow_passes_a_frame_are_counted() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        let mut counts = vec![planner.plan(input(at, SUN)).passes()];
        counts.extend((0..3).map(|_| planner.plan(input(at, SUN)).passes()));
        assert_eq!(counts, [2, 1, 1, 1]);
        let big = turned_by(REDRAW_ANGLE_DEG * 2.0);
        let staged: Vec<usize> = (0..STAGE_BANDS + 1).map(|_| planner.plan(input(at, big)).passes()).collect();
        assert_eq!(staged, [2, 2, 2, 2, 1], "a pass a band, then the moving map's alone");
        assert_eq!(planner.plan(PlanInput { casting: false, ..input(at, SUN) }).passes(), 0);
    }

    /// A later walk of a two-eye draw reads the first walk's map and
    /// advances nothing.
    #[test]
    fn a_later_walk_advances_no_redraw() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        let first = planner.plan(input(at, SUN));
        let big = turned_by(REDRAW_ANGLE_DEG * 2.0);
        let walk = planner.plan(input(at, big));
        assert!(walk.build.is_some_and(|d| d.band[1] == 0));
        for _ in 0..8 {
            let later = planner.plan(PlanInput { advance: false, ..input(at, big) });
            assert!(later.build.is_none(), "it draws no band");
            assert_eq!(later.maps[0], first.maps[0]);
        }
        let next = planner.plan(input(at, big));
        assert_eq!(next.build.map(|d| d.band[1]), Some(EDGE / STAGE_BANDS), "the next band, not the ninth");
    }

    /// A changed world, or frames whose writes were lost, redraw whole.
    #[test]
    fn a_new_world_or_a_lost_frame_redraws_whole() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        planner.plan(input(at, SUN));
        assert!(planner.plan(input(at, SUN)).build.is_none());
        let other = planner.plan(PlanInput { key: 2, ..input(at, SUN) });
        assert_eq!(other.build.map(|d| d.band), Some([0, 0, EDGE, EDGE]), "another world");
        assert!(planner.plan(PlanInput { key: 2, ..input(at, SUN) }).build.is_none());
        let lost = planner.plan(PlanInput { key: 2, lost: 1, ..input(at, SUN) });
        assert_eq!(lost.build.map(|d| d.band), Some([0, 0, EDGE, EDGE]), "a lost frame");
    }

    /// The coverage tooling reads says where the map is and how far its
    /// redraw is.
    #[test]
    fn the_coverage_reports_the_map_and_its_redraw() {
        let at = camera().position;
        let mut planner = Planner::<u32>::default();
        assert!(planner.coverage(&moving_fit(at, DISTANCE, SUN), at).is_none(), "nothing before the first frame");
        planner.plan(input(at, SUN));
        let moving = moving_fit(at, DISTANCE, SUN);
        let c = planner.coverage(&moving, at).expect("a map");
        assert_eq!((c.centre, c.half, c.redraw), (at, STATIC_HALF, None));
        assert!((c.texel - 2.0 * STATIC_HALF / EDGE as f32).abs() < 1e-3);
        assert_eq!((c.moving_half, c.moving_centre), (MOVING_HALF, at));
        assert_eq!(c.fade, [fade_start(DISTANCE), DISTANCE]);
        planner.plan(input(at, turned_by(REDRAW_ANGLE_DEG * 2.0)));
        let c = planner.coverage(&moving, at).unwrap();
        assert_eq!(c.to_light, SUN, "the old map's sun until the new is whole");
        let r = c.redraw.expect("a redraw in progress");
        assert_eq!((r.bands_done, r.bands), (1, STAGE_BANDS));
        assert_eq!(r.progress(), 1.0 / STAGE_BANDS as f32);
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
    fn reflection_replay_reconstructs_the_mirrored_eye_and_each_probe_face() {
        use crate::frame_graph::{mirror, probe};
        let cam = camera();
        let mut main = ViewInputs::from_camera(&cam, (640, 480)).with_game_view_block(&cam);
        main.size = (1280, 960);
        let height = -1.75;
        let lake = mirror::inputs(&main, &mirror::reflected(&main.constants, height), height, None);
        let check = |v: &ViewInputs, eye: [f32; 3], point: [f32; 3]| {
            let b = SunBlock::projection(v).unwrap();
            let c = &v.constants;
            let at = |i: usize| dot([c[i][0], c[i][1], c[i][2]], point) + c[i][3];
            let w = at(3);
            assert!(w > 0.0);
            let scale = [v.size.0 as f32 / v.guest_size.0 as f32, v.size.1 as f32 / v.guest_size.1 as f32];
            let pixel = std::array::from_fn(|i| (c[10][i] * at(i) / w + c[11][i]) * scale[i]);
            for (got, want) in [(b.world(pixel, 0.0), eye), (b.world(pixel, w), point)] {
                assert!(got.iter().zip(want).all(|(a, b)| (*a - b).abs() < 1e-3), "{got:?} vs {want:?}");
            }
        };
        check(&lake, [cam.position[0], cam.position[1], 2.0 * height - cam.position[2]], [18.0, 13.0, 1.0]);
        let centre = [20.0, -4.0, 7.0];
        for side in 0..6 {
            let face = probe::face_camera(centre, side, &cam);
            let size = (probe::SIZE, probe::SIZE);
            let v = mirror::probe_inputs(&ViewInputs { size, ..main }, &probe::face_words(&face), size);
            check(&v, centre, std::array::from_fn(|i| centre[i] + face.forward[i] * 5.0 + face.up[i]));
        }
    }

    #[test]
    fn reflection_replay_preserves_lighting_and_restores_the_parent_in_draw_order() {
        use crate::frame_graph::mirror;
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let cam = camera();
        let view = ViewInputs::from_camera(&cam, (640, 480)).with_game_view_block(&cam);
        let reflected = mirror::inputs(&view, &mirror::reflected(&view.constants, 1.0), 1.0, None);
        let parent = SunBlock::new(&view, &cam, &fit(&cam, SUN, 300.0), SUN).unwrap()
            .static_layer(1).exposed(Some((1.25, 0.6))).scaled(0.7).tinted(Some([0.7, 0.6, 0.5]));
        let sun = SunShared::placeholder(&ctx.device, &ctx.queue, 0);
        let len = size_of::<SunBlock>() as u64;
        let snapshots = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: 4 * len, mapped_at_creation: false,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        });
        let arena = gfx::ring::UploadPool::default().begin();
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &ctx.device, queue: &ctx.queue, encoder: &mut enc };
        for (i, block) in [parent, SunBlock::off()].into_iter().enumerate() {
            uploads.write(&sun.block, 0, bytemuck::bytes_of(&block));
            assert!(sun.replay_view(&mut uploads, &reflected));
            let at = i as u64 * 2 * len;
            uploads.encoder.copy_buffer_to_buffer(&sun.block, 0, &snapshots, at, len);
            sun.restore_view(uploads.encoder);
            uploads.encoder.copy_buffer_to_buffer(&sun.block, 0, &snapshots, at + len, len);
        }
        arena.flush(&ctx.queue);
        ctx.queue.submit([enc.finish()]);
        snapshots.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = snapshots.slice(..).get_mapped_range().unwrap();
        let projection = SunBlock::projection(&reflected).unwrap();
        for (pair, block) in data.chunks_exact(2 * len as usize).zip([parent, SunBlock::off()]) {
            let mut replay = projection;
            replay.offset[3] = block.offset[3];
            let expected = SunBlock { inverse: replay.inverse, offset: replay.offset, pixel: replay.pixel, ..block };
            assert_eq!(&pair[..len as usize], bytemuck::bytes_of(&expected));
            assert_eq!(&pair[len as usize..], bytemuck::bytes_of(&block));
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
