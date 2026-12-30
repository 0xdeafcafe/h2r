//! The shell for a native host that owns the window and the run loop
//! (Apple, Xbox UWP and Android). The Quest app's OpenXR compositor
//! supplies an Android Surface and calls this shell on the XR thread.
//!
//! The host hands over its surface ([`host_surface`]) and calls [`Embedded::redraw`] from
//! its display link on the main thread; everything else is the windowed
//! shell's: the same [`GuestHost`] on a guest thread, the same frame
//! handoff, compositor and pacing. Quest uses the shared headset pad
//! (`input_hands::headset`). On Apple the input is GameController: pads, the
//! Apple TV remote and iOS's on-screen controls, behind the shell's usual
//! player-one pad (no key or mouse events arrive; the pad tracks the
//! device last used, for the button icons). Text typed into the game's
//! virtual keyboard comes from the host's system keyboard through
//! [`Embedded::keyboard`] (docs/platform/input/host-keyboard.md).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gfx::GfxContext;

use crate::audio_out::{AudioOut, FALLBACK_RATE};
use crate::frame::{self, Compositor, FrameSource};
use crate::lifecycle::Lifecycle;
use crate::pacing::{PaceStats, Pacer};
use crate::surface::{SurfaceKind, WindowSurface};
use crate::worker::{GuestFn, GuestWorker};
use crate::{AppConfig, ExitReport, GuestExit, GuestHost};

/// What a native host presents into, per platform: the one place
/// [`Embedded::start`] differs between them.
pub mod host_surface {
    /// The surface the host passes as `layer`.
    #[cfg(target_vendor = "apple")]
    pub const NAME: &str = "CAMetalLayer";
    /// The surface the host passes as `layer`: a XAML `SwapChainPanel`
    /// (its `IInspectable*`), which wgpu's DX12 backend binds a swap chain
    /// to through `ISwapChainPanelNative`. The UWP host (Xbox Dev Mode,
    /// docs/apps/app/windows.md) owns it; wgpu 30 has no `CoreWindow` target.
    #[cfg(windows)]
    pub const NAME: &str = "SwapChainPanel";
    #[cfg(target_os = "android")]
    pub const NAME: &str = "ANativeWindow";

    /// The GPU host the shell's instance is made for
    /// ([`gfx::GpuHost`]): the tvOS and iOS apps are Apple hosts.
    #[cfg(target_vendor = "apple")]
    pub const GPU: gfx::GpuHost = gfx::GpuHost::Apple;
    /// The GPU host the shell's instance is made for
    /// ([`gfx::GpuHost`]): the UWP app, DX12 alone.
    #[cfg(windows)]
    pub const GPU: gfx::GpuHost = gfx::GpuHost::WindowsApp;
    #[cfg(target_os = "android")]
    pub const GPU: gfx::GpuHost = gfx::GpuHost::Unix;

    /// Both a CAMetalLayer and an ANativeWindow are opaque windows.
    #[cfg(any(target_vendor = "apple", target_os = "android"))]
    pub(crate) const SURFACE: super::SurfaceKind = super::SurfaceKind::Window;
    /// What the host's layer presents as: a `SwapChainPanel` is a DXGI
    /// composition swap chain.
    #[cfg(windows)]
    pub(crate) const SURFACE: super::SurfaceKind = super::SurfaceKind::Composition;

    /// The wgpu target for the host's `layer`.
    #[cfg(target_vendor = "apple")]
    pub fn target(layer: *mut std::ffi::c_void) -> wgpu::SurfaceTargetUnsafe {
        wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)
    }
    /// The wgpu target for the host's `layer`.
    #[cfg(windows)]
    pub fn target(layer: *mut std::ffi::c_void) -> wgpu::SurfaceTargetUnsafe {
        wgpu::SurfaceTargetUnsafe::SwapChainPanel(layer)
    }
    /// The caller holds the ANativeWindow reference through shell shutdown.
    #[cfg(target_os = "android")]
    pub fn target(layer: *mut std::ffi::c_void) -> wgpu::SurfaceTargetUnsafe {
        use wgpu::rwh::{AndroidDisplayHandle, AndroidNdkWindowHandle};
        let window = std::ptr::NonNull::new(layer).expect("checked in Embedded::start");
        wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(AndroidDisplayHandle::new().into()),
            raw_window_handle: AndroidNdkWindowHandle::new(window).into(),
        }
    }
}

