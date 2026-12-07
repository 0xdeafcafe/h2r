//! RGBA8 to NV12 for the eye stream's sidecar (docs/extensions/game/vr-head-look.md,
//! "The eye stream"): the planar-luma, interleaved-chroma layout the
//! encoder takes, at 1.5 bytes a pixel against RGBA's 4.
//!
//! The maths is what the sidecar's scaler did with
//! `scale=in_range=full:out_range=tv:out_color_matrix=bt709,format=nv12`:
//! the RGBA bytes are full-range values used as they are (the sRGB
//! encoding is the stream's transfer, not undone), the BT.709 matrix
//! (Kr 0.2126, Kb 0.0722) takes them to Y 16..235 and Cb, Cr 16..240, and
//! each 2x2 block's chroma comes from the block's mean colour.
//!
//! [`reference`] is the CPU version (the encoder's route for a frame that
//! arrives as RGBA, and what the GPU pass is tested against);
//! [`Nv12Pass`] is the compute pass, whose output is read back in place
//! of the RGBA texture.
//!
//! The pass reads its source through a [`Warp`] (foveated encoding,
//! [`crate::foveation`]): each output pixel is its warped source position,
//! sampled bilinearly from the drawn eyes, so the eyes are squeezed to
//! the encoded size in the same pass. [`reference_warped`] is its CPU
//! version; [`Warp::none`] reads each pixel where it is.

use crate::foveation::Warp;

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;

/// The sample depth of the planar 4:2:0 frame the pass writes: `Eight` is
/// NV12 (one byte a sample, Y 16..235, UV 16..240), `Ten` is P010 (a
/// little-endian `u16` a sample with the 10-bit code in its top bits: Y
/// 64..940 and UV 64..960, then `<< 6`), the Main10 stream's input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Depth {
    #[default]
    Eight,
    Ten,
}

impl Depth {
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Depth::Eight => 1,
            Depth::Ten => 2,
        }
    }
}

/// The bytes of a frame `size` pixels wide and high (both even) at
/// `depth`: [`nv12_len`] for eight bits, twice that for ten.
pub const fn frame_len(size: (u32, u32), depth: Depth) -> usize {
    nv12_len(size) * depth.bytes_per_sample()
}

/// The bytes of an NV12 frame `size` pixels wide and high (both even):
/// the plane of luma, then the interleaved chroma at half the width and
/// height.
pub const fn nv12_len(size: (u32, u32)) -> usize {
    (size.0 as usize * size.1 as usize) * 3 / 2
}

fn luma(p: [f32; 3]) -> f32 {
    KR * p[0] + (1.0 - KR - KB) * p[1] + KB * p[2]
}

/// `rgba` (tightly packed rows, `size` pixels) as NV12 of its even
/// top-left part, `(w & !1, h & !1)`, which is what 4:2:0 needs.
pub fn reference(size: (u32, u32), rgba: &[u8]) -> Vec<u8> {
    reference_at(size, rgba, Depth::Eight)
}

/// [`reference`] at `depth` (P010 for [`Depth::Ten`]).
pub fn reference_at(size: (u32, u32), rgba: &[u8], depth: Depth) -> Vec<u8> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    assert!(rgba.len() >= w * h * 4, "nv12::reference: {} bytes for {w}x{h}", rgba.len());
    let px = |x: u32, y: u32| {
        let at = (y as usize * w + x as usize) * 4;
        [rgba[at] as f32 / 255.0, rgba[at + 1] as f32 / 255.0, rgba[at + 2] as f32 / 255.0]
    };
    convert((size.0 & !1, size.1 & !1), depth, px)
}

/// `rgba`, the drawn side-by-side frame of [`Warp::src_size`], warped to
/// the encoded frame ([`Warp::out_size`], foveated encoding) as NV12:
/// what the compute pass makes of it, and the encoder's route for an
/// immersive frame read as RGBA.
pub fn reference_warped(warp: &Warp, rgba: &[u8]) -> Vec<u8> {
    reference_warped_at(warp, rgba, Depth::Eight)
}

