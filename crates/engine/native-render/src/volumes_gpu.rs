//! The volumetrics' passes on the GPU (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts"; the CPU side is [`crate::volumes`]): the grid's
//! textures and pipelines, kept across frames a device, and one view's
//! commands ([`Volumes::encode`]).
//!
//! | Resource | Format | Size |
//! |---|---|---|
//! | Visibility, two (this frame's and last frame's, the history) | `Rgba8Unorm`: r the sun's, g the sky's, b held | the grid |
//! | Integrated | `Rgba16Float`, rgb in-scatter to the slice's far side, a transmittance | the grid |
//! | Tiles | `f32` a column: the farthest view depth under it | [`volumes::COLUMNS`] x the most rows |
//! | Blue noise | [`volumes::NOISE`], 64 KiB, a storage buffer a device | 64 x 64 x 16 |
//!
//! The lit in-scatter is never kept: the froxel pass lights and integrates
//! each column in one go, so the only per-froxel volumes are the two
//! visibility textures and the integrated one, 16 bytes a froxel.
//!
//! A flat view builds its grid every frame. In a two-eye draw the first
//! eye's walk builds one grid over both eyes' cover and the second reads
//! it ([`crate::immersive::WalkEyes::draw`]); each eye's apply pass reads
//! the grid through its own lens. Only a flat view's grid has the tile
//! pass (its lens is the grid's).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use wgpu::util::DeviceExt;

use crate::volumes::{self, ApplyBlock, Built, GridBlock, GridCamera, Inputs, Status, VolLight};

const WGSL: &str = include_str!("volumes.wgsl");
/// The group the local lights' shadows sit in, at bindings 0 to 3.
const LOCAL_GROUP: u32 = 1;
/// The passes' workgroup edge, in grid columns.
const TILE: u32 = 8;

/// The module's source: `volumes.wgsl`, the local lights' lookup
/// (`shaders::psh::LOCAL_SHADOW_WGSL`) in [`LOCAL_GROUP`], the lamps'
/// window the solve shares ([`crate::live_bounce::attached::WINDOW_WGSL`])
/// and the sky tint's constants ([`crate::atmosphere::tint_wgsl`]).
pub fn source() -> String {
    format!(
        "{WGSL}\n{}\n{}\n{}\n{}",
        shaders::psh::local_shadow_wgsl_at(LOCAL_GROUP, [0, 1, 2, 3]),
        crate::live_bounce::attached::WINDOW_WGSL,
        crate::atmosphere::tint_wgsl(),
        crate::sky_compose::wgsl()
    )
}

/// The commands of one view's grid and apply pass.
pub type Commands = Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>;

/// Bytes a froxel takes: two visibility texels and an integrated one.
pub const FROXEL_BYTES: u64 = 4 + 4 + 8;

struct Textures {
    size: [u32; 3],
    visibility: [wgpu::TextureView; 2],
    integrated: wgpu::TextureView,
}

impl Textures {
    fn new(device: &wgpu::Device, size: [u32; 3]) -> Self {
        let make = |label, format| {
            gfx::churn::create_texture(device, &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            size,
            visibility: [make("volumes visibility a", volumes::VISIBILITY_FORMAT), make("volumes visibility b", volumes::VISIBILITY_FORMAT)],
            integrated: make("volumes integrated", volumes::FORMAT),
        }
    }

    fn bytes(&self) -> u64 {
        FROXEL_BYTES * u64::from(self.size[0]) * u64::from(self.size[1]) * u64::from(self.size[2])
    }
}

/// One view's grid, kept for its history.
struct Grid {
    textures: Textures,
    /// The visibility texture the last build wrote.
    current: usize,
    /// Builds so far: the blue noise's frame.
    builds: u64,
    /// The lens of the last build, and when it was.
    camera: Option<GridCamera>,
    last: Option<Instant>,
    /// The grid's block, rewritten in place by each build; a second eye's
    /// apply pass reads the last build's.
    block: wgpu::Buffer,
    /// The apply pass's block, rewritten in place ahead of each apply.
    apply: wgpu::Buffer,
    /// The tile pass's farthest depths, a column each.
    tiles: wgpu::Buffer,
    /// The two-eye draw the last build was for.
    draw: Option<u64>,
    /// The groups made over the kept textures and blocks, by what else
    /// they bind; dropped with the textures ([`Groups`]).
    groups: Groups,
}

/// Froxel groups by the visibility texture read and the sun's, the far
/// map's, the cloud map's and the roof map's bindings.
type FroxelKey = (
    usize,
    Option<(wgpu::Buffer, wgpu::TextureView)>,
    Option<wgpu::TextureView>,
    Option<wgpu::TextureView>,
    Option<wgpu::TextureView>,
);

/// A grid's bind groups, kept across frames: each is made once for what it
/// binds, so a settled view makes no group a frame
/// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
#[derive(Default)]
struct Groups {
    froxels: Vec<(FroxelKey, wgpu::BindGroup)>,
    /// By the local lights' publication ([`crate::local_shadows::Published::generation`]).
    local: Vec<(Option<u64>, wgpu::BindGroup)>,
    /// By the depth texture the tile pass reads, with the view made for it.
    tiles: Vec<(wgpu::Texture, (wgpu::TextureView, wgpu::BindGroup))>,
    /// By the apply pipeline's format, the depth texture and the aerial
    /// LUT, with the depth view made for them.
    apply: Vec<((wgpu::TextureFormat, wgpu::Texture, Option<wgpu::TextureView>), (wgpu::TextureView, wgpu::BindGroup))>,
    /// The sky tint's, by its pipeline's format, the depth texture and the
    /// bodies' paint ([`Paint::key`]).
    sky: Vec<(SkyKey, (wgpu::TextureView, wgpu::BindGroup))>,
}

/// A sky passes' group's key: the pipeline's format, the depth texture and
/// the bodies' paint ([`Paint::key`]).
type SkyKey = (wgpu::TextureFormat, wgpu::Texture, u64);

/// The 3D sky's bodies' paint on the GPU (`sky_paint::worn`): every worn
/// part's triangles (four `vec4f` each: corners and base map coordinates),
/// concatenated in the bodies' order, and each body's part's picture with
/// its levels, body `i`'s at binding `22 + i`. 1-texel and 16-byte
/// stand-ins where none is worn; the original sky uploads none.
struct Paint {
    /// Changes whenever the buffers or textures do: the sky groups' key.
    key: u64,
    /// `sky_paint::Worn::key` of what is uploaded (0: nothing yet).
    worn: u64,
    /// Each body's part (`sky_paint::Wear`), for the rows.
    wear: [Option<crate::sky_paint::Wear>; sky_light::sky3d::MAX_BODIES],
    triangles: wgpu::Buffer,
    pictures: [wgpu::TextureView; sky_light::sky3d::MAX_BODIES],
    /// The ring's band ([`crate::sky_ring`]): its unrolled strip (binding
    /// 25), its tile (26) and the table of band widths and strip weights
    /// round the arch (27, a `vec4f` a bin: width ratio, strip weight).
    strip: wgpu::TextureView,
    tile: wgpu::TextureView,
    table: wgpu::Buffer,
    /// The albedo of a moon painted with a phase ([`crate::sky_phase`],
    /// binding 28), the picture's size.
    albedos: [wgpu::TextureView; sky_light::sky3d::MAX_BODIES],
    /// The atmosphere's sky-view (binding 29) and transmittance (30) LUTs,
    /// the device's own ([`crate::atmosphere::registered`]).
    sky_view: wgpu::TextureView,
    transmittance: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl Paint {
    fn new(device: &wgpu::Device) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("volumes sky paint"),
            // As the part's own picture stage samples it: wrapping, linear
            // with linear mips.
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let blank = || picture_texture(device, "volumes no sky picture", 1, 1, 1).create_view(&Default::default());
        let atmosphere = crate::atmosphere::registered(device);
        Self {
            key: 1,
            worn: 0,
            wear: [None; sky_light::sky3d::MAX_BODIES],
            triangles: paint_buffer(device, "volumes no sky triangles", &[0u8; 16]),
            pictures: std::array::from_fn(|_| blank()),
            strip: blank(),
            tile: blank(),
            table: paint_buffer(device, "volumes no ring table", &[0u8; 16]),
            albedos: std::array::from_fn(|_| blank()),
            sky_view: atmosphere.sky_view().clone(),
            transmittance: atmosphere.transmittance_view().clone(),
            sampler,
        }
    }

    /// Uploads what the bodies in force wear when it changed. A body whose
    /// part has none is a named gap: it draws nothing (its painted part is
    /// still left out of the sky draw).
    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let worn = crate::sky_paint::worn();
        if worn.key != self.worn {
            for source in &worn.missing {
                logging::warn!(
                    target: "native_render",
                    "3D sky: the body from {source} has no paint (its part's picture did not load or read as its body); it draws nothing"
                );
            }
            self.upload(device, queue, &worn);
        }
    }

