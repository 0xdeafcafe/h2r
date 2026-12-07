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
    assert!(rgba.len() >= w * h * 4, "nv12::reference: {} bytes for {w}x{h}", rgba.len());
    let px = |x: u32, y: u32| {
        let at = (y as usize * w + x as usize) * 4;
        [rgba[at] as f32 / 255.0, rgba[at + 1] as f32 / 255.0, rgba[at + 2] as f32 / 255.0]
    };
    convert((size.0 & !1, size.1 & !1), px)
}

/// `rgba`, the drawn side-by-side frame of [`Warp::src_size`], warped to
/// the encoded frame ([`Warp::out_size`], foveated encoding) as NV12:
/// what the compute pass makes of it, and the encoder's route for an
/// immersive frame read as RGBA.
pub fn reference_warped(warp: &Warp, rgba: &[u8]) -> Vec<u8> {
    let (w, h) = warp.src_size();
    assert!(rgba.len() >= (w * h * 4) as usize, "nv12::reference_warped: {} bytes for {w}x{h}", rgba.len());
    let out = warp.out_size();
    convert((out.0 & !1, out.1 & !1), |x, y| warp.sample(rgba, x, y))
}

/// NV12 of an `(ow, oh)` frame (both even) whose pixel `(x, y)` is
/// `px(x, y)`, 0..1 per channel.
fn convert(size: (u32, u32), px: impl Fn(u32, u32) -> [f32; 3]) -> Vec<u8> {
    let (ow, oh) = (size.0 as usize, size.1 as usize);
    let mut out = vec![0u8; ow * oh * 3 / 2];
    let mut rows = vec![[0.0f32; 3]; ow * 2];
    for by in 0..oh / 2 {
        for dy in 0..2 {
            let y = by * 2 + dy;
            for x in 0..ow {
                let p = px(x as u32, y as u32);
                rows[dy * ow + x] = p;
                out[y * ow + x] = code(16.0 + 219.0 * luma(p), 16.0, 235.0);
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
            out[at] = code(128.0 + 224.0 * (mean[2] - y) / (2.0 * (1.0 - KB)), 16.0, 240.0);
            out[at + 1] = code(128.0 + 224.0 * (mean[0] - y) / (2.0 * (1.0 - KR)), 16.0, 240.0);
        }
    }
    out
}

/// The two planes of an NV12 picture as textures the pass copies into
/// ([`Nv12Pass::convert_into`]): `luma` is `R8Unorm` at `size`, `chroma`
/// `Rg8Unorm` at half of it (Cb in red, Cr in green: NV12's byte order).
/// On macOS they are an encoder pool buffer's IOSurface planes
/// ([`crate::surface::nv12_planes`]), so the encoder reads what the GPU
/// wrote with no copy through the CPU.
#[cfg(feature = "gpu")]
pub struct Nv12Planes {
    pub luma: wgpu::Texture,
    pub chroma: wgpu::Texture,
    pub size: (u32, u32),
}

/// The compute pass: an `Rgba8Unorm` texture to an NV12 storage buffer.
#[cfg(feature = "gpu")]
pub struct Nv12Pass {
    pipeline: wgpu::ComputePipeline,
    params: Option<([u8; 64], wgpu::Buffer)>,
    /// The tight output [`Self::convert`] answers with, and the pitched
    /// one (rows at the copy alignment) [`Self::convert_into`] copies the
    /// planes from; each with its size in bytes.
    out: Option<(u64, wgpu::Buffer)>,
    pitched: Option<(u64, wgpu::Buffer)>,
}

/// The row pitch, in bytes, of the pitched output for an NV12 picture
/// `width` pixels wide: each luma row and each chroma row (`width` bytes
/// of Cb, Cr pairs) starts at a multiple of wgpu's copy alignment, so the
/// buffer copies straight into the planes' textures.
#[cfg(feature = "gpu")]
pub fn pitch(width: u32) -> u32 {
    width.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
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
        Self { pipeline, params: None, out: None, pitched: None }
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
    ) -> Result<(&wgpu::Buffer, u64), String> {
        let even = Self::check(src, warp)?;
        let bytes = nv12_len(even) as u64;
        let encoder = self.record(ctx, src, warp, None)?;
        ctx.queue.submit([encoder.finish()]);
        Ok((&self.out.as_ref().expect("recorded").1, bytes))
    }

    /// [`Self::convert`] straight into `planes` (the zero-copy eye
    /// stream): the pass writes rows at the copy pitch ([`pitch`]) and
    /// the same submission copies them into the two plane textures, so
    /// nothing is mapped or read back. `planes` must be the warp's
    /// [`Warp::out_size`]. The planes hold the picture once the
    /// submission is done (`Queue::on_submitted_work_done`).
    pub fn convert_into(
        &mut self,
        ctx: &crate::GfxContext,
        src: &wgpu::Texture,
        warp: &Warp,
        planes: &Nv12Planes,
    ) -> Result<(), String> {
        let even = Self::check(src, warp)?;
        if planes.size != even {
            return Err(format!("{}x{} planes for a {}x{} picture", planes.size.0, planes.size.1, even.0, even.1));
        }
        let row = pitch(even.0);
        let mut encoder = self.record(ctx, src, warp, Some(row))?;
        let buffer = &self.pitched.as_ref().expect("recorded").1;
        let (w, h) = even;
        for (texture, offset, extent) in [
            (&planes.luma, 0u64, (w, h)),
            (&planes.chroma, u64::from(row) * u64::from(h), (w / 2, h / 2)),
        ] {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(row), rows_per_image: Some(extent.1) },
                },
                texture.as_image_copy(),
                wgpu::Extent3d { width: extent.0, height: extent.1, depth_or_array_layers: 1 },
            );
        }
        ctx.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// The warp's even output size, or why the pass cannot write it from `src`.
    fn check(src: &wgpu::Texture, warp: &Warp) -> Result<(u32, u32), String> {
        let even = warp.out_size();
        if !Self::supports(even) || even.1 % 2 != 0 {
            return Err(format!("{}x{} is not an NV12 size the pass writes", even.0, even.1));
        }
        let (have, need) = ((src.width(), src.height()), warp.src_size());
        if warp.render.0 == 0 || warp.render.1 == 0 || have.0 < need.0 || have.1 < need.1 {
            return Err(format!("the warp reads {}x{} of a {}x{} texture", need.0, need.1, have.0, have.1));
        }
        Ok(even)
    }

    /// Records the pass into a new encoder: into the tight output, or with
    /// `pitch` (bytes, a multiple of 4) into the pitched one.
    fn record(
        &mut self,
        ctx: &crate::GfxContext,
        src: &wgpu::Texture,
        warp: &Warp,
        pitch: Option<u32>,
    ) -> Result<wgpu::CommandEncoder, String> {
        let even = Self::check(src, warp)?;
        let device = &ctx.device;
        let mut uniform = warp.uniform();
        // `Params.row_words`: 0 is tight rows.
        uniform[24..28].copy_from_slice(&(pitch.unwrap_or(0) / 4).to_le_bytes());
        match &mut self.params {
            Some((was, buffer)) if *was != uniform => {
                ctx.queue.write_buffer(buffer, 0, &uniform);
                *was = uniform;
            }
            Some(_) => {}
            None => {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("eye NV12 warp"),
                    size: uniform.len() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                ctx.queue.write_buffer(&buffer, 0, &uniform);
                self.params = Some((uniform, buffer));
            }
        }
        let (slot, bytes) = match pitch {
            Some(row) => (&mut self.pitched, u64::from(row) * u64::from(even.1) * 3 / 2),
            None => (&mut self.out, nv12_len(even) as u64),
        };
        if slot.as_ref().is_none_or(|(b, _)| *b != bytes) {
            *slot = Some((
                bytes,
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("eye NV12"),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
            ));
        }
        let out = &slot.as_ref().expect("just made").1;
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
        Ok(encoder)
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
    fn gpu_pass(ctx: &crate::GfxContext, size: (u32, u32), rgba: &[u8], warp: &Warp) -> Vec<u8> {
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
        let (buffer, bytes) = pass.convert(ctx, &texture, warp).expect("converts");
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
        let got = gpu_pass(&ctx, size, &rgba, &Warp::none(size));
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
        let got = gpu_pass(&ctx, warp.src_size(), &rgba, &warp);
        let want = reference_warped(&warp, &rgba);
        assert_eq!(got.len(), want.len());
        let worst = got.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 1, "the GPU's warped NV12 is {worst} codes from the reference");
    }

    /// One plane texture read back as tight rows.
    #[cfg(feature = "gpu")]
    fn plane_rows(ctx: &crate::GfxContext, texture: &wgpu::Texture, bytes_per_pixel: u32) -> Vec<u8> {
        let size = (texture.width(), texture.height());
        crate::readback::read_texture(ctx, texture, wgpu::TextureAspect::All, bytes_per_pixel, size)
    }

    /// The zero-copy route writes the same NV12 into the two plane
    /// textures as the tight buffer holds, at a width whose rows are not a
    /// multiple of the copy alignment (the pitched rows are cut back to it),
    /// and the tight route still answers the same bytes after it.
    #[cfg(feature = "gpu")]
    #[test]
    fn convert_into_planes_matches_the_tight_buffer() {
        let Ok(ctx) = crate::GfxContext::headless() else { return };
        let encoded = (100u32, 72u32);
        let [rw, rh] = crate::foveation::render_extent([encoded.0, encoded.1]);
        let warp = Warp::new((rw, rh), encoded);
        let rgba = noisy(warp.src_size());
        let want = gpu_pass(&ctx, warp.src_size(), &rgba, &warp);
        let out = warp.out_size();
        assert_ne!(pitch(out.0), out.0, "the test wants padded rows");
        let plane = |format, size: (u32, u32)| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("nv12 plane test"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let planes = Nv12Planes {
            luma: plane(wgpu::TextureFormat::R8Unorm, out),
            chroma: plane(wgpu::TextureFormat::Rg8Unorm, (out.0 / 2, out.1 / 2)),
            size: out,
        };
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nv12 test"),
            size: wgpu::Extent3d { width: warp.src_size().0, height: warp.src_size().1, depth_or_array_layers: 1 },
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
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(warp.src_size().0 * 4), rows_per_image: Some(warp.src_size().1) },
            wgpu::Extent3d { width: warp.src_size().0, height: warp.src_size().1, depth_or_array_layers: 1 },
        );
        let mut pass = Nv12Pass::new(&ctx.device);
        pass.convert_into(&ctx, &texture, &warp, &planes).expect("converts into the planes");
        let mut got = plane_rows(&ctx, &planes.luma, 1);
        got.extend(plane_rows(&ctx, &planes.chroma, 2));
        assert_eq!(got, want, "the planes hold the tight buffer's bytes");
        let wrong = Nv12Planes { size: (out.0 + 4, out.1), ..planes };
        assert!(pass.convert_into(&ctx, &texture, &warp, &wrong).is_err(), "planes of another size are refused");
        // The tight route after a pitched one: the row pitch goes back to 0.
        let (buffer, bytes) = pass.convert(&ctx, &texture, &warp).expect("converts");
        assert_eq!(read_buffer(&ctx, buffer, bytes), want, "the tight rows after a pitched pass");
    }

    #[cfg(feature = "gpu")]
    fn read_buffer(ctx: &crate::GfxContext, buffer: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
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
}

