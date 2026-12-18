//! The view snapshot: the guest's colour copy `0x000352e0`, made on the GPU
//! (docs/engine/native-render/notes/2026-11-27-snapshot-slot.md).
//!
//! `0x000352e0(target, four)` copies the view's colour into a render
//! target (`-1`: target 19, `0x13`) through one or four stages. The
//! camouflage and hologram handlers (`0x00041cc0`, `0x000423c0`) call it at
//! the entry of their sorted entry, so a snapshot is taken in the view's
//! order at that entry, in slot 9 or 10, and holds every pixel drawn before
//! it. Its other callers (the water's `0x0003bea0`, `0x00025820`,
//! `0x0001c0d0`) take the same copy at their own place.
//!
//! [`Snapshots`] keeps one scratch texture per target copy, made again when
//! the extent or format changes, or writes a guest target's own colour
//! ([`Snapshots::into_target`]); [`ViewSnapshot::record`] downsamples the
//! colour into it before the pass that samples it. Every stage that
//! samples the snapshot binds [`ViewSnapshot::view`].
//!
//! [`ColourCopies`] is the full-size copy beside it: the water edge blend's
//! stages that sample the view's own target (id 5) read the bound colour as
//! the pass found it ([`ColourCopy::record`], a texture copy, no filter),
//! since an attachment cannot be sampled as it is drawn into.
//!
//! Both copies bind as layered peeks (`shaders::psh::PixelOptions::layered`,
//! docs/engine/native-render/stereo-single-pass.md): each has a `layers`
//! view, a `D2Array` of its one layer, or of two in a stereo run, where the
//! bound colour is the run's two-layer target and the copy a two-layer copy,
//! layer `n` the eye `n`'s colour.

use std::sync::{Arc, Mutex};

/// The guest's snapshot size at render scale 1 (engine texture 17,
/// `object_program::SCENE_COPY_SIZE`).
pub const GUEST_SIZE: (u32, u32) = crate::object_program::SCENE_COPY_SIZE;

/// The snapshot's size for a colour drawn at `size` whose guest surface is
/// `guest`: [`GUEST_SIZE`] times the render scale, at least one texel a
/// side.
pub fn extent(guest: (u32, u32), size: (u32, u32)) -> (u32, u32) {
    let side = |copy: u32, size: u32, guest: u32| -> u32 {
        ((u64::from(copy) * u64::from(size) + u64::from(guest.max(1)) / 2) / u64::from(guest.max(1))).max(1) as u32
    };
    (side(GUEST_SIZE.0, size.0, guest.0), side(GUEST_SIZE.1, size.1, guest.1))
}

/// One snapshot: the downsample of the colour `from` into `view`, to record
/// before the pass that samples it. Of a stereo run's two-layer colour it is
/// a two-layer snapshot, each layer the downsample of the eye's.
pub struct ViewSnapshot {
    pub from: wgpu::TextureView,
    pub view: wgpu::TextureView,
    /// `view` as a `D2Array` view of all its layers, for a stage that peeks
    /// it as a layered stage.
    pub layers: wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub extent: (u32, u32),
    /// A two-layer colour's eyes: each layer of `from` and of `view`, as
    /// single-layer views. Empty for a one-layer colour.
    eyes: Vec<(wgpu::TextureView, wgpu::TextureView)>,
    blitter: Arc<Mutex<Option<gfx::blit::Blitter>>>,
}

impl ViewSnapshot {
    /// Records the downsample into `encoder`: a linear read of the whole
    /// colour into the snapshot, [`Self::extent`] texels (the guest's
    /// four-stage copy averages the same neighbourhood), once per layer of
    /// a two-layer colour.
    pub fn record(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        let mut guard = self.blitter.lock().unwrap_or_else(|e| e.into_inner());
        let blitter = guard.get_or_insert_with(|| gfx::blit::Blitter::on_device(device));
        let one = [(self.from.clone(), self.view.clone())];
        let pairs = if self.eyes.is_empty() { &one[..] } else { &self.eyes[..] };
        for (from, to) in pairs {
            blitter.blit_on(
                device, encoder, from, to, self.format,
                gfx::blit::BlitOptions { linear: true, ..Default::default() },
            );
        }
    }
}

