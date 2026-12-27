//! Device acquisition. Windowing-agnostic: the only thing a platform layer
//! has to supply is a `wgpu::Surface` (or nothing, for headless use).

use crate::translate::Capabilities;
pub use mem_watch::gpu::DeviceRegistration;

/// Errors from bringing up the GPU.
#[derive(Debug, thiserror::Error)]
pub enum GfxError {
    /// No adapter satisfied the request.
    #[error("no suitable GPU adapter: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    /// The adapter refused to create a device.
    #[error("device request failed: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// Surface creation failed.
    #[error("surface creation failed: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    /// Acquiring the next frame failed unrecoverably.
    #[error("surface error: {0}")]
    Frame(String),
}

/// Owns the wgpu instance, adapter, device and queue. Clones share the device.
#[derive(Clone)]
pub struct GfxContext {
    /// The instance (kept alive for the surface's lifetime).
    pub instance: wgpu::Instance,
    /// The chosen adapter.
    pub adapter: wgpu::Adapter,
    /// The logical device.
    pub device: wgpu::Device,
    /// The submission queue.
    pub queue: wgpu::Queue,
    /// Optional features that were enabled.
    pub caps: Capabilities,
}

impl GfxContext {
    /// Keep this device visible to the memory census while its owner is active.
    pub fn watch_resources(&self) -> DeviceRegistration {
        DeviceRegistration::new(&self.instance, &self.adapter, &self.device)
    }

    /// Creates a context, preferring an adapter that can present to
    /// `compatible_surface`.
    pub async fn new(instance: wgpu::Instance, compatible_surface: Option<&wgpu::Surface<'_>>) -> Result<Self, GfxError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await?;
        let features = adapter.features() & Capabilities::wanted_features();
        // The views a multiview pass may draw: the adapter's own count when
        // it offers multiview (Metal's vertex amplification gives 2 on
        // Apple silicon), so the stereo draw can draw both eyes at once.
        let max_multiview_view_count = if features.contains(wgpu::Features::MULTIVIEW) {
            adapter.limits().max_multiview_view_count
        } else {
            0
        };
        // Allow compute stages to use more than the default eight storage buffers.
        // Apple silicon offers 31 and current Vulkan GPUs, Quest's included,
        // 24 or more; 16 is asked for where the adapter has it.
        let max_storage_buffers_per_shader_stage = adapter.limits().max_storage_buffers_per_shader_stage.min(16).max(8);
        // Textures a stage may sample: a Halo 3 terrain's fragment stage
        // samples 17 (four layers' base, detail and bump, the blend map, the
        // probe array, the environment cube and the two shadow maps:
        // `h3_render::world`), past wgpu's default 16. Apple silicon offers
        // 128 and Quest's Vulkan driver more than 32; 32 is asked for where
        // the adapter has it.
        let max_sampled_textures_per_shader_stage =
            adapter.limits().max_sampled_textures_per_shader_stage.min(32).max(16);
        // Lamp shadows' depth array (native_render::local_shadows, 512 faces).
        let max_texture_array_layers = adapter.limits().max_texture_array_layers.min(2048).max(256);
        // The largest buffer and storage binding: the light bake's paths
        // bind a whole lightmap page's texels, and a Halo 3 page passes
        // wgpu's default 128 MiB binding (it then ran on the CPU, for an
        // hour a map). The adapter's own, up to 1 GiB a binding and 2 GiB a
        // buffer (Apple silicon offers more), never below the defaults.
        let d = wgpu::Limits::default();
        let max_storage_buffer_binding_size =
            adapter.limits().max_storage_buffer_binding_size.min(1 << 30).max(d.max_storage_buffer_binding_size);
        let max_buffer_size = adapter.limits().max_buffer_size.min(2 << 30).max(d.max_buffer_size);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("gfx device"),
                required_features: features,
                required_limits: wgpu::Limits {
                    max_multiview_view_count,
                    max_storage_buffers_per_shader_stage,
                    max_sampled_textures_per_shader_stage,
                    max_texture_array_layers,
                    max_storage_buffer_binding_size,
                    max_buffer_size,
                    ..d
                },
                ..Default::default()
            })
            .await?;
        Ok(Self { instance, adapter, device, queue, caps: Capabilities::from_features(features) })
    }

    /// The web build's context and surface, on a Web Worker's
    /// `OffscreenCanvas` (docs/apps/web-runtime/wasm32-port.md, `gfx`): the WebGPU
    /// instance ([`web_instance`]), an adapter that can present to the
    /// canvas and its device, all awaited on the browser's event loop. Hand the surface to
    /// [`Presenter::new`](crate::Presenter::new) at the canvas's size.
    #[cfg(target_arch = "wasm32")]
    pub async fn for_offscreen_canvas(
        canvas: web_sys::OffscreenCanvas,
    ) -> Result<(Self, wgpu::Surface<'static>), GfxError> {
        let instance = web_instance().await;
        let surface = instance.create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))?;
        let ctx = Self::new(instance, Some(&surface)).await?;
        Ok((ctx, surface))
    }

    /// The instance every headless context of the process is of. A window
    /// whose process makes headless contexts too takes it for its surface:
    /// `wgpu::Device` equality compares the id within the instance's
    /// registry, so devices from separate instances can compare equal (both
    /// `(0, 1)`), and the per-device caches keyed by `Device`
    /// (`native_render::frame_graph::sun`) would hand one's layouts to the
    /// other.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn shared_instance() -> wgpu::Instance {
        static SHARED: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        SHARED.get_or_init(instance).clone()
    }

    /// Headless context (no surface), blocking, of the
    /// [`shared_instance`](Self::shared_instance). Not on wasm32, where
    /// nothing may block: await [`new`](Self::new) there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn headless() -> Result<Self, GfxError> {
        pollster::block_on(Self::new(Self::shared_instance(), None))
    }
}

