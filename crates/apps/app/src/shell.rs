//! The winit side: window, surface, event routing, guest thread.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use timeline::host_clock::Instant as HostInstant;

use gfx::GfxContext;
use input::backend::keyboard::KeyboardMouse;
use input::bindings::MouseButton;
use input::pointer::{self, Button as PButton, PointerId};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio_out::{AudioOut, FALLBACK_RATE};
use crate::forge_overlay;
use crate::fps::DisplaySchedule;
use crate::frame::{self, Compositor, FrameSource, FrameStats};
use crate::keymap::{self, Shortcut};
use crate::lifecycle::Lifecycle;
use crate::menu_overlay::{self, MenuRenderer};
use crate::overlay::marks::{MarkFrameStatus, MarkRenderer};
use gfx::world_lines::TrisLayer;
use crate::overlay::{EditorPlateRenderer, OverlayRenderer};
use crate::pacing::{PaceStats, Pacer, ShownSpread, WindowedRate};
use crate::scale::Viewport;
use crate::surface::{SurfaceKind, WindowSurface};
use crate::theater_overlay;
use crate::watermark::{LiveStats, Panels, WatermarkRenderer};
use crate::worker::{GuestFn, GuestWorker};
use crate::{AppConfig, ExitReport, GuestExit, GuestHost};

#[derive(Debug)]
enum UserEvent {
    /// A frame was published since the last wake.
    Frame,
    /// The guest thread finished.
    GuestExited,
    /// The editor changed its plate or asked for focus.
    EditorChanged,
    /// A [`crate::Closer`] asked to close.
    Close,
    /// `host.pause` asked for the window's pause
    /// ([`agent_proto::host_pause`]).
    HostPause,
    /// `host.quit` asked to close the window ([`agent_proto::host_quit`]).
    Quit,
    /// `host.window.resize` asked for a size or fullscreen
    /// ([`agent_proto::host_window`]).
    HostWindow,
}

struct Gpu {
    window: Arc<Window>,
    ctx: GfxContext,
    surface: WindowSurface,
    compositor: Compositor,
    overlay: OverlayRenderer,
    editor: Option<EditorPlateRenderer>,
    marks: MarkRenderer,
    watermark: WatermarkRenderer,
    menu: MenuRenderer,
    theater: Option<theater_overlay::Renderer>,
    /// The adapter's backend, lower case (`metal`), for the watermark.
    backend: String,
    source: FrameSource,
    /// Where the guest frame landed at the last draw: the menu pointer's
    /// frame.
    last_viewport: Viewport,
    #[cfg(target_os = "macos")]
    metal_resize: Option<crate::metal_resize::MetalResize>,
    #[cfg(target_os = "macos")]
    last_presented_size: (u32, u32),
}

/// How often the watermark's numbers change.
const WATERMARK_REFRESH: Duration = Duration::from_millis(250);

/// The watermark's text and when it was made.
struct WatermarkText {
    at: Instant,
    /// The game's frames by then (`timeline::frames`), for its fps
    /// without frame stats.
    frames: u64,
    panels: Panels,
}

/// The title's rates average this long: the guest can present slower than
/// once a second, where a one-second window reads 0.
const STATUS_WINDOW: Duration = Duration::from_secs(5);

struct Status {
    last: Instant,
    /// The guest's own presents.
    guest: WindowedRate,
    /// In-between frames the render thread made (`FrameStats::made`).
    made: WindowedRate,
    /// The game's frames the render thread drew and published
    /// (`published - made`): below `guest` when it fell behind and drew only the
    /// newest of the frames sealed meanwhile.
    drawn: WindowedRate,
    shown: WindowedRate,
    dropped: WindowedRate,
    /// How evenly new frames reached the window (the watermark's `shown`
    /// line).
    spread: ShownSpread,
    epoch: Instant,
}

struct Shell {
    config: AppConfig,
    guest: Option<GuestFn>,
    proxy: EventLoopProxy<UserEvent>,
    gpu: Option<Gpu>,
    keyboard: Option<KeyboardMouse>,
    audio: Option<AudioOut>,
    life: Lifecycle,
    worker: Option<GuestWorker>,
    exit: Option<GuestExit>,
    pace_stats: Arc<Mutex<PaceStats>>,
    init_error: Option<anyhow::Error>,
    captured: bool,
    super_held: bool,
    shift_held: bool,
    ime_composing: bool,
    feedback: crate::incursion_feedback::desktop::Feedback,
    ime_allowed: bool,
    #[cfg(target_os = "linux")]
    steam_keyboard: Option<crate::steam_keyboard::SteamKeyboard>,
    user_paused: bool,
    focus_paused: bool,
    closing: bool,
    status: Status,
    frames_at_exit: FrameStats,
    window_stats: crate::redraw_stats::WindowStats,
    /// The banner generation last drawn.
    banner_drawn: u64,
    editor_redraw: EditorRedraw,
    mark_frame_status: Option<MarkFrameStatus>,
    restart_requested: bool,
    watermark_text: Option<WatermarkText>,
    theater_view: theater_overlay::View,
    theater_refresh: Instant,
    theater_screenshot: Option<std::path::PathBuf>,
    theater_cursor: Option<(f64, f64)>,
    /// The mouse is a menu pointer ([`input::pointer::menu_up`] seen last
    /// turn): the OS cursor is hidden and mouse capture released.
    menu_pointer: bool,
    /// Mouse capture was held when the menu came up; restored when it goes.
    capture_before_menu: bool,
    /// What `host.screenshot`'s capture needs ([`agent_proto::host_shot`]),
    /// once the window and its frame handoff are up.
    shot_parts: Arc<Mutex<Option<(GfxContext, FrameSource)>>>,
    /// The window's own redraw clock above 30 fps (`AppConfig::fps`).
    display: DisplaySchedule,
    /// `host.window.resize`'s size not yet taken, asked again on each
    /// resize (leaving fullscreen animates, and the window keeps its
    /// windowed size until it has), with the asks left.
    window_size: Option<((u32, u32), u8)>,
    redraw_gate: RedrawGate,
}

/// Whether an event-loop turn asks the window for a redraw. A redraw of
/// a wholly hidden window (minimised, on another Space, covered) acquires
/// nothing and returns, so what `about_to_wait` asks a redraw for (a debug
/// menu change, the watermark's numbers, the display grid) stays undrawn
/// and the next turn asked again at once: the main thread spun a core for
/// as long as the window was hidden. A hidden window asks for none; a
/// publish, a resize and `Occluded(false)` still redraw, and the first
/// redraw that acquires clears it.
#[derive(Default)]
struct RedrawGate {
    hidden: bool,
}

impl RedrawGate {
    /// The window's `Occluded` event, or a redraw's acquire: hidden when
    /// it found the window wholly hidden.
    fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// Whether a turn that `wanted` a redraw asks for one (once, however
    /// many of its checks wanted it).
    fn ask(&self, wanted: bool) -> bool {
        wanted && !self.hidden
    }
}

/// Keep an expired or changed overlay dirty until a replacement presents.
#[derive(Default)]
struct EditorRedraw {
    expires: Option<HostInstant>,
    changed: bool,
    retry_at: Option<HostInstant>,
}

