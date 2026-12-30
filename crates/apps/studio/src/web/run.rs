//! The web build's window loop (docs/apps/studio-web/web-editor.md, "How it
//! runs"): winit on the page's canvas, wgpu on WebGPU, Dear ImGui through
//! the `imgui-sys-v1` provider, and the shell's frame. It follows
//! `h2studio`'s own loop (`src/main.rs`, `Win`) with the parts the browser
//! changes: the device is made asynchronously and the canvas is the page's.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Context, Key};
use dear_imgui_wgpu::{FramebufferExtent, GammaMode, WgpuInitInfo, WgpuRenderer};
use dear_imgui_winit::{HiDpiMode, WinitPlatform};
use gfx::context::{GfxContext, GfxError, web_instance};
use gfx::options::GfxOptions;
use wasm_bindgen::JsCast;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::{Window, WindowId};

mod events;
mod game;

use super::page;
use super::shell::WebStudio;
use crate::viewport::Gpu;

/// The page's canvas (`web/ick.html`).
const CANVAS_ID: &str = "studio-canvas";

/// The window once the GPU is ready.
struct Win {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// The game's own device request, which the viewport's renderer needs.
    gpu: GfxContext,
    platform: WinitPlatform,
    renderer: WgpuRenderer,
    studio: WebStudio,
    /// The newest picture of the game that plays in the page.
    game: game::GamePicture,
    /// The visitor's notifications and the tab's title.
    reach: crate::app::notices::Reach,
    title: String,
    // Declared last: dropped after the platform and renderer.
    ctx: Context,
}

thread_local! {
    /// The window, from the task that made the device to the event loop.
    static READY: RefCell<Option<Result<Win, String>>> = const { RefCell::new(None) };
}

fn err(what: &str, e: impl std::fmt::Display) -> String {
    format!("{what}: {e}")
}

impl Win {
    async fn new(window: Arc<Window>) -> Result<Self, String> {
        // Before the first device: no compile threads, no cache file.
        gfx::options::set(GfxOptions::web());
        let instance = web_instance().await;
        let surface = instance.create_surface(window.clone()).map_err(|e| err("create_surface", e))?;
        let gpu = GfxContext::new(instance, Some(&surface)).await.map_err(|e| match e {
            GfxError::Adapter(e) => {
                format!("ick in the browser needs WebGPU, and this browser offers no adapter ({e}).")
            }
            e => err("WebGPU device", e),
        })?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or("the canvas offers no surface format")?;
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&gpu.device, &config);

        page::init_theme(window.theme() == Some(winit::window::Theme::Light));
        let (mut ctx, _fonts) = crate::context(None);
        // Dear ImGui knows a Mac at compile time, which a page is not: said
        // here, Cmd is the command key in every text field, as on the Mac.
        let platform = web_sys::window().and_then(|w| w.navigator().platform().ok()).unwrap_or_default();
        ctx.io_mut().set_config_macosx_behaviors(super::clipboard::apple(&platform));
        let mut platform = WinitPlatform::new(&mut ctx).map_err(|e| err("platform", e))?;
        platform
            .attach_window(window.clone(), HiDpiMode::Default, &mut ctx)
            .map_err(|e| err("attach window", e))?;
        let mut renderer = WgpuRenderer::new(WgpuInitInfo::new(gpu.device.clone(), gpu.queue.clone(), format), &mut ctx)
            .map_err(|e| err("renderer", e))?;
        renderer.set_gamma_mode(if format.is_srgb() { GammaMode::Srgb } else { GammaMode::Linear });
        let mut studio = WebStudio::new();
        if let Some(backdrop) = page::stored_backdrop() {
            studio.set_backdrop(backdrop);
        }
        if let Some(light) = page::stored_preview_light() {
            *studio.preview_light() = light;
        }
        let title = studio.title();
        Ok(Self { window, surface, config, gpu, platform, renderer, studio, game: Default::default(), reach: Default::default(), title, ctx })
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    fn interface(&mut self, clipboard: Option<Key>, pixels: [u32; 2]) -> Result<(), String> {
        if crate::theme::refresh(self.ctx.style_mut()) {
            page::show_theme();
        }
        let ui = crate::theme::typography::frame(&mut self.ctx, pixels, self.config.format);
        if let Some(key) = clipboard {
            events::give_field_ownership(ui, key);
        }
        let mut gpu = Gpu { device: &self.gpu.device, queue: &self.gpu.queue, renderer: &mut self.renderer, ctx: Some(&self.gpu) };
        let picture = self.game.follow(&mut gpu, self.studio.game_shows());
        self.studio.show_game(picture);
        let backdrop = self.studio.backdrop();
        let light = self.studio.preview_light().clone();
        self.studio.frame(ui, &mut gpu);
        if self.studio.backdrop() != backdrop {
            page::store_backdrop(self.studio.backdrop());
        }
        if *self.studio.preview_light() != light {
            page::store_preview_light(self.studio.preview_light());
        }
        self.platform.prepare_render(ui, &self.window).map_err(|e| err("prepare render", e))
    }

