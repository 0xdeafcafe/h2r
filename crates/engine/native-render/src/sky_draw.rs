//! The 3D sky's draw on the GPU (docs/engine/native-render/notes/2026-12-07-3d-sky.md;
//! the stage that runs it is `frame_graph::sky_stage`): the painted sky's
//! tint for the live sun, the 3D sky's bodies each wearing its painted part,
//! the air laid over them, the night's holes, and the moving sun's disc,
//! each a fullscreen pass over the scene's sky pixels (`sky_draw.wgsl`),
//! kept across frames a device ([`SkyDraw::encode_sky`]).
//!
//! | Piece | Where |
//! |---|---|
//! | The bodies' paint (triangles, pictures, ring band, phase albedos, LUTs) | [`Paint`], bindings 19 to 32 |
//! | The passes: tint, bodies, air, floor, holes, night bodies, sun disc | [`SkyPass`], `sky_draw.wgsl` |
//! | The block the passes read: the view's lens, the tint, the bodies' rows | [`SkyBlock`], [`sky_block`] |
//! | Where the sky's tint goes in a sky cut into runs | [`SkyTinting`] |
//! | The tint and sun a frame draws with | [`bodies_tint`], [`live_sun`] |

use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use frame_scene::RenderCamera;
use wgpu::util::DeviceExt;

const WGSL: &str = include_str!("sky_draw.wgsl");

/// The module's source: `sky_draw.wgsl`, the sky tint's constants
/// ([`crate::atmosphere::tint_wgsl`]) and the night sky's
/// ([`crate::sky_compose::wgsl`]).
pub fn source() -> String {
    format!("{WGSL}\n{}\n{}", crate::atmosphere::tint_wgsl(), crate::sky_compose::wgsl())
}

/// The commands of one view's sky draw.
pub type Commands = Box<dyn Fn(&mut wgpu::CommandEncoder) + Send>;

/// A stored W-buffer depth from which a pixel is the sky.
pub const SKY_DEPTH: f32 = 0.9999;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| a.map(|x| x / l))
}

/// The view's lens as the sky passes read it: its eye and axes and the
/// projection's `xs, ys, dx, dy`, so a pixel's ray is
/// `forward + right * (ndc.x + dx) / xs + up * (ndc.y + dy) / ys`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyCamera {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub proj: [f32; 4],
}

impl SkyCamera {
    /// `camera`'s lens; `None` for an unusable camera.
    pub fn of(camera: &RenderCamera) -> Option<Self> {
        if !camera.is_usable() {
            return None;
        }
        let p = camera.projection();
        let forward = unit(camera.forward)?;
        let right = unit(cross(forward, camera.up))?;
        let up = cross(right, forward);
        Some(Self { eye: camera.position, right, up, forward, proj: [p[0][0], p[1][1], p[2][0], p[2][1]] })
    }

    /// The lens of a view given by its clip rows over world points: `x`, `y`
    /// and `w` (`c[0]`, `c[1]` and `c[3]` of a view's block). A mirror's or a
    /// probe face's words are rows, not a camera, and the sky is at infinity:
    /// the ray through clip position `(nx, ny)` is where `x - nx w` and
    /// `y - ny w` are both 0 over the directions, `(x - nx w) x (y - ny w)`
    /// (its sign taken so `w` is positive), which is `forward + right nx + up
    /// ny` of the three cross products. The eye is not read by the sky
    /// passes. `None` for rows that make no ray.
    pub fn of_clip(x: [f32; 4], y: [f32; 4], w: [f32; 4]) -> Option<Self> {
        let xyz = |r: [f32; 4]| [r[0], r[1], r[2]];
        let (a, b, c) = (xyz(x), xyz(y), xyz(w));
        let forward = cross(a, b);
        let length = dot(forward, forward).sqrt();
        if !length.is_finite() || length <= 0.0 {
            return None;
        }
        let sign = if dot(c, forward) < 0.0 { -1.0 } else { 1.0 };
        let k = sign / length;
        let scaled = |v: [f32; 3]| v.map(|e| e * k);
        Some(Self { eye: [0.0; 3], right: scaled(cross(b, c)), up: scaled(cross(c, a)), forward: scaled(forward), proj: [1.0, 1.0, 0.0, 0.0] })
    }

    /// The block's five rows: eye, right, up, forward, projection.
    pub fn rows(&self) -> [[f32; 4]; 5] {
        let v = |a: [f32; 3]| [a[0], a[1], a[2], 0.0];
        [v(self.eye), v(self.right), v(self.up), v(self.forward), self.proj]
    }
}