const EDITOR_REDRAW_RETRY: Duration = Duration::from_millis(100);

impl EditorRedraw {
    fn change(&mut self) {
        self.changed = true;
    }

    fn presented(&mut self, expires: Option<HostInstant>) {
        self.expires = expires;
        self.changed = false;
        self.retry_at = None;
    }

    fn schedule(&mut self, now: HostInstant) -> (bool, Option<HostInstant>) {
        if !self.changed && self.expires.is_none_or(|expires| now < expires) {
            return (false, self.expires);
        }
        if let Some(retry) = self.retry_at
            && now < retry
        {
            return (false, Some(retry));
        }
        let retry = now + EDITOR_REDRAW_RETRY;
        self.retry_at = Some(retry);
        (true, Some(retry))
    }
}

/// The activation policy of a game a tool owns (`AppConfig::tool_owned`):
/// no Dock icon, no app-switcher entry, no focus taken. A hidden game (its
/// picture shown inside the tool) may never activate; one with its own
/// window may, when the tool asks (`editor.focus`).
#[cfg(target_os = "macos")]
fn owned_policy(hidden: bool) -> winit::platform::macos::ActivationPolicy {
    use winit::platform::macos::ActivationPolicy;
    if hidden { ActivationPolicy::Prohibited } else { ActivationPolicy::Accessory }
}

/// Keeps macOS from napping the process. App Nap drops a process whose
/// window is covered to background priority, and on a busy machine the game
/// then stops ticking and its agent socket stops answering. The activity is
/// held for the life of the process; the display and the machine may still
/// sleep.
#[cfg(target_os = "macos")]
fn hold_awake() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let reason = NSString::from_str("the game runs while its window is covered");
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep | NSActivityOptions::LatencyCritical,
        &reason,
    );
    std::mem::forget(activity);
}

pub(crate) fn run(config: AppConfig, guest: GuestFn) -> anyhow::Result<ExitReport> {
    #[cfg(target_os = "macos")]
    hold_awake();
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    if config.tool_owned {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder
            .with_activation_policy(owned_policy(config.hidden))
            .with_activate_ignoring_other_apps(false)
            .with_default_menu(false);
    }
    let event_loop = builder.build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let now = Instant::now();
    let config_fps = config.fps;
    let mut shell = Shell {
        proxy: event_loop.create_proxy(),
        config,
        guest: Some(guest),
        gpu: None,
        keyboard: None,
        audio: None,
        life: Lifecycle::new(),
        worker: None,
        exit: None,
        pace_stats: Arc::default(),
        init_error: None,
        captured: false,
        super_held: false,
        shift_held: false,
        ime_composing: false,
        feedback: Default::default(),
        ime_allowed: false,
        #[cfg(target_os = "linux")]
        steam_keyboard: crate::steam_keyboard::SteamKeyboard::from_env(),
        user_paused: false,
        focus_paused: false,
        closing: false,
        window_size: None,
        status: Status {
            last: now,
            guest: WindowedRate::new(STATUS_WINDOW),
            made: WindowedRate::new(STATUS_WINDOW),
            drawn: WindowedRate::new(STATUS_WINDOW),
            shown: WindowedRate::new(STATUS_WINDOW),
            dropped: WindowedRate::new(STATUS_WINDOW),
            spread: ShownSpread::new(STATUS_WINDOW),
            epoch: now,
        },
        frames_at_exit: FrameStats::default(),
        window_stats: Default::default(),
        banner_drawn: 0,
        editor_redraw: EditorRedraw::default(),
        mark_frame_status: None,
        restart_requested: false,
        watermark_text: None,
        theater_view: theater_overlay::View::default(),
        theater_refresh: now,
        theater_screenshot: None,
        theater_cursor: None,
        menu_pointer: false,
        capture_before_menu: false,
        shot_parts: Arc::default(),
        display: DisplaySchedule::new(config_fps),
        redraw_gate: RedrawGate::default(),
    };
    if let Some(c) = &shell.config.closer {
        let proxy = shell.proxy.clone();
        c.attach(
            shell.life.clone(),
            Box::new(move || {
                let _ = proxy.send_event(UserEvent::Close);
            }),
        );
    }
    // host.pause reaches this window's pause (Cmd+P's) through the hub.
    struct HostPauseAttached;
    impl Drop for HostPauseAttached {
        fn drop(&mut self) {
            agent_proto::host_pause::hub().detach();
        }
    }
    let proxy = shell.proxy.clone();
    agent_proto::host_pause::hub().attach(Box::new(move || {
        let _ = proxy.send_event(UserEvent::HostPause);
    }));
    let _host_pause = HostPauseAttached;
    // host.screenshot captures the newest frame through the hub.
    struct HostShotAttached;
    impl Drop for HostShotAttached {
        fn drop(&mut self) {
            agent_proto::host_shot::hub().detach();
        }
    }
    let parts = Arc::clone(&shell.shot_parts);
    let dir = shell.config.screenshots.clone();
    agent_proto::host_shot::hub().attach(Box::new(move |path| {
        host_shot(&parts, &dir, path)
    }));
    let _host_shot = HostShotAttached;
    // render.picture reads the same handoff back (crate::picture).
    let _picture = crate::picture::attach(Arc::clone(&shell.shot_parts));
    // host.quit closes the window as its close button does (the lab's
    // takeover, docs/apps/cli/lab.md).
    struct HostQuitAttached;
    impl Drop for HostQuitAttached {
        fn drop(&mut self) {
            agent_proto::host_quit::hub().detach();
        }
    }
    let proxy = shell.proxy.clone();
    agent_proto::host_quit::hub().attach(Box::new(move || {
        let _ = proxy.send_event(UserEvent::Quit);
    }));
    let _host_quit = HostQuitAttached;
    // host.window.resize sizes the window or changes its fullscreen
    // (aspect and field-of-view checks, docs/extensions/agent/agent-api.md).
    struct HostWindowAttached;
    impl Drop for HostWindowAttached {
        fn drop(&mut self) {
            agent_proto::host_window::hub().detach();
        }
    }
    let proxy = shell.proxy.clone();
    agent_proto::host_window::hub().attach(Box::new(move || {
        let _ = proxy.send_event(UserEvent::HostWindow);
    }));
    let _host_window = HostWindowAttached;
    event_loop.run_app(&mut shell)?;
    if let Some(e) = shell.init_error.take() {
        return Err(e);
    }
    shell.stop_guest();
    if let Some(g) = &shell.gpu {
        shell.frames_at_exit = g.source.stats();
    }
    Ok(ExitReport {
        guest: shell.exit.take().unwrap_or(GuestExit::NotStarted),
        frames: shell.frames_at_exit,
        pacing: *shell.pace_stats.lock().unwrap_or_else(|e| e.into_inner()),
        window: shell.window_stats,
        restart_requested: shell.restart_requested,
    })
}

