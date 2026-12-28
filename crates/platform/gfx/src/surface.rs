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

/// An RGBA8 IOSurface shared between processes: `render.picture`'s surface
/// transport (docs/apps/studio/game-view.md, "Frames"). The game makes a
/// pair ([`SharedSurface::create`]) and copies each frame into one; the
/// client opens the same surfaces by id ([`SharedSurface::lookup`]) and
/// samples them as textures ([`SharedSurface::texture`]), with no copy.
///
/// The surfaces are global (`kIOSurfaceIsGlobal`), so their 32-bit id is
/// enough to open them in another process. Apple has deprecated global
/// surfaces in favour of handing over a Mach port, which needs a Mach or
/// XPC channel Studio and the game do not have; a lookup that fails is the
/// client's cue to open a ring instead.
pub struct SharedSurface {
    surface: objc2_core_foundation::CFRetained<objc2_io_surface::IOSurfaceRef>,
    size: (u32, u32),
}

// SAFETY: an IOSurfaceRef is a thread-safe CoreFoundation object.
unsafe impl Send for SharedSurface {}
unsafe impl Sync for SharedSurface {}

impl std::fmt::Debug for SharedSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSurface").field("id", &self.id()).field("size", &self.size).finish()
    }
}

/// `'RGBA'`: the surfaces' pixel format, four bytes a pixel.
const FOURCC_RGBA: i32 = i32::from_be_bytes(*b"RGBA");

