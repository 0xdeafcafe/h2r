//! The cloud shadow map (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts" and "Sky light"): under Lighting Dynamic, the cloud
//! layer's optical depth towards the sun, top down over the BSP's bounds,
//! [`EDGE`] texels a side (`R16Float`). Clouds draws an eighth of its rows
//! a frame ([`crate::clouds::Clouds::apply`], `fs_cloud_shadow`) with the
//! layer it marches, so the shadows drift with the clouds overhead.
//!
//! | Reader | Through |
//! |---|---|
//! | The bundle arm's sun on pixels (`xps_sun_lit` times the map) | `shaders::psh::CLOUD_SHADOW_WGSL` at `CLOUD_SHADOW_BINDINGS` ([`layout_entries`], [`CloudShadowMap::entries`]) |
//! | The live bounce's surfels (the sun's relight) | [`wgsl`] in `live_bounce.wgsl`'s group |
//! | The sky term's cloud dimming | [`cover`], the layer's cover |
//! | Slice 3's froxels (shafts through cloud gaps) | [`offer_to_volumes`]: the map and [`uv_rows`] through `volumes::CloudShadowBinding` |
//!
//! A world point `p` reads the map where the sun's ray through it meets
//! the map's plane (the layer's base): `exp(-strength * depth)`. The block
//! a reader binds has strength 0, fully lit, unless the map was drawn in
//! the last [`FRESH_FRAMES`] frames under Dynamic's live light: Clouds
//! Off, no cloud layer (no `clds` tag), Retail and Evolved all read no shadow.

use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};

/// Texels a side.
pub const EDGE: u32 = 1024;
/// The map's format: optical depth.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// Bands the map is drawn in, one a frame.
pub const BANDS: u32 = 8;
/// Frames a drawn map stays the readers' after its last band.
pub const FRESH_FRAMES: u64 = 2;

/// The block a reader binds (`XpsCloud`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CloudBlock {
    /// xy: world x, y to the map's u, v scale; zw: the offset.
    pub map: [f32; 4],
    /// xyz: towards the sun; w: the map's plane, world z.
    pub sun: [f32; 4],
    /// x: strength (0: no shadow); y: the map's edge in texels.
    pub info: [f32; 4],
}

/// The block `fs_cloud_shadow` draws a band with (`ShadowDraw` in
/// `clouds.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct DrawBlock {
    /// xy: the map's world x, y at texel (0, 0)'s corner; zw: its world size.
    pub map: [f32; 4],
    /// xyz: towards the sun; w: the map's plane.
    pub sun: [f32; 4],
    /// x: the map's edge in texels.
    pub info: [f32; 4],
}

/// The map's square over the BSP: its corner and side, world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Square {
    pub corner: [f32; 2],
    pub side: f32,
}

impl Square {
    /// The square holding `lo..hi` in x and y, with a texel's margin.
    pub fn over(lo: [f32; 3], hi: [f32; 3]) -> Self {
        let side = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0) * (1.0 + 2.0 / EDGE as f32);
        let centre = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
        Self { corner: [centre[0] - 0.5 * side, centre[1] - 0.5 * side], side }
    }

    /// The reader's block for the sun towards `to_sun` over the plane at
    /// world z `plane`, at `strength`.
    pub fn block(&self, to_sun: [f32; 3], plane: f32, strength: f32) -> CloudBlock {
        let s = 1.0 / self.side;
        CloudBlock {
            map: [s, s, -self.corner[0] * s, -self.corner[1] * s],
            sun: [to_sun[0], to_sun[1], to_sun[2], plane],
            info: [strength, EDGE as f32, 0.0, 0.0],
        }
    }

    pub fn draw_block(&self, to_sun: [f32; 3], plane: f32) -> DrawBlock {
        DrawBlock {
            map: [self.corner[0], self.corner[1], self.side, self.side],
            sun: [to_sun[0], to_sun[1], to_sun[2], plane],
            info: [EDGE as f32, 0.0, 0.0, 0.0],
        }
    }
}

/// The CPU twin of `xps_cloud_lit`'s placing: the map's `(u, v)` a world
/// point reads, `None` outside the map.
pub fn uv_of(block: &CloudBlock, p: [f32; 3]) -> Option<[f32; 2]> {
    let s = block.sun;
    let t = (s[3] - p[2]) / s[2].max(0.05);
    let q = [p[0] + s[0] * t, p[1] + s[1] * t];
    let uv = [q[0] * block.map[0] + block.map[2], q[1] * block.map[1] + block.map[3]];
    uv.iter().all(|v| (0.0..=1.0).contains(v)).then_some(uv)
}