/// A running guest presenting into a host's layer on its owner thread.
pub struct Embedded {
    config: AppConfig,
    ctx: GfxContext,
    surface: WindowSurface,
    compositor: Compositor,
    source: FrameSource,
    life: Lifecycle,
    worker: GuestWorker,
    pace_stats: Arc<Mutex<PaceStats>>,
    _audio: AudioOut,
    exit: Option<GuestExit>,
    keyboard: Option<input::backend::keyboard::KeyboardMouse>,
    /// The frames of `render.picture`, once they are answered.
    picture: Option<crate::picture::Attached>,
    // OpenXR retains the last submitted Android Surface image across XR frames.
    #[cfg(target_os = "android")]
    presented: Option<u64>,
}

impl Embedded {
    /// Creates the device on `layer` (`size` in pixels), and starts
    /// `guest` on a guest thread with a [`GuestHost`] built from `config`.
    ///
    /// # Safety
    /// `layer` must be a valid host surface ([`host_surface::NAME`]: a
    /// `CAMetalLayer*` on Apple platforms, a XAML `SwapChainPanel` on
    /// Windows, an `ANativeWindow*` on Android) that outlives the returned
    /// value. Use the host's UI thread, or the XR loop thread on Android.
    pub unsafe fn start(
        config: AppConfig,
        layer: *mut std::ffi::c_void,
        size: (u32, u32),
        guest: GuestFn,
    ) -> anyhow::Result<Self> {
        if layer.is_null() {
            anyhow::bail!("no {}", host_surface::NAME);
        }
        let instance = gfx::instance_for(host_surface::GPU);
        // SAFETY: the caller guarantees the layer and its lifetime.
        let surface = unsafe { instance.create_surface_unsafe(host_surface::target(layer)) }?;
        let ctx = pollster::block_on(GfxContext::new(instance, Some(&surface)))?;
        let surface = WindowSurface::new(&ctx, surface, size, &config, host_surface::SURFACE)?;
        let info = ctx.adapter.get_info();
        eprintln!(
            "app: {} ({:?}), surface {:?} {}x{}, features {:?}",
            info.name, info.backend, surface.config.format, size.0, size.1, ctx.caps
        );
        // What the display side runs with, once: the present mode asked
        // for and what the surface offers (AutoVsync is Fifo where offered),
        // the swap chain's frame latency, and the CPUs this process may use.
        eprintln!(
            "app: present mode {:?} (surface offers {:?}), max frame latency {}, alpha {:?}, {} logical CPUs",
            surface.config.present_mode,
            caps_present_modes(&ctx, &surface),
            surface.config.desired_maximum_frame_latency,
            surface.config.alpha_mode,
            std::thread::available_parallelism().map_or(0, |n| n.get())
        );
        let (sink, source) = frame::channel(&ctx);
        let life = Lifecycle::new();
        // As in `h2 play`, the guest's DirectSound opens the device itself;
        // the shell's mixer only needs consuming.
        let audio = AudioOut::silent(FALLBACK_RATE, Some(life.clone()));
        let (input, keyboard) = crate::build_input(&config);
        let kept_keyboard = keyboard.clone();
        let pace_stats = Arc::default();
        let host = GuestHost {
            native_size: surface.native_size.clone(),
            gfx: crate::share_context(&ctx),
            sink,
            input: Some(input),
            keyboard,
            mixer: Arc::clone(audio.mixer()),
            sample_rate: audio.sample_rate(),
            life: life.clone(),
            pacer: Pacer::new(config.pacing),
            epoch: Instant::now(),
            pace_stats: Arc::clone(&pace_stats),
            _source: None,
            _picture: None,
            _discard: None,
        };
        let worker = GuestWorker::spawn(host, guest, || {})?;
        Ok(Self {
            compositor: Compositor::new(&ctx.device),
            config,
            ctx,
            surface,
            source,
            life,
            worker,
            pace_stats,
            _audio: audio,
            exit: None,
            keyboard: kept_keyboard,
            picture: None,
            #[cfg(target_os = "android")]
            presented: None,
        })
    }

    /// The OpenXR shell can replace its loading card with the surface layer
    /// after the first successful present.
    #[cfg(target_os = "android")]
    pub fn has_picture(&self) -> bool {
        self.presented.is_some()
    }

    /// Sequence zero belongs to the loading screen. Studio waits for an
    /// actual guest image before reporting the first game frame.
    #[cfg(target_os = "android")]
    pub fn has_game_frame(&self) -> bool {
        self.presented.is_some_and(|seq| seq != 0)
    }