    /// Puts `worn` on the GPU in place of what was there.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, worn: &crate::sky_paint::Worn) {
        let mut triangles: Vec<[f32; 4]> = Vec::new();
        let mut fresh = Self { sampler: self.sampler.clone(), ..Self::new(device) };
        for (i, part) in worn.parts.iter().enumerate() {
            let Some(part) = part else { continue };
            let base = (triangles.len() / 4) as u32;
            for (p, st) in &part.triangles {
                triangles.extend([
                    [p[0][0], p[0][1], p[0][2], st[0][0]],
                    [p[1][0], p[1][1], p[1][2], st[0][1]],
                    [p[2][0], p[2][1], p[2][2], st[1][0]],
                    [st[1][1], st[2][0], st[2][1], 0.0],
                ]);
            }
            let (w, h) = part.size;
            let texture = picture_texture(device, "volumes sky picture", w, h, part.levels.len() as u32);
            for (level, bytes) in part.levels.iter().enumerate() {
                let (lw, lh) = ((w >> level).max(1), (h >> level).max(1));
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    bytes,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * lw), rows_per_image: Some(lh) },
                    wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
                );
            }
            fresh.pictures[i] = texture.create_view(&Default::default());
            if let Some(band) = &part.band {
                let image = |label: &str, image: &crate::sky_ring::Image| {
                    let levels = crate::sky_paint::chain(image.rgba.clone(), image.width, image.height);
                    let texture = picture_texture(device, label, image.width, image.height, levels.len() as u32);
                    for (level, bytes) in levels.iter().enumerate() {
                        let (lw, lh) = ((image.width >> level).max(1), (image.height >> level).max(1));
                        queue.write_texture(
                            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                            bytes,
                            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * lw), rows_per_image: Some(lh) },
                            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
                        );
                    }
                    texture.create_view(&Default::default())
                };
                fresh.strip = image("volumes ring strip", &band.strip);
                fresh.tile = image("volumes ring tile", &band.tile);
                let table: Vec<[f32; 4]> = band.table.iter().map(|&[ratio, weight]| [ratio, weight, 0.0, 0.0]).collect();
                fresh.table = paint_buffer(device, "volumes ring table", bytemuck::cast_slice(&table));
            }
            // A painted-phase body's albedo (a planet's or a moon's), body
            // `i`'s at binding 28, 31 or 32.
            let phase = part.phase.as_ref();
            if let Some(phase) = phase {
                let levels = crate::sky_paint::chain(phase.albedo.clone(), w, h);
                let albedo = picture_texture(device, "volumes moon albedo", w, h, levels.len() as u32);
                for (level, bytes) in levels.iter().enumerate() {
                    let (lw, lh) = ((w >> level).max(1), (h >> level).max(1));
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo { texture: &albedo, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        bytes,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * lw), rows_per_image: Some(lh) },
                        wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
                    );
                }
                fresh.albedos[i] = albedo.create_view(&Default::default());
            }
            fresh.wear[i] = Some(crate::sky_paint::Wear {
                part: part.frame,
                look: part.look,
                first: base,
                count: part.triangles.len() as u32,
                margin: part.margin,
                band: part.band.as_ref().map(|b| b.rows()),
                phase: phase.is_some(),
            });
        }
        if !triangles.is_empty() {
            fresh.triangles = paint_buffer(device, "volumes sky triangles", bytemuck::cast_slice(&triangles));
        }
        // The one width profile of the ring's band: the visible edges, its
        // triangles, the disc's cover, the shadows and the eclipse all cut by it
        // (`sky_bodies::set_ring_profile`).
        let ring = worn.parts.iter().flatten().find(|p| p.frame.ring);
        crate::sky_bodies::set_ring_profile(ring.map(|p| match &p.band {
            Some(band) => band.table.iter().map(|t| t[0]).collect(),
            None => vec![0.0; crate::sky_ring::BINS],
        }));
        fresh.worn = worn.key;
        fresh.key = self.key + 1;
        *self = fresh;
    }

    /// The sky passes' paint entries (19, 20, 22 to 30, 31 and 32).
    fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 13] {
        let [p0, p1, p2] = &self.pictures;
        let [a0, a1, a2] = &self.albedos;
        [
            entry(19, self.triangles.as_entire_binding()),
            entry(20, wgpu::BindingResource::Sampler(&self.sampler)),
            entry(22, wgpu::BindingResource::TextureView(p0)),
            entry(23, wgpu::BindingResource::TextureView(p1)),
            entry(24, wgpu::BindingResource::TextureView(p2)),
            entry(25, wgpu::BindingResource::TextureView(&self.strip)),
            entry(26, wgpu::BindingResource::TextureView(&self.tile)),
            entry(27, self.table.as_entire_binding()),
            entry(28, wgpu::BindingResource::TextureView(a0)),
            entry(29, wgpu::BindingResource::TextureView(&self.sky_view)),
            entry(30, wgpu::BindingResource::TextureView(&self.transmittance)),
            entry(31, wgpu::BindingResource::TextureView(a1)),
            entry(32, wgpu::BindingResource::TextureView(a2)),
        ]
    }
}

/// A read-only storage buffer of the bodies' paint holding `bytes`.
fn paint_buffer(device: &wgpu::Device, label: &str, bytes: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage: wgpu::BufferUsages::STORAGE })
}