/// The sky passes' block (`SkyBlock` in `sky_draw.wgsl`): the view's own lens.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SkyBlock {
    /// eye, right, up, forward, projection, as [`SkyCamera::rows`].
    pub camera: [[f32; 4]; 5],
    /// The view's rectangle in the scene's texels.
    pub rect: [f32; 4],
    /// x [`SKY_DEPTH`], yzw the tint floor at the horizon.
    pub sky_depth: [f32; 4],
    /// The painted sky's tint for the live sun (`atmosphere::SkyTint`,
    /// read by `fs_sky_tint`), rgb each: the zenith's (w the dome's share,
    /// `SkyTint::dome`), the horizon's three
    /// rows towards the sun and three away from it, the glow round it, the
    /// night's floor overhead (w 1 when the tint is drawn), and towards the sun
    /// (xyz) with the repaint's share (w), then the sun's disc: its
    /// colour (rgb, `atmosphere::sun_disc` before the profile) and radius
    /// in radians (w).
    pub sky: [[f32; 4]; 11],
    /// The 3D sky's bodies (`sky_bodies::rows`, read by `fs_sky_bodies`
    /// and `fs_sun_disc`): count 0 under the original sky. [`sky_block`]
    /// leaves it empty; the frame sets it ([`SkyDraw::encode_sky`]).
    pub bodies: [[f32; 4]; crate::sky_bodies::ROWS],
}

/// Multipliers on the painted sky at the horizon and overhead. The night
/// floor is a linear light ratio, but the tint pass multiplies display
/// values, so take its square root (gamma two). Approximate the longer
/// path through luminous air low in the sky with three times the light
/// at the horizon and half overhead. Ease in over civil twilight. The 3D
/// sky composes its own air and needs the linear floor unchanged.
fn painted_floor(t: &crate::atmosphere::SkyTint, sky_3d: bool) -> [[f32; 3]; 2] {
    if sky_3d || t.to_sun[2] >= 0.0 {
        return [t.floor; 2];
    }
    let night = crate::day_cycle::smoothstep(0.0, -6.0, crate::day_cycle::angles(t.to_sun).1.to_degrees());
    [3.0, 0.5].map(|path| t.floor.map(|v| v + night * ((v * path).sqrt().min(1.0) - v)))
}