/// One scratch texture's views: its own, and as a `D2Array`.
struct Scratch {
    view: wgpu::TextureView,
    layers: wgpu::TextureView,
}

impl Scratch {
    fn new(device: &wgpu::Device, label: &str, size: wgpu::Extent3d, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> Self {
        let texture = gfx::texture_memory::SNAPSHOT.create(device, &wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let layers = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self { view: texture.create_view(&Default::default()), layers }
    }

    /// Whether the scratch is not of `size` and `format`.
    fn differs(&self, size: wgpu::Extent3d, format: wgpu::TextureFormat) -> bool {
        let t = self.view.texture();
        t.size() != size || t.format() != format
    }
}

/// The scratch slot of target copy `copy` for a colour of `layers` layers: a
/// stereo run's two-layer colour has its own, so a frame drawn per eye does
/// not make it again.
fn slot(copy: gfx::external::TargetCopy, layers: u32) -> usize {
    2 * usize::from(layers > 1)
        + match copy {
            gfx::external::TargetCopy::Reference => 0,
            gfx::external::TargetCopy::Display => 1,
        }
}

/// Layer `n` of `texture` as a single-layer 2D view.
fn layer_view(texture: &wgpu::Texture, n: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_array_layer: n,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

/// The snapshots' scratch textures, one per target copy (and one more each
/// for a stereo run's two-layer colour), and the downsample's pipeline.
#[derive(Default)]
pub struct Snapshots {
    scratch: [Option<Scratch>; 4],
    blitter: Arc<Mutex<Option<gfx::blit::Blitter>>>,
}

impl Snapshots {
    /// The snapshot of `color` (guest surface `guest`) for target copy
    /// `copy`: its scratch texture ([`extent`]), kept or made again, and
    /// the downsample to record ([`ViewSnapshot::record`]). A two-layer
    /// `color` (a stereo run's) gives a two-layer snapshot.
    pub fn take(
        &mut self, device: &wgpu::Device, color: &wgpu::TextureView, guest: (u32, u32), copy: gfx::external::TargetCopy,
    ) -> ViewSnapshot {
        let texture = color.texture();
        let format = texture.format();
        let count = texture.depth_or_array_layers();
        let extent = extent(guest, (texture.width(), texture.height()));
        let size = wgpu::Extent3d { width: extent.0, height: extent.1, depth_or_array_layers: count };
        let scratch = &mut self.scratch[slot(copy, count)];
        if scratch.as_ref().is_some_and(|s| s.differs(size, format)) {
            *scratch = None;
        }
        let made = scratch.get_or_insert_with(|| {
            // COPY_SRC: render.target reads it back (target_tap).
            Scratch::new(
                device, "native view snapshot", size, format,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            )
        });
        crate::target_tap::note_snapshot(&made.view);
        let eyes = if count > 1 {
            (0..count).map(|n| (layer_view(texture, n), layer_view(made.view.texture(), n))).collect()
        } else {
            Vec::new()
        };
        ViewSnapshot {
            from: color.clone(), view: made.view.clone(), layers: made.layers.clone(), format, extent, eyes,
            blitter: self.blitter.clone(),
        }
    }

    /// Records the part `region` (normalized `[x, y, w, h]`) of `from`, a
    /// single-layer 2D view, filtered linearly onto the whole of `to` (of
    /// `format`): the weapon screen's fan (`0x0002afa0`), which reads a
    /// window of the view into target `0x10`.
    pub fn region(
        &self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, from: &wgpu::TextureView, to: &wgpu::TextureView,
        format: wgpu::TextureFormat, region: [f32; 4],
    ) {
        let mut guard = self.blitter.lock().unwrap_or_else(|e| e.into_inner());
        let blitter = guard.get_or_insert_with(|| gfx::blit::Blitter::on_device(device));
        blitter.blit_on(device, encoder, from, to, format, gfx::blit::BlitOptions { linear: true, src_rect: region, ..Default::default() });
    }

    /// The snapshot of `color` into a guest render target's own colour
    /// `to` (of `format`) at its size: the copy a caller of `0x000352e0`
    /// makes into a target other samplers bind, such as `0x0003bea0`'s
    /// into the refraction target `0x16`. A two-layer `color` (a stereo
    /// run's) goes into a two-layer `to` (the target's layered peek), each
    /// eye's layer into its own; `layers` is then the peek's `D2Array` view.
    pub fn into_target(&self, color: &wgpu::TextureView, to: &wgpu::TextureView, format: wgpu::TextureFormat) -> ViewSnapshot {
        let t = to.texture();
        let layers = t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let source = color.texture();
        let count = source.depth_or_array_layers();
        assert!(
            count == 1 || t.depth_or_array_layers() == count,
            "a {count}-layer colour is copied into a target of {} layers",
            t.depth_or_array_layers(),
        );
        let eyes = if count > 1 { (0..count).map(|n| (layer_view(source, n), layer_view(t, n))).collect() } else { Vec::new() };
        ViewSnapshot {
            from: color.clone(), view: to.clone(), layers, format, extent: (t.width(), t.height()), eyes,
            blitter: self.blitter.clone(),
        }
    }
}

/// Whether `color` (`size` texels) can be copied: a single-sampled 2D
/// texture of that size that allows copies from it.
pub fn can_copy(color: &wgpu::TextureView, size: (u32, u32)) -> bool {
    can_copy_layers(color, size, 1)
}

/// [`can_copy`] for a colour of `layers` layers: one, or the two of a stereo
/// run's target, whose copy is a two-layer one.
pub fn can_copy_layers(color: &wgpu::TextureView, size: (u32, u32), layers: u32) -> bool {
    let texture = color.texture();
    texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
        && texture.dimension() == wgpu::TextureDimension::D2
        && texture.sample_count() == 1
        && texture.depth_or_array_layers() == layers
        && (texture.width(), texture.height()) == size
}

/// One full-size copy of the bound colour: `from` into `to` (`extent`),
/// to record before the pass; `view` is `to`'s, `layers` its `D2Array` view.
/// A stereo run's two-layer colour copies as two layers (`extent` counts
/// them), each the eye's.
pub struct ColourCopy {
    pub from: wgpu::Texture,
    pub to: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub layers: wgpu::TextureView,
    pub extent: wgpu::Extent3d,
}

impl ColourCopy {
    /// Records the copy into `encoder`.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_texture(self.from.as_image_copy(), self.to.as_image_copy(), self.extent);
    }
}

/// The full-size copies' scratch textures, one per target copy (and one
/// more each for a stereo run's two-layer colour).
#[derive(Default)]
pub struct ColourCopies {
    scratch: [Option<Scratch>; 4],
}

impl ColourCopies {
    /// The copy of `color` for target copy `copy`: its scratch texture, of
    /// `color`'s extent (its layers too) and format, kept or made again.
    pub fn take(&mut self, device: &wgpu::Device, color: &wgpu::TextureView, copy: gfx::external::TargetCopy) -> ColourCopy {
        let texture = color.texture();
        let extent = texture.size();
        let format = texture.format();
        let scratch = &mut self.scratch[slot(copy, extent.depth_or_array_layers)];
        if scratch.as_ref().is_some_and(|s| s.differs(extent, format)) {
            *scratch = None;
        }
        let made = scratch.get_or_insert_with(|| {
            Scratch::new(
                device, "native view colour copy", extent, format,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            )
        });
        ColourCopy { from: texture.clone(), to: made.view.texture().clone(), view: made.view.clone(), layers: made.layers.clone(), extent }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_is_the_guest_size_times_the_render_scale() {
        assert_eq!(extent((640, 480), (640, 480)), (320, 240));
        assert_eq!(extent((640, 480), (1280, 960)), (640, 480));
        assert_eq!(extent((640, 480), (1920, 1080)), (960, 540));
        assert_eq!(extent((640, 480), (1, 1)), (1, 1), "never empty");
    }

    /// The frame's colour is 8-bit and not sRGB, as retail's backbuffer: the
    /// hologram's `lerp(scene, 1 - scene, 0.3)` runs on gamma-encoded values.
    #[test]
    fn the_scene_colour_is_gamma_ldr_like_retail() {
        let f = crate::frame_graph::targets::COLOUR_FORMAT;
        assert_eq!(f, wgpu::TextureFormat::Rgba8Unorm);
        assert!(!f.is_srgb());
    }

    /// A camouflaged biped's layer 18 samples the snapshot of its entry:
    /// the colour drawn before it, downsampled, one per target copy and made
    /// again at another scale.
    #[test]
    fn a_camouflaged_biped_samples_the_snapshot() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut snapshots = Snapshots::default();
        let color = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color"),
            size: wgpu::Extent3d { width: 1280, height: 960, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color = color.create_view(&Default::default());
        let first = snapshots.take(&ctx.device, &color, (640, 480), gfx::external::TargetCopy::Reference);
        assert_eq!(first.extent, (640, 480));
        // Retail's copy is 8-bit and gamma-encoded as the backbuffer is: the
        // snapshot is the colour's own format, never an sRGB or float view.
        assert_eq!(first.view.texture().format(), wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!((first.view.texture().width(), first.view.texture().height()), (640, 480));
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        first.record(&ctx.device, &mut encoder);
        ctx.queue.submit([encoder.finish()]);
        let again = snapshots.take(&ctx.device, &color, (640, 480), gfx::external::TargetCopy::Reference);
        assert_eq!(again.view.texture(), first.view.texture(), "kept for the same copy and size");
        let display = snapshots.take(&ctx.device, &color, (640, 480), gfx::external::TargetCopy::Display);
        assert_ne!(display.view.texture(), first.view.texture(), "one per target copy");
        let other = snapshots.take(&ctx.device, &color, (1280, 960), gfx::external::TargetCopy::Reference);
        assert_eq!((other.view.texture().width(), other.view.texture().height()), (320, 240));
    }

    /// `0x0003bea0`'s copy into the refraction target: the bound colour,
    /// downsampled into the target's own colour at its size.
    #[test]
    fn the_refraction_copy_writes_the_targets_own_colour() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let texture = |size: (u32, u32), usage: wgpu::TextureUsages| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("color"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        // Written by the queue below, so a copy destination too.
        let color = texture((64, 32), wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let rgba: Vec<u8> = [200u8, 40, 10, 255].repeat(64 * 32);
        ctx.queue.write_texture(
            color.as_image_copy(), &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(64 * 4), rows_per_image: None },
            color.size(),
        );
        let target = texture((16, 8), wgpu::TextureUsages::COPY_SRC);
        let copy = Snapshots::default().into_target(&color.create_view(&Default::default()), &target.create_view(&Default::default()), target.format());
        assert_eq!(copy.extent, (16, 8), "the target's own size");
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        copy.record(&ctx.device, &mut encoder);
        ctx.queue.submit([encoder.finish()]);
        let read = gfx::readback::read_texture(&ctx, &target, wgpu::TextureAspect::All, 4, (16, 8));
        assert!(read.chunks(4).all(|p| p == [200, 40, 10, 255]), "every texel the colour's");
    }

    /// The water's colour copy is the bound colour at full size, one per
    /// target copy, made again when the colour's size changes; a colour
    /// that does not allow copies, or of another size, cannot be copied.
    #[test]
    fn the_colour_copy_is_full_size_and_one_per_target_copy() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let texture = |size: (u32, u32), usage: wgpu::TextureUsages| {
            ctx.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("color"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let color = texture((64, 32), wgpu::TextureUsages::COPY_SRC);
        assert!(can_copy(&color, (64, 32)));
        assert!(!can_copy(&color, (32, 32)), "another size");
        assert!(!can_copy(&texture((64, 32), wgpu::TextureUsages::empty()), (64, 32)), "no copies from it");
        let mut copies = ColourCopies::default();
        let first = copies.take(&ctx.device, &color, gfx::external::TargetCopy::Reference);
        assert_eq!((first.to.width(), first.to.height()), (64, 32));
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        first.record(&mut encoder);
        ctx.queue.submit([encoder.finish()]);
        assert_eq!(copies.take(&ctx.device, &color, gfx::external::TargetCopy::Reference).to, first.to, "kept");
        assert_ne!(copies.take(&ctx.device, &color, gfx::external::TargetCopy::Display).to, first.to, "one per target copy");
        let larger = texture((128, 64), wgpu::TextureUsages::COPY_SRC);
        assert_eq!(copies.take(&ctx.device, &larger, gfx::external::TargetCopy::Reference).to.width(), 128);
    }
}