impl SharedSurface {
    /// A new global RGBA8 surface of `size` pixels.
    pub fn create(size: (u32, u32)) -> Result<SharedSurface, String> {
        use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFString, CFType};
        use objc2_io_surface as io;
        let (w, h) = size;
        if w == 0 || h == 0 || w > 16384 || h > 16384 {
            return Err(format!("a shared surface of {w}x{h}"));
        }
        // SAFETY: the keys are IOSurface's own constants.
        let keys = unsafe {
            [
                io::kIOSurfaceWidth,
                io::kIOSurfaceHeight,
                io::kIOSurfaceBytesPerElement,
                io::kIOSurfaceBytesPerRow,
                io::kIOSurfacePixelFormat,
                #[allow(deprecated)]
                io::kIOSurfaceIsGlobal,
            ]
        };
        // SAFETY: a key constant, read once.
        let row = io::IOSurfaceRef::align_property(unsafe { io::kIOSurfaceBytesPerRow }, w as usize * 4);
        let numbers = [
            CFNumber::new_i64(i64::from(w)),
            CFNumber::new_i64(i64::from(h)),
            CFNumber::new_i64(4),
            CFNumber::new_i64(row as i64),
            CFNumber::new_i32(FOURCC_RGBA),
        ];
        let mut values: Vec<&CFType> = numbers.iter().map(|n| -> &CFType { n }).collect();
        values.push(CFBoolean::new(true));
        let keys: Vec<&CFString> = keys.to_vec();
        let props = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
        // SAFETY: the properties are IOSurface keys with CFNumber and
        // CFBoolean values of the types IOSurfaceCreate documents.
        let surface = unsafe { io::IOSurfaceRef::new(props.as_opaque()) }
            .ok_or_else(|| format!("IOSurfaceCreate refused a {w}x{h} surface"))?;
        Ok(SharedSurface { surface, size })
    }

    /// Opens another process's global surface by its id and the size it
    /// says it has.
    pub fn lookup(id: u32, wanted: (u32, u32)) -> Result<SharedSurface, String> {
        let surface = objc2_io_surface::IOSurfaceRef::lookup(id)
            .ok_or_else(|| format!("no shared surface {id} (IOSurfaceLookup refused it)"))?;
        let size = (surface.width() as u32, surface.height() as u32);
        if surface.bytes_per_element() != 4 {
            return Err(format!("shared surface {id} has {} bytes a pixel, not 4", surface.bytes_per_element()));
        }
        if size != wanted {
            return Err(format!("shared surface {id} is {}x{}, not the {}x{} it was given as", size.0, size.1, wanted.0, wanted.1));
        }
        Ok(SharedSurface { surface, size })
    }

    /// Whether `device` can wrap shared surfaces ([`Self::texture`]): Metal
    /// with unified memory.
    pub fn supported(device: &wgpu::Device) -> Result<(), String> {
        use objc2_metal::MTLDevice;
        // SAFETY: the HAL device is only asked a property.
        let hal = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }.ok_or("the device is not Metal")?;
        if !hal.raw_device().hasUnifiedMemory() {
            return Err("the Metal device has no unified memory".to_owned());
        }
        Ok(())
    }

    /// The id another process opens it by.
    pub fn id(&self) -> u32 {
        self.surface.id()
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The surface as an `Rgba8Unorm` texture of `device` with `usage`
    /// (`COPY_DST` for the game's copy, `TEXTURE_BINDING` for a client's
    /// draw). An error when the device is not Metal with unified memory
    /// (a managed texture on a discrete GPU would need its own sync), or
    /// Metal refuses the surface.
    pub fn texture(&self, device: &wgpu::Device, label: &'static str, usage: wgpu::TextureUsages) -> Result<wgpu::Texture, String> {
        use objc2_metal::{MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
        let (w, h) = self.size;
        Self::supported(device)?;
        // SAFETY: the HAL device is used for the texture call below and
        // not kept.
        let hal = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }.ok_or("the device is not Metal")?;
        let metal = hal.raw_device();
        // SAFETY: plain descriptor setup and a texture over our own
        // retained surface (the texture retains it too).
        let raw = unsafe {
            let desc = MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(MTLPixelFormat::RGBA8Unorm, w as usize, h as usize, false);
            desc.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
            desc.setStorageMode(MTLStorageMode::Shared);
            metal.newTextureWithDescriptor_iosurface_plane(&desc, &self.surface, 0)
        }
        .ok_or_else(|| format!("Metal made no texture over shared surface {} ({w}x{h})", self.id()))?;
        // SAFETY: the texture is this device's, 2D, one layer and level, of
        // the format and size given.
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                raw,
                wgpu::TextureFormat::Rgba8Unorm,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent { width: w, height: h, depth: 1 },
                None,
            )
        };
        let desc = wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        };
        // SAFETY: made on this device to `desc`. The writer's copy writes
        // it whole before a frame is published; a reader samples only
        // published frames, so its contents are initialised for wgpu's
        // purposes (RESOURCE: no clear is inserted).
        let initial = if usage.contains(wgpu::TextureUsages::COPY_DST) {
            wgpu::TextureUses::UNINITIALIZED
        } else {
            wgpu::TextureUses::RESOURCE
        };
        Ok(unsafe { device.create_texture_from_hal::<wgpu::hal::api::Metal>(hal_texture, &desc, initial) })
    }

    /// The surface's pixels on the CPU, tightly packed RGBA8 rows (a still
    /// for a PNG; the picture itself is never read this way).
    pub fn read_rgba(&self) -> Result<Vec<u8>, String> {
        use objc2_io_surface::IOSurfaceLockOptions;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        // SAFETY: a null seed is allowed.
        let locked = unsafe { self.surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
        if locked != 0 {
            return Err(format!("IOSurfaceLock failed ({locked})"));
        }
        let row = self.surface.bytes_per_row();
        let base = self.surface.base_address().cast::<u8>();
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            // SAFETY: locked; `row` bytes a row, `h` rows, `w * 4 <= row`.
            let line = unsafe { std::slice::from_raw_parts(base.as_ptr().add(y * row), w * 4) };
            out.extend_from_slice(line);
        }
        // SAFETY: the lock taken above.
        unsafe { self.surface.unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
        Ok(out)
    }

    /// Writes tightly packed RGBA8 rows into the surface on the CPU (tests
    /// and fakes; the game writes on the GPU).
    pub fn write_rgba(&self, rgba: &[u8]) -> Result<(), String> {
        use objc2_io_surface::IOSurfaceLockOptions;
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        if rgba.len() != w * h * 4 {
            return Err(format!("{} bytes for a {w}x{h} surface", rgba.len()));
        }
        // SAFETY: a null seed is allowed.
        let locked = unsafe { self.surface.lock(IOSurfaceLockOptions::empty(), std::ptr::null_mut()) };
        if locked != 0 {
            return Err(format!("IOSurfaceLock failed ({locked})"));
        }
        let row = self.surface.bytes_per_row();
        let base = self.surface.base_address().cast::<u8>();
        for y in 0..h {
            // SAFETY: locked for writing; within row `y`.
            unsafe { std::ptr::copy_nonoverlapping(rgba[y * w * 4..].as_ptr(), base.as_ptr().add(y * row), w * 4) };
        }
        // SAFETY: the lock taken above.
        unsafe { self.surface.unlock(IOSurfaceLockOptions::empty(), std::ptr::null_mut()) };
        Ok(())
    }
}

#[cfg(test)]
mod shared_tests {
    use super::SharedSurface;

    #[test]
    fn a_shared_surface_opens_by_its_id_and_keeps_its_pixels() {
        let made = SharedSurface::create((3, 2)).unwrap();
        let px: Vec<u8> = (0..24).collect();
        made.write_rgba(&px).unwrap();
        let opened = SharedSurface::lookup(made.id(), (3, 2)).unwrap();
        assert_eq!(opened.size(), (3, 2));
        assert_eq!(opened.read_rgba().unwrap(), px);
        assert!(SharedSurface::lookup(made.id(), (2, 3)).is_err(), "it is not the size it was given as");
        assert!(SharedSurface::lookup(u32::MAX, (3, 2)).is_err(), "an unknown id is refused, not a panic");
        assert!(SharedSurface::create((0, 4)).is_err());
    }
}
