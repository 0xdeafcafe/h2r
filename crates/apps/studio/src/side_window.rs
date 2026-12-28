//! A window of ick's beside its main one: the Game window and the splash.
//! A wgpu surface on the main window's instance and device, and a Dear
//! ImGui context, platform and renderer of its own, so the main window's
//! frame and docking are untouched.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use dear_imgui_rs::{Context, ScopedActivationError, SuspendedContext, Ui};
use dear_imgui_wgpu::{FramebufferExtent, GammaMode, WgpuInitInfo, WgpuRenderer};
use dear_imgui_winit::{HiDpiMode, WinitPlatform};
use studio::viewport::Gpu;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

use super::{Win, imgui_err};

/// Runs `f` with a side window's context current. One context is current at
/// a time: the main window's is suspended around `f` and made current again
/// after, whatever `f` returned.
fn with_ctx<T>(main: &mut Option<Context>, side: &mut SuspendedContext, f: impl FnOnce(&mut Context) -> Result<T>) -> Result<T> {
    let ctx = main
        .take()
        .ok_or_else(|| anyhow!("ick's Dear ImGui context is not current"))?;
    let suspended = match ctx.suspend() {
        Ok(suspended) => suspended,
        Err(e) => {
            let why = e.to_string();
            *main = Some(e.into_owner());
            bail!("{why}");
        }
    };
    let result = side.try_with_active(f);
    *main = Some(suspended.activate_or_panic());
    match result {
        Ok(v) => Ok(v),
        Err(ScopedActivationError::Closure(e)) => Err(e),
        Err(ScopedActivationError::Scope(e)) => Err(anyhow!("its context: {e}")),
        Err(_) => Err(anyhow!("its context could not be made current")),
    }
}

pub(crate) struct SideWindow {
    pub window: Arc<Window>,
    appearance: (studio::theme::Theme, bool),
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    platform: WinitPlatform,
    renderer: WgpuRenderer,
    // Declared last: dropped after the platform and renderer.
    ctx: SuspendedContext,
}

impl SideWindow {
    /// Open one as `look` says. `begin` sets its context up: its theme and
    /// its fonts.
    pub fn open<T>(event_loop: &ActiveEventLoop, win: &mut Win, look: WindowAttributes, begin: impl FnOnce(&mut Context) -> T) -> Result<(Self, T)> {
        let window = Arc::new(event_loop.create_window(look.with_theme(crate::window_theme()))?);
        let surface = win.instance.create_surface(window.clone())?;
        let size = window.inner_size();
        let mut config = win.config.clone();
        config.width = size.width.max(1);
        config.height = size.height.max(1);
        surface.configure(&win.device, &config);
        let mut ctx = SuspendedContext::try_create().map_err(imgui_err)?;
        let format = config.format;
        let (device, queue) = (win.device.clone(), win.queue.clone());
        let attach = window.clone();
        let (platform, renderer, begun) = with_ctx(&mut win.ctx, &mut ctx, move |ctx| {
            let begun = begin(ctx);
            let mut platform = WinitPlatform::new(ctx).map_err(imgui_err)?;
            platform
                .attach_window(attach, HiDpiMode::Default, ctx)
                .map_err(imgui_err)?;
            let mut renderer = WgpuRenderer::new(WgpuInitInfo::new(device, queue, format), ctx).map_err(imgui_err)?;
            renderer.set_gamma_mode(if format.is_srgb() { GammaMode::Srgb } else { GammaMode::Linear });
            Ok((platform, renderer, begun))
        })?;
        Ok((Self { window, surface, config, platform, renderer, ctx, appearance: (studio::theme::choice(), studio::theme::is_light()) }, begun))
    }

    /// The window's event, to its own context's input.
    pub fn handle(&mut self, main: &mut Option<Context>, event: &WindowEvent) -> Result<()> {
        let id = self.window.id();
        let Self { platform, ctx, .. } = self;
        with_ctx(main, ctx, |ctx| {
            platform.handle_window_event(ctx, id, event).map_err(imgui_err)?;
            Ok(())
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device) {
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 && (size.width, size.height) != (self.config.width, self.config.height) {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(device, &self.config);
        }
    }

    /// One frame of it, over black. Whether the surface took one.
    pub fn draw(
        &mut self,
        main: &mut Option<Context>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gfx: &gfx::GfxContext,
        draw: impl FnOnce(&Ui, &mut Gpu<'_>),
    ) -> Result<bool> {
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(device, &self.config);
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                bail!("its surface failed with a wgpu validation error")
            }
        };
        let Self { window, platform, renderer, ctx, appearance, .. } = self;
        with_ctx(main, ctx, |ctx| {
            platform.prepare_frame(ctx, window).map_err(imgui_err)?;
            let current = (studio::theme::choice(), studio::theme::is_light());
            if *appearance != current {
                window.set_theme(crate::window_theme());
                studio::theme::apply(ctx.style_mut());
                *appearance = current;
            }
            let ui = studio::theme::typography::frame(ctx, [frame.texture.width(), frame.texture.height()], frame.texture.format());
            {
                let mut gpu = Gpu {
                    device,
                    queue,
                    renderer: &mut *renderer,
                    // The main window's device context: a viewport here
                    // draws the level through the game's renderer too.
                    ctx: Some(gfx),
                };
                draw(ui, &mut gpu);
            }
            platform.prepare_render(ui, window).map_err(imgui_err)?;
            let view = frame.texture.create_view(&Default::default());
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("h2studio side window"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let consumer = renderer.renderer_consumer().map_err(imgui_err)?;
                let pending = studio::theme::typography::finish(ctx, consumer).map_err(imgui_err)?;
                renderer
                    .render(pending, &mut pass, FramebufferExtent::from_texture(&frame.texture))
                    .map_err(imgui_err)?;
            }
            queue.submit([enc.finish()]);
            Ok(())
        })?;
        queue.present(frame);
        if reconfigure {
            self.surface.configure(device, &self.config);
        }
        Ok(true)
    }

    /// Shut it down in its own context and close it.
    pub fn close(self, main: &mut Option<Context>) {
        let Self { window, surface, mut platform, mut renderer, mut ctx, .. } = self;
        let title = window.title();
        let shut = with_ctx(main, &mut ctx, |ctx| {
            renderer.shutdown(ctx).map_err(imgui_err)?;
            platform.shutdown(ctx).map_err(imgui_err)?;
            Ok(())
        });
        if let Err(e) = shut {
            eprintln!("h2studio: closing the {title} window: {e:#}");
        }
        drop(renderer);
        drop(platform);
        drop(surface);
        drop(window);
        drop(ctx);
    }
}