/// `host.screenshot`'s capture ([`agent_proto::host_shot`]): the newest
/// frame of the window's handoff as a PNG, at `path` or a new file under
/// `dir` (`AppConfig::screenshots`). Runs on the asking thread, the menu's
/// included, so it never waits on the event loop.
fn host_shot(
    parts: &Mutex<Option<(GfxContext, FrameSource)>>,
    dir: &Option<std::path::PathBuf>,
    path: Option<std::path::PathBuf>,
) -> Result<agent_proto::host_shot::Shot, String> {
    let (ctx, source) = parts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("the window is still starting")?;
    let frame = source.peek().ok_or("no frame to capture yet")?;
    let path = match path {
        Some(p) => p,
        None => {
            let dir = dir
                .as_ref()
                .ok_or("this window has no screenshots directory; pass a path")?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            dir.join(format!("h2-{now}.png"))
        }
    };
    let (width, height) = theater_overlay::screenshot_to(&ctx, &frame, &path)?;
    Ok(agent_proto::host_shot::Shot {
        path,
        width,
        height,
    })
}

impl Shell {
    fn init(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let mut initial = self.config.window_size;
        if self.config.window_matches_monitor_aspect
            && let Some(monitor) = event_loop.primary_monitor()
        {
            let logical = monitor.size().to_logical::<u32>(monitor.scale_factor());
            initial = crate::scale::initial_monitor_window(initial, (logical.width, logical.height));
        }
        let (w, h) = initial;
        let mut attrs = Window::default_attributes()
            .with_title(self.config.title.clone())
            .with_inner_size(LogicalSize::new(w.max(160), h.max(120)))
            .with_min_inner_size(LogicalSize::new(160, 120))
            .with_visible(!self.config.hidden);
        // The editor measures its picture pane in framebuffer pixels, the
        // same units as a later host.window.resize. Scaling a second time
        // allocates four times the requested pixels on a 2x display.
        if let Some((width, height)) = self.config.editor_pixels {
            attrs = attrs
                .with_min_inner_size(PhysicalSize::new(64_u32, 64))
                .with_inner_size(PhysicalSize::new(width, height));
        }
        if let Some((index, count)) = self.config.tile
            && let Some(monitor) = event_loop.primary_monitor()
        {
            let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
            if let Some((x, y, w, h)) =
                crate::tile::tile((size.width, size.height), 40.0, index, count)
            {
                attrs = attrs
                    .with_position(winit::dpi::LogicalPosition::new(x, y))
                    .with_inner_size(LogicalSize::new(w, h));
            }
        }
        if self.config.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(event_loop.create_window(attrs)?);
        // No bundle carries an .icns, so the Dock shows a generic icon
        // unless the app sets one (content/app-icon).
        #[cfg(target_os = "macos")]
        if !self.config.tool_owned {
            app_icon::set_dock_icon();
        }
        let size = window.inner_size();
        let instance = gfx::instance();
        let surface = instance.create_surface(Arc::clone(&window))?;
        let ctx = pollster::block_on(GfxContext::new(instance, Some(&surface)))?;
        let info = ctx.adapter.get_info();
        #[cfg(target_os = "macos")]
        let metal_resize = if info.backend == wgpu::Backend::Metal {
            crate::metal_resize::MetalResize::new(&window, &surface)
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let size = metal_resize
            .as_ref()
            .map_or(size, |metal| metal.drawable_size());
        let mut surface = WindowSurface::new(
            &ctx,
            surface,
            (size.width, size.height),
            &self.config,
            SurfaceKind::Window,
        )?;
        surface.resize((size.width, size.height), window.fullscreen().is_some());
        eprintln!(
            "app: {} ({:?}), surface {:?}",
            info.name, info.backend, surface.config.format
        );

        let (sink, source) = frame::channel(&ctx);
        let proxy = self.proxy.clone();
        source.set_waker(move || {
            let _ = proxy.send_event(UserEvent::Frame);
        });
        // host.screenshot's capture reads the newest frame of this handoff.
        *self.shot_parts.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((crate::share_context(&ctx), source.clone()));

        let audio = if self.config.audio {
            match AudioOut::start_default() {
                Ok(a) => {
                    eprintln!(
                        "app: audio on {} at {} Hz",
                        a.device_name(),
                        a.sample_rate()
                    );
                    a
                }
                Err(e) => {
                    eprintln!("app: no audio output ({e}); the guest mixes into a silent mixer");
                    AudioOut::silent(FALLBACK_RATE, Some(self.life.clone()))
                }
            }
        } else {
            AudioOut::silent(FALLBACK_RATE, Some(self.life.clone()))
        };

        let (input, keyboard) = crate::build_input(&self.config);
        self.keyboard = keyboard.clone();
        let host = GuestHost {
            native_size: surface.native_size.clone(),
            gfx: crate::share_context(&ctx),
            sink,
            input: Some(input),
            keyboard,
            mixer: Arc::clone(audio.mixer()),
            sample_rate: audio.sample_rate(),
            life: self.life.clone(),
            pacer: Pacer::new(self.config.pacing),
            epoch: Instant::now(),
            pace_stats: Arc::clone(&self.pace_stats),
            _source: None,
            _picture: None,
            _discard: None,
        };
        self.audio = Some(audio);

        if let Some(editor) = &self.config.editor_link {
            let proxy = self.proxy.clone();
            editor.set_waker(Arc::new(move || {
                let _ = proxy.send_event(UserEvent::EditorChanged);
            }));
        }
        let guest = self.guest.take().expect("init runs once");
        let proxy = self.proxy.clone();
        self.worker = Some(GuestWorker::spawn(host, guest, move || {
            let _ = proxy.send_event(UserEvent::GuestExited);
        })?);

        window.request_redraw();
        self.gpu = Some(Gpu {
            window,
            compositor: Compositor::new(&ctx.device),
            overlay: OverlayRenderer::new(&ctx.device),
            editor: self
                .config
                .editor_link
                .as_ref()
                .map(|_| EditorPlateRenderer::new(&ctx.device)),
            marks: MarkRenderer::default(),
            watermark: WatermarkRenderer::new(&ctx.device),
            menu: MenuRenderer::new(&ctx.device),
            theater: self
                .config
                .theater
                .is_some()
                .then(|| theater_overlay::Renderer::new(&ctx.device)),
            backend: format!("{:?}", info.backend).to_lowercase(),
            ctx,
            surface,
            source,
            last_viewport: Viewport::default(),
            #[cfg(target_os = "macos")]
            metal_resize,
            #[cfg(target_os = "macos")]
            last_presented_size: (0, 0),
        });
        Ok(())
    }

    fn redraw(&mut self, size: Option<PhysicalSize<u32>>) {
        let Some(g) = self.gpu.as_mut() else { return };
        // AppKit can call drawRect before delivering Resized. A queued
        // resize event can also refer to an older size than the live view.
        #[cfg(target_os = "macos")]
        let size = g
            .metal_resize
            .as_ref()
            .map(|metal| metal.drawable_size())
            .or(size);
        let size = size.unwrap_or_else(|| g.window.inner_size());
        if size.width == 0 || size.height == 0 {
            return;
        }
        g.surface.resize((size.width, size.height), g.window.fullscreen().is_some());
        let size = g.surface.size();
        #[cfg(target_os = "macos")]
        let transaction = g
            .metal_resize
            .as_ref()
            .and_then(|metal| metal.transaction(size != g.last_presented_size));
        let redraw_began = Instant::now();
        let Some(target) = g.surface.acquire(&g.ctx) else {
            self.window_stats.miss(redraw_began.elapsed());
            self.redraw_gate.set_hidden(g.surface.occluded());
            if g.surface.needs_configure() {
                g.window.request_redraw();
            }
            return;
        };
        let acquire_took = redraw_began.elapsed();
        self.redraw_gate.set_hidden(false);
        let frame = g.source.latest();
        let view = target.texture.create_view(&Default::default());
        let viewport = g.surface.viewport(frame.as_ref());
        g.last_viewport = viewport;
        let mut enc = g
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("app present"),
            });
        g.compositor.draw(
            &g.ctx.device,
            &mut enc,
            frame.as_ref().map(|f| &f.view),
            &view,
            g.surface.config.format,
            viewport,
            self.config.filter,
            wgpu::Color::BLACK,
        );
        let now = HostInstant::now();
        let mut overlay_expires = None;
        let mut mark_status = MarkFrameStatus::Waiting;
        let probing = gfx::world_lines::probe::PRESENTED.armed();
        let mut anchors = Vec::new();
        if let Some(frame) = &frame {
            if frame.loading {
                mark_status = MarkFrameStatus::Loading;
            } else {
                let mut drawn_generation = None;
                if let Some(marks) = frame.marks.marks() {
                    g.marks.begin();
                    // Fills under the lines, glyphs over them.
                    marks.visit_tris(now, TrisLayer::Fill, &mut |cameras, tris| {
                        g.marks.push_tris(&tris, cameras, viewport, g.surface.size());
                    });
                    let shown = marks.visit(now, &mut |cameras, mark| {
                        if probing && anchors.len() < gfx::world_lines::probe::ANCHORS {
                            anchors.push(crate::overlay::marks::anchor_pixels(
                                cameras,
                                viewport,
                                mark.anchor,
                            ));
                        }
                        g.marks.push(&mark, cameras, viewport, g.surface.size());
                    });
                    marks.visit_tris(now, TrisLayer::Glyph, &mut |cameras, tris| {
                        g.marks.push_tris(&tris, cameras, viewport, g.surface.size());
                    });
                    marks.visit_hud(now, &mut |mark| {
                        g.marks.push_hud(&mark, viewport, g.surface.size());
                    });
                    overlay_expires = shown.expires;
                    drawn_generation = shown.editor_generation;
                    g.marks.draw(
                        &g.ctx.device,
                        &g.ctx.queue,
                        &mut enc,
                        &view,
                        g.surface.config.format,
                    );
                }
                mark_status = frame.marks.status(drawn_generation);
            }
        }
        if probing {
            crate::overlay::marks::record_probe(
                frame.as_ref().map(|f| &f.marks),
                frame.as_ref().is_some_and(|f| f.loading),
                anchors,
                now,
            );
        }
        // The cheat line is the watermark's, but it stays while the perf
        // overlay is off, and goes while the debug menu covers the corner.
        let menu_open = self
            .config
            .debug_menu
            .as_ref()
            .is_some_and(debug_menu::Shared::is_open);
        let mut notice = self.config.banner.as_ref().and_then(|banner| {
            self.banner_drawn = banner.generation();
            banner.visible()
        });
        // A short confirmation borrows the notice plate without replacing
        // any persistent banner or changing its dismissal/restart state.
        if let Some((toast, expires)) = &self.feedback.toast
            && now < *expires
            && !menu_open
            && notice.as_ref().is_none_or(|n| n.kind != crate::NoticeKind::Crashed)
        {
            if let Some(banner) = &mut notice {
                banner.text.push('\n');
                banner.text.push_str(&toast.text);
            } else {
                notice = Some(toast.clone());
            }
            overlay_expires = Some(overlay_expires.map_or(*expires, |t| t.min(*expires)));
        }
        if frame.as_ref().is_some_and(|f| f.loading) {
            self.watermark_text = None;
        } else if let Some(wm) = &self.config.watermark
            && wm.visible()
        {
            let frames = timeline::frames();
            let stale = self
                .watermark_text
                .as_ref()
                .is_none_or(|t| t.at.elapsed() >= WATERMARK_REFRESH);
            if stale {
                let stats = timeline::phase::window_summary()
                    .map(|s| LiveStats::from_summary(&s))
                    .or_else(|| {
                        let t = self.watermark_text.as_ref()?;
                        LiveStats::from_rate(
                            frames.saturating_sub(t.frames),
                            t.at.elapsed().as_secs_f64(),
                        )
                    });
                let dropped = self.status.dropped.count();
                let shown = self
                    .status
                    .spread
                    .spread(self.status.epoch.elapsed())
                    .map(|s| crate::pacing::Spread { dropped, ..s });
                self.watermark_text = Some(WatermarkText {
                    at: Instant::now(),
                    frames,
                    panels: wm.panels(stats.as_ref(), shown.as_ref(), &g.backend),
                });
            }
            if let Some(t) = &self.watermark_text {
                let mut panels = t.panels.clone();
                if let Some(f) = &frame {
                    let (rw, rh) = f.size;
                    let (dw, dh) = size;
                    panels.live.push(format!("raster {rw}x{rh}"));
                    panels.live.push(format!("drawable {dw}x{dh}"));
                }
                if menu_open {
                    panels.cheats.clear();
                }
                g.watermark.draw(
                    &g.ctx.device,
                    &g.ctx.queue,
                    &mut enc,
                    &panels,
                    &view,
                    g.surface.config.format,
                    size,
                    viewport,
                    crate::overlay::notice_bottom(notice.as_ref()),
                );
            }
        } else if let Some(wm) = &self.config.watermark
            && !menu_open
        {
            let panels = Panels {
                cheats: wm.cheat_panel(),
                ..Panels::default()
            };
            if !panels.cheats.is_empty() {
                g.watermark.draw(
                    &g.ctx.device,
                    &g.ctx.queue,
                    &mut enc,
                    &panels,
                    &view,
                    g.surface.config.format,
                    size,
                    viewport,
                    0,
                );
            }
        }
        // While the debug menu is open, the banner and the editor plate
        // are lines inside it (docs/extensions/debug-menu/debug-menu.md "Layout"), so
        // nothing is drawn over the menu. While it is closed they are drawn
        // as plates, and the menu's lone result keeps clear of them.
        let mut in_menu: Vec<debug_menu::Line> = Vec::new();
        let mut plates: Vec<Viewport> = Vec::new();
        if menu_open && let Some(n) = &notice {
            in_menu.push(debug_menu::Line {
                text: n.text.clone(),
                tone: menu_overlay::notice_tone(n.kind),
                row: None,
                look: None,
            });
        }
        if let Some(editor) = &self.config.editor_link
            && let Some(renderer) = &mut g.editor
            && let Some((plate, expires)) = editor.current(now)
        {
            overlay_expires = Some(overlay_expires.map_or(expires, |marks| marks.min(expires)));
            if menu_open {
                in_menu.push(debug_menu::Line {
                    text: plate.lines().collect::<Vec<_>>().join("\n"),
                    tone: menu_overlay::notice_tone(plate.tone),
                    row: None,
                    look: None,
                });
            } else if let Some(at) = renderer.draw(
                &g.ctx.device,
                &g.ctx.queue,
                &mut enc,
                &plate,
                notice.is_some(),
                &view,
                g.surface.config.format,
                g.surface.size(),
            ) {
                plates.push(at);
            }
        }
        if let Some(renderer) = &mut g.theater {
            renderer.draw(
                &g.ctx,
                &mut enc,
                &self.theater_view,
                &view,
                g.surface.config.format,
                size,
                viewport,
            );
        }
        if !menu_open && let Some(notice) = &notice {
            plates.push(g.overlay.draw(
                &g.ctx.device,
                &g.ctx.queue,
                &mut enc,
                notice,
                &view,
                g.surface.config.format,
                size,
            ));
        }
        // The debug menu over everything else, never under a plate.
        if let Some(lines) = self
            .config
            .debug_menu
            .as_ref()
            .and_then(|menu| menu.lines_with(&in_menu))
        {
            g.menu.draw(
                &g.ctx.device,
                &g.ctx.queue,
                &mut enc,
                &lines,
                &view,
                g.surface.config.format,
                size,
                viewport,
                &plates,
            );
        }
        g.ctx.queue.submit([enc.finish()]);
        g.window.pre_present_notify();
        // On the device's turn: between the render thread's submits, never
        // while it finishes an encoder (gfx::turn).
        let present_began = Instant::now();
        {
            let _turn = gfx::turn::hold();
            g.ctx.queue.present(target);
        }
        self.window_stats
            .drawn(acquire_took, present_began.elapsed(), redraw_began.elapsed());
        if frame.as_ref().is_some_and(|f| f.new && !f.loading) {
            let at = self.status.epoch.elapsed();
            self.status.spread.shown(at);
            crate::pacing::observed(crate::pacing::FrameEvent::Shown(at));
        }
        #[cfg(target_os = "macos")]
        {
            drop(transaction);
            g.last_presented_size = size;
        }
        self.editor_redraw.presented(overlay_expires);
        if let Some(editor) = &self.config.editor_link
            && self.mark_frame_status != Some(mark_status)
        {
            editor.set_mark_frame_status(mark_status);
            self.mark_frame_status = Some(mark_status);
        }
        if let Some(theater) = &self.config.theater
            && let Some(dir) = self.theater_screenshot.take()
        {
            theater.0.screenshot_saved(theater_overlay::screenshot(&g.ctx, frame.as_ref(), &dir));
        }
    }

    fn update_status(&mut self) {
        let Some(g) = self.gpu.as_ref() else { return };
        let dt = self.status.last.elapsed();
        if dt < Duration::from_secs(1) {
            return;
        }
        let stats = g.source.stats();
        let now = self.status.epoch.elapsed();
        // The game's frames (the frame clock), and of them the ones drawn
        // and published; in-between frames are counted apart.
        let guest_fps = self.status.guest.record(now, timeline::frames());
        let drawn_fps = self
            .status
            .drawn
            .record(now, stats.published.saturating_sub(stats.made));
        let made_fps = self.status.made.record(now, stats.made);
        let shown_fps = self.status.shown.record(now, stats.shown);
        // Frames the window replaced unshown, and sealed frames the render
        // thread never took (the game never waits for it).
        let dropped = stats.dropped + timeline::scenes_dropped();
        self.status.dropped.record(now, dropped);
        crate::pacing::observed(crate::pacing::FrameEvent::Dropped(dropped));
        self.status.last = Instant::now();
        let mut line = format!(
            "{} | guest {:.1} fps | drawn {:.1} fps",
            self.config.title, guest_fps, drawn_fps
        );
        if made_fps > 0.0 {
            line.push_str(&format!(" | made {made_fps:.1} fps"));
        }
        line.push_str(&format!(
            " | shown {:.1} fps | dropped {} (last {}s)",
            shown_fps,
            self.status.dropped.count(),
            STATUS_WINDOW.as_secs()
        ));
        if self.life.is_paused() {
            line.push_str(" | paused");
        }
        if let Some(e) = &self.exit {
            line.push_str(&format!(" | guest exited: {}", describe(e)));
        }
        if self.config.log_status {
            eprintln!("{line}");
        }
        if self.config.status_in_title {
            g.window.set_title(&line);
        }
    }

    /// A menu is up and nothing with priority (the debug menu, the theater
    /// player) owns the mouse: it is the menu pointer.
    fn menu_pointer_live(&self) -> bool {
        pointer::menu_up()
            && !self.theater_view.playing
            && !self.config.debug_menu.as_ref().is_some_and(debug_menu::Shared::is_open)
    }

    /// Follows [`menu_pointer_live`](Self::menu_pointer_live): on rising,
    /// release mouse capture and hide the OS cursor (the game draws its
    /// own); on falling, show it again, restore capture if it was held and
    /// let go of the pointer.
    fn follow_menu_pointer(&mut self) {
        let live = self.menu_pointer_live();
        if live == self.menu_pointer {
            return;
        }
        self.menu_pointer = live;
        if live {
            self.capture_before_menu = self.captured;
            self.capture(false);
            if let Some(g) = &self.gpu {
                g.window.set_cursor_visible(false);
            }
        } else {
            pointer::set_pos(PointerId::Mouse, None);
            pointer::set_button(PointerId::Mouse, PButton::Primary, false);
            pointer::set_button(PointerId::Mouse, PButton::Secondary, false);
            if let Some(g) = &self.gpu {
                g.window.set_cursor_visible(true);
            }
            if std::mem::take(&mut self.capture_before_menu) {
                self.capture(true);
            }
        }
    }

    fn capture(&mut self, on: bool) {
        let Some(g) = self.gpu.as_ref() else { return };
        if on == self.captured {
            return;
        }
        if on {
            let grabbed = g
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| g.window.set_cursor_grab(CursorGrabMode::Confined));
            if let Err(e) = grabbed {
                eprintln!("app: mouse capture unavailable: {e}");
                return;
            }
            g.window.set_cursor_visible(false);
        } else {
            let _ = g.window.set_cursor_grab(CursorGrabMode::None);
            g.window.set_cursor_visible(true);
            if let Some(kb) = &self.keyboard {
                for b in [
                    MouseButton::Left,
                    MouseButton::Right,
                    MouseButton::Middle,
                    MouseButton::Back,
                    MouseButton::Forward,
                ] {
                    kb.mouse_button(b, false);
                }
            }
        }
        self.captured = on;
    }

    fn apply_pause(&mut self) {
        let paused = self.user_paused || self.focus_paused;
        if paused != self.life.pause_requested() {
            self.life.set_paused(paused);
            if let Some(a) = &self.audio {
                if paused { a.pause() } else { a.resume() }
            }
        }
        // host.pause and host.step see Cmd+P's pause, whoever set it.
        agent_proto::host_pause::hub().report(self.user_paused);
    }

    /// `host.pause`'s request, applied as Cmd+P applies its own.
    fn take_host_pause(&mut self) {
        if let Some(on) = agent_proto::host_pause::hub().take_request() {
            self.user_paused = on;
            self.apply_pause();
        }
    }

    /// `host.window.resize`'s request, applied to the window: fullscreen
    /// first, then the inner size in physical pixels.
    fn take_host_window(&mut self) {
        let Some(r) = agent_proto::host_window::hub().take_request() else {
            return;
        };
        if let Some(g) = &self.gpu {
            if g.window.fullscreen().is_some() != r.fullscreen {
                g.window.set_fullscreen(r.fullscreen.then_some(Fullscreen::Borderless(None)));
            }
            if let Some((w, h)) = r.size {
                let _ = g.window.request_inner_size(PhysicalSize::new(w, h));
            }
            g.window.request_redraw();
        }
        self.window_size = r.size.map(|size| (size, 3));
        self.window_resized();
    }

    /// The window's shape after a request or a resize, for
    /// `host.window.resize`; a size asked for and not yet taken is asked
    /// again once the window is out of fullscreen.
    fn window_resized(&mut self) {
        let Some(g) = &self.gpu else {
            return;
        };
        let size = g.window.inner_size();
        let fullscreen = g.window.fullscreen().is_some();
        if let Some(((w, h), left)) = self.window_size {
            if (size.width, size.height) == (w, h) || left == 0 {
                self.window_size = None;
            } else if !fullscreen {
                let _ = g.window.request_inner_size(PhysicalSize::new(w, h));
                self.window_size = Some(((w, h), left - 1));
            }
        }
        agent_proto::host_window::hub().observe(agent_proto::host_window::WindowState {
            width: size.width,
            height: size.height,
            fullscreen,
            scale: g.window.scale_factor(),
        });
    }

    fn toggle_fullscreen(&self) {
        if let Some(g) = &self.gpu {
            let next = match g.window.fullscreen() {
                Some(_) => None,
                None => Some(Fullscreen::Borderless(None)),
            };
            g.window.set_fullscreen(next);
            g.window.request_redraw();
        }
    }

    /// Ask the guest to stop and wait up to `shutdown_timeout` for it.
    fn stop_guest(&mut self) {
        let Some(w) = self.worker.as_mut() else {
            return;
        };
        let e = w.stop(self.config.shutdown_timeout);
        if e == GuestExit::StillRunning {
            eprintln!(
                "app: guest did not stop within {:?}; leaving it to process exit",
                self.config.shutdown_timeout
            );
        }
        self.exit = Some(e);
    }

    fn close(&mut self, event_loop: &ActiveEventLoop, why: &str) {
        if self.closing {
            return;
        }
        eprintln!("app: closing ({why})");
        self.closing = true;
        self.capture(false);
        if let Some(a) = &self.audio {
            a.pause();
        }
        self.stop_guest();
        if let Some(g) = &self.gpu {
            self.frames_at_exit = g.source.stats();
        }
        event_loop.exit();
    }
}