/// [`reference_warped`] at `depth`.
pub fn reference_warped_at(warp: &Warp, rgba: &[u8], depth: Depth) -> Vec<u8> {
    let (w, h) = warp.src_size();
    assert!(rgba.len() >= (w * h * 4) as usize, "nv12::reference_warped: {} bytes for {w}x{h}", rgba.len());
    let out = warp.out_size();
    convert((out.0 & !1, out.1 & !1), depth, |x, y| warp.sample(rgba, x, y))
}

/// The frame of an `(ow, oh)` picture (both even) whose pixel `(x, y)` is
/// `px(x, y)`, 0..1 per channel, at `depth`. The ten-bit codes are the
/// eight-bit ranges times four (Y 64..940, UV 64..960), written as
/// `code << 6` in a little-endian `u16`.
fn convert(size: (u32, u32), depth: Depth, px: impl Fn(u32, u32) -> [f32; 3]) -> Vec<u8> {
    let (ow, oh) = (size.0 as usize, size.1 as usize);
    let scale = match depth {
        Depth::Eight => 1.0f32,
        Depth::Ten => 4.0,
    };
    let put = |out: &mut [u8], at: usize, v: f32, lo: f32, hi: f32| {
        let code = (v * scale + 0.5).floor().clamp(lo * scale, hi * scale);
        match depth {
            Depth::Eight => out[at] = code as u8,
            Depth::Ten => out[at * 2..at * 2 + 2].copy_from_slice(&((code as u16) << 6).to_le_bytes()),
        }
    };
    let mut out = vec![0u8; frame_len((ow as u32, oh as u32), depth)];
    let mut rows = vec![[0.0f32; 3]; ow * 2];
    for by in 0..oh / 2 {
        for dy in 0..2 {
            let y = by * 2 + dy;
            for x in 0..ow {
                let p = px(x as u32, y as u32);
                rows[dy * ow + x] = p;
                put(&mut out, y * ow + x, 16.0 + 219.0 * luma(p), 16.0, 235.0);
            }
        }
        for bx in 0..ow / 2 {
            let mut mean = [0.0f32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = rows[dy * ow + bx * 2 + dx];
                for c in 0..3 {
                    mean[c] += p[c];
                }
            }
            let mean = mean.map(|v| v * 0.25);
            let y = luma(mean);
            let at = ow * oh + by * ow + bx * 2;
            put(&mut out, at, 128.0 + 224.0 * (mean[2] - y) / (2.0 * (1.0 - KB)), 16.0, 240.0);
            put(&mut out, at + 1, 128.0 + 224.0 * (mean[0] - y) / (2.0 * (1.0 - KR)), 16.0, 240.0);
        }
    }
    out
}

/// The compute pass: an `Rgba8Unorm` texture to an NV12 storage buffer.
#[cfg(feature = "gpu")]
pub struct Nv12Pass {
    pipeline: wgpu::ComputePipeline,
    params: Option<([u8; 80], wgpu::Buffer)>,
    out: Option<(u64, wgpu::Buffer)>,
}