/// Which kind of host a wgpu instance is made for: the one place the
/// backends differ between them (docs/runtime/switches.md, `WGPU_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuHost {
    /// macOS, and the tvOS and iOS apps: every backend wgpu was built with,
    /// which is Metal.
    Apple,
    /// A Windows desktop window: DX12 alone, the one whose textures the
    /// game, `level-view` and Studio can share (`crate::surface`). Left to
    /// choose, wgpu takes Vulkan where a driver has both.
    Windows,
    /// The UWP app (Xbox Dev Mode, docs/apps/app/windows.md): DX12 alone, and
    /// no `WGPU_BACKEND`. wgpu's GL backend imports `opengl32.dll`, which an
    /// Xbox app container lacks: it is delay-loaded (ship/platform/xbox/build.sh)
    /// and must never be called.
    WindowsApp,
    /// Linux and every other Unix: Vulkan alone, so adapter selection cannot
    /// land on GLES, which cannot present on Wayland without a display
    /// handle.
    Unix,
}

impl GpuHost {
    /// The desktop host this binary is built for: Apple targets and Windows
    /// are named, every other target is Unix. An embedded host names its
    /// own (`app::embedded::host_surface::GPU`).
    pub const DESKTOP: Self = if cfg!(target_vendor = "apple") {
        Self::Apple
    } else if cfg!(windows) {
        Self::Windows
    } else {
        Self::Unix
    };

    /// The backends used when `WGPU_BACKEND` is unset or not read.
    pub fn backends(self) -> wgpu::Backends {
        match self {
            Self::Unix => wgpu::Backends::VULKAN,
            Self::WindowsApp | Self::Windows => wgpu::Backends::DX12,
            Self::Apple => wgpu::Backends::all(),
        }
    }

    /// Whether `WGPU_BACKEND` may replace [`backends`](Self::backends).
    pub fn reads_env(self) -> bool {
        !matches!(self, Self::WindowsApp)
    }
}

/// The wgpu instance for `host`: `WGPU_BACKEND` when set and the host reads
/// it, else [`GpuHost::backends`]. On wasm32 the browser's WebGPU whatever
/// `host` names; `web_instance` also checks that the browser has it.
pub fn instance_for(host: GpuHost) -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    let from_env = if host.reads_env() { wgpu::Backends::from_env() } else { None };
    desc.backends = from_env.unwrap_or_else(|| host.backends());
    if cfg!(target_arch = "wasm32") {
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
    }
    if host == GpuHost::WindowsApp {
        // The swap chain kind and whether acquire waits on DXGI's frame
        // latency object, once (the Xbox's frame pacing, docs/apps/uwp-host/xbox.md).
        eprintln!(
            "app: dx12 presentation {:?}, frame latency waitable object {:?}",
            desc.backend_options.dx12.presentation_system, desc.backend_options.dx12.latency_waitable_object
        );
    }
    wgpu::Instance::new(desc)
}

/// The wgpu instance every desktop window, headless context, tool and GPU
/// test starts from: [`instance_for`] the [`GpuHost::DESKTOP`] host.
pub fn instance() -> wgpu::Instance {
    instance_for(GpuHost::DESKTOP)
}

/// The web build's wgpu instance: the browser's WebGPU, or no backend
/// (so the adapter request fails with [`GfxError::Adapter`]) when the
/// browser has none. Asynchronous: the check asks the browser for an
/// adapter.
#[cfg(target_arch = "wasm32")]
pub async fn web_instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::BROWSER_WEBGPU;
    wgpu::util::new_instance_with_webgpu_detection(desc).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_host_has_its_backends() {
        let table = [
            (GpuHost::Apple, wgpu::Backends::all(), true),
            (GpuHost::Windows, wgpu::Backends::DX12, true),
            // No GL on the Xbox: opengl32.dll is not in the app container.
            (GpuHost::WindowsApp, wgpu::Backends::DX12, false),
            (GpuHost::Unix, wgpu::Backends::VULKAN, true),
        ];
        for (host, backends, reads_env) in table {
            assert_eq!(host.backends(), backends, "{host:?}");
            assert_eq!(host.reads_env(), reads_env, "{host:?}");
        }
    }

    #[test]
    fn the_desktop_host() {
        let want = if cfg!(target_vendor = "apple") {
            GpuHost::Apple
        } else if cfg!(windows) {
            GpuHost::Windows
        } else {
            GpuHost::Unix
        };
        assert_eq!(GpuHost::DESKTOP, want);
    }
}