/// A part's picture, RGBA8 as the bitmap stores it (no sRGB decode: the
/// retail combiner works on the stored values), `levels` mips.
fn picture_texture(device: &wgpu::Device, label: &str, width: u32, height: u32, levels: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
        mip_level_count: levels.max(1),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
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

/// The tile buffer's bytes: a word for every column of the tallest grid.
fn tile_bytes() -> u64 {
    4 * u64::from(volumes::COLUMNS) * u64::from(volumes::ROWS.1)
}

impl Grid {
    fn new(device: &wgpu::Device, size: [u32; 3]) -> Self {
        let buffer = |label, size: u64, usage| {
            gfx::churn::create_buffer(device, &wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        Grid {
            textures: Textures::new(device, size),
            current: 0,
            builds: 0,
            camera: None,
            last: None,
            block: buffer("volumes grid", std::mem::size_of::<GridBlock>() as u64, uniform),
            apply: buffer("volumes apply", std::mem::size_of::<ApplyBlock>() as u64, uniform),
            tiles: buffer("volumes tiles", tile_bytes(), wgpu::BufferUsages::STORAGE),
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
            // Also the roof map's: the block says none is bound.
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

/// A device's pipelines, samplers, stand-ins, blue noise and grids.
pub struct Volumes {
    tiles: wgpu::ComputePipeline,
    froxels: wgpu::ComputePipeline,
    module: wgpu::ShaderModule,
    applies: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The sky tint's pipelines, by format (`fs_sky_tint`).
    sky_tints: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The sun disc's, by format (`fs_sun_disc`).
    sun_discs: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The 3D sky's bodies', by format (`fs_sky_bodies`).
    sky_bodies: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The air laid over the 3D sky's, by format (`fs_sky_air`), and the
    /// night sky's floor after it (`fs_sky_floor`).
    sky_airs: Vec<(wgpu::TextureFormat, (wgpu::RenderPipeline, wgpu::RenderPipeline))>,
    /// The night's holes and bodies' pipelines, by pass and format
    /// ([`SkyPass::HoleFirst`], [`SkyPass::HoleNext`], [`SkyPass::BodiesNight`]).
    sky_night: Vec<(u8, wgpu::TextureFormat, wgpu::RenderPipeline)>,
    /// The sky passes' one layout: the apply block, the scene's depth and
    /// the bodies' paint.
    sky_layout: wgpu::BindGroupLayout,
    /// The 3D sky's bodies' paint ([`Volumes::paint_targets`]).
    paint: Paint,
    linear: wgpu::Sampler,
    compare: wgpu::Sampler,
    fallbacks: Fallbacks,
    /// [`volumes::NOISE`], four texels a word.
    noise: wgpu::Buffer,
    grids: Vec<(u8, Grid)>,
    /// The sky-only draw's apply block and its groups ([`Volumes::encode_sky`]).
    sky_block: wgpu::Buffer,
    sky_groups: Vec<(SkyKey, (wgpu::TextureView, wgpu::BindGroup))>,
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

/// Drops the 3D sky's paint from every device ([`Volumes::release_paint`]):
/// the map the paint belonged to has gone, so no picture, strip, tile or
/// albedo of it stays resident while the next map loads. The bodies of the
/// next sky upload their own at their first sync.
pub fn release_paint_everywhere() {
    // The registry's lock is let go before any device's, as a frame holding
    // its device's asks the registry for it.
    let all: Vec<(wgpu::Device, Arc<Mutex<Volumes>>)> =
        SHARED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(d, v)| (d.clone(), Arc::clone(v))).collect();
    for (device, volumes) in all {
        volumes.lock().unwrap_or_else(|e| e.into_inner()).release_paint(&device);
    }
}

/// The grids' bytes on every device, for `render.stats`' budget: each
/// grid's volumes and tiles, and a device's blue noise.
pub fn bytes() -> u64 {
    let all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .map(|(_, v)| {
            let v = v.lock().unwrap_or_else(|e| e.into_inner());
            volumes::NOISE.len() as u64 + v.grids.iter().map(|(_, g)| g.textures.bytes() + tile_bytes()).sum::<u64>()
        })
        .sum()
}

/// Where a sky-only stage lays the sky's tint (`fs_sky_tint`, the painted sky
/// times its direction's tint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyTinting {
    /// Before its bodies, over the sky drawn so far: the sky is one stage.
    Before,
    /// Never: the sky is cut into runs and a later stage lays the tint; the
    /// bodies draw divided by it (rows flag 4), so it leaves them as they
    /// were.
    Later,
    /// After its bodies, the last of the sky's stages: every run before it,
    /// whatever the hour, takes the tint exactly as the unsplit sky did.
    After,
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
    /// The view's planar fog ([`volumes::planar_row`]).
    pub planar: Option<[f32; 4]>,
    /// The painted sky's tint and the 3D sky's bodies were drawn after the
    /// view's sky, before its fog ([`Volumes::encode_sky`]): the apply pass
    /// draws neither again.
    pub early_sky: bool,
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
        let noise = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("volumes blue noise"),
            contents: volumes::NOISE,
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            tiles: compute("cs_tiles"),
            froxels: compute("cs_froxels"),
            module,
            applies: Vec::new(),
            sky_tints: Vec::new(),
            sun_discs: Vec::new(),
            sky_bodies: Vec::new(),
            sky_airs: Vec::new(),
            sky_night: Vec::new(),
            sky_layout: sky_layout(device),
            paint: Paint::new(device),
            linear,
            compare,
            fallbacks: Fallbacks::new(device),
            noise,
            grids: Vec::new(),
            sky_block: gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some("volumes sky block"),
                size: std::mem::size_of::<ApplyBlock>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sky_groups: Vec::new(),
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

    /// The painted sky's tint (`fs_sky_tint`): scene times the source's
    /// colour, the scene's alpha kept.
    fn sky_tint_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.sky_tints.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let pipeline = sky_pipeline(device, &self.module, &self.sky_layout, format, SkyPass::Tint);
        self.sky_tints.push((format, pipeline.clone()));
        pipeline
    }

    /// The 3D sky's bodies (`fs_sky_bodies`): over the scene's colour,
    /// premultiplied.
    fn sky_bodies_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.sky_bodies.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let pipeline = sky_pipeline(device, &self.module, &self.sky_layout, format, SkyPass::Bodies);
        self.sky_bodies.push((format, pipeline.clone()));
        pipeline
    }

    /// One of the night's passes ([`SkyPass::HoleFirst`], [`SkyPass::HoleNext`],
    /// [`SkyPass::BodiesNight`]).
    fn sky_night_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, pass: SkyPass) -> wgpu::RenderPipeline {
        let id = pass as u8;
        if let Some((_, _, p)) = self.sky_night.iter().find(|(i, f, _)| *i == id && *f == format) {
            return p.clone();
        }
        let pipeline = sky_pipeline(device, &self.module, &self.sky_layout, format, pass);
        self.sky_night.push((id, format, pipeline.clone()));
        pipeline
    }

    /// The air over the 3D sky (`fs_sky_air`): added to the scene's colour.
    /// The air's in-scatter added over the 3D sky (`fs_sky_air`), then the
    /// night sky's floor (`fs_sky_floor`, a max: a sky already brighter is
    /// left as it is).
    fn sky_air_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
        if let Some((_, p)) = self.sky_airs.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let air = sky_pipeline(device, &self.module, &self.sky_layout, format, SkyPass::Air);
        let floor = sky_pipeline(device, &self.module, &self.sky_layout, format, SkyPass::Floor);
        self.sky_airs.push((format, (air.clone(), floor.clone())));
        (air, floor)
    }

    /// The sun's disc (`fs_sun_disc`): added to the scene's colour.
    fn sun_disc_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some((_, p)) = self.sun_discs.iter().find(|(f, _)| *f == format) {
            return p.clone();
        }
        let pipeline = sky_pipeline(device, &self.module, &self.sky_layout, format, SkyPass::Disc);
        self.sun_discs.push((format, pipeline.clone()));
        pipeline
    }

    /// Uploads what the 3D sky's bodies wear when it changed
    /// (`sky_paint::worn`): a map's sky loaded, a body edited in Studio.
    /// Nothing under the original sky.
    pub fn sync_paint(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if crate::day_cycle::sky_3d() {
            self.paint.sync(device, queue);
        } else if self.paint.worn != 0 {
            // The original sky keeps no picture, strip, tile, albedo or
            // bind group of the 3D sky resident.
            self.release_paint(device);
        }
    }

    /// Drops the 3D sky's paint from this device: the pictures, the ring's
    /// strip and tile, the albedos, the triangles, and the bind groups that
    /// held them (a group keeps its textures alive until it is dropped). The
    /// next [`Self::sync_paint`] under the 3D sky uploads what the bodies
    /// wear again. Called when the 3D sky is left and by
    /// [`release_paint_everywhere`] when a map retires.
    pub fn release_paint(&mut self, device: &wgpu::Device) {
        let key = self.paint.key + 1;
        self.paint = Paint { sampler: self.paint.sampler.clone(), key, ..Paint::new(device) };
        self.sky_groups.clear();
        for (_, grid) in &mut self.grids {
            grid.groups.sky.clear();
        }
        crate::sky_bodies::set_ring_profile(None);
    }

    /// The 3D sky's bodies over the scene's sky pixels, drawn right after
    /// the view's sky, where the retail sky drew the parts they wear, so
    /// the fog and everything else the view lays over its sky lie over
    /// them too (`frame_graph::volumes::plan`): the painted sky's tint, then
    /// the bodies, each wearing its painted part's picture. With `live`
    /// (a Lighting with the live sun) the tint and the sun are the frame's,
    /// as the apply pass would have drawn them. The 3D sky is always live
    /// ([`sky_stage_live`]): under any Lighting and with the grid off (`vol.on`
    /// 0) its sun is the clock's, so the dome's share, the bodies' light and
    /// the night are the hour's. No grid and no aerial perspective; with `disc`
    /// (a view with no grid, whose apply pass would have drawn the moving sun)
    /// the stage that lays the air draws the sun's disc over it, once. `mask`
    /// names the bodies it draws
    /// (bit `i` for body `i`: each body draws where its painted part was in
    /// the sky's order, `frame_graph::volumes::body_runs`) and `tinting` where
    /// the sky's tint goes ([`SkyTinting`]). `None` with no body to draw, no sun
    /// noted yet, or no usable rectangle (an empty body set is no stage: the
    /// planner schedules none for it, [`crate::frame_graph::volumes::plan`]).
    /// With the commands, the number of full-screen draws they issue
    /// ([`sky_draw_count`]), so the frame's counters are what ran.
    pub fn encode_sky(
        &mut self, device: &wgpu::Device, w: &ViewWork<'_>, stage: &dyn Fn(&[u8]) -> (wgpu::Buffer, u64), live: bool, mask: u32, tinting: SkyTinting,
        first_body: bool, disc: bool,
    ) -> Option<(Commands, usize)> {
        let live = sky_stage_live(live, crate::day_cycle::sky_3d());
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
        let bodies = crate::sky_bodies::drawn();
        if bodies.is_empty() {
            return None;
        }
        let noon = crate::sky_bodies::noon_now();
        let sky_tint = if live {
            // As the apply pass takes them ([`Self::encode`]).
            let light = crate::sun_live::noted_light();
            bodies_tint(crate::atmosphere::noted_tint(), true, live_sun(light), noon)?
        } else {
            let sun = noon?;
            crate::atmosphere::tint(sun, sun)
        };
        let then = noon.unwrap_or(sky_tint.to_sun);
        let cut_sun = crate::sky_bodies::bodies_cut_sun(crate::sun_live::day_hours());
        let mut block: ApplyBlock = volumes::apply_block(&w.lens, w.far, w.rect, None, 0, Some(&sky_tint));
        let split = tinting != SkyTinting::Before;
        // As the dome gives way the tint's multiplier is small, and a body
        // divided by it overflows the target's 0..1 (a lit side of 0.9 over
        // 0.08 stores 1 and comes back 0.08): so a split sky's bodies are
        // not divided but laid once after the tint, by the last stage, over
        // everything (`sky_compose::body_on_target`).
        let dusk = split && crate::day_cycle::sky_3d() && crate::sky_compose::bodies_after_tint(&sky_tint);
        // At dusk each body's stage cuts a hole where the body stands
        // (`hole`, the stage's own `mask`), and the last stage lays every
        // body through what the clouds after it left (`sky_compose::night_body`).
        let hole = if dusk { mask } else { 0 };
        let mask = if dusk && tinting == SkyTinting::After { (1u32 << sky_light::sky3d::MAX_BODIES) - 1 } else if dusk { hole } else { mask };
        // A body outside `mask` wears nothing here, so draws nothing.
        let mut wear = self.paint.wear;
        for (i, w) in wear.iter_mut().enumerate() {
            if mask >> i & 1 == 0 {
                *w = None;
            }
        }
        let residual = crate::sky_bodies::residual_of(crate::sun_live::day_hours(), sky_tint.to_sun, then);
        block.bodies = crate::sky_bodies::rows(&bodies, residual, sky_tint.light, then, &wear, cut_sun, split && !dusk);
        crate::sky_bodies::mark_profiles(&mut block.bodies, &bodies, &self.paint.wear);
        crate::sky_bodies::inert_unworn(&mut block.bodies, &crate::sky_bodies::sources(), &self.paint.wear);
        // Row 2's x: the bodies the hole pass draws (`fs_sky_hole`).
        for i in 0..sky_light::sky3d::MAX_BODIES {
            if hole >> i & 1 != 0 {
                block.bodies[crate::sky_bodies::HEADER_ROWS + crate::sky_bodies::BODY_ROWS * i + 2][0] = 1.0;
            }
        }
        let bytes = bytemuck::bytes_of(&block);
        let (src, src_at) = stage(bytes);
        let (dst, len) = (self.sky_block.clone(), bytes.len() as u64);
        let tint_pipe = self.sky_tint_pipeline(device, w.format);
        let body_pipe = self.sky_bodies_pipeline(device, w.format);
        let air_pipe = self.sky_air_pipeline(device, w.format);
        let hole_pipe = (hole != 0).then(|| self.sky_night_pipeline(device, w.format, if first_body { SkyPass::HoleFirst } else { SkyPass::HoleNext }));
        // The night's star cut before the tint (`fs_sky_star_cut`): only with
        // the 3D sky's dome giving way and a stars part (`star_cut_laid`).
        let cut_pipe = (tinting != SkyTinting::Later && star_cut_laid(sky_tint.dome))
            .then(|| self.sky_night_pipeline(device, w.format, SkyPass::StarCut));
        let night_pipe = (dusk && tinting == SkyTinting::After).then(|| self.sky_night_pipeline(device, w.format, SkyPass::BodiesNight));
        // The sun's disc over the air, once: a view with no grid has no apply
        // pass to draw it.
        let disc_pipe = (disc && tinting != SkyTinting::Later).then(|| self.sun_disc_pipeline(device, w.format));
        // The air's LUTs under any Lighting but Dynamic (whose frames draw
        // them): the sky-view for the live sun at the painted sky's scale.
        let luts = {
            let (look, tables) = crate::atmosphere::tables();
            let atmosphere = crate::atmosphere::registered(device);
            let block = crate::atmosphere::AtmoBlock::for_sky(&look, sky_tint.to_sun, crate::atmosphere::lut_light(&tables, then));
            let (planned, writes) = atmosphere.plan_sky(block);
            let staged: Vec<_> = writes.iter().map(|(buffer, offset, bytes)| (stage(bytes), buffer.clone(), *offset, bytes.len() as u64)).collect();
            planned.map(|planned| (atmosphere, planned, staged))
        };
        let draws = sky_draw_count(&SkyDraws {
            tinting,
            cut: cut_pipe.is_some(),
            hole: hole_pipe.is_some(),
            bodies: mask != 0 && !dusk,
            night: night_pipe.is_some(),
            disc: disc_pipe.is_some(),
        });
        let layout = &self.sky_layout;
        let block_buffer = &self.sky_block;
        let paint = &self.paint;
        let (_, group) = kept(&mut self.sky_groups, (w.format, depth_texture.clone(), paint.key), || {
            let depth_only = depth_view(depth_texture);
            let [p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32] = paint.entries();
            let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some("volumes sky only"),
                layout,
                entries: &[entry(11, block_buffer.as_entire_binding()), entry(12, wgpu::BindingResource::TextureView(&depth_only)), p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32],
            });
            (depth_only, group)
        });
        let colour = w.colour.clone();
        let commands: Commands = Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            encoder.copy_buffer_to_buffer(&src, src_at, &dst, 0, len);
            if let Some((atmosphere, planned, staged)) = &luts {
                for ((source, at), buffer, offset, length) in staged {
                    encoder.copy_buffer_to_buffer(source, *at, buffer, *offset, *length);
                }
                atmosphere.record(encoder, planned);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("volumes sky only"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_bind_group(0, &group, &[]);
            if tinting == SkyTinting::Before {
                if let Some(cut) = &cut_pipe {
                    pass.set_pipeline(cut);
                    pass.draw(0..3, 0..1);
                }
                pass.set_pipeline(&tint_pipe);
                pass.draw(0..3, 0..1);
            }
            if let Some(hole_pipe) = &hole_pipe {
                pass.set_pipeline(hole_pipe);
                pass.draw(0..3, 0..1);
            }
            if mask != 0 && !dusk {
                pass.set_pipeline(&body_pipe);
                pass.draw(0..3, 0..1);
            }
            if tinting == SkyTinting::After {
                if let Some(cut) = &cut_pipe {
                    pass.set_pipeline(cut);
                    pass.draw(0..3, 0..1);
                }
                pass.set_pipeline(&tint_pipe);
                pass.draw(0..3, 0..1);
            }
            if let Some(night_pipe) = &night_pipe {
                pass.set_pipeline(night_pipe);
                pass.draw(0..3, 0..1);
            }
            // The air over the sky and its bodies, once (the stage that lays
            // the tint).
            if tinting != SkyTinting::Later {
                for pipe in [&air_pipe.0, &air_pipe.1] {
                    pass.set_pipeline(pipe);
                    pass.draw(0..3, 0..1);
                }
                if let Some(disc) = &disc_pipe {
                    pass.set_pipeline(disc);
                    pass.draw(0..3, 0..1);
                }
            }
        });
        Some((commands, draws))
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
    /// Nothing here runs per froxel on the CPU.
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
        // The light that casts (the sun, or past sunset the moon) at its
        // weight (dynamic-live-gi.md, "Day and night").
        let light = crate::sun_live::noted_light();
        let to_sun = crate::glamour::sun();
        let noted = crate::atmosphere::noted_tint();
        // The 3D sky's bodies: none under the original sky.
        let bodies = crate::sky_bodies::drawn();
        // With no live sun (Evolved), the sky tag's own sun at the level's
        // time: the bodies draw as the retail sky paints them.
        let tint = bodies_tint(noted, !bodies.is_empty(), live_sun(light), crate::sky_bodies::noon_now());
        // Drawn after the sky, before its fog, when the bodies were
        // (`ViewWork::early_sky`).
        let sky_tint = tint.filter(|_| !w.early_sky).map(|_| self.sky_tint_pipeline(device, w.format));
        // The night's star cut right before it.
        let star_cut = tint
            .filter(|t| !w.early_sky && star_cut_laid(t.dome))
            .map(|_| self.sky_night_pipeline(device, w.format, SkyPass::StarCut));
        // The moving disc only where the sun moved off the painted one.
        let sun_disc = noted.map(|_| self.sun_disc_pipeline(device, w.format));
        let body_pipe = tint.filter(|_| !bodies.is_empty() && !w.early_sky).map(|_| self.sky_bodies_pipeline(device, w.format));
        let air_pipe = body_pipe.as_ref().map(|_| self.sky_air_pipeline(device, w.format));
        // A two-eye draw's second walk reads the grid the first built.
        let built = w.draw.is_some() && self.grids[at].1.draw == w.draw && self.grids[at].1.builds > 0;
        // A flat view's grid is its own lens: the tile pass's early out.
        let tiles = w.draw.is_none();
        // Staged bytes for a kept block: (source, offset, block, length).
        type Staged = (wgpu::Buffer, u64, wgpu::Buffer, u64);
        let mut build: Option<(Staged, Option<wgpu::BindGroup>, wgpu::BindGroup, wgpu::BindGroup, [u32; 3])> = None;
        let mut status = None;
        if !built {
            let grid = &mut self.grids[at].1;
            if grid.textures.size != size {
                grid.textures = Textures::new(device, size);
                grid.camera = None;
                grid.groups = Groups::default();
            }
            let now = Instant::now();
            let dt = grid.last.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
            let prev = grid.camera.filter(|_| !w.cut && dials.history > 0.0 && grid.builds > 0);
            let sun = crate::sun_world::registered(device);
            let local = crate::local_shadows::published(device);
            let lights: Vec<VolLight> = w
                .lights
                .iter()
                .filter_map(|(handle, light)| {
                    let record = local.as_ref().and_then(|p| p.slot(*handle));
                    if record.is_none() {
                        logging::warn_once!(
                            target: "native_render",
                            key: "volumes unshadowed lamp",
                            "volumes: a chosen light has no local shadow, so it lights no air: unshadowed it would light the air through walls (light {handle:#x}, the first so left out)"
                        );
                    }
                    volumes::light_of(light, record)
                })
                .take(volumes::MAX_LIGHTS)
                .collect();
            let cloud = volumes::cloud_shadow(device);
            let live = volumes::live_sun(device);
            // A cloud layer lowered to the ground is fog in this air
            // (`cloud_fog`), on the live solve's floor or the level's.
            let ground_fog = crate::cloud_fog::drawn_layer()
                .zip(live.as_ref().and_then(|l| l.floor).or_else(crate::cloud_shadow::ground))
                .and_then(|(layer, ground)| crate::cloud_fog::ground_fog(&layer, ground));
            let inputs = Inputs {
                dials,
                to_sun,
                cascades: sun.is_some() && crate::sun_world::cascades_live(),
                live,
                ground_fog,
                strength: crate::sun_live::scale() * light.map_or(1.0, |l| l.weight) * crate::cloud_shadow::sun_share(),
                cloud: cloud.clone(),
                local: local.is_some(),
                lights,
                planar: w.planar,
                sky_tint: noted.map(|t| t.mean()),
            };
            let block: GridBlock = volumes::grid_block(&w.grid, size, Built { frame: grid.builds, prev: prev.as_ref(), dt, tiles }, &inputs);
            let bytes = bytemuck::bytes_of(&block);
            let (src, src_at) = stage(bytes);
            let copy = (src, src_at, grid.block.clone(), bytes.len() as u64);
            let (read, write) = (grid.current, 1 - grid.current);
            let live = inputs.live.as_ref();
            let far = live.and_then(|l| l.far.as_ref()).map(|f| f.view.clone());
            let roof = live.and_then(|l| l.roof.as_ref()).map(|r| r.view.clone());
            let f = &self.fallbacks;
            let (froxels, tile_pass, linear, compare, noise) = (&self.froxels, &self.tiles, &self.linear, &self.compare, &self.noise);
            let textures = &grid.textures;
            let (buffer, apply_buffer, tile_buffer) = (&grid.block, &grid.apply, &grid.tiles);
            let key: FroxelKey = (
                read,
                sun.as_ref().map(|s| (s.block.clone(), s.map.clone())),
                far.clone(),
                cloud.as_ref().map(|c| c.view.clone()),
                roof.clone(),
            );
            let froxel_group = kept(&mut grid.groups.froxels, key, || {
                gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("volumes froxels"),
                    layout: &froxels.get_bind_group_layout(0),
                    entries: &[
                        entry(0, buffer.as_entire_binding()),
                        entry(1, wgpu::BindingResource::TextureView(&textures.visibility[read])),
                        entry(2, wgpu::BindingResource::TextureView(&textures.visibility[write])),
                        entry(3, wgpu::BindingResource::Sampler(linear)),
                        entry(4, sun.as_ref().map_or(f.sun_block.as_entire_binding(), |s| s.block.as_entire_binding())),
                        entry(5, wgpu::BindingResource::TextureView(sun.as_ref().map_or(&f.depth_array, |s| &s.map))),
                        entry(6, wgpu::BindingResource::Sampler(compare)),
                        entry(7, wgpu::BindingResource::TextureView(far.as_ref().unwrap_or(&f.depth))),
                        entry(8, wgpu::BindingResource::TextureView(cloud.as_ref().map_or(&f.cloud, |c| &c.view))),
                        entry(10, wgpu::BindingResource::TextureView(&textures.integrated)),
                        entry(15, wgpu::BindingResource::TextureView(roof.as_ref().unwrap_or(&f.depth))),
                        entry(16, noise.as_entire_binding()),
                        entry(17, tile_buffer.as_entire_binding()),
                    ],
                })
            });
            let local_group = kept(&mut grid.groups.local, local.as_ref().map(|p| p.generation), || {
                gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("volumes local shadows"),
                    layout: &froxels.get_bind_group_layout(LOCAL_GROUP),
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
            let tile_group = tiles.then(|| {
                kept(&mut grid.groups.tiles, depth_texture.clone(), || {
                    let depth_only = depth_view(depth_texture);
                    let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                        label: Some("volumes tiles"),
                        layout: &tile_pass.get_bind_group_layout(0),
                        entries: &[
                            entry(0, buffer.as_entire_binding()),
                            entry(11, apply_buffer.as_entire_binding()),
                            entry(12, wgpu::BindingResource::TextureView(&depth_only)),
                            entry(18, tile_buffer.as_entire_binding()),
                        ],
                    });
                    (depth_only, group)
                })
                .1
            });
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
            grid.last = Some(now);
            grid.draw = w.draw;
            build = Some((copy, tile_group, froxel_group, local_group, size));
        }
        let linear = &self.linear;
        let noise = &self.noise;
        let grid = &mut self.grids[at].1;
        let frame = grid.builds;
        let mut apply_block: ApplyBlock = volumes::apply_block(&w.lens, w.far, w.rect, aerial.as_ref(), frame, tint.as_ref());
        if let Some(t) = &tint {
            // The sun the paint was painted under; the live one (the paint
            // as painted) before the frame has noted the tag's.
            let noon = crate::sky_bodies::noon_now().unwrap_or(t.to_sun);
            let residual = crate::sky_bodies::residual_of(crate::sun_live::day_hours(), t.to_sun, noon);
            apply_block.bodies = crate::sky_bodies::rows(&bodies, residual, t.light, noon, &self.paint.wear, crate::sky_bodies::bodies_cut_sun(crate::sun_live::day_hours()), false);
            crate::sky_bodies::mark_profiles(&mut apply_block.bodies, &bodies, &self.paint.wear);
            crate::sky_bodies::inert_unworn(&mut apply_block.bodies, &crate::sky_bodies::sources(), &self.paint.wear);
            // The sky passes lay the 3D sky's own air over its pixels (the
            // early stage or this one); the grid's aerial slice then takes
            // only the dome's share of them (`fs_apply`).
            if !bodies.is_empty() {
                apply_block.aerial[0] = 1.0;
            }
        }
        let bytes = bytemuck::bytes_of(&apply_block);
        let (src, src_at) = stage(bytes);
        let apply_copy: Staged = (src, src_at, grid.apply.clone(), bytes.len() as u64);
        let (grid_buffer, apply_buffer, integrated) = (&grid.block, &grid.apply, &grid.textures.integrated);
        let aerial_view = aerial.as_ref().map(|a| a.view.clone());
        let fallback_aerial = &self.fallbacks.aerial;
        let apply_group = kept(&mut grid.groups.apply, (w.format, depth_texture.clone(), aerial_view.clone()), || {
            let depth_only = depth_view(depth_texture);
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
                    entry(16, noise.as_entire_binding()),
                ],
            });
            (depth_only, group)
        })
        .1;
        let sky_layout = &self.sky_layout;
        let paint = &self.paint;
        let sky_group = tint.as_ref().map(|_| {
            kept(&mut grid.groups.sky, (w.format, depth_texture.clone(), paint.key), || {
                let depth_only = depth_view(depth_texture);
                let [p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32] = paint.entries();
                let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                    label: Some("volumes sky tint"),
                    layout: sky_layout,
                    entries: &[entry(11, apply_buffer.as_entire_binding()), entry(12, wgpu::BindingResource::TextureView(&depth_only)), p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32],
                });
                (depth_only, group)
            })
            .1
        });
        volumes::note_drawn(w.view, status);
        let (tile_pass, froxels, colour) = (self.tiles.clone(), self.froxels.clone(), w.colour.clone());
        let builds = build.is_some();
        let commands: Commands = Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            // The blocks first, in record order: this view's (or eye's)
            // bytes land before its passes and after any earlier view's.
            if let Some(((src, from, dst, len), ..)) = &build {
                encoder.copy_buffer_to_buffer(src, *from, dst, 0, *len);
            }
            let (src, from, dst, len) = &apply_copy;
            encoder.copy_buffer_to_buffer(src, *from, dst, 0, *len);
            if let Some((_, tile_group, froxel_group, local_group, size)) = &build {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("volumes"),
                    timestamp_writes: gfx::timing::pass_stamps("volumes grid").compute(),
                });
                let groups = (size[0].div_ceil(TILE), size[1].div_ceil(TILE));
                if let Some(tile_group) = tile_group {
                    pass.set_pipeline(&tile_pass);
                    pass.set_bind_group(0, tile_group, &[]);
                    pass.dispatch_workgroups(groups.0, groups.1, 1);
                }
                pass.set_pipeline(&froxels);
                pass.set_bind_group(0, froxel_group, &[]);
                pass.set_bind_group(LOCAL_GROUP, local_group, &[]);
                pass.dispatch_workgroups(groups.0, groups.1, 1);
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
            // The painted sky's tint first, so the beams lie over it.
            if let Some(group) = &sky_group {
                pass.set_bind_group(0, group, &[]);
                if let Some(pipe) = &sky_tint {
                    if let Some(cut) = &star_cut {
                        pass.set_pipeline(cut);
                        pass.draw(0..3, 0..1);
                    }
                    pass.set_pipeline(pipe);
                    pass.draw(0..3, 0..1);
                }
                // The 3D sky's bodies over it, then the sun's disc, which
                // they hide.
                if let Some(bodies) = &body_pipe {
                    pass.set_pipeline(bodies);
                    pass.draw(0..3, 0..1);
                }
                if let Some((air, floor)) = &air_pipe {
                    for pipe in [air, floor] {
                        pass.set_pipeline(pipe);
                        pass.draw(0..3, 0..1);
                    }
                }
                if let Some(disc) = &sun_disc {
                    pass.set_pipeline(disc);
                    pass.draw(0..3, 0..1);
                }
            }
            pass.set_pipeline(&apply);
            pass.set_bind_group(0, &apply_group, &[]);
            pass.draw(0..3, 0..1);
        });
        Some((commands, builds))
    }
}

