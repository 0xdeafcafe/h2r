//! The sky's light without a bake: Lighting Dynamic's live sky term (the
//! open sky's light through the day, [`sky_light`], [`day_of`], [`note_day`])
//! and the block and the one-texel stand-in every arm program binds at
//! `shaders::psh::SKY_VISIBILITY_BINDINGS` (the arm's shader still reads a
//! roof field there; the stand-in is shut, so the sky is the open sky
//! alone).
//!
//! | Step | Where |
//! |---|---|
//! | The block and its stand-in texture, one per device, bound by every arm program | [`registered`], [`SkyMap`] |
//! | The sky term through the day: the atmosphere's open sky at the live sun over the authored one, to the night's floor | [`day_of`], [`note_day`] (`GpuWorld::sun_frame`, `GpuWorld::sky_frame`) |

use std::sync::{Arc, Mutex};

use shaders::psh::SKY_VISIBILITY_BINDINGS;

/// The open sky's light in page units: a floor under the open sky takes
/// all of it, a wall half. A **Guess**, to be set on the lab.
pub const OPEN_SKY: [f32; 3] = [0.28, 0.34, 0.45];
/// The block's bytes (`XpsSky`).
pub const BLOCK_BYTES: usize = 48;

/// The open sky's light now: [`OPEN_SKY`] scaled by the sky's change with
/// the time of day ([`day`]): at night it falls to the night's floor.
pub fn sky_light() -> [f32; 3] {
    let day = day();
    std::array::from_fn(|c| OPEN_SKY[c] * day[c])
}

/// [`sky_light`] over [`OPEN_SKY`]: how far the open sky is from the
/// authored one now (`gi.sky`, the time of day, the clouds), a channel. The
/// per-cluster hemispheres ([`crate::cluster_light`]) are authored at
/// [`OPEN_SKY`]'s brightness and scaled by it each frame.
pub fn day_scale() -> [f32; 3] {
    let sky = sky_light();
    std::array::from_fn(|c| sky[c] / OPEN_SKY[c])
}

/// The sun a world with no sun of ours stands in for the sky's own
/// (dynamic-live-gi.md, "Before the bounce exists"): 50 degrees up. The
/// sky term is [`OPEN_SKY`] when the live sun stands there, which is where
/// it stands with no time of day set; the time moves the live sun from it
/// on the map's world (`sun_live::light`), and the sky term with it.
pub const STAND_IN_SUN: [f32; 3] = [0.642_787_6, 0.0, 0.766_044_4];

/// The open sky's change, a channel, for the live (true) sun towards
/// `to_sun` over the sun the world was lit for (`authored`): the
/// atmosphere's open floor (`crate::sky_shape::sky_scale` of
/// `atmosphere::shape`), dimmed by the clouds, never under the night's
/// floor. 1 where the two suns are one and no cloud dims it.
pub fn day_of(to_sun: [f32; 3], authored: [f32; 3]) -> [f32; 3] {
    use crate::sky_shape::{sky_scale, sky_word};
    let shape = crate::atmosphere::shape(to_sun, authored);
    sky_scale(Some(&shape), sky_word([0.0, 0.0, 1.0], 1.0)).map(|v| if v.is_finite() { v.max(0.0) } else { 1.0 })
}

/// The sky's change the frames note ([`note_day`]); 1 until one does.
static DAY: Mutex<[f32; 3]> = Mutex::new([1.0; 3]);

/// Notes the sky's change for this frame ([`day_of`]): the sky term's
/// block ([`SkyMap::sky_write`]) and the arm's take it.
pub fn note_day(scale: [f32; 3]) {
    *DAY.lock().unwrap_or_else(|e| e.into_inner()) = scale;
}

/// The sky's change last noted.
pub fn day() -> [f32; 3] {
    *DAY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The block's bytes (`XpsSky`): no field bound (the sky is shut) and the
/// open sky's light.
pub fn block_bytes(sky: [f32; 3]) -> [u8; BLOCK_BYTES] {
    let rows: [[f32; 4]; 3] = [[0.0; 4], [0.0; 4], [sky[0], sky[1], sky[2], 0.0]];
    let mut out = [0; BLOCK_BYTES];
    for (i, v) in rows.iter().flatten().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// The stand-in field on one device: the texture every arm program binds
/// and its block.
pub struct SkyMap {
    pub view: wgpu::TextureView,
    pub block: wgpu::Buffer,
}

impl SkyMap {
    fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky visibility field"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // No field bound: the sky is shut.
        let block = gfx::churn::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("sky visibility block"),
                contents: &block_bytes(OPEN_SKY),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        Self { view, block }
    }

    /// The group entries at [`SKY_VISIBILITY_BINDINGS`].
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        let [map, block] = SKY_VISIBILITY_BINDINGS;
        [
            wgpu::BindGroupEntry { binding: map, resource: wgpu::BindingResource::TextureView(&self.view) },
            wgpu::BindGroupEntry { binding: block, resource: self.block.as_entire_binding() },
        ]
    }

    /// The write of the open sky's light now (the block's last row), for a
    /// frame's writes: the day moves it live.
    pub fn sky_write(&self) -> (wgpu::Buffer, u64, Vec<u8>) {
        let sky = sky_light();
        (self.block.clone(), 32, [sky[0], sky[1], sky[2], 0.0].iter().flat_map(|f| f.to_le_bytes()).collect())
    }
}

/// The layout entries an arm program adds for the field and its block.
pub fn arm_layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    let [map, block] = SKY_VISIBILITY_BINDINGS;
    [
        wgpu::BindGroupLayoutEntry {
            binding: map,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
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
                min_binding_size: std::num::NonZeroU64::new(BLOCK_BYTES as u64),
            },
            count: None,
        },
    ]
}

static REGISTERED: Mutex<Vec<(wgpu::Device, Arc<SkyMap>)>> = Mutex::new(Vec::new());

/// `device`'s one field, made at the first call with none bound.
pub fn registered(device: &wgpu::Device) -> Arc<SkyMap> {
    let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(m);
    }
    let m = Arc::new(SkyMap::new(device));
    all.push((device.clone(), Arc::clone(&m)));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sky term follows the time of day: the open sky at the
    /// authored sun, dimmer at dusk, and at night no more than the
    /// night's floor; the stand-in sun is a unit vector 50 degrees up.
    #[test]
    fn the_sky_term_falls_to_the_floor_at_night() {
        let len = STAND_IN_SUN.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((len - 1.0).abs() < 1e-5);
        assert!((STAND_IN_SUN[2].asin().to_degrees() - 50.0).abs() < 1e-3);
        let up = |deg: f32| [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
        let lum = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
        let noon = day_of(STAND_IN_SUN, STAND_IN_SUN);
        assert!(noon.iter().all(|v| (v - 1.0).abs() < 0.05), "the authored sun keeps the open sky: {noon:?}");
        let dusk = lum(day_of(up(4.0), STAND_IN_SUN));
        let night = lum(day_of(up(-30.0), STAND_IN_SUN));
        assert!(dusk < 1.0 && dusk > night, "dusk {dusk}, night {night}");
        assert!(night > 0.0 && night < 0.1, "a night is dark but its shade reads: {night}");
        note_day([0.5; 3]);
        assert!((sky_light()[0] - OPEN_SKY[0] * 0.5).abs() < 1e-6);
        note_day([1.0; 3]);
    }
}
