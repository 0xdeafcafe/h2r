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

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;

/// The bytes of an NV12 frame `size` pixels wide and high (both even):
/// the plane of luma, then the interleaved chroma at half the width and
/// height.
pub const fn nv12_len(size: (u32, u32)) -> usize {
    (size.0 as usize * size.1 as usize) * 3 / 2
}

fn luma(p: [f32; 3]) -> f32 {
    KR * p[0] + (1.0 - KR - KB) * p[1] + KB * p[2]
}

fn code(v: f32, lo: f32, hi: f32) -> u8 {
    (v + 0.5).floor().clamp(lo, hi) as u8
}

/// `rgba` (tightly packed rows, `size` pixels) as NV12 of its even
/// top-left part, `(w & !1, h & !1)`, which is what 4:2:0 needs.
pub fn reference(size: (u32, u32), rgba: &[u8]) -> Vec<u8> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (ow, oh) = (w & !1, h & !1);
    assert!(rgba.len() >= w * h * 4, "nv12::reference: {} bytes for {w}x{h}", rgba.len());
    let px = |x: usize, y: usize| {
        let at = (y * w + x) * 4;
        [rgba[at] as f32 / 255.0, rgba[at + 1] as f32 / 255.0, rgba[at + 2] as f32 / 255.0]
    };
    let mut out = vec![0u8; ow * oh * 3 / 2];
    for y in 0..oh {
        for x in 0..ow {
            out[y * ow + x] = code(16.0 + 219.0 * luma(px(x, y)), 16.0, 235.0);
        }
    }
    for by in 0..oh / 2 {
        for bx in 0..ow / 2 {
            let mut mean = [0.0f32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = px(bx * 2 + dx, by * 2 + dy);
                for c in 0..3 {
                    mean[c] += p[c];
                }
            }
            let mean = mean.map(|v| v * 0.25);
            let y = luma(mean);
            let at = ow * oh + by * ow + bx * 2;
            out[at] = code(128.0 + 224.0 * (mean[2] - y) / (2.0 * (1.0 - KB)), 16.0, 240.0);
            out[at + 1] = code(128.0 + 224.0 * (mean[0] - y) / (2.0 * (1.0 - KR)), 16.0, 240.0);
        }
    }
    out
}

/// The compute pass: an `Rgba8Unorm` texture to an NV12 storage buffer.
#[cfg(feature = "gpu")]
pub struct Nv12Pass {
    pipeline: wgpu::ComputePipeline,
    params: Option<((u32, u32), wgpu::Buffer)>,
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

    /// Converts `src` (`Rgba8Unorm`, `size` pixels) and submits the pass.
    /// The buffer holds [`nv12_len`] of `(w, h & !1)` bytes once the queue
    /// reaches it; the next call overwrites it, which queue order makes
    /// safe after a copy submitted in between.
    pub fn convert(
        &mut self,
        ctx: &crate::GfxContext,
        src: &wgpu::Texture,
        size: (u32, u32),
    ) -> Result<(&wgpu::Buffer, u64), String> {
        if !Self::supports(size) {
            return Err(format!("{}x{} is not an NV12 size the pass writes", size.0, size.1));
        }
        let device = &ctx.device;
        let even = (size.0, size.1 & !1);
        let bytes = nv12_len(even) as u64;
        if self.params.as_ref().is_none_or(|(s, _)| *s != even) {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("eye NV12 size"),
                size: 8,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut raw = [0u8; 8];
            raw[..4].copy_from_slice(&even.0.to_le_bytes());
            raw[4..].copy_from_slice(&even.1.to_le_bytes());
            ctx.queue.write_buffer(&buffer, 0, &raw);
            self.params = Some((even, buffer));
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

    /// Needs a GPU adapter (`GfxContext::headless`); without one the test
    /// returns early, as the readback tests do.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_gpu_pass_matches_the_reference_within_one_code() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        // A frame with ramps and noise, an odd height to crop.
        let size = (68u32, 37u32);
        let mut seed = 12345u32;
        let rgba: Vec<u8> = (0..size.0 * size.1)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let (x, y) = (i % size.0, i / size.0);
                let n = (seed >> 24) as u8;
                [(x * 255 / size.0) as u8, (y * 255 / size.1) as u8, if x < 20 { n } else { 255 - n }, 255]
            })
            .collect();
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
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
            wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        );
        let mut pass = Nv12Pass::new(&ctx.device);
        let (buffer, bytes) = pass.convert(&ctx, &texture, size).expect("converts");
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
        let got = staging.slice(..).get_mapped_range().expect("mapped").to_vec();
        let want = reference(size, &rgba);
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "the GPU's NV12 is {worst} codes from the reference");
    }
}
