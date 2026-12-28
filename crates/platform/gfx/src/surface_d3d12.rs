//! An RGBA8 texture two processes share on Windows: `render.picture`'s
//! surface transport over Direct3D 12 (docs/apps/studio/game-view.md,
//! "Frames"), with the shape of the Mac's (`surface.rs`).
//!
//! ```text
//!  writer: committed texture, D3D12_HEAP_FLAG_SHARED
//!            └─ CreateSharedHandle(name of the id) ── kept while it lives
//!  reader: OpenSharedHandleByName(name of the id) ─► the same texture
//! ```
//!
//! The id is all that crosses the picture's block. Making and opening a
//! texture needs a device, so both happen in [`SharedSurface::texture`], and
//! a reader that cannot open one is told there: another adapter than the
//! writer's, another backend (Vulkan has no such texture), or a writer that
//! has gone. The client then opens the ring.
//!
//! The texture allows simultaneous access, so it is in the common state
//! between two submissions whichever process made them, and wgpu's own
//! record of its state in each process stays true. Who may touch it when is
//! the block's agreement (`agent_proto::picture_surface`): a frame is
//! published once the writer's GPU is done, and held until the reader's is.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_FLAG_SHARED,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
    D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION_0,
    D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12CommandAllocator,
    ID3D12CommandList, ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12PipelineState, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{HSTRING, Interface};

/// The widest or tallest texture Direct3D 12 makes.
const MAX_SIDE: u32 = 16384;

pub struct SharedSurface {
    id: u32,
    size: (u32, u32),
    /// Whether this process makes the texture, or opens another's.
    ours: bool,
    shared: OnceLock<Shared>,
}

/// The textures this process let go of last. A reader opens a picture's
/// textures when it first draws one, and the writer may have made new ones
/// at another size by then: the old names last until as many again are let
/// go of.
static LET_GO: Mutex<VecDeque<Shared>> = Mutex::new(VecDeque::new());
/// One picture's worth (`agent_proto::picture_surface::SURFACES`).
const KEPT: usize = 3;

impl Drop for SharedSurface {
    fn drop(&mut self) {
        let Some(shared) = self.shared.take().filter(|_| self.ours) else { return };
        let mut kept = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
        kept.push_back(shared);
        while kept.len() > KEPT {
            kept.pop_front();
        }
    }
}

/// The texture on the first device that asked for it.
struct Shared {
    device: ID3D12Device,
    resource: ID3D12Resource,
    /// The writer's named handle: the name lasts as long as it is open.
    name: Option<HANDLE>,
}

// SAFETY: Direct3D 12 devices and resources are free threaded, and the
// handle is a number only `drop` uses.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Some(handle) = self.name.take() {
            // SAFETY: the handle `make` was given, closed once.
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

impl std::fmt::Debug for SharedSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSurface").field("id", &self.id).field("size", &self.size).finish()
    }
}

/// The name both processes know texture `id` by, in this logon session.
fn name_of(id: u32) -> HSTRING {
    HSTRING::from(format!("Local\\h2recomp-picture-{id:08x}"))
}

/// An id no other live surface has: a Windows process id is a multiple of
/// four, and no process holds 4096 surfaces.
fn next_id() -> u32 {
    static MADE: AtomicU32 = AtomicU32::new(0);
    ((std::process::id() / 4) << 12) | (MADE.fetch_add(1, Ordering::Relaxed) & 0xfff)
}

fn texture_desc((w, h): (u32, u32)) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(w),
        Height: h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        ..Default::default()
    }
}

impl Shared {
    fn make(device: &ID3D12Device, id: u32, size: (u32, u32)) -> Result<Shared, String> {
        let said = |what: &str, e: windows::core::Error| format!("{what} a shared {}x{} texture: {e}", size.0, size.1);
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the descriptions live over the call, which writes `resource`.
        unsafe {
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_SHARED, &texture_desc(size), D3D12_RESOURCE_STATE_COMMON, None, &mut resource)
        }
        .map_err(|e| said("making", e))?;
        let resource = resource.ok_or("Direct3D made no shared texture")?;
        // SAFETY: the resource was made shareable above; `drop` closes the handle.
        let handle = unsafe { device.CreateSharedHandle(&resource, None, GENERIC_ALL.0, &name_of(id)) }.map_err(|e| said("naming", e))?;
        Ok(Shared { device: device.clone(), resource, name: Some(handle) })
    }

    fn open(device: &ID3D12Device, id: u32, size: (u32, u32)) -> Result<Shared, String> {
        let said = |e: windows::core::Error| format!("opening shared texture {id:08x}: {e}");
        // SAFETY: a name, and a handle closed below.
        let handle = unsafe { device.OpenSharedHandleByName(&name_of(id), GENERIC_ALL.0) }.map_err(said)?;
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the handle just opened; the texture outlives it.
        let opened = unsafe {
            let opened = device.OpenSharedHandle(handle, &mut resource);
            let _ = CloseHandle(handle);
            opened
        };
        opened.map_err(said)?;
        let resource = resource.ok_or("Direct3D opened no shared texture")?;
        // SAFETY: a read of the texture's description.
        let desc = unsafe { resource.GetDesc() };
        if (desc.Width, desc.Height, desc.Format) != (u64::from(size.0), size.1, DXGI_FORMAT_R8G8B8A8_UNORM) {
            return Err(format!("shared texture {id:08x} is {}x{} in format {}, not {}x{} RGBA8", desc.Width, desc.Height, desc.Format.0, size.0, size.1));
        }
        Ok(Shared { device: device.clone(), resource, name: None })
    }
}