fn describe(e: &GuestExit) -> String {
    match e {
        GuestExit::Returned => "ok".into(),
        GuestExit::Failed(m) | GuestExit::Panicked(m) => {
            m.lines().next().unwrap_or("").chars().take(120).collect()
        }
        GuestExit::StillRunning => "still running".into(),
        GuestExit::NotStarted => "not started".into(),
    }
}

impl ApplicationHandler<UserEvent> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() || self.init_error.is_some() {
            return;
        }
        if let Err(e) = self.init(event_loop) {
            self.init_error = Some(e);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Frame => {
                if let Some(g) = &self.gpu {
                    g.source.ack_wake();
                    // Every publish (a guest frame or an in-between frame)
                    // is drawn once; the display grid only fills gaps.
                    self.display.published(self.status.epoch.elapsed());
                    g.window.request_redraw();
                }
            }
            UserEvent::EditorChanged => {
                self.editor_redraw.change();
                if let (Some(editor), Some(g)) = (&self.config.editor_link, &self.gpu) {
                    if editor.take_focus_request() {
                        if g.window.is_minimized() == Some(true) {
                            g.window.set_minimized(false);
                        }
                        g.window.focus_window();
                    }
                }
            }
            UserEvent::Close => self.close(event_loop, "close requested"),
            UserEvent::HostPause => self.take_host_pause(),
            UserEvent::Quit => self.close(event_loop, "host.quit"),
            UserEvent::HostWindow => self.take_host_window(),
            UserEvent::GuestExited => {
                if let Some(e) = self.worker.as_mut().and_then(|w| w.try_finish()).cloned() {
                    eprintln!("app: guest thread exited: {e:?}");
                    self.exit = Some(e);
                }
                if self.config.keep_open_on_guest_exit {
                    // Say what happened over the last frame, and offer F5
                    // to start again (docs/apps/app/app.md "When the game
                    // stops").
                    if let Some(notice) = self.exit.as_ref().and_then(crate::overlay::stopped_notice) {
                        self.config.banner.get_or_insert_with(crate::Banner::new).set(Some(notice));
                    }
                    self.status.last = Instant::now() - Duration::from_secs(2);
                    self.update_status();
                    if let Some(g) = &self.gpu {
                        g.window.request_redraw();
                    }
                } else {
                    self.close(event_loop, "the guest exited");
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close(event_loop, "window closed"),
            WindowEvent::Resized(size) => {
                self.redraw(Some(size));
                self.window_resized();
            }
            WindowEvent::RedrawRequested => self.redraw(None),
            WindowEvent::Occluded(hidden) => {
                self.redraw_gate.set_hidden(hidden);
                if !hidden {
                    self.redraw(None);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(g) = &self.gpu {
                    g.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                if !focused && let Some(theater) = &self.config.theater {
                    theater.0.release_keys();
                }
                if !focused {
                    if let Some(forge) = &self.config.forge {
                        forge.0.release_keys();
                    }
                    if let Some(kb) = &self.keyboard {
                        kb.release_all();
                    }
                    self.capture(false);
                    self.ime_composing = false;
                    self.feedback = Default::default();
                }
                self.focus_paused = self.config.pause_on_focus_loss && !focused;
                self.apply_pause();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.super_held = m.state().super_key();
                self.shift_held = m.state().shift_key();
                if self.super_held {
                    if let Some(forge) = &self.config.forge {
                        forge.0.release_keys();
                    }
                    self.capture(false);
                }
            }
            WindowEvent::Ime(ime) => match ime {
                Ime::Commit(text) => {
                    if !self.super_held
                        && let Some(kb) = &self.keyboard
                    {
                        kb.commit_text(&text);
                    }
                    self.ime_composing = false;
                }
                Ime::Preedit(text, _) => self.ime_composing = !text.is_empty(),
                Ime::Disabled => self.ime_composing = false,
                Ime::Enabled => {}
            },
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    if !self.super_held
                        && let Some(kb) = &self.keyboard
                    {
                        keymap::text_input(
                            kb,
                            None,
                            &event.logical_key,
                            event.text.as_deref(),
                            event.state == ElementState::Pressed,
                            self.ime_composing,
                        );
                    }
                    return;
                };
                let down = event.state == ElementState::Pressed;
                if matches!(code, KeyCode::ArrowUp | KeyCode::ArrowDown) {
                    let eligible = !is_synthetic
                        && !self.super_held
                        && !self.ime_composing
                        && !self.keyboard.as_ref().is_some_and(KeyboardMouse::text_active)
                        && !self.life.pause_requested()
                        && !self.life.is_paused()
                        && !self.closing
                        && self.exit.is_none()
                        && self.config.forge.is_none()
                        && !self.theater_view.playing
                        && self.theater_view.page.is_none()
                        && !pointer::menu_up()
                        && !self.config.debug_menu.as_ref().is_some_and(debug_menu::Shared::is_open);
                    if self.feedback.key(code == KeyCode::ArrowUp, down, event.repeat, eligible) {
                        if down && !event.repeat {
                            self.editor_redraw.change();
                        }
                        return;
                    }
                }
                if !self.config.debug_menu.as_ref().is_some_and(debug_menu::Shared::is_open)
                    && let Some(forge) = &self.config.forge
                    && let Some(key) = forge_overlay::key(code, self.super_held, self.shift_held)
                    && forge.0.key(key, down, event.repeat)
                {
                    if !down && let (Some(kb), Some(name)) = (&self.keyboard, keymap::key_name(code)) {
                        kb.key_up(name);
                    }
                    if let Some(g) = &self.gpu {
                        g.window.request_redraw();
                    }
                    return;
                }
                if self.super_held {
                    if down && !event.repeat {
                        match keymap::shortcut(code) {
                            Some(Shortcut::Quit) => self.close(event_loop, "Cmd+Q"),
                            Some(Shortcut::Fullscreen) => self.toggle_fullscreen(),
                            Some(Shortcut::Pause) => {
                                self.user_paused = !self.user_paused;
                                self.apply_pause();
                            }
                            None => {}
                        }
                    }
                    if down {
                        return;
                    }
                }
                if let Some(wm) = &self.config.watermark
                    && code == KeyCode::F3
                {
                    if down && !event.repeat {
                        wm.toggle();
                        if let Some(g) = &self.gpu {
                            g.window.request_redraw();
                        }
                    }
                    return;
                }
                if let Some(menu) = self.config.debug_menu.clone() {
                    match keymap::menu_key(code, menu.is_open()) {
                        keymap::MenuKey::Take(k) => {
                            // The OS repeats a held arrow, page key or
                            // Backspace; the other keys act once a press.
                            if down
                                && let Some(k) = k
                                && (!event.repeat || k.repeats())
                            {
                                menu.key(k);
                                if let Some(g) = &self.gpu {
                                    g.window.request_redraw();
                                }
                            }
                            // A release still reaches the pad, so a key held
                            // when the menu opened is not stuck down.
                            if !down
                                && let (Some(kb), Some(name)) =
                                    (&self.keyboard, keymap::key_name(code))
                            {
                                kb.key_up(name);
                            }
                            return;
                        }
                        keymap::MenuKey::Pass => {}
                    }
                }
                if let Some(theater) = &self.config.theater
                    && let Some(key) = theater_overlay::key(code)
                    && theater.0.key(key, down, event.repeat)
                {
                    if !down && let (Some(kb), Some(name)) = (&self.keyboard, keymap::key_name(code)) {
                        kb.key_up(name);
                    }
                    self.theater_refresh = Instant::now();
                    if let Some(g) = &self.gpu {
                        g.window.request_redraw();
                    }
                    return;
                }
                if let Some(banner) = self.config.banner.clone()
                    && matches!(code, KeyCode::F5 | KeyCode::F6)
                {
                    if down && !event.repeat {
                        if code == KeyCode::F6 {
                            banner.dismiss();
                            if let Some(g) = &self.gpu {
                                g.window.request_redraw();
                            }
                        } else if banner.restart_offered() {
                            self.restart_requested = true;
                            self.close(event_loop, "F5: restart");
                        }
                    }
                    return;
                }
                if let Some(kb) = &self.keyboard
                    && keymap::text_input(
                        kb,
                        keymap::key_name(code),
                        &event.logical_key,
                        event.text.as_deref(),
                        down,
                        self.ime_composing,
                    )
                {
                    return;
                }
                if let (Some(kb), Some(name)) = (&self.keyboard, keymap::key_name(code)) {
                    if down {
                        kb.key_down(name);
                    } else {
                        kb.key_up(name);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } if self.config.theater.is_some() => {
                self.theater_cursor = Some((position.x, position.y));
            }
            WindowEvent::CursorMoved { position, .. } if self.menu_pointer_live() => {
                if let Some(g) = &self.gpu {
                    let size = g.window.inner_size();
                    let at = keymap::frame_point(
                        (position.x, position.y),
                        g.last_viewport,
                        (size.width, size.height),
                    );
                    pointer::set_pos(PointerId::Mouse, at);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.theater_cursor = None;
                pointer::set_pos(PointerId::Mouse, None);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 * 0.05,
                };
                if self.menu_pointer_live() {
                    pointer::add_scroll(PointerId::Mouse, notches);
                } else if self.theater_view.playing {
                    if let Some(theater) = &self.config.theater {
                        theater.0.mouse_zoom(notches);
                    }
                } else if !self.super_held
                    && !self.config.debug_menu.as_ref().is_some_and(debug_menu::Shared::is_open)
                    && let Some(forge) = &self.config.forge
                {
                    forge.0.mouse_wheel(notches);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                if !self.super_held
                    && !self.config.debug_menu.as_ref().is_some_and(debug_menu::Shared::is_open)
                    && let Some(forge) = &self.config.forge
                {
                    use winit::event::MouseButton as B;
                    if matches!(button, B::Left | B::Right)
                        && forge.0.mouse_button(button == B::Left, down)
                    {
                        if down && self.config.mouse_capture {
                            self.capture(true);
                        }
                        return;
                    }
                }
                if self.theater_view.playing
                    && !self.super_held
                    && let Some(theater) = &self.config.theater
                {
                    match button {
                        winit::event::MouseButton::Right
                            if !down || theater.0.mouse_look(0.0, 0.0) =>
                        {
                            self.capture(down);
                            return;
                        }
                        winit::event::MouseButton::Left if down && !self.captured => {
                            if let Some((x, y)) = self.theater_cursor
                                && let Some(fraction) = self.gpu.as_ref()
                                    .and_then(|gpu| gpu.theater.as_ref())
                                    .and_then(|renderer| renderer.timeline_fraction(x, y))
                                && theater.0.scrub(fraction)
                            {
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                let action = keymap::mouse_action(keymap::MouseContext {
                    capture_enabled: self.config.mouse_capture,
                    captured: self.captured,
                    super_held: self.super_held,
                    down,
                    left: button == winit::event::MouseButton::Left,
                    menu_up: self.menu_pointer_live(),
                });
                match action {
                    keymap::MouseAction::Pointer => {
                        use winit::event::MouseButton as B;
                        match button {
                            B::Left => pointer::set_button(PointerId::Mouse, PButton::Primary, down),
                            B::Right => {
                                pointer::set_button(PointerId::Mouse, PButton::Secondary, down);
                            }
                            _ => {}
                        }
                    }
                    keymap::MouseAction::Capture => self.capture(true),
                    keymap::MouseAction::Forward => {
                        if let (Some(kb), Some(b)) = (&self.keyboard, keymap::mouse_button(button))
                        {
                            kb.mouse_button(b, down);
                        }
                    }
                    keymap::MouseAction::Ignore => {}
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.captured
        {
            if let Some(forge) = &self.config.forge
                && forge.0.mouse_look(delta.0 as f32, delta.1 as f32)
            {
                return;
            }
            if self.theater_view.playing && let Some(theater) = &self.config.theater {
                theater.0.mouse_look(delta.0, delta.1);
            } else if let Some(kb) = &self.keyboard {
                kb.mouse_motion(delta.0, delta.1);
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.follow_menu_pointer();
        let text_active = self
            .keyboard
            .as_ref()
            .is_some_and(KeyboardMouse::text_active);
        if text_active != self.ime_allowed {
            if let Some(g) = &self.gpu {
                g.window.set_ime_allowed(text_active);
            }
            self.ime_allowed = text_active;
            #[cfg(target_os = "linux")]
            if let (Some(steam), Some(kb)) = (&mut self.steam_keyboard, &self.keyboard) {
                steam.update(text_active, kb.active_device().get());
            }
            if !text_active {
                self.ime_composing = false;
            }
        }
        self.update_status();
        // What this turn wants redrawn; one ask at the end (`RedrawGate`).
        let mut redraw = false;
        // The debug menu redraws as it changes and as answers come in,
        // also while the guest presents slowly (a load).
        if let (Some(menu), Some(_)) = (&self.config.debug_menu, &self.gpu)
            && menu.needs_redraw()
        {
            redraw = true;
        }
        // A banner change shows without waiting for the guest's next present.
        if let (Some(banner), Some(_)) = (&self.config.banner, &self.gpu)
            && banner.generation() != self.banner_drawn
        {
            redraw = true;
        }
        // Fresh numbers while the guest presents slower than the refresh.
        if let (Some(wm), Some(_)) = (&self.config.watermark, &self.gpu)
            && wm.visible()
            && self
                .watermark_text
                .as_ref()
                .is_some_and(|t| t.at.elapsed() >= Duration::from_secs(1))
        {
            redraw = true;
        }
        // Above 30 fps, sample the latest guest or replay frame on the display grid.
        let mut wake = self.status.last + Duration::from_secs(1);
        if self.gpu.is_some() {
            let host_now = HostInstant::now();
            let (editor, next) = self.editor_redraw.schedule(host_now);
            redraw |= editor;
            if let Some(next) = next {
                // `wake` is on std's clock, the redraw deadline on the host's.
                wake = wake.min(Instant::now() + next.saturating_duration_since(host_now));
            }
        }
        if let Some(theater) = &self.config.theater {
            let now = Instant::now();
            if now >= self.theater_refresh {
                let view = theater.0.update();
                if theater.0.take_leave() {
                    self.close(event_loop, "leave Theater playback");
                    return;
                }
                let rate = if view.playing { 16 } else { 150 };
                if self.theater_screenshot.is_none() {
                    self.theater_screenshot = theater.0.take_screenshot();
                }
                if self.theater_view != view || self.theater_screenshot.is_some() {
                    self.theater_view = view;
                    redraw = true;
                }
                self.theater_refresh = now + Duration::from_millis(rate);
            }
            wake = wake.min(self.theater_refresh);
        }
        // A new frame-rate target (the Video screen's row): the schedule
        // from now, and the surface's vsync when that changes too.
        if let Some(c) = &self.config.fps_control
            && let Some((target, vsync)) = crate::fps::follow(c, self.config.fps, self.config.vsync)
        {
            self.config.fps = target;
            self.display.retarget(target);
            if let Some(g) = self.gpu.as_mut() {
                if let Some(v) = vsync {
                    g.surface.set_vsync(&g.ctx, v);
                }
                // A publish just before the switch may still be waiting.
                redraw = true;
            }
            eprintln!("app: frame rate {target}");
        }
        if self.gpu.is_some() && !self.closing {
            redraw |= self.display.due(self.status.epoch.elapsed());
            if let Some(next) = self.display.next_due() {
                wake = wake.min(self.status.epoch + next);
            }
        }
        if self.redraw_gate.ask(redraw)
            && let Some(g) = &self.gpu
        {
            g.window.request_redraw();
        }
        if !self.closing {
            event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.life.request_stop();
    }
}

#[cfg(test)]
mod editor_redraw_tests {
    use super::HostInstant as Instant;
    use super::*;

    #[test]
    fn expired_editor_overlay_retries_until_a_replacement_presents() {
        let start = Instant::now();
        let expires = start + Duration::from_millis(500);
        let mut redraw = EditorRedraw::default();
        redraw.presented(Some(expires));
        assert_eq!(redraw.schedule(start), (false, Some(expires)));
        let retry = expires + EDITOR_REDRAW_RETRY;
        assert_eq!(redraw.schedule(expires), (true, Some(retry)));

        // Surface acquisition fails: there is no call to presented().
        assert_eq!(redraw.schedule(expires), (false, Some(retry)));
        assert_eq!(redraw.schedule(retry), (true, Some(retry + EDITOR_REDRAW_RETRY)));
        redraw.presented(None);
        assert_eq!(redraw.schedule(retry), (false, None));

        // A clear or an epoch cut also needs to erase the previous pixels.
        redraw.change();
        assert_eq!(redraw.schedule(retry), (true, Some(retry + EDITOR_REDRAW_RETRY)));
        redraw.presented(None);
        assert_eq!(redraw.schedule(retry), (false, None));
    }
}

#[cfg(test)]
mod redraw_gate_tests {
    use super::RedrawGate;

    /// A hidden window asks for no redraw however many checks want one, so
    /// an undrawable overlay no longer wakes the event loop every turn; an
    /// acquire that draws, or the window showing again, lets the asks
    /// through.
    #[test]
    fn a_hidden_window_asks_for_no_redraw_until_it_draws_or_shows() {
        let mut gate = RedrawGate::default();
        assert!(gate.ask(true));
        assert!(!gate.ask(false));

        // A redraw's acquire found the window occluded.
        gate.set_hidden(true);
        assert!(!gate.ask(true));
        assert!(!gate.ask(false));

        // `Occluded(false)`, or the next redraw acquiring a texture.
        gate.set_hidden(false);
        assert!(gate.ask(true));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod owned_policy_tests {
    use winit::platform::macos::ActivationPolicy;

    /// A game embedded in a tool's window never gets a Dock icon or a menu
    /// bar; one with a window of its own is an Accessory.
    #[test]
    fn an_embedded_game_has_no_dock_icon_and_no_menu() {
        assert!(matches!(super::owned_policy(true), ActivationPolicy::Prohibited));
        assert!(matches!(super::owned_policy(false), ActivationPolicy::Accessory));
    }
}