    /// A single logcat entry for the Android host. These are the driver's
    /// advertised texture formats and limits, alongside the actual surface.
    #[cfg(target_os = "android")]
    pub fn adapter_summary(&self) -> String {
        let adapter = &self.ctx.adapter;
        let info = adapter.get_info();
        let limits = adapter.limits();
        let features = adapter.features();
        let surface = &self.surface.config;
        format!(
            "{} ({:?}), {:?} {}x{} {:?}, BC={} ASTC={} ETC2={}, max texture {} layers {} views {} buffer {} MiB, enabled {:?}",
            info.name,
            info.backend,
            surface.format,
            surface.width,
            surface.height,
            surface.present_mode,
            features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC),
            features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2),
            limits.max_texture_dimension_2d,
            limits.max_texture_array_layers,
            limits.max_multiview_view_count,
            limits.max_buffer_size >> 20,
            self.ctx.caps
        )
    }

    /// Whether the guest has a picture to show yet. Until then the layer is
    /// black, and the app says what goes on.
    pub fn has_frame(&self) -> bool {
        self.source.peek().is_some()
    }

    /// Draws the newest guest frame, letterboxed as `config` says. Call it
    /// from the display link.
    pub fn redraw(&mut self) {
        // The host perf line (timeline::host): this thread's CPU time and
        // where it waits.
        timeline::host::sample_thread(timeline::host::Role::Ui);
        let frame = self.source.latest();
        // Don't feed duplicate game frames into Android's BufferQueue at
        // the XR refresh rate. A missed acquire must retry even when this
        // is no longer a "new" frame. Loading pictures all use sequence 0.
        #[cfg(target_os = "android")]
        if !surface_needs_frame(self.presented, frame.as_ref().map(|f| f.seq)) {
            return;
        }
        let t = timeline::host::enabled().then(Instant::now);
        let target = self.surface.acquire(&self.ctx);
        if let Some(t) = t {
            let ns = t.elapsed().as_nanos() as u64;
            timeline::host::ACQUIRE.record(ns);
            if target.is_none() {
                timeline::host::ACQUIRE_MISSED.record(ns);
            }
        }
        let Some(target) = target else {
            return;
        };
        let view = target.texture.create_view(&Default::default());
        let viewport = self.surface.viewport(frame.as_ref());
        let mut enc = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("embedded present"),
            });
        self.compositor.draw(
            &self.ctx.device,
            &mut enc,
            frame.as_ref().map(|f| &f.view),
            &view,
            self.surface.config.format,
            viewport,
            self.config.filter,
            wgpu::Color::BLACK,
        );
        let cmd = enc.finish();
        timeline::host::UI_SUBMIT.time(|| self.ctx.queue.submit([cmd]));
        // On the device's turn, as the shell's present (gfx::turn).
        timeline::host::PRESENT.time(|| {
            let _turn = gfx::turn::hold();
            self.ctx.queue.present(target)
        });
        #[cfg(target_os = "android")]
        {
            self.presented = frame.map(|f| f.seq);
        }
    }

    /// The player-one pad's handle: whether the game's virtual keyboard has
    /// a field open ([`KeyboardMouse::text_active`]) and where the host's
    /// committed text goes ([`KeyboardMouse::commit_text`]).
    ///
    /// [`KeyboardMouse::text_active`]: input::backend::keyboard::KeyboardMouse::text_active
    /// [`KeyboardMouse::commit_text`]: input::backend::keyboard::KeyboardMouse::commit_text
    pub fn keyboard(&self) -> Option<&input::backend::keyboard::KeyboardMouse> {
        self.keyboard.as_ref()
    }

    /// The layer's drawable size changed (pixels).
    pub fn resize(&mut self, size: (u32, u32)) {
        self.surface.resize(size, false);
        #[cfg(target_os = "android")]
        {
            self.presented = None;
        }
    }

    /// Pauses or resumes the guest (the app left or regained the screen).
    pub fn set_paused(&self, paused: bool) {
        self.life.set_paused(paused);
    }

    /// Lets `host.screenshot` write the newest frame of this shell to the
    /// path it is given and `render.picture` send its frames, until
    /// [`Self::stop`]. The computer paired with the device asks for both over
    /// the game's agent (docs/apps/device-play/device-link.md).
    pub fn answer_pictures(&mut self) {
        self.picture = Some(crate::picture::attach_small(crate::share_context(&self.ctx), self.source.clone()));
        let (ctx, source) = (self.ctx.clone(), self.source.clone());
        agent_proto::host_shot::hub().attach(Box::new(move |path| {
            let path = path.ok_or("this app keeps no pictures; pass a path")?;
            let frame = source.peek().ok_or("no frame to capture yet")?;
            let (width, height) = crate::theater_overlay::screenshot_to(&ctx, &frame, &path)?;
            Ok(agent_proto::host_shot::Shot {
                path,
                width,
                height,
            })
        }));
    }

    /// How the guest thread ended, once it has.
    pub fn guest_exit(&mut self) -> Option<&GuestExit> {
        if self.exit.is_none() {
            self.exit = self.worker.try_finish().cloned();
        }
        self.exit.as_ref()
    }

    /// Stops the guest (joining on Android, otherwise waiting up to `config.shutdown_timeout`) and
    /// reports as [`crate::run`] does.
    pub fn stop(mut self) -> ExitReport {
        agent_proto::host_shot::hub().detach();
        drop(self.picture.take());
        let guest = match self.guest_exit().cloned() {
            Some(e) => e,
            #[cfg(target_os = "android")]
            None => self.worker.stop_and_join(),
            #[cfg(not(target_os = "android"))]
            None => self.worker.stop(self.config.shutdown_timeout),
        };
        ExitReport {
            guest,
            frames: self.source.stats(),
            pacing: *self.pace_stats.lock().unwrap_or_else(|e| e.into_inner()),
            window: Default::default(),
            restart_requested: false,
        }
    }
}