/// The tint the sky passes draw with: the noted one (the live sun moved
/// off the sun the map was lit for), else, while the 3D sky has bodies to
/// draw, the tint at the live sun itself (1 over the painted sky, the
/// sun's full light on the bodies), so the ring, planet and moon draw at
/// the authored sun too and not only once it moves
/// (docs/engine/native-render/notes/2026-12-07-3d-sky.md). `None` with
/// neither, or with no live sun noted (a Lighting value that draws no live
/// sky).
fn bodies_tint(
    noted: Option<crate::atmosphere::SkyTint>, bodies: bool, to_sun: Option<[f32; 3]>, authored: Option<[f32; 3]>,
) -> Option<crate::atmosphere::SkyTint> {
    noted.or_else(|| to_sun.filter(|_| bodies).map(|s| crate::atmosphere::tint(s, authored.unwrap_or(s))))
}

/// Whether the sky-only stage lights with the live sun: the 3D sky always
/// does, under any Lighting and with the grid off (`vol.on` 0 under Evolved
/// or Dynamic): its sun is the clock's, so the dome, the bodies' light and the
/// night are the hour's whatever the level's baked light. Without the 3D sky
/// (a stage that draws no bodies) the sky tag's sun at the level's time.
pub(crate) fn sky_stage_live(live: bool, sky_3d: bool) -> bool {
    live || sky_3d
}