/// [`uv_of`]'s placing as two rows from world `(x, y, z, 1)` to `(u, v)`:
/// the sun's ray through a point meets the plane at an affine function of
/// it. Points off the map clamp to its edge (`uv_of` reads them as none).
pub fn uv_rows(block: &CloudBlock) -> [[f32; 4]; 2] {
    let s = block.sun;
    let sz = s[2].max(0.05);
    let row = |axis: usize| {
        let scale = block.map[axis];
        let mut r = [0.0; 4];
        r[axis] = scale;
        r[2] = -scale * s[axis] / sz;
        r[3] = scale * s[axis] * s[3] / sz + block.map[2 + axis];
        r
    };
    [row(0), row(1)]
}

/// Feeds the froxel grid's cloud seam
/// ([`crate::volumes::offer_cloud_shadow`]) on `device` from
/// [`registered`] and [`block`]: offered while the map is fresh under the
/// live light, else withdrawn.
pub fn offer_to_volumes(device: &wgpu::Device) {
    let b = block();
    let binding = (b.info[0] > 0.0).then(|| crate::volumes::CloudShadowBinding {
        view: registered(device).view.clone(),
        rows: uv_rows(&b),
        scale: b.info[0],
    });
    crate::volumes::offer_cloud_shadow(device, binding);
}

/// What the frame knows of the map.
struct State {
    /// The BSP's square ([`note_bounds`]); none: nothing drawn.
    square: Option<Square>,
    /// The cloud layer's cover, 0 to 1 ([`note_cover`]).
    cover: f32,
    /// The frame the last band was drawn in, its sun and plane.
    drawn: Option<(u64, [f32; 3], f32)>,
    /// The next band.
    band: u32,
}

static STATE: Mutex<State> = Mutex::new(State { square: None, cover: 0.0, drawn: None, band: 0 });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The BSP's bounds (the live bounce's surfels): the map covers them.
/// `None` when the BSP goes.
pub fn note_bounds(bounds: Option<[[f32; 3]; 2]>) {
    let mut s = state();
    s.square = bounds.map(|[lo, hi]| Square::over(lo, hi));
    s.drawn = None;
}

/// The cloud layer's cover this frame (`coverage` times its opacity), 0
/// with no layer drawn.
pub fn note_cover(cover: f32) {
    state().cover = if cover.is_finite() { cover.clamp(0.0, 1.0) } else { 0.0 };
}

/// The cloud layer's cover while the map is fresh, else 0: what dims the
/// sky light (`sky.cloud * cover`).
pub fn cover() -> f32 {
    let s = state();
    if fresh(&s) { s.cover } else { 0.0 }
}

fn fresh(s: &State) -> bool {
    let frame = crate::live_bounce::frame();
    s.drawn.is_some_and(|(f, ..)| frame.saturating_sub(f) <= FRESH_FRAMES)
}

/// The band to draw this frame for the sun towards `to_sun` over the
/// layer's base at `plane`: its rows and the draw's block. `None` outside
/// Dynamic's live light, with no BSP noted or a sun under the horizon.
pub fn due(to_sun: [f32; 3], plane: f32) -> Option<(std::ops::Range<u32>, DrawBlock)> {
    if crate::live_bounce::mode() != level_packs::live_bounce::Mode::Live || to_sun[2] <= 0.0 {
        return None;
    }
    let mut s = state();
    let square = s.square?;
    let rows = EDGE / BANDS;
    let band = s.band % BANDS;
    s.band = (band + 1) % BANDS;
    s.drawn = Some((crate::live_bounce::frame(), to_sun, plane));
    Some((band * rows..(band + 1) * rows, square.draw_block(to_sun, plane)))
}

/// The readers' block now: the map's with strength 1 while fresh, else
/// strength 0.
pub fn block() -> CloudBlock {
    let s = state();
    match (s.square, s.drawn) {
        (Some(square), Some((_, sun, plane))) if fresh(&s) && crate::live_bounce::mode() == level_packs::live_bounce::Mode::Live => square.block(sun, plane, 1.0),
        _ => CloudBlock::default(),
    }
}

/// Whether the map's shadows move: drawn and fresh (the live bounce
/// trickles while they do).
pub fn drifting() -> bool {
    fresh(&state())
}

/// The map and the readers' block on one device ([`registered`]).
pub struct CloudShadowMap {
    #[allow(dead_code)]
    texture: wgpu::Texture,
    /// The map, as a render target and as the readers bind it.
    pub view: wgpu::TextureView,
    /// [`CloudBlock`], written each frame ([`Self::write`]).
    pub block: wgpu::Buffer,
}