/// OpenXR retains the last successful submission. Zero is reserved for
/// host loading pictures, which can change without a new guest sequence.
#[cfg(any(target_os = "android", test))]
fn surface_needs_frame(presented: Option<u64>, latest: Option<u64>) -> bool {
    latest.is_some() && (latest == Some(0) || latest != presented)
}

/// The present modes the host's surface offers.
fn caps_present_modes(ctx: &GfxContext, surface: &WindowSurface) -> Vec<wgpu::PresentMode> {
    surface.surface.get_capabilities(&ctx.adapter).present_modes
}

/// The shell settings a tvOS or iOS host starts from: full screen with the
/// drawable's native aspect, pads (the remote, the on-screen controls) on,
/// no mouse, and `h2 play`'s shutdown grace. `keyboard` stays on for the
/// player-one pad that merges the devices and records the one last used,
/// and for the host's text in the game's virtual keyboard.
pub fn device_config() -> AppConfig {
    AppConfig {
        title: "Halo 2".into(),
        fullscreen: true,
        aspect: crate::DisplayAspect::Source,
        keyboard: true,
        mouse_capture: false,
        gamepads: true,
        audio: false,
        shutdown_timeout: Duration::from_secs(10),
        ..AppConfig::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_surface_only_reuses_successful_guest_presents() {
        assert!(!surface_needs_frame(None, None));
        assert!(surface_needs_frame(None, Some(1)));
        assert!(!surface_needs_frame(Some(1), Some(1)));
        // Missing an acquire leaves the previous present in place.
        assert!(surface_needs_frame(Some(1), Some(2)));
        assert!(surface_needs_frame(Some(2), Some(0)));
        assert!(surface_needs_frame(Some(0), Some(0)));
        assert!(surface_needs_frame(Some(0), Some(2)));
    }

    #[test]
    fn device_config_keeps_pads_and_the_player_one_pad() {
        let c = device_config();
        assert!(c.keyboard && !c.mouse_capture && c.gamepads && c.fullscreen);
        // The player-one pad tracks the last-used device for the icons.
        let (_, keyboard) = crate::build_input(&AppConfig {
            gamepads: false,
            ..c.clone()
        });
        assert!(keyboard.is_some());
        assert!(!c.audio, "boot's DirectSound owns the device");
        assert_eq!(c.aspect, crate::DisplayAspect::Source);
        assert_eq!(c.scaling, crate::Scaling::Fit);
    }

    #[test]
    fn each_embedded_host_has_its_gpu_host() {
        // The backends per host are gfx's table (gfx::context's tests).
        let want = if cfg!(windows) { gfx::GpuHost::WindowsApp } else { gfx::GpuHost::DESKTOP };
        assert_eq!(host_surface::GPU, want);
        let want = if cfg!(windows) { SurfaceKind::Composition } else { SurfaceKind::Window };
        assert_eq!(host_surface::SURFACE, want);
    }

    #[test]
    fn a_null_layer_is_refused_before_any_device_work() {
        // SAFETY: null is checked first and nothing else is touched.
        let r = unsafe {
            Embedded::start(
                device_config(),
                std::ptr::null_mut(),
                (1920, 1080),
                Box::new(|_| Ok(())),
            )
        };
        assert!(r.is_err());
    }
}