/// Which full-screen draws a sky-only stage's pass issues
/// ([`Volumes::encode_sky`]).
struct SkyDraws {
    tinting: SkyTinting,
    /// The star cut ([`SkyPass::StarCut`]) is laid with the tint.
    cut: bool,
    /// The night's hole at the stage's bodies.
    hole: bool,
    /// The bodies drawn in place (not through the night's after-the-tint lay).
    bodies: bool,
    /// The night's bodies, laid after the tint.
    night: bool,
    /// The sun's disc.
    disc: bool,
}

/// How many draws the pass issues for `d`: what the stage reports to the
/// frame's counters, in the order the pass runs them.
fn sky_draw_count(d: &SkyDraws) -> usize {
    let before = if d.tinting == SkyTinting::Before { usize::from(d.cut) + 1 } else { 0 };
    let after = if d.tinting == SkyTinting::After { usize::from(d.cut) + 1 } else { 0 };
    let air = if d.tinting != SkyTinting::Later { 2 + usize::from(d.disc) } else { 0 };
    before + usize::from(d.hole) + usize::from(d.bodies) + after + usize::from(d.night) + air
}

#[cfg(test)]
mod sky_draw_tests {
    use super::*;

    /// The counters follow the draws the pass makes: a run that only holds a
    /// place (tint later, no bodies) is no draw, and the air, floor and disc
    /// are counted where they run.
    #[test]
    fn the_draw_count_is_what_the_pass_issues() {
        let draws = |tinting, cut, hole, bodies, night, disc| sky_draw_count(&SkyDraws { tinting, cut, hole, bodies, night, disc });
        // The unsplit sky: tint, bodies, air, floor.
        assert_eq!(draws(SkyTinting::Before, false, false, true, false, false), 4);
        // With the star cut and the disc.
        assert_eq!(draws(SkyTinting::Before, true, false, true, false, true), 6);
        // A run between others: its bodies only.
        assert_eq!(draws(SkyTinting::Later, false, false, true, false, false), 1);
        // A run that holds a place and draws nothing.
        assert_eq!(draws(SkyTinting::Later, false, false, false, false, false), 0);
        // The last night stage: tint after, the night's bodies, air, floor.
        assert_eq!(draws(SkyTinting::After, true, false, false, true, false), 6);
    }
}

