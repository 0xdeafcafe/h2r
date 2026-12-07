//! An IOSurface-backed NV12 picture's planes as wgpu textures, for the eye
//! stream's zero-copy route (docs/extensions/game/vr-head-look.md,
//! "Latency"): the NV12 pass copies its rows into them on the GPU
//! ([`crate::nv12::Nv12Pass::convert_into`]) and VideoToolbox encodes the
//! same IOSurface, so no picture crosses the CPU.
//!
//! Each plane is a Metal texture over the surface
//! (`newTextureWithDescriptor:iosurface:plane:`), wrapped for wgpu through
//! its Metal HAL. Only a Metal device with unified memory takes it (Apple
//! silicon): a managed texture on a discrete GPU would need a blit to the
//! surface, which is what the readback already is.

use crate::nv12::{Depth, Nv12Planes};
use crate::readback::IoSurface;

/// `surface`'s two planes, `size` pixels (even sides) at `depth`, as
/// textures the queue can copy into: `R8Unorm` and `Rg8Unorm` for NV12,
/// `R16Uint` and `Rg16Uint` for P010 (the copy moves the samples' bytes as
/// they are, so a uint view needs no 16-bit norm feature). An error (and
/// the caller keeps the readback) when the device is not Metal with
/// unified memory, or Metal refuses a plane.
///
/// # Safety
///
/// `surface` is a live IOSurfaceRef of a two-plane 4:2:0 picture of `size`
/// at `depth` (NV12 `'420v'` for eight bits, P010 `'x420'` for ten), kept
/// alive by the caller until the GPU work that writes the textures is done.
pub unsafe fn nv12_planes(device: &wgpu::Device, surface: IoSurface, size: (u32, u32), depth: Depth) -> Result<Nv12Planes, String> {
    use objc2_metal::{MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
    let (w, h) = size;
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
        return Err(format!("NV12 planes of {w}x{h}"));
    }
    // SAFETY: the HAL device is used for the two texture calls below and
    // not kept.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }.ok_or("the device is not Metal")?;
    let metal = hal.raw_device();
    if !metal.hasUnifiedMemory() {
        return Err("the Metal device has no unified memory".to_owned());
    }
    // SAFETY: the caller's contract: a live IOSurfaceRef.
    let io: &objc2_io_surface::IOSurfaceRef = unsafe { surface.0.cast::<objc2_io_surface::IOSurfaceRef>().as_ref() };
    let plane = |format: MTLPixelFormat, wgpu_format: wgpu::TextureFormat, index: usize, (pw, ph): (u32, u32)| -> Result<wgpu::Texture, String> {
        // SAFETY: plain descriptor setup and a texture over the caller's surface.
        let raw = unsafe {
            let desc = MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(format, pw as usize, ph as usize, false);
            desc.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite | MTLTextureUsage::RenderTarget);
            desc.setStorageMode(MTLStorageMode::Shared);
            metal.newTextureWithDescriptor_iosurface_plane(&desc, io, index)
        }
        .ok_or_else(|| format!("Metal made no texture for plane {index} ({pw}x{ph})"))?;
        // SAFETY: the texture is this device's, 2D, one layer and level, of
        // the format and size given; its contents are written whole by the
        // copy before anything reads them.
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                raw,
                wgpu_format,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent { width: pw, height: ph, depth: 1 },
                None,
            )
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("eye NV12 surface plane"),
            size: wgpu::Extent3d { width: pw, height: ph, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu_format,
            usage: wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        };
        // SAFETY: made on this device to `desc`; uninitialised is the
        // truth for wgpu's tracker (the copy writes it whole).
        Ok(unsafe { device.create_texture_from_hal::<wgpu::hal::api::Metal>(hal_texture, &desc, wgpu::TextureUses::UNINITIALIZED) })
    };
    let [(luma_mtl, luma_wgpu), (chroma_mtl, chroma_wgpu)] = match depth {
        Depth::Eight => [(MTLPixelFormat::R8Unorm, wgpu::TextureFormat::R8Unorm), (MTLPixelFormat::RG8Unorm, wgpu::TextureFormat::Rg8Unorm)],
        Depth::Ten => [(MTLPixelFormat::R16Uint, wgpu::TextureFormat::R16Uint), (MTLPixelFormat::RG16Uint, wgpu::TextureFormat::Rg16Uint)],
    };
    let luma = plane(luma_mtl, luma_wgpu, 0, (w, h))?;
    let chroma = plane(chroma_mtl, chroma_wgpu, 1, (w / 2, h / 2))?;
    Ok(Nv12Planes { luma, chroma, size, depth })
}