/// The view's block: `camera` the view's lens (each eye's own in a
/// two-eye draw), `tint` the painted sky's tint (`None`: the sky as
/// painted, no tint pass).
pub fn sky_block(camera: &SkyCamera, rect: [f32; 4], tint: Option<&crate::atmosphere::SkyTint>) -> SkyBlock {
    let rgb = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
    let sky_3d = crate::day_cycle::sky_3d();
    let [horizon, overhead] = tint.map_or([[0.0; 3]; 2], |t| painted_floor(t, sky_3d));
    let sky = tint.map_or([[0.0; 4]; 11], |t| {
        [
            rgb(t.zenith, if sky_3d { t.dome } else { 1.0 }),
            // w: 1 when the sky has a stars part (`sky_bodies::stars`): only
            // then does the night's dome take the stars' gain and twinkle.
            rgb(t.toward[0], if crate::sky_bodies::stars() { 1.0 } else { 0.0 }),
            // w: the star cut (`sky_compose::star_cut_now`) with a stars part, else 0
            // (`fs_sky_star_cut`, `sky_k`).
            rgb(t.toward[1], if crate::sky_bodies::stars() { crate::sky_compose::star_cut_now() } else { 0.0 }),
            rgb(t.toward[2], 0.0),
            rgb(t.away[0], 0.0),
            rgb(t.away[1], 0.0),
            rgb(t.away[2], 0.0),
            // w: the game clock in seconds, wrapped (`sky_compose::clock`), the stars'
            // scintillation's time.
            rgb(t.glow, crate::sky_compose::clock(crate::sun_live::game_tick())),
            rgb(overhead, 1.0),
            rgb(t.to_sun, t.colour_share()),
            rgb(t.light.map(|k| k * crate::atmosphere::DISC_PEAK), crate::atmosphere::disc_radius()),
        ]
    });
    crate::sky_compose::note(|s| s.block_w = tint.map(|t| if sky_3d { t.dome } else { 1.0 }));
    let sky_depth = [SKY_DEPTH, horizon[0], horizon[1], horizon[2]];
    SkyBlock { camera: camera.rows(), rect, sky_depth, sky, bodies: [[0.0; 4]; crate::sky_bodies::ROWS] }
}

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
            label: Some("sky paint"),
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
        let blank = || picture_texture(device, "no sky picture", 1, 1, 1).create_view(&Default::default());
        let atmosphere = crate::atmosphere::registered(device);
        Self {
            key: 1,
            worn: 0,
            wear: [None; sky_light::sky3d::MAX_BODIES],
            triangles: paint_buffer(device, "no sky triangles", &[0u8; 16]),
            pictures: std::array::from_fn(|_| blank()),
            strip: blank(),
            tile: blank(),
            table: paint_buffer(device, "no ring table", &[0u8; 16]),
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
            let texture = picture_texture(device, "sky picture", w, h, part.levels.len() as u32);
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
                fresh.strip = image("sky ring strip", &band.strip);
                fresh.tile = image("sky ring tile", &band.tile);
                let table: Vec<[f32; 4]> = band.table.iter().map(|&[ratio, weight]| [ratio, weight, 0.0, 0.0]).collect();
                fresh.table = paint_buffer(device, "sky ring table", bytemuck::cast_slice(&table));
            }
            // A painted-phase body's albedo (a planet's or a moon's), body
            // `i`'s at binding 28, 31 or 32.
            let phase = part.phase.as_ref();
            if let Some(phase) = phase {
                let levels = crate::sky_paint::chain(phase.albedo.clone(), w, h);
                let albedo = picture_texture(device, "sky moon albedo", w, h, levels.len() as u32);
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
            fresh.triangles = paint_buffer(device, "sky triangles", bytemuck::cast_slice(&triangles));
        }
        // The one width profile of the ring's band: the visible edges, its
        // triangles, the disc's cover, the shadows and the eclipse all cut by it
        // (`sky_bodies::set_ring_profile`).
        // Published with the placement, ahead of the sun
        // (`sky_bodies::publish_ring_profile`); here for a draw with no sun
        // before it.
        crate::sky_bodies::publish_ring_profile();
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

/// A sky passes' group's key: the pipeline's format, the depth texture and
/// the bodies' paint ([`Paint::key`]).
type SkyKey = (wgpu::TextureFormat, wgpu::Texture, u64);

/// A device's pipelines, bodies' paint and bind groups for the sky passes.
pub struct SkyDraw {
    module: wgpu::ShaderModule,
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
    /// The sky passes' one layout: the block, the scene's depth and the
    /// bodies' paint.
    sky_layout: wgpu::BindGroupLayout,
    /// The 3D sky's bodies' paint ([`SkyDraw::sync_paint`]).
    paint: Paint,
    /// The sky draw's block and its groups ([`SkyDraw::encode_sky`]).
    sky_block: wgpu::Buffer,
    sky_groups: Vec<(SkyKey, (wgpu::TextureView, wgpu::BindGroup))>,
    /// The far models' layer over the sky's pixels ([`crate::sky_far_layer`]).
    far_composite: crate::sky_far_layer::Composite,
}

/// Each device's [`SkyDraw`], made at first use.
static SHARED: Mutex<Vec<(wgpu::Device, Arc<Mutex<SkyDraw>>)>> = Mutex::new(Vec::new());

pub(crate) fn shared_for(device: &wgpu::Device) -> Arc<Mutex<SkyDraw>> {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(v);
    }
    let made = Arc::new(Mutex::new(SkyDraw::new(device)));
    all.push((device.clone(), Arc::clone(&made)));
    made
}

/// Drops the 3D sky's paint from every device ([`SkyDraw::release_paint`]):
/// the map the paint belonged to has gone, so no picture, strip, tile or
/// albedo of it stays resident while the next map loads. The bodies of the
/// next sky upload their own at their first sync.
pub fn release_paint_everywhere() {
    // The registry's lock is let go before any device's, as a frame holding
    // its device's asks the registry for it.
    let all: Vec<(wgpu::Device, Arc<Mutex<SkyDraw>>)> =
        SHARED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(d, v)| (d.clone(), Arc::clone(v))).collect();
    for (device, volumes) in all {
        volumes.lock().unwrap_or_else(|e| e.into_inner()).release_paint(&device);
    }
}