/// The sun the sky passes light with: the frame's noted light, else under
/// the 3D sky the live light the clock gives for the tag's sun
/// (`sun_live::light`, as `GpuWorld::sky_frame` notes it), never the tag's
/// own (the noon sun), so a frame that noted none (a walk after an original
/// sky, whose end clears the note) still draws the hour; else the tag's.
fn live_sun(noted: Option<crate::day_cycle::Light>) -> Option<[f32; 3]> {
    // Noted again for what reads it after (the fog, the clouds, the next
    // passes): the walk end cleared it and no sun frame made it this walk.
    if noted.is_none()
        && crate::day_cycle::sky_3d()
        && let Some(tag) = crate::sun_live::noted_tag()
    {
        crate::sun_live::note_light(Some(crate::sun_live::light(tag)));
    }
    live_sun_of(noted.map(|l| l.to_sun), crate::day_cycle::sky_3d(), crate::sun_live::noted_tag(), |tag| crate::sun_live::light(tag).to_sun)
}

fn live_sun_of(noted: Option<[f32; 3]>, sky_3d: bool, tag: Option<[f32; 3]>, live: impl Fn([f32; 3]) -> [f32; 3]) -> Option<[f32; 3]> {
    noted.or_else(|| if sky_3d { tag.map(live) } else { tag })
}

/// Whether the night's star cut is laid before the tint: the 3D sky's dome
/// (share `dome`) is giving way, the sky has a stars part and the cut is on
/// (`sky.star_cut`).
fn star_cut_laid(dome: f32) -> bool {
    crate::day_cycle::sky_3d() && dome < 1.0 && crate::sky_bodies::stars() && crate::sky_compose::star_cut_now() > 0.0
}

/// The two sky passes over the scene's sky pixels.
#[derive(Clone, Copy)]
enum SkyPass {
    /// `fs_sky_tint`: scene times the source's colour, alpha kept.
    Tint,
    /// `fs_sun_disc`: the source's colour added.
    Disc,
    /// `fs_sky_bodies`: premultiplied over the scene.
    Bodies,
    /// `fs_sky_air`: the air's in-scatter added.
    Air,
    /// `fs_sky_floor`: the night sky's floor, the larger of it and the
    /// scene (a max), alpha kept.
    Floor,
    /// `fs_sky_hole` at the view's first body stage at night: the colour
    /// cut away by the bodies' cover, the alpha set to the cover.
    HoleFirst,
    /// `fs_sky_hole` at a later body stage: the cover over the alpha the
    /// stages before left.
    HoleNext,
    /// `fs_sky_bodies_night`: the bodies' colour added, weighted by the
    /// alpha the holes and the clouds after them left.
    BodiesNight,
    /// `fs_sky_star_cut`: the source's colour taken off the scene's (a
    /// reverse subtract, the unorm target stops at 0), alpha kept. Drawn
    /// right before the tint at night.
    StarCut,
}

/// The sky passes' layout: the apply block (11), the scene's depth (12) and
/// the 3D sky's bodies' paint ([`Paint`]: 19 the parts' triangles, 20 the
/// pictures' sampler, 22 to 24 the bodies' pictures).
fn sky_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let picture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let storage = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("volumes sky"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 11,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 12,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            storage(19),
            wgpu::BindGroupLayoutEntry {
                binding: 20,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            picture(22),
            picture(23),
            picture(24),
            picture(25),
            picture(26),
            storage(27),
            picture(28),
            picture(29),
            picture(30),
            picture(31),
            picture(32),
        ],
    })
}