impl SharedSurface {
    /// A new RGBA8 surface of `size` pixels. Its texture is made with the
    /// first [`Self::texture`], and can be opened elsewhere after it.
    pub fn create(size: (u32, u32)) -> Result<SharedSurface, String> {
        if size.0 == 0 || size.1 == 0 || size.0 > MAX_SIDE || size.1 > MAX_SIDE {
            return Err(format!("a shared surface of {}x{}", size.0, size.1));
        }
        Ok(SharedSurface { id: next_id(), size, ours: true, shared: OnceLock::new() })
    }

    /// Another process's surface by its id and the size it says it has.
    /// [`Self::texture`] opens it, and answers when it cannot.
    pub fn lookup(id: u32, size: (u32, u32)) -> Result<SharedSurface, String> {
        if id == 0 {
            return Err("no shared surface 0".to_owned());
        }
        Ok(SharedSurface { id, size, ours: false, shared: OnceLock::new() })
    }

    /// Whether `device` can wrap shared surfaces ([`Self::texture`]):
    /// Direct3D 12.
    pub fn supported(device: &wgpu::Device) -> Result<(), String> {
        // SAFETY: the HAL device is only asked for.
        let hal = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() };
        hal.map(|_| ()).ok_or_else(|| "the device is not Direct3D 12".to_owned())
    }

    /// The id another process opens it by.
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The surface as an `Rgba8Unorm` texture of `device` with `usage`
    /// (`COPY_DST` for the game's copy, `TEXTURE_BINDING` for a client's
    /// draw).
    pub fn texture(&self, device: &wgpu::Device, label: &'static str, usage: wgpu::TextureUsages) -> Result<wgpu::Texture, String> {
        let resource = {
            // SAFETY: the HAL device is used for the calls below and not kept
            // (the Direct3D device is, which counts its own references).
            let hal = unsafe { device.as_hal::<wgpu::hal::api::Dx12>() }.ok_or("the device is not Direct3D 12")?;
            let raw = hal.raw_device();
            let shared = match self.shared.get() {
                Some(shared) => shared,
                None => {
                    let made = if self.ours { Shared::make(raw, self.id, self.size)? } else { Shared::open(raw, self.id, self.size)? };
                    self.shared.get_or_init(|| made)
                }
            };
            if shared.device.as_raw() != raw.as_raw() {
                return Err("the shared surface is another device's".to_owned());
            }
            shared.resource.clone()
        };
        let size = wgpu::Extent3d { width: self.size.0, height: self.size.1, depth_or_array_layers: 1 };
        // SAFETY: the resource is this device's, 2D, one layer and level, of
        // the format and size given.
        let hal_texture = unsafe {
            wgpu::hal::dx12::Device::texture_from_raw(resource, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureDimension::D2, size, 1, 1)
        };
        let desc = wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        };
        // The writer's copy writes it whole before a frame is published; a
        // reader samples only published frames.
        let initial =
            if usage.contains(wgpu::TextureUsages::COPY_DST) { wgpu::TextureUses::UNINITIALIZED } else { wgpu::TextureUses::RESOURCE };
        // SAFETY: made on this device to `desc`. Common, the state it is
        // really in, is promoted to either use without a barrier.
        Ok(unsafe { device.create_texture_from_hal::<wgpu::hal::api::Dx12>(hal_texture, &desc, initial) })
    }

    /// The surface's pixels on the CPU, tightly packed RGBA8 rows (a still
    /// for a PNG; the picture itself is never read this way). It copies the
    /// texture on a queue of its own and returns once that is done.
    pub fn read_rgba(&self) -> Result<Vec<u8>, String> {
        let shared = self.shared.get().ok_or("the shared surface has no texture yet")?;
        read(shared, self.size).map_err(|e| format!("reading shared texture {:08x}: {e}", self.id))
    }
}

fn read(shared: &Shared, (w, h): (u32, u32)) -> windows::core::Result<Vec<u8>> {
    let device = &shared.device;
    let mut placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut total = 0u64;
    // SAFETY: every pointer is to a local that outlives its call. The GPU is
    // done with the buffer and the list (the fence) before any is dropped.
    unsafe {
        device.GetCopyableFootprints(&shared.resource.GetDesc(), 0, 1, 0, Some(&mut placed), None, None, Some(&mut total));
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: total,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)?;
        let buffer = buffer.ok_or_else(windows::core::Error::empty)?;

        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None::<&ID3D12PipelineState>)?;
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(buffer.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed },
        };
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::ManuallyDrop::new(Some(shared.resource.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        // The locations' own references.
        std::mem::ManuallyDrop::drop(&mut to.pResource);
        std::mem::ManuallyDrop::drop(&mut from.pResource);
        list.Close()?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let lists = [Some(list.cast::<ID3D12CommandList>()?)];
        queue.ExecuteCommandLists(&lists);
        queue.Signal(&fence, 1)?;
        // With no event, this returns when the fence gets there.
        fence.SetEventOnCompletion(1, HANDLE::default())?;

        let mut at = std::ptr::null_mut();
        buffer.Map(0, None, Some(&mut at))?;
        let row = w as usize * 4;
        let mut rgba = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            let line = at.cast::<u8>().add(placed.Offset as usize + y * placed.Footprint.RowPitch as usize);
            rgba.extend_from_slice(std::slice::from_raw_parts(line, row));
        }
        buffer.Unmap(0, None);
        Ok(rgba)
    }
}