static REFLECTING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Held while a mirror's or a probe's replay of a view's sky also replays the
/// 3D sky's own stages (`frame_graph::sky_stage::replayed`): the painted
/// parts the bodies replace stay out of that replay, the live bodies stand
/// in their place ([`reflecting`]).
pub struct ReflectScope(());

impl Drop for ReflectScope {
    fn drop(&mut self) {
        REFLECTING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Holds the 3D sky's reflection ([`ReflectScope`]) while the guard lives.
pub fn reflect_scope() -> ReflectScope {
    REFLECTING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ReflectScope(())
}

/// Whether a replay now draws the live 3D sky: the objects stage leaves out
/// the painted parts of the bodies ([`reflect_scope`]).
pub fn reflecting() -> bool {
    REFLECTING.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// Where a stage lays the sky's tint (`fs_sky_tint`, the painted sky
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

/// What a stage draws of the sun's disc ([`SkyDraw::encode_sky`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyDisc {
    /// None: the sky's own stages.
    Off,
    /// The disc after the tint, the bodies and the air, where the sun has
    /// moved off the painted one (a noted tint, under a live Lighting).
    With,
    /// The disc alone: the tint and the bodies drew in an earlier stage.
    Only,
}

/// What one view's stage hands [`SkyDraw::encode_sky`].
pub struct ViewWork<'a> {
    pub colour: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub depth: &'a wgpu::TextureView,
    pub size: (u32, u32),
    /// The view's rectangle in the scene's texels.
    pub rect: [f32; 4],
    /// The view's own lens.
    pub lens: SkyCamera,
    /// The far models' layer the walk drew for this view, laid over the
    /// sky's pixels before the air ([`crate::sky_far_layer`]).
    pub far: Option<crate::sky_far_layer::Layer>,
}

impl SkyDraw {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky draw"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        Self {
            module,
            sky_tints: Vec::new(),
            sun_discs: Vec::new(),
            sky_bodies: Vec::new(),
            sky_airs: Vec::new(),
            sky_night: Vec::new(),
            sky_layout: sky_layout(device),
            paint: Paint::new(device),
            sky_block: gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
                label: Some("sky draw block"),
                size: std::mem::size_of::<SkyBlock>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sky_groups: Vec::new(),
            far_composite: crate::sky_far_layer::Composite::new(device),
        }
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
        crate::sky_bodies::forget_ring_profile();
    }

    /// The painted sky's tint and the 3D sky's bodies over the scene's sky
    /// pixels, drawn right after the view's sky, where the retail sky drew
    /// the parts they wear, so the fog and everything else the view lays
    /// over its sky lie over them too (`frame_graph::sky_stage::plan`): the
    /// painted sky's tint, then the bodies, each wearing its painted part's
    /// picture. With `live` (Lighting Dynamic) the tint and the sun are the
    /// frame's; without (any other Lighting) the sky tag's sun at the
    /// level's own time ([`crate::sky_bodies::noon_now`]), exactly as the
    /// retail sky paints them. The 3D sky is always live
    /// ([`sky_stage_live`]): under any Lighting its sun is the clock's. `mask` names the bodies it draws (bit `i` for
    /// body `i`: each body draws where its painted part was in the sky's
    /// order, `frame_graph::sky_stage::body_runs`), `tinting` where the sky's
    /// tint goes ([`SkyTinting`]) and `disc` the moving sun's disc
    /// ([`SkyDisc`]; only under `live`, and only once the sun has moved). A
    /// `live` stage with no bodies in the level draws the tint and the disc.
    /// `None` with nothing to draw, no sun noted yet, or no usable
    /// rectangle.
    pub fn encode_sky(
        &mut self, device: &wgpu::Device, w: &ViewWork<'_>, stage: &dyn Fn(&[u8]) -> (wgpu::Buffer, u64), live: bool, mask: u32, tinting: SkyTinting,
        first_body: bool, disc: SkyDisc,
    ) -> Option<Commands> {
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
        let has_bodies = !bodies.is_empty();
        if !has_bodies && !live {
            return None;
        }
        let noted = crate::atmosphere::noted_tint();
        // The moving disc only where the sun moved off the painted one.
        let disc_drawn = disc != SkyDisc::Off && live && noted.is_some();
        let only_disc = disc == SkyDisc::Only;
        if only_disc && !disc_drawn {
            return None;
        }
        let noon = crate::sky_bodies::noon_now();
        let sky_tint = if live {
            let light = crate::sun_live::noted_light();
            bodies_tint(noted, has_bodies || w.far.is_some(), live_sun(light), noon)?
        } else {
            let sun = noon?;
            crate::atmosphere::tint(sun, sun)
        };
        let then = noon.unwrap_or(sky_tint.to_sun);
        let cut_sun = crate::sky_bodies::bodies_cut_sun(crate::sun_live::day_hours());
        let mut block: SkyBlock = sky_block(&w.lens, w.rect, Some(&sky_tint));
        let split = tinting != SkyTinting::Before;
        // As the dome gives way the tint's multiplier is small, and a body
        // divided by it overflows the target's 0..1 (a lit side of 0.9 over
        // 0.08 stores 1 and comes back 0.08): so a split sky's bodies are
        // not divided but laid once after the tint, by the last stage, over
        // everything (`sky_compose::body_on_target`).
        // The sky's planning decided whether its parts take the night's alpha
        // (`sky_compose::night_planned`); the stage lays the bodies the way
        // the parts were planned for, not by a tint read again here. With no
        // plan yet, the tint's own bound.
        let dusk = split && crate::day_cycle::sky_3d() && crate::sky_compose::night_planned().unwrap_or_else(|| crate::sky_compose::bodies_after_tint(&sky_tint));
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
        let air_pipe = has_bodies.then(|| self.sky_air_pipeline(device, w.format));
        // The far models over the sky's pixels, once (the stage that lays
        // the air), under the sky's own tint and before its air.
        let far_draw = if tinting != SkyTinting::Later && !only_disc {
            w.far.as_ref().and_then(|layer| self.far_composite.prepare(device, w.format, layer, depth_texture))
        } else {
            None
        };
        let disc_pipe = disc_drawn.then(|| self.sun_disc_pipeline(device, w.format));
        let hole_pipe = (hole != 0).then(|| self.sky_night_pipeline(device, w.format, if first_body { SkyPass::HoleFirst } else { SkyPass::HoleNext }));
        // The night's star cut before the tint (`fs_sky_star_cut`): only with
        // the 3D sky's dome giving way and a stars part (`star_cut_laid`).
        let cut_pipe = (tinting != SkyTinting::Later && star_cut_laid(sky_tint.dome))
            .then(|| self.sky_night_pipeline(device, w.format, SkyPass::StarCut));
        let night_pipe = (dusk && tinting == SkyTinting::After).then(|| self.sky_night_pipeline(device, w.format, SkyPass::BodiesNight));
        // The air's LUTs for the live sun at the painted sky's scale, drawn
        // once a frame with the first stage that needs them.
        let luts = (has_bodies && !only_disc).then(|| {
            let (look, tables) = crate::atmosphere::tables();
            let atmosphere = crate::atmosphere::registered(device);
            let block = crate::atmosphere::AtmoBlock::for_sky(&look, sky_tint.to_sun, crate::atmosphere::lut_light(&tables, then));
            let (planned, writes) = atmosphere.plan_sky(block);
            let staged: Vec<_> = writes.iter().map(|(buffer, offset, bytes)| (stage(bytes), buffer.clone(), *offset, bytes.len() as u64)).collect();
            planned.map(|planned| (atmosphere, planned, staged))
        })
        .flatten();
        let layout = &self.sky_layout;
        let block_buffer = &self.sky_block;
        let paint = &self.paint;
        let (_, group) = kept(&mut self.sky_groups, (w.format, depth_texture.clone(), paint.key), || {
            let depth_only = depth_view(depth_texture);
            let [p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32] = paint.entries();
            let group = gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                label: Some("sky draw"),
                layout,
                entries: &[entry(11, block_buffer.as_entire_binding()), entry(12, wgpu::BindingResource::TextureView(&depth_only)), p19, p20, p22, p23, p24, p25, p26, p27, p28, p29, p30, p31, p32],
            });
            (depth_only, group)
        });
        let colour = w.colour.clone();
        Some(Box::new(move |encoder: &mut wgpu::CommandEncoder| {
            encoder.copy_buffer_to_buffer(&src, src_at, &dst, 0, len);
            if let Some((atmosphere, planned, staged)) = &luts {
                for ((source, at), buffer, offset, length) in staged {
                    encoder.copy_buffer_to_buffer(source, *at, buffer, *offset, *length);
                }
                atmosphere.record(encoder, planned);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sky draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: gfx::timing::pass_stamps("sky draw").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_bind_group(0, &group, &[]);
            if !only_disc {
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
                if mask != 0 && !dusk && has_bodies {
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
                // The far models, where the level's depth leaves the sky.
                if let Some((pipe, far_group)) = &far_draw {
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, far_group, &[]);
                    pass.draw(0..3, 0..1);
                    pass.set_bind_group(0, &group, &[]);
                }
                // The air over the sky and its bodies, once (the stage that lays
                // the tint).
                if let Some((air, floor)) = air_pipe.as_ref().filter(|_| tinting != SkyTinting::Later) {
                    for pipe in [air, floor] {
                        pass.set_pipeline(pipe);
                        pass.draw(0..3, 0..1);
                    }
                }
            }
            // The sun's disc over the bodies, which hide it.
            if let Some(disc) = &disc_pipe {
                pass.set_pipeline(disc);
                pass.draw(0..3, 0..1);
            }
        }))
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

/// The tint the 3D sky's stage resolves now under the live sun (the
/// frame's noted tint, else the live sun's), for what the sky lights
/// outside its own stage: the far models (`sky_far::sky_sun`).
pub(crate) fn live_tint() -> Option<crate::atmosphere::SkyTint> {
    bodies_tint(crate::atmosphere::noted_tint(), true, live_sun(crate::sun_live::noted_light()), crate::sky_bodies::noon_now())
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

/// The sky passes' layout: the block (11), the scene's depth (12) and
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
        label: Some("sky sky"),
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
        SkyPass::Tint => ("fs_sky_tint", F::Zero, F::Src, "sky tint"),
        SkyPass::Disc => ("fs_sun_disc", F::One, F::One, "sky sun disc"),
        SkyPass::Bodies => ("fs_sky_bodies", F::One, F::OneMinusSrcAlpha, "sky bodies"),
        SkyPass::Air => ("fs_sky_air", F::One, F::One, "sky air"),
        SkyPass::Floor => ("fs_sky_floor", F::One, F::One, "sky floor"),
        SkyPass::HoleFirst | SkyPass::HoleNext => ("fs_sky_hole", F::SrcAlpha, F::OneMinusSrcAlpha, "sky hole"),
        SkyPass::BodiesNight => ("fs_sky_bodies_night", F::DstAlpha, F::One, "sky bodies night"),
        SkyPass::StarCut => ("fs_sky_star_cut", F::One, F::One, "sky star cut"),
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
    texture.create_view(&wgpu::TextureViewDescriptor { label: Some("sky depth"), aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() })
}

fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, -0.2],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 720, 1280],
            near: 0.05,
            far: 1000.0,
        }
    }

    /// A view's rays from its clip rows are its camera's: the same unit rays
    /// across the screen, and a mirror about the water's plane turns them
    /// over (the sky a reflection shows is the one above, in the direction
    /// with its z turned).
    #[test]
    fn a_views_rays_come_from_its_clip_rows_and_a_mirror_turns_them_over() {
        let camera = camera();
        let want = SkyCamera::of(&camera).unwrap();
        let inputs = crate::program::ViewInputs::from_camera(&camera, (640, 480));
        let c = inputs.constants;
        let got = SkyCamera::of_clip(c[0], c[1], c[3]).expect("rays");
        let ray = |l: &SkyCamera, nx: f32, ny: f32| {
            let v: [f32; 3] = std::array::from_fn(|i| l.forward[i] + l.right[i] * (nx + l.proj[2]) / l.proj[0] + l.up[i] * (ny + l.proj[3]) / l.proj[1]);
            unit(v).unwrap()
        };
        for (nx, ny) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.5), (0.3, -1.0), (0.9, 0.9), (-0.7, -0.4)] {
            let (a, b) = (ray(&want, nx, ny), ray(&got, nx, ny));
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 2e-3), "({nx}, {ny}): {a:?} against {b:?}");
        }
        // The same rows reflected about a plane: z of every ray turned.
        let words = crate::frame_graph::mirror::reflected(&c, 3.5);
        let row = |r: usize| -> [f32; 4] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
        let mirrored = SkyCamera::of_clip(row(0), row(1), row(3)).expect("rays");
        for (nx, ny) in [(0.0, 0.0), (0.6, -0.3), (-0.8, 0.8)] {
            let (a, b) = (ray(&want, nx, ny), ray(&mirrored, nx, ny));
            assert!((a[0] - b[0]).abs() < 2e-3 && (a[1] - b[1]).abs() < 2e-3 && (a[2] + b[2]).abs() < 2e-3, "({nx}, {ny}): {a:?} against {b:?}");
        }
        assert!(SkyCamera::of_clip([0.0; 4], [0.0; 4], [0.0; 4]).is_none(), "rows that make no ray");
    }

    /// The reflection scope nests and ends with its guard.
    #[test]
    fn the_reflection_scope_nests_and_ends() {
        let outside = reflecting();
        {
            let _a = reflect_scope();
            let _b = reflect_scope();
            assert!(reflecting());
        }
        assert_eq!(reflecting(), outside, "back to what it was");
    }

    /// Each pass's entry points are in the module, and the passes' block
    /// and bindings validate (naga); the module holds no froxel pass.
    #[test]
    fn the_passes_are_in_the_module() {
        let (module, _) = shaders::validate(&source()).expect("sky draw WGSL");
        let entries: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        for name in ["vs", "fs_sky_tint", "fs_sun_disc", "fs_sky_bodies", "fs_sky_air", "fs_sky_floor", "fs_sky_hole", "fs_sky_bodies_night", "fs_sky_star_cut"] {
            assert!(entries.contains(&name), "{name} in {entries:?}");
        }
        assert!(!entries.contains(&"cs_froxels") && !entries.contains(&"fs_apply"), "no froxel pass: {entries:?}");
    }

    /// The block is the shader's size: 18 rows and the bodies'.
    #[test]
    fn the_block_is_the_shaders_size() {
        assert_eq!(std::mem::size_of::<SkyBlock>(), 16 * (18 + crate::sky_bodies::ROWS));
    }

    /// The block carries the lens, the sky's depth and, with a tint, the
    /// tint's rows; with none the sky as painted.
    #[test]
    fn the_block_names_its_tint() {
        let lens = SkyCamera::of(&camera()).unwrap();
        let b = sky_block(&lens, [0.0, 0.0, 1280.0, 720.0], None);
        assert_eq!(b.sky_depth[0], SKY_DEPTH);
        assert_eq!(b.camera, lens.rows());
        assert_eq!(b.sky[8][3], 0.0, "no tint: the sky as painted");
        // A day sun: the colour's share is the repaint's.
        let t = crate::atmosphere::SkyTint { repaint: 0.5, floor: [0.1, 0.2, 0.3], to_sun: [0.6, 0.0, 0.8], ..crate::atmosphere::SkyTint::NONE };
        let b = sky_block(&lens, [0.0, 0.0, 1280.0, 720.0], Some(&t));
        assert_eq!((b.sky[8], b.sky[9]), ([0.1, 0.2, 0.3, 1.0], [0.6, 0.0, 0.8, 0.5]));
        // A sun under the horizon: the blue hour takes the colour whole.
        let dusk = crate::atmosphere::SkyTint { to_sun: [0.9976, 0.0, -0.0698], ..t };
        assert_eq!(sky_block(&lens, [0.0, 0.0, 1280.0, 720.0], Some(&dusk)).sky[9][3], 1.0);
        // Row 0's w is the painted dome's share (`SkyTint::dome`): whole
        // with the 3D sky off.
        assert_eq!((b.sky[0], b.sky[7]), ([1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0]));
    }

    #[test]
    fn the_painted_night_encodes_the_floor_only_for_display() {
        let floor = crate::day_cycle::Night::default().floor_colour();
        let t = crate::atmosphere::SkyTint { floor, to_sun: [0.0, 0.0, -1.0], ..crate::atmosphere::SkyTint::NONE };
        let [low, high] = painted_floor(&t, false);
        // A painted blue-grey horizon and a darker blue horizon.
        for paint in [[107.0, 127.0, 175.0], [61.0, 83.0, 128.0]] {
            let shown = |k: [f32; 3]| luma(std::array::from_fn(|i| paint[i] * k[i]));
            assert!((24.0..=40.0).contains(&shown(low)), "{paint:?} under {low:?}");
            assert!(shown(high) < 0.6 * shown(low));
        }
        assert_eq!(painted_floor(&t, true), [floor; 2], "3D air uses the linear floor");
        assert_eq!(painted_floor(&crate::atmosphere::SkyTint { floor, ..crate::atmosphere::SkyTint::NONE }, false), [floor; 2]);
        assert_eq!(painted_floor(&crate::atmosphere::SkyTint { floor: [0.0; 3], ..t }, false), [[0.0; 3]; 2]);
    }

    /// The lens is orthonormal and looks where the camera does.
    #[test]
    fn the_drawn_sun_is_the_lit_sun_at_every_hour() {
        use crate::day_cycle::{Kind, Night, World};
        let tag = sky_light::sun::to_sun((-50.0f32).to_radians(), 35.0f32.to_radians());
        let lens = SkyCamera::of(&camera()).unwrap();
        for kind in [Kind::Planet, Kind::Ring] {
            let world = World::of_kind(kind);
            for hour in [6.5f32, 9.0, 12.0, 15.0, 17.5] {
                let mut live = crate::sun_live::Live::new();
                live.set_time_at(Some(hour), 0);
                let light = live.light_at(tag, 0, &world, &Night::default());
                // The sky passes draw the disc round the block's sun (`fs_sun_disc`).
                let tint = crate::atmosphere::tint(light.to_sun, tag);
                let block = sky_block(&lens, [0.0, 0.0, 720.0, 1280.0], Some(&tint));
                let drawn = [block.sky[9][0], block.sky[9][1], block.sky[9][2]];
                assert_eq!(drawn, light.to_sun, "{kind:?} {hour}: the drawn sun is the lit sun");
                if light.to_sun[2] > 0.02 {
                    let disc = crate::atmosphere::sun_disc(&tint, light.to_sun);
                    let length = light.to_sun.iter().map(|c| c * c).sum::<f32>().sqrt();
                    assert!(
                        disc.iter().any(|&c| c > 0.0),
                        "{kind:?} {hour}: the disc stands at the lit sun (to_sun {:?}, length {length}, tint light {:?}, radius {})",
                        light.to_sun,
                        tint.light,
                        crate::atmosphere::disc_radius()
                    );
                    let mirrored = [-light.to_sun[0], -light.to_sun[1], light.to_sun[2]];
                    assert_eq!(crate::atmosphere::sun_disc(&tint, mirrored), [0.0; 3], "{kind:?} {hour}: and nowhere else");
                }
            }
        }
    }

    #[test]
    fn the_lens_is_the_cameras() {
        let c = camera();
        let lens = SkyCamera::of(&c).unwrap();
        assert!(dot(lens.right, lens.forward).abs() < 1e-6 && dot(lens.up, lens.forward).abs() < 1e-6 && dot(lens.right, lens.up).abs() < 1e-6);
        assert!(dot(lens.forward, unit(c.forward).unwrap()) > 0.9999);
        assert_eq!(lens.eye, c.position);
        let unusable = RenderCamera { forward: [0.0; 3], ..c };
        assert_eq!(SkyCamera::of(&unusable), None);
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
            label: Some("sky test"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let layout = sky_layout(device);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let (tables_look, tables) = crate::atmosphere::tables();
        let e = elevation.to_radians();
        let sun = [e.cos(), 0.0, e.sin()];
        let authored = [50f32.to_radians().cos(), 0.0, 50f32.to_radians().sin()];
        let tint = crate::atmosphere::sky_tint(&tables, sun, authored, tables_look.repaint, crate::day_cycle::Night::default().floor_colour());
        let camera = SkyCamera {
            eye: [0.0; 3],
            right: [0.0, -1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            forward: [1.0, 0.0, 0.0],
            proj: [1.0, 1.0, 0.0, 0.0],
        };
        let mut block = sky_block(&camera, [0.0, 0.0, EDGE as f32, EDGE as f32], Some(&tint));
        block.bodies = crate::sky_bodies::rows(bodies, 1.0, tint.light, noon.unwrap_or(sun), &painted.wear, true, false);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sky test block"),
            contents: bytemuck::bytes_of(&block),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let size = wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 };
        let make = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sky test"),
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
            label: Some("sky test"),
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
            label: Some("sky test depth"),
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
                label: Some("sky test sky"),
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
            label: Some("sky test read"),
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

    #[test]
    fn the_painted_night_is_blue_and_brighter_low_in_the_sky() {
        let Some(frame) = sky_frame(-30.0, false) else { return };
        let low = at_pixel(&frame, EDGE / 2, row_of(0.0));
        let high = at_pixel(&frame, EDGE / 2, row_of(40.0));
        assert!((0.12..0.17).contains(&luma(low)), "half-grey horizon under the night sky: {low:?}");
        assert!(low[2] > low[1] && low[1] > low[0] && luma(high) < 0.7 * luma(low), "{low:?} {high:?}");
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

    /// The 3D sky follows the clock even when the level keeps its own light.
    #[test]
    fn the_3d_sky_is_live_under_every_lighting() {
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