    fn draw(&mut self) -> Result<(), String> {
        for event in page::take() {
            self.studio.incoming(event);
        }
        page::status(self.studio.opening_workspace().then_some("Opening workspace…"));
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        if size.width != self.config.width || size.height != self.config.height {
            self.resize(size.width, size.height);
        }
        let (frame, reconfigure) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("surface acquisition failed with a wgpu validation error".into());
            }
        };
        self.platform.prepare_frame(&mut self.ctx, &self.window).map_err(|e| err("prepare frame", e))?;
        crate::perf::begin_frame();
        self.interface(None, [frame.texture.width(), frame.texture.height()])?;

        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("h2r-studio"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, a] = crate::theme::clear_colour(self.config.format.is_srgb());
                            wgpu::Color { r, g, b, a }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let consumer = self.renderer.renderer_consumer().map_err(|e| err("renderer", e))?;
            let pending = crate::theme::typography::finish(&mut self.ctx, consumer).map_err(|e| err("render", e))?;
            self.renderer
                .render(pending, &mut pass, FramebufferExtent::from_texture(&frame.texture))
                .map_err(|e| err("render", e))?;
        }
        self.gpu.queue.submit([enc.finish()]);
        self.gpu.queue.present(frame);
        crate::perf::end_frame();
        if reconfigure {
            self.surface.configure(&self.gpu.device, &self.config);
        }

        // Asked after the frame, inside the user-activation window of the
        // click or key press that asked, so the host's pickers may open.
        for request in self.studio.take_requests() {
            if let Some(failed) = page::ask(request) {
                self.studio.incoming(failed);
            }
        }
        let back = self.studio.tell(&mut self.reach);
        if back.forward {
            self.window.focus_window();
        }
        if let Some(note) = back.note {
            crate::ui::toast::stay(note);
        }
        let title = host_shell::progress::titled(&self.studio.title()).into_owned();
        if title != self.title {
            if let Some(d) = web_sys::window().and_then(|w| w.document()) {
                d.set_title(&title);
            }
            self.title = title;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Runner {
    win: Option<Rc<RefCell<Win>>>,
    listeners: Option<events::Listeners>,
    started: bool,
    touched_before_ready: bool,
}

impl Runner {
    /// The window, once the task that makes the device has finished.
    fn pick_up(&mut self, event_loop: &ActiveEventLoop) {
        if self.win.is_some() {
            return;
        }
        match READY.with_borrow_mut(Option::take) {
            Some(Ok(mut w)) => {
                if std::mem::take(&mut self.touched_before_ready) {
                    w.studio.input();
                }
                page::status(None);
                w.window.request_redraw();
                let win = Rc::new(RefCell::new(w));
                match events::Listeners::install(&win) {
                    Ok(listeners) => self.listeners = Some(listeners),
                    Err(e) => web_sys::console::error_2(&"Could not connect the clipboard".into(), &e),
                }
                self.win = Some(win);
            }
            Some(Err(e)) => {
                page::start_failed(&e);
                web_sys::console::error_1(&e.as_str().into());
                event_loop.exit();
            }
            None => {}
        }
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(CANVAS_ID))
            .and_then(|el| el.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let Some(canvas) = canvas else {
            page::start_failed("The page has no #studio-canvas.");
            event_loop.exit();
            return;
        };
        // The page sizes the canvas with CSS; winit follows its size and
        // pixel density.
        let attrs = Window::default_attributes().with_title(crate::brand::PRODUCT).with_canvas(Some(canvas));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                page::start_failed(&format!("create window: {e}"));
                event_loop.exit();
                return;
            }
        };
        page::status(Some("Starting the picture…"));
        let wake = window.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let made = Win::new(window).await;
            READY.with_borrow_mut(|r| *r = Some(made));
            wake.request_redraw();
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.pick_up(event_loop);
        let input = matches!(&event,
            WindowEvent::MouseInput { .. } | WindowEvent::Touch(winit::event::Touch { phase: TouchPhase::Started | TouchPhase::Ended, .. })
            | WindowEvent::Ime(Ime::Commit(_)) | WindowEvent::MouseWheel { .. }
        ) || matches!(&event, WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed);
        let Some(win) = self.win.as_ref() else {
            self.touched_before_ready |= input;
            return;
        };
        let win = &mut *win.borrow_mut();
        if input {
            win.studio.input();
        }
        if let Err(e) = win.platform.handle_window_event(&mut win.ctx, id, &event) {
            web_sys::console::error_1(&format!("{}: {e}", crate::brand::PRODUCT).into());
            return;
        }
        match event {
            WindowEvent::Resized(size) => {
                win.resize(size.width, size.height);
                win.window.request_redraw();
            }
            WindowEvent::Focused(focused) => win.studio.front(focused),
            WindowEvent::ThemeChanged(theme) => {
                crate::theme::system_changed(theme == winit::window::Theme::Light);
                win.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = win.draw() {
                    web_sys::console::error_1(&format!("{}: {e}", crate::brand::PRODUCT).into());
                }
                win.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.pick_up(event_loop);
    }
}

/// Start Studio on the page's `#studio-canvas`. Called once by
/// `studio-web`'s start function.
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        page::workspace_crashed();
        let message = format!("{} stopped: {info}", crate::brand::PRODUCT);
        web_sys::console::error_1(&message.as_str().into());
        page::start_failed(&message);
    }));
    page::install_clock();
    page::install_random();
    // Before the window is made, which has our menus' icons listed from its
    // first moment. Files that do not read are told on the pages of screens.
    #[cfg(feature = "web-screens")]
    if let Some(why) = crate::app::screen_kit::off() {
        web_sys::console::error_1(&why.into());
    }
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            page::start_failed(&format!("event loop: {e}"));
            return;
        }
    };
    // Redrawn on each animation frame (RedrawRequested asks for the next).
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop.spawn_app(Runner::default());
}