#[cfg(feature = "gpu")]
impl Nv12Pass {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("eye NV12"),
            source: wgpu::ShaderSource::Wgsl(include_str!("nv12.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("eye NV12"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, params: None, out: None }
    }

    /// Whether `size` can go through the pass: the shader writes words of
    /// four luma bytes, so the width is a multiple of four (two eyes of
    /// an even width are); an odd last row is cropped.
    pub fn supports(size: (u32, u32)) -> bool {
        size.0 > 0 && size.0 % 4 == 0 && size.1 >= 2
    }

    /// Converts `src` (`Rgba8Unorm`, at least the warp's
    /// [`Warp::src_size`]) to NV12 of the warp's [`Warp::out_size`] and
    /// submits the pass. The buffer holds [`nv12_len`] of the output's
    /// bytes once the queue reaches it; the next call overwrites it, which
    /// queue order makes safe after a copy submitted in between.
    pub fn convert(
        &mut self,
        ctx: &crate::GfxContext,
        src: &wgpu::Texture,
        warp: &Warp,
        depth: Depth,
    ) -> Result<(&wgpu::Buffer, u64), String> {
        let even = warp.out_size();
        if !Self::supports(even) || even.1 % 2 != 0 {
            return Err(format!("{}x{} is not an NV12 size the pass writes", even.0, even.1));
        }
        let (have, need) = ((src.width(), src.height()), warp.src_size());
        if warp.render.0 == 0 || warp.render.1 == 0 || have.0 < need.0 || have.1 < need.1 {
            return Err(format!("the warp reads {}x{} of a {}x{} texture", need.0, need.1, have.0, have.1));
        }
        let device = &ctx.device;
        let bytes = frame_len(even, depth) as u64;
        let mut uniform = warp.uniform();
        // `Params.ten`: 1 writes P010.
        uniform[32..36].copy_from_slice(&u32::from(depth == Depth::Ten).to_le_bytes());
        if self.params.as_ref().is_none_or(|(u, _)| *u != uniform) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("eye NV12 warp"),
                size: uniform.len() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            ctx.queue.write_buffer(&buffer, 0, &uniform);
            self.params = Some((uniform, buffer));
        }
        if self.out.as_ref().is_none_or(|(b, _)| *b != bytes) {
            self.out = Some((
                bytes,
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("eye NV12"),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
            ));
        }
        let out = &self.out.as_ref().expect("just made").1;
        let params = &self.params.as_ref().expect("just made").1;
        let view = src.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("eye NV12"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: params.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((even.0 / 4).div_ceil(16), (even.1 / 2).div_ceil(8), 1);
        }
        ctx.queue.submit([encoder.finish()]);
        Ok((out, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(size: (u32, u32), px: [u8; 3]) -> Vec<u8> {
        (0..size.0 * size.1).flat_map(|_| [px[0], px[1], px[2], 255]).collect()
    }

    #[test]
    fn the_reference_maps_the_primaries_to_bt709_limited_range() {
        // (rgb, [Y, U, V]): BT.709 limited range, rounded.
        for (rgb, want) in [
            ([0, 0, 0], [16, 128, 128]),
            ([255, 255, 255], [235, 128, 128]),
            ([255, 0, 0], [63, 102, 240]),
            ([0, 255, 0], [173, 42, 26]),
            ([0, 0, 255], [32, 240, 118]),
        ] {
            let out = reference((4, 2), &flat((4, 2), rgb));
            assert_eq!(out.len(), nv12_len((4, 2)));
            assert_eq!(&out[..8], &[want[0]; 8], "luma of {rgb:?}");
            assert_eq!(&out[8..12], &[want[1], want[2], want[1], want[2]], "chroma of {rgb:?}");
        }
    }

    #[test]
    fn chroma_is_the_mean_of_the_two_by_two_block() {
        // Left column red, right column blue: the block's mean is (0.5, 0, 0.5).
        let rgba: Vec<u8> = [[255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255], [0, 0, 255, 255]].concat();
        let out = reference((2, 2), &rgba);
        assert_eq!(&out[..2], &[63, 32], "luma is per pixel");
        let y = 0.0722f32 * 0.5 + 0.2126 * 0.5;
        let u = (128.0 + 224.0 * (0.5 - y) / (2.0 * (1.0 - 0.0722)) + 0.5).floor() as u8;
        let v = (128.0 + 224.0 * (0.5 - y) / (2.0 * (1.0 - 0.2126)) + 0.5).floor() as u8;
        assert_eq!(&out[4..6], &[u, v]);
    }

    #[test]
    fn an_odd_frame_is_cropped_to_even() {
        let out = reference((5, 3), &flat((5, 3), [10, 20, 30]));
        assert_eq!(out.len(), nv12_len((4, 2)));
    }

    /// A frame of `size` with ramps and noise: hard edges where the warp's
    /// bilinear weights matter.
    fn noisy(size: (u32, u32)) -> Vec<u8> {
        let mut seed = 12345u32;
        (0..size.0 * size.1)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let (x, y) = (i % size.0, i / size.0);
                let n = (seed >> 24) as u8;
                [(x * 255 / size.0) as u8, (y * 255 / size.1) as u8, if x % 34 < 20 { n } else { 255 - n }, 255]
            })
            .collect()
    }

    /// The stock warp's centre copies the drawn pixels: the encoded eye's
    /// middle luma is the drawn eye's, offset by half the size difference.
    #[test]
    fn the_warped_reference_keeps_the_centre_one_to_one() {
        let encoded = (64u32, 48u32);
        let [rw, rh] = crate::foveation::render_extent([encoded.0, encoded.1]);
        let warp = Warp::new((rw, rh), encoded);
        assert!(!warp.foveation.is_none());
        let rgba = noisy(warp.src_size());
        let out = reference_warped(&warp, &rgba);
        assert_eq!(out.len(), nv12_len(warp.out_size()));
        let flat = reference(warp.src_size(), &rgba);
        let (ow, sw) = (warp.out_size().0 as usize, warp.src_size().0 as usize);
        let (dx, dy) = (((rw - encoded.0) / 2) as usize, ((rh - encoded.1) / 2) as usize);
        for eye in 0..2 {
            for y in encoded.1 as usize / 2 - 4..encoded.1 as usize / 2 + 4 {
                for x in encoded.0 as usize / 2 - 4..encoded.0 as usize / 2 + 4 {
                    let got = out[y * ow + eye * encoded.0 as usize + x];
                    let want = flat[(y + dy) * sw + eye * rw as usize + x + dx];
                    assert!(got.abs_diff(want) <= 1, "eye {eye} ({x},{y}): {got} vs {want}");
                }
            }
        }
    }

    /// The pass's NV12 of `rgba` (a `size` texture) through `warp`. The
    /// GPU tests need an adapter (`GfxContext::headless`); without one they
    /// return early, as the readback tests do.
    #[cfg(feature = "gpu")]
    fn gpu_pass(ctx: &crate::GfxContext, size: (u32, u32), rgba: &[u8], warp: &Warp, depth: Depth) -> Vec<u8> {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nv12 test"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        ctx.queue.write_texture(
            texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
        let mut pass = Nv12Pass::new(&ctx.device);
        let (buffer, bytes) = pass.convert(ctx, &texture, warp, depth).expect("converts");
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nv12 test read"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes);
        ctx.queue.submit([enc.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        staging.slice(..).get_mapped_range().expect("mapped").to_vec()
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_pass_matches_the_reference_within_one_code() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        // An odd height to crop.
        let size = (68u32, 37u32);
        let rgba = noisy(size);
        let got = gpu_pass(&ctx, size, &rgba, &Warp::none(size), Depth::Eight);
        let want = reference(size, &rgba);
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "the GPU's NV12 is {worst} codes from the reference");
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_warp_matches_the_warped_reference_within_one_code() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let encoded = (100u32, 72u32);
        let [rw, rh] = crate::foveation::render_extent([encoded.0, encoded.1]);
        let warp = Warp::new((rw, rh), encoded);
        assert!(!warp.foveation.is_none());
        let rgba = noisy(warp.src_size());
        let got = gpu_pass(&ctx, warp.src_size(), &rgba, &warp, Depth::Eight);
        let want = reference_warped(&warp, &rgba);
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "the GPU's warped NV12 is {worst} codes from the reference");
    }

    /// An inset atlas: the warped eyes and the column of insets copied one
    /// to one, the GPU within a code of the reference.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_inset_atlas_matches_the_reference_within_one_code() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let warp = Warp::with_inset((72, 64), (40, 36), (24, 20));
        let rgba = noisy(warp.src_size());
        let got = gpu_pass(&ctx, warp.src_size(), &rgba, &warp, Depth::Eight);
        let want = reference_warped(&warp, &rgba);
        assert_eq!(want.len(), nv12_len(warp.out_size()));
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "the GPU's inset NV12 is {worst} codes from the reference");
    }

    /// The inset column's luma is the drawn inset's, texel for texel.
    #[test]
    fn the_reference_copies_the_insets_one_to_one() {
        let warp = Warp::with_inset((72, 64), (40, 36), (24, 20));
        let rgba = noisy(warp.src_size());
        let out = reference_warped(&warp, &rgba);
        let flat = reference(warp.src_size(), &rgba);
        let (ow, sw) = (warp.out_size().0 as usize, warp.src_size().0 as usize);
        for y in 0..40 {
            for x in 0..24 {
                assert_eq!(out[y * ow + 80 + x], flat[y * sw + 144 + x], "({x},{y})");
            }
        }
    }

    fn samples(bytes: &[u8]) -> Vec<u16> {
        bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()
    }

    /// P010 is the same frame at four times the codes in the top ten bits
    /// of each u16: black, white and the chroma extremes land on 64, 940
    /// and 960, and each 10-bit code is within 2 of four times the 8-bit one.
    #[test]
    fn the_ten_bit_reference_is_p010_of_the_same_colours() {
        let size = (68u32, 36u32);
        let rgba = noisy(size);
        let eight = reference(size, &rgba);
        let ten = reference_at(size, &rgba, Depth::Ten);
        assert_eq!(ten.len(), frame_len(size, Depth::Ten));
        assert_eq!(ten.len(), eight.len() * 2);
        for (i, (&t, &e)) in samples(&ten).iter().zip(&eight).enumerate() {
            assert_eq!(t & 0x3f, 0, "sample {i}: the low six bits are zero in P010");
            let code = i32::from(t >> 6);
            assert!((code - 4 * i32::from(e)).abs() <= 2, "sample {i}: {code} against 4 x {e}");
        }
        // (rgb, [Y, U, V]) in 10-bit codes.
        for (rgb, want) in [([0, 0, 0], [64, 512, 512]), ([255, 255, 255], [940, 512, 512]), ([0, 0, 255], [127, 960, 471])] {
            let out = samples(&reference_at((4, 2), &flat((4, 2), rgb), Depth::Ten));
            assert_eq!(out[0] >> 6, want[0], "luma of {rgb:?}");
            assert_eq!([out[8] >> 6, out[9] >> 6], [want[1], want[2]], "chroma of {rgb:?}");
        }
    }

    /// The point of ten bits: the 32 darkest greys, which 8-bit limited
    /// range squeezes onto fewer codes (bands), keep all their steps.
    #[test]
    fn a_dark_ramp_keeps_every_step_in_ten_bits() {
        let size = (32u32, 2u32);
        let rgba: Vec<u8> = (0..size.0 * size.1).flat_map(|i| [(i % 32) as u8; 3].into_iter().chain([255])).collect();
        let distinct = |mut v: Vec<u16>| {
            v.dedup();
            v.len()
        };
        let eight = distinct(reference(size, &rgba)[..32].iter().map(|&b| u16::from(b)).collect());
        let ten = distinct(samples(&reference_at(size, &rgba, Depth::Ten))[..32].to_vec());
        assert!(eight < 32, "{eight} codes for 32 greys in 8-bit limited range");
        assert_eq!(ten, 32);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_pass_in_ten_bits_matches_the_reference_within_two_codes() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let size = (68u32, 37u32);
        let rgba = noisy(size);
        let got = samples(&gpu_pass(&ctx, size, &rgba, &Warp::none(size), Depth::Ten));
        let want = samples(&reference_at(size, &rgba, Depth::Ten));
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| (a >> 6).abs_diff(b >> 6)).max().unwrap();
        assert!(worst <= 2, "the GPU's P010 is {worst} codes from the reference");
        assert!(got.iter().all(|s| s & 0x3f == 0), "the low six bits are zero");
        let encoded = (100u32, 72u32);
        let [rw, rh] = crate::foveation::render_extent([encoded.0, encoded.1]);
        let warp = Warp::new((rw, rh), encoded);
        let rgba = noisy(warp.src_size());
        let got = samples(&gpu_pass(&ctx, warp.src_size(), &rgba, &warp, Depth::Ten));
        let want = samples(&reference_warped_at(&warp, &rgba, Depth::Ten));
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| (a >> 6).abs_diff(b >> 6)).max().unwrap();
        assert!(worst <= 2, "the GPU's warped P010 is {worst} codes from the reference");
    }
}