fn sky_pipeline(
    device: &wgpu::Device, module: &wgpu::ShaderModule, layout: &wgpu::BindGroupLayout, format: wgpu::TextureFormat, pass: SkyPass,
) -> wgpu::RenderPipeline {
    use wgpu::BlendFactor as F;
    let (entry, src, dst, label) = match pass {
        SkyPass::Tint => ("fs_sky_tint", F::Zero, F::Src, "volumes sky tint"),
        SkyPass::Disc => ("fs_sun_disc", F::One, F::One, "volumes sun disc"),
        SkyPass::Bodies => ("fs_sky_bodies", F::One, F::OneMinusSrcAlpha, "volumes sky bodies"),
        SkyPass::Air => ("fs_sky_air", F::One, F::One, "volumes sky air"),
        SkyPass::Floor => ("fs_sky_floor", F::One, F::One, "volumes sky floor"),
        SkyPass::HoleFirst | SkyPass::HoleNext => ("fs_sky_hole", F::SrcAlpha, F::OneMinusSrcAlpha, "volumes sky hole"),
        SkyPass::BodiesNight => ("fs_sky_bodies_night", F::DstAlpha, F::One, "volumes sky bodies night"),
        SkyPass::StarCut => ("fs_sky_star_cut", F::One, F::One, "volumes sky star cut"),
    };
    // The alpha channel is the night's visibility of the bodies: every pass
    // keeps it but the holes (`sky_compose::hole`).
    let (alpha_src, alpha_dst) = match pass {
        SkyPass::HoleFirst => (F::One, F::Zero),
        SkyPass::HoleNext => (F::One, F::OneMinusSrcAlpha),
        _ => (F::Zero, F::One),
    };
    // A max takes factors of one; the floor's alpha is 0, so the max keeps
    // the scene's.
    let (colour, alpha) = if matches!(pass, SkyPass::Floor) {
        let max = wgpu::BlendComponent { src_factor: F::One, dst_factor: F::One, operation: wgpu::BlendOperation::Max };
        (max, max)
    } else {
        let op = if matches!(pass, SkyPass::StarCut) { wgpu::BlendOperation::ReverseSubtract } else { wgpu::BlendOperation::Add };
        (
            wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation: op },
            wgpu::BlendComponent { src_factor: alpha_src, dst_factor: alpha_dst, operation: wgpu::BlendOperation::Add },
        )
    };
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState { color: colour, alpha }), write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// A depth-only view of the scene's depth, made once a kept group.
fn depth_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { label: Some("volumes depth"), aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() })
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grid's memory: 16 bytes a froxel, two visibility volumes and an
    /// integrated one, no lit history (the research note's rank 1).
    #[test]
    fn a_froxel_is_sixteen_bytes() {
        assert_eq!(volumes::VISIBILITY_FORMAT.block_copy_size(None), Some(4));
        assert_eq!(volumes::FORMAT.block_copy_size(None), Some(8));
        assert_eq!(FROXEL_BYTES, 2 * 4 + 8);
        let flat = FROXEL_BYTES * 160 * 90 * 64;
        assert_eq!(flat, 14_745_600, "a 16:9 view's grid, 14.7 MB");
    }

    /// Each pass's entry points are in the module, and the passes' blocks
    /// and bindings validate (naga).
    #[test]
    fn the_passes_are_in_the_module() {
        let (module, _) = shaders::validate(&source()).expect("volumes WGSL");
        let entries: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        for name in ["cs_tiles", "cs_froxels", "vs", "fs_apply", "fs_sky_tint", "fs_sun_disc", "fs_sky_bodies", "fs_sky_air", "fs_sky_hole", "fs_sky_bodies_night", "fs_sky_star_cut"] {
            assert!(entries.contains(&name), "{name} in {entries:?}");
        }
        assert!(!entries.contains(&"cs_inject") && !entries.contains(&"cs_integrate"), "no separate inject: the lit result is never kept");
    }
    // -------------------------------------------------------- the sun's set

    const EDGE: u32 = 1024;

    /// One frame of the sky passes over a cleared grey scene whose depth is
    /// all sky: the camera looks along +x, level, 90 degrees across, and
    /// the sun stands `elevation` degrees up on that bearing. The pixels
    /// (rgb8) with the sun's disc drawn or not. `None` without an adapter.
    fn sky_frame(elevation: f32, disc: bool) -> Option<Vec<[u8; 3]>> {
        sky_frame_with(elevation, disc, &[])
    }

    /// [`sky_frame`] under the 3D sky's `bodies`.
    fn sky_frame_with(elevation: f32, disc: bool, bodies: &[crate::sky_bodies::Placed]) -> Option<Vec<[u8; 3]>> {
        sky_frame_painted(elevation, disc, bodies, None)
    }

    /// [`sky_frame_with`], the bodies wearing `worn`'s parts.
    fn sky_frame_painted(
        elevation: f32,
        disc: bool,
        bodies: &[crate::sky_bodies::Placed],
        worn: Option<&crate::sky_paint::Worn>,
    ) -> Option<Vec<[u8; 3]>> {
        sky_frame_under(elevation, disc, bodies, worn, None)
    }

    /// [`sky_frame_painted`] with the parts painted under the sun `noon`
    /// (the live sun's, `None`: as painted).
    fn sky_frame_under(
        elevation: f32,
        disc: bool,
        bodies: &[crate::sky_bodies::Placed],
        worn: Option<&crate::sky_paint::Worn>,
        noon: Option<[f32; 3]>,
    ) -> Option<Vec<[u8; 3]>> {
        let ctx = gfx::GfxContext::headless().ok()?;
        let device = &ctx.device;
        let mut painted = Paint::new(device);
        if let Some(worn) = worn {
            painted.upload(device, &ctx.queue, worn);
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volumes test"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let layout = sky_layout(device);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let (tables_look, tables) = crate::atmosphere::tables();
        let e = elevation.to_radians();
        let sun = [e.cos(), 0.0, e.sin()];
        let authored = [50f32.to_radians().cos(), 0.0, 50f32.to_radians().sin()];
        let tint = crate::atmosphere::sky_tint(&tables, sun, authored, tables_look.repaint, [0.0; 3]);
        let camera = GridCamera {
            eye: [0.0; 3],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            forward: [1.0, 0.0, 0.0],
            proj: [1.0, 1.0, 0.0, 0.0],
            near: 0.1,
            far: 1000.0,
        };
        let mut block = volumes::apply_block(&camera, 1000.0, [0.0, 0.0, EDGE as f32, EDGE as f32], None, 0, Some(&tint));
        block.bodies = crate::sky_bodies::rows(bodies, 1.0, tint.light, noon.unwrap_or(sun), &painted.wear, true, false);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("volumes test block"),
            contents: bytemuck::bytes_of(&block),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let size = wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 };
        let make = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("volumes test"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let colour = make(format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let depth = make(wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let (colour_view, depth_target) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
        let depth_only = depth_view(&depth);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("volumes test"),
            layout: &layout,
            entries: &{
                let [p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32] = painted.entries();
                [entry(11, uniform.as_entire_binding()), entry(12, wgpu::BindingResource::TextureView(&depth_only)), p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32]
            },
        });
        let tint_pipe = sky_pipeline(device, &module, &layout, format, SkyPass::Tint);
        let disc_pipe = sky_pipeline(device, &module, &layout, format, SkyPass::Disc);
        let body_pipe = sky_pipeline(device, &module, &layout, format, SkyPass::Bodies);
        let mut encoder = device.create_command_encoder(&Default::default());
        // Depth cleared to the far plane: every pixel is sky.
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("volumes test depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_target,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("volumes test sky"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &group, &[]);
            pass.set_pipeline(&tint_pipe);
            pass.draw(0..3, 0..1);
            if !bodies.is_empty() {
                pass.set_pipeline(&body_pipe);
                pass.draw(0..3, 0..1);
            }
            if disc {
                pass.set_pipeline(&disc_pipe);
                pass.draw(0..3, 0..1);
            }
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("volumes test read"),
            size: (EDGE * EDGE * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            colour.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(EDGE * 4), rows_per_image: Some(EDGE) },
            },
            size,
        );
        ctx.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        Some(bytes.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect())
    }

    /// The pixel `(x, y)` of a frame.
    fn at_pixel(frame: &[[u8; 3]], x: u32, y: u32) -> [f32; 3] {
        frame[(y * EDGE + x) as usize].map(|c| c as f32 / 255.0)
    }

    /// The row of the pixel `elevation` degrees up on the camera's bearing.
    fn row_of(elevation: f32) -> u32 {
        ((0.5 - 0.5 * elevation.to_radians().tan()) * EDGE as f32) as u32
    }

    fn luma(c: [f32; 3]) -> f32 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    /// The sky at sunset is redder than at noon, and the sun's disc goes
    /// dimmer and redder as it nears the horizon, is half hidden with its
    /// centre on it and gone once under; the shader draws what
    /// `atmosphere::sun_disc` says.
    #[test]
    fn the_sky_reddens_and_the_sun_sinks_into_the_horizon() {
        let Some(noon) = sky_frame(40.0, false) else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let dusk = sky_frame(2.0, false).unwrap();
        // A sky pixel on the sun's side 6 degrees up, away from either disc.
        let (x, y) = (EDGE / 2 + 60, row_of(7.0));
        let (n, d) = (at_pixel(&noon, x, y), at_pixel(&dusk, x, y));
        assert!(d[0] / d[2] > 1.3 * n[0] / n[2], "the sunset's low sky is redder: noon {n:?} dusk {d:?}");

        // The disc: the difference the pass makes at the sun's pixel.
        let centre = |e: f32| -> [f32; 3] {
            let (with, without) = (sky_frame(e, true).unwrap(), sky_frame(e, false).unwrap());
            let y = row_of(e);
            let (w, o) = (at_pixel(&with, EDGE / 2, y), at_pixel(&without, EDGE / 2, y));
            [w[0] - o[0], w[1] - o[1], w[2] - o[2]]
        };
        let (high, low, near, rim) = (centre(40.0), centre(10.0), centre(2.0), centre(0.5));
        assert!(luma(high) > 0.3, "the noon disc is bright: {high:?}");
        assert!(luma(high) + 0.01 >= luma(low) && luma(low) > luma(near) && luma(near) > luma(rim), "dimmer as it sinks: {high:?} {low:?} {near:?} {rim:?}");
        assert!(luma(rim) > 0.0, "still drawn above the line: {rim:?}");
        assert!(near[2] < near[0] && rim[2] < rim[0], "orange to red: {near:?} {rim:?}");
        assert!(rim[0] / rim[2].max(1e-3) > near[0] / near[2].max(1e-3), "redder at the line");

        // The same frame as the CPU mirror (the disc's colour, clamped).
        let (_, tables) = crate::atmosphere::tables();
        let e = 2f32.to_radians();
        let tint = crate::atmosphere::sky_tint(&tables, [e.cos(), 0.0, e.sin()], [50f32.to_radians().cos(), 0.0, 50f32.to_radians().sin()], 0.5, [0.0; 3]);
        let ray = {
            let y = (row_of(2.0) as f32 + 0.5) / EDGE as f32;
            let (rx, rz) = (0.0, 1.0 - 2.0 * y);
            let v = [1.0, rx, rz];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            v.map(|c| c / l)
        };
        let cpu = crate::atmosphere::sun_disc(&tint, ray);
        // The pass adds to a 0.5 grey, so the frame holds at most 0.5 more.
        for c in 0..3 {
            assert!((near[c] - cpu[c].min(0.5)).abs() < 0.12, "channel {c}: gpu {near:?} cpu {cpu:?}");
        }

        // Sinking: the disc centred on the horizon shows only its upper
        // half; one fully under shows nothing.
        let (with, without) = (sky_frame(0.0, true).unwrap(), sky_frame(0.0, false).unwrap());
        let radius = (crate::atmosphere::disc_radius() * EDGE as f32 / 2.0) as u32;
        let row = EDGE / 2;
        let lit = |dy: i32| {
            let y = (row as i32 + dy) as u32;
            luma(at_pixel(&with, EDGE / 2, y)) - luma(at_pixel(&without, EDGE / 2, y))
        };
        assert!(lit(-(radius as i32) / 2) > 0.05, "the upper half is lit: {}", lit(-(radius as i32) / 2));
        assert!(lit(radius as i32 / 2) < 0.01, "the lower half is under the horizon: {}", lit(radius as i32 / 2));
        let (with, without) = (sky_frame(-1.0, true).unwrap(), sky_frame(-1.0, false).unwrap());
        assert!(with == without, "a sun a degree below the horizon draws nothing");
    }

    /// A painted grey planet: a card at (`yaw`, `pitch`) holding a solid
    /// disc `degrees` in angular radius, the body read from it and the
    /// worn part of its slot 0.
    fn grey_planet(yaw: f32, pitch: f32, degrees: f32) -> (crate::sky_bodies::Placed, crate::sky_paint::Worn) {
        let (yr, pr) = (yaw.to_radians(), pitch.to_radians());
        let c = [pr.cos() * yr.cos(), pr.cos() * yr.sin(), pr.sin()];
        let [u, v] = crate::sky_bodies::sphere_frame(c);
        // The disc fills 0.8 of the card's half-extent.
        let half = degrees.to_radians().tan() / 0.8;
        let at = |s: f32, t: f32| -> [f32; 3] { std::array::from_fn(|k| 5.0 * (c[k] + u[k] * s * half + v[k] * t * half)) };
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        let corners = [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
        let edge = 64u32;
        let mut rgba = vec![0u8; (edge * edge * 4) as usize];
        for y in 0..edge {
            for x in 0..edge {
                let (s, t) = ((x as f32 + 0.5) / edge as f32 - 0.5, (y as f32 + 0.5) / edge as f32 - 0.5);
                if s * s + t * t <= 0.4 * 0.4 {
                    rgba[((y * edge + x) * 4) as usize..][..4].copy_from_slice(&[200, 200, 200, 255]);
                }
            }
        }
        let picture = crate::sky_paint::Picture { corners: &corners, rgba: &rgba, width: edge, height: edge };
        let part = crate::sky_paint::part(r"skies\test\shaders\test_planet", &picture, crate::sky_paint::Look::default()).expect("a planet's part");
        let body = part.frame;
        let mut worn = crate::sky_paint::Worn { key: 7, ..Default::default() };
        worn.parts[0] = Some(std::sync::Arc::new(part));
        (body, worn)
    }

    /// Under the 3D sky a painted planet in front of the sun hides its
    /// disc, and one painted lit from the eye's side is dark on its night
    /// side under a sun behind it and lit on the sun's side under a high
    /// one; with no bodies the frame is the original sky's, bit for bit.
    #[test]
    fn a_planet_hides_the_sun_and_is_lit_on_its_side() {
        let Some(plain) = sky_frame(10.0, true) else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        assert!(sky_frame_with(10.0, true, &[]).unwrap() == plain, "no bodies: the original sky");
        let y = row_of(10.0);
        // Painted lit from behind the eye (10 degrees up).
        let eye_side = Some([-(10f32.to_radians().cos()), 0.0, 10f32.to_radians().sin()]);
        // In front of the sun: the disc's pixel takes nothing from the disc.
        let (body, worn) = grey_planet(0.0, 10.0, 4.0);
        let (with, without) = (
            sky_frame_under(10.0, true, &[body], Some(&worn), eye_side).unwrap(),
            sky_frame_under(10.0, false, &[body], Some(&worn), eye_side).unwrap(),
        );
        assert_eq!(at_pixel(&with, EDGE / 2, y), at_pixel(&without, EDGE / 2, y), "the sun is behind the planet");
        assert!(luma(at_pixel(&plain, EDGE / 2, y)) > luma(at_pixel(&with, EDGE / 2, y)) + 0.1, "and its night side is dark");
        // The sun high (80 degrees, off the picture) over a planet ahead:
        // its upper limb, towards the sun, is lit, its lower one dark.
        let (body, worn) = grey_planet(0.0, 10.0, 6.0);
        let f = sky_frame_under(80.0, false, &[body], Some(&worn), eye_side).unwrap();
        let (toward, away) = (at_pixel(&f, EDGE / 2, row_of(14.0)), at_pixel(&f, EDGE / 2, row_of(6.0)));
        assert!(luma(toward) > luma(away) + 0.05, "lit towards the sun: {toward:?} away {away:?}");
    }

    /// A painted planet draws its part's own picture where the original
    /// sky drew it (a card ahead holding four quadrants: the picture's top
    /// left, rows down from `v = 0`, is the view's lower right, as the card
    /// lies) and exactly as painted with the sun it was painted under; the
    /// sky round it is the plain frame's.
    #[test]
    fn a_painted_planet_draws_its_paint() {
        let edge = 64u32;
        let mut quadrants = vec![0u8; (edge * edge * 4) as usize];
        for y in 0..edge {
            for x in 0..edge {
                let c = match (x < edge / 2, y < edge / 2) {
                    (true, true) => [200, 30, 30],
                    (false, true) => [30, 200, 30],
                    (true, false) => [30, 30, 200],
                    (false, false) => [220, 220, 220],
                };
                quadrants[((y * edge + x) * 4) as usize..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        // The card ahead, 10 degrees up, 3 degrees either side, its right
        // along the gnomonic frame's (the view's left).
        let e = 10f32.to_radians();
        let c = [e.cos(), 0.0, e.sin()];
        let [u, v] = crate::sky_bodies::sphere_frame(c);
        let half = 3f32.to_radians().tan();
        let at = |s: f32, t: f32| -> [f32; 3] { std::array::from_fn(|k| 5.0 * (c[k] + u[k] * s * half + v[k] * t * half)) };
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        let corners = [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
        let picture = crate::sky_paint::Picture { corners: &corners, rgba: &quadrants, width: edge, height: edge };
        let part = crate::sky_paint::part(r"skies\test\shaders\test_planet", &picture, crate::sky_paint::Look::default()).expect("a planet's part");
        let planet = [part.frame];
        let mut worn = crate::sky_paint::Worn { key: 7, ..Default::default() };
        worn.parts[0] = Some(std::sync::Arc::new(part));
        let Some(f) = sky_frame_painted(10.0, false, &planet, Some(&worn)) else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let near = |got: [f32; 3], want: [u8; 3]| (0..3).all(|c| (got[c] * 255.0 - f32::from(want[c])).abs() <= 2.0);
        let (right, left) = (EDGE / 2 + 15, EDGE / 2 - 15);
        let (up, down) = (row_of(11.5), row_of(8.5));
        assert!(near(at_pixel(&f, right, up), [30, 30, 200]), "up right: {:?}", at_pixel(&f, right, up));
        assert!(near(at_pixel(&f, left, up), [220, 220, 220]), "up left: {:?}", at_pixel(&f, left, up));
        assert!(near(at_pixel(&f, right, down), [200, 30, 30]), "down right: {:?}", at_pixel(&f, right, down));
        assert!(near(at_pixel(&f, left, down), [30, 200, 30]), "down left: {:?}", at_pixel(&f, left, down));
        let plain = sky_frame(10.0, false).unwrap();
        assert_eq!(at_pixel(&f, EDGE / 2, row_of(30.0)), at_pixel(&plain, EDGE / 2, row_of(30.0)), "the sky off the planet");
    }

    /// Under the 3D sky a frame with no noted light takes the live hour's
    /// sun, never the tag's noon one; the original sky keeps the tag's.
    #[test]
    fn the_3d_sky_never_falls_back_to_noon() {
        let noon = [0.0, 0.6f32.cos(), 0.6f32.sin()];
        let night = [0.0, 0.124_034_73, -0.992_277_9];
        let live = |_: [f32; 3]| night;
        assert_eq!(live_sun_of(None, true, Some(noon), live), Some(night));
        assert_eq!(live_sun_of(Some(noon), true, Some(noon), live), Some(noon), "a noted light stands");
        assert_eq!(live_sun_of(None, false, Some(noon), live), Some(noon), "the original sky: the tag's");
        assert_eq!(live_sun_of(None, true, None, live), None);
        let tint = bodies_tint(None, true, live_sun_of(None, true, Some(noon), live), Some(noon)).unwrap();
        assert_eq!((tint.to_sun, tint.authored), (night, noon));
        assert_eq!(tint.dome, 0.0, "night: not the full day dome");
    }

    /// One live sun for the 3D sky, whatever the Lighting or `vol.on`: the
    /// sky-only stage a grid-less plan makes (Retail, or Evolved and Dynamic
    /// with the volumes off) is live under the 3D sky, so at 00:15 it has the
    /// night's dome and the moving sun, not the tag's noon sun at its full
    /// day dome; only a stage with no 3D sky keeps the level's own hour.
    #[test]
    fn the_3d_sky_is_live_under_every_lighting_and_with_the_volumes_off() {
        for planned_live in [false, true] {
            assert!(sky_stage_live(planned_live, true), "under the 3D sky: live ({planned_live})");
        }
        assert!(!sky_stage_live(false, false), "no 3D sky, no grid: the level's own hour");
        assert!(sky_stage_live(true, false));
        // The two suns: what the old grid-less stage lit with and what the
        // 3D sky is lit with at night.
        let noon = [0.0, 0.6f32.cos(), 0.6f32.sin()];
        let night = [0.0, 0.124_034_73, -0.992_277_9];
        let old = crate::atmosphere::tint(noon, noon);
        let live = bodies_tint(None, true, live_sun_of(None, sky_stage_live(false, true), Some(noon), |_| night), Some(noon)).unwrap();
        assert_eq!(old.dome, 1.0, "the old stage drew the full day dome at night");
        assert_eq!(live.dome, 0.0);
        assert_eq!(live.to_sun, night);
        assert_eq!(live.authored, noon, "the tag stays the authored reference");
    }

    /// The 3D sky draws at the sun the map was lit for, where no tint is
    /// noted (the live sun has not moved): its bodies take the tint at the
    /// live sun itself, the sun's full light and no change to the painted
    /// sky. The original sky and a frame with no live sun keep none.
    #[test]
    fn the_3d_sky_draws_at_the_authored_sun_too() {
        let up = [0.0, 0.6f32.cos(), 0.6f32.sin()];
        let at_rest = bodies_tint(None, true, Some(up), Some(up)).expect("bodies at the authored sun draw");
        assert_eq!((at_rest.to_sun, at_rest.authored), (up, up));
        for c in 0..3 {
            assert!((at_rest.light[c] - 1.0).abs() < 1e-4, "the sun's full light: {:?}", at_rest.light);
            assert!((at_rest.zenith[c] - 1.0).abs() < 1e-3, "the painted sky unchanged: {:?}", at_rest.zenith);
        }
        assert!(bodies_tint(None, false, Some(up), Some(up)).is_none(), "the original sky: no pass");
        assert!(bodies_tint(None, true, None, None).is_none(), "no live sun: no pass");
        let low = [0.0, 0.05f32.cos(), 0.05f32.sin()];
        let moved = crate::atmosphere::tint(low, up);
        assert_eq!(bodies_tint(Some(moved), true, Some(low), Some(up)).map(|t| t.to_sun), Some(low), "the noted tint wins");
    }
}