impl CloudShadowMap {
    pub fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cloud shadow map"),
            size: wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let block = gfx::churn::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("cloud shadow block"),
                contents: bytemuck::bytes_of(&CloudBlock::default()),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        Self { texture, view, block }
    }

    /// The frame's write of the readers' block ([`block`]).
    pub fn write(&self) -> (wgpu::Buffer, u64, Vec<u8>) {
        (self.block.clone(), 0, bytemuck::bytes_of(&block()).to_vec())
    }

    /// The map and the block at `first` and `first + 1`.
    pub fn entries(&self, first: u32) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            wgpu::BindGroupEntry { binding: first, resource: wgpu::BindingResource::TextureView(&self.view) },
            wgpu::BindGroupEntry { binding: first + 1, resource: self.block.as_entire_binding() },
        ]
    }
}

/// The layout entries of the map and the block at `first` and `first + 1`,
/// visible to `stages`.
pub fn layout_entries(first: u32, stages: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: first,
            visibility: stages,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: first + 1,
            visibility: stages,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(std::mem::size_of::<CloudBlock>() as u64),
            },
            count: None,
        },
    ]
}

/// The bundle arm's entries at `shaders::psh::CLOUD_SHADOW_BINDINGS`.
pub fn arm_layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    layout_entries(shaders::psh::CLOUD_SHADOW_BINDINGS[0], wgpu::ShaderStages::FRAGMENT)
}

/// `xps_cloud_lit(p)` (`shaders::psh::CLOUD_SHADOW_WGSL`) with its map and
/// block at `group` from binding `first`.
pub fn wgsl(group: u32, first: u32) -> String {
    let [map, block] = shaders::psh::CLOUD_SHADOW_BINDINGS;
    shaders::psh::CLOUD_SHADOW_WGSL
        .replace(&format!("@group(1) @binding({map})"), &format!("@group({group}) @binding({first})"))
        .replace(&format!("@group(1) @binding({block})"), &format!("@group({group}) @binding({})", first + 1))
}

static REGISTERED: Mutex<Vec<(wgpu::Device, Arc<CloudShadowMap>)>> = Mutex::new(Vec::new());

/// The device's map, made at the first ask: one for every reader, so the
/// groups made at a bundle's install keep it.
pub fn registered(device: &wgpu::Device) -> Arc<CloudShadowMap> {
    let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(m);
    }
    let m = Arc::new(CloudShadowMap::new(device));
    all.push((device.clone(), Arc::clone(&m)));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A point under the sun's ray through a texel reads that texel,
    /// whatever its height under the plane; outside the square, none.
    #[test]
    fn a_point_reads_where_the_sun_meets_the_plane() {
        let square = Square::over([-100.0, -50.0, 0.0], [100.0, 50.0, 30.0]);
        assert!(square.side >= 200.0);
        let sun = {
            let v = [0.3f32, -0.2, 0.9];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            v.map(|x| x / l)
        };
        let b = square.block(sun, 200.0, 1.0);
        let ground = uv_of(&b, [10.0, 5.0, 0.0]).unwrap();
        let along: [f32; 3] = std::array::from_fn(|i| [10.0, 5.0, 0.0][i] + sun[i] * 50.0);
        let up = uv_of(&b, along).unwrap();
        assert!((ground[0] - up[0]).abs() < 1e-5 && (ground[1] - up[1]).abs() < 1e-5, "{ground:?} {up:?}");
        let centre = uv_of(&square.block([0.0, 0.0, 1.0], 200.0, 1.0), [0.0, 0.0, 0.0]).unwrap();
        assert!((centre[0] - 0.5).abs() < 1e-5 && (centre[1] - 0.5).abs() < 1e-5);
        assert_eq!(uv_of(&b, [5000.0, 0.0, 0.0]), None);
        let rows = uv_rows(&b);
        for p in [[10.0, 5.0, 0.0], along, [-60.0, 20.0, 35.0]] {
            let uv = uv_of(&b, p).unwrap();
            let r: Vec<f32> = rows.iter().map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]).collect();
            assert!((r[0] - uv[0]).abs() < 1e-4 && (r[1] - uv[1]).abs() < 1e-4, "the froxels' rows place {p:?} as the arm does: {r:?} {uv:?}");
        }
        let d = square.draw_block(sun, 200.0);
        assert_eq!([d.map[0], d.map[1]], square.corner, "the draw's texel (0, 0) is the reader's uv (0, 0)");
    }

    #[test]
    fn the_blocks_are_their_wgsl_sizes_and_the_default_reads_no_shadow() {
        assert_eq!(std::mem::size_of::<CloudBlock>(), 48);
        assert_eq!(std::mem::size_of::<DrawBlock>(), 48);
        assert_eq!(CloudBlock::default().info[0], 0.0);
        let source = format!("{}\n@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{ return vec4f(xps_cloud_lit(p.xyz)); }}", wgsl(2, 5));
        shaders::validate(&source).expect("the cloud lookup at moved bindings");
        assert!(source.contains("@group(2) @binding(5)") && source.contains("@group(2) @binding(6)"));
    }
}
