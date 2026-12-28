//! The render's install (docs/engine/native-render/native-renderer.md, "How a frame
//! flows"). Every run overrides the guest's D3D entries
//! (`render_bridge::guest_entries`) and its frame wait, with vblanks on the
//! 60 Hz logical clock (`render_bridge::frame_wait`). With a window, a
//! `native_render::Renderer` on the host's device draws each sealed frame
//! on the frame owner's thread and presents it on the window's
//! `gfx::Presenter`, and the native stages' glue is installed.
//! Hosts, `h2 sim` and headless runs build no renderer.

#[cfg(feature = "gpu")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "gpu")]
mod output_size;
#[cfg(feature = "gpu")]
pub use output_size::output_size;

/// What [`install_headless`] and [`install_game`] leave the boot.
pub struct Installed {
    /// The vblank callback on the 60 Hz logical clock, for
    /// `Kernel::add_periodic` (taken once).
    pub vblank: Option<kernel::periodic::Handler>,
    /// The UI fit the native UI items read.
    #[cfg(feature = "gpu")]
    pub ui_layout: Arc<dyn crate::render_aspect::UiLayoutSink>,
    /// The frame owner's thread; it ends when the mailbox's publisher drops.
    #[cfg(feature = "gpu")]
    _owner: Option<std::thread::JoinHandle<()>>,
    renderer: bool,
}

/// The guest entries and the frame wait: every run has them.
fn install_guest(rt: &runtime::Runtime) -> Option<kernel::periodic::Handler> {
    rt.edit_dispatch(|d| {
        render_bridge::guest_entries::register(d);
        render_bridge::frame_wait::register(d);
    });
    crate::presents::install();
    Some(Box::new(render_bridge::frame_wait::clocked_vblanks()))
}

/// No renderer: a host, `h2 sim` or a headless run.
pub fn install_headless(rt: &runtime::Runtime) -> anyhow::Result<Installed> {
    Ok(Installed {
        vblank: install_guest(rt),
        #[cfg(feature = "gpu")]
        ui_layout: Arc::new(UiLayout),
        #[cfg(feature = "gpu")]
        _owner: None,
        renderer: false,
    })
}

/// A renderer on `ctx` at `output`'s size, drawing on the frame owner's
/// thread at `fps` and presenting on `presenter`. Each scene the frame step
/// seals becomes a `native_render::Frame` and goes to the owner through the
/// mailbox: the newest frame replaces one the owner has not taken, unless
/// a capture reads that one back. The frame step waits only to hand over
/// such a frame to a full queue (`mailbox::KEPT_WAIT` at most).
/// `loading_screen`: the host draws the loading screen while a load
/// keeps the guest from sealing frames (off for runs that capture presents
/// in order: headless, present-limited, film export, `--unpaced`).
#[cfg(feature = "gpu")]
pub fn install_game(
    rt: &runtime::Runtime,
    ctx: gfx::GfxContext,
    presenter: gfx::Presenter,
    output: crate::run_opts::NativeSize,
    fps: FrameRate,
    options: LiveOptions,
    loading_screen: bool,
    profile: film::RenderHooks,
) -> anyhow::Result<Installed> {
    // The page draws the loading screen from its own callback, between steps
    // (`crate::loading_host::Host`).
    #[cfg(target_arch = "wasm32")]
    let _ = loading_screen;
    anyhow::ensure!(
        crate::run_plan::compiled_render_hooks().supports(profile),
        "unavailable render hook profile {profile:?}"
    );
    let vblank = install_guest(rt);
    let archive = gfx::pipeline_store::default_path().map(|path| path.with_added_extension("native-v1"));
    native_render::pipelines::start(archive);
    let (publisher, frames) = frame_scene::mailbox::channel(native_render::Frame::is_read_back);
    anyhow::ensure!(FRAMES.set(publisher).is_ok(), "the renderer is installed once per process");
    render_bridge::scene_step::set_seal_observer(Some(render_bridge::scene_step::SealObserver { sealed, reset }));
    crate::native_world_glue::set_render_device(ctx.device.clone(), ctx.queue.clone());
    let mut renderer = native_render::Renderer::new(ctx, output());
    // The menu pointer's cursor: the display's renderer only, so a private
    // capture carries none (crate::pointer_cursor).
    renderer.set_cursor(Box::new(crate::pointer_cursor::GameCursor));
    let live_output = output.clone();
    let display = native_render::frame_graph::display_rate::Display::new(fps);
    let owner = native_render::FrameOwner::new(renderer, presenter, frames, display).with_options(options)
        .with_output(Box::new(move || live_output()));
    let captures = owner.captures();
    let _ = CAPTURES.set(Mutex::new(captures));
    // Whole-frame `render.capture`: the frame owner reads presents back
    // (crate::frame_writer).
    crate::render_agent::CAPTURE.set_writer();
    // The render thread is a host service: its own thread natively, the
    // page's frame callback on wasm32 (`take_page_frames`).
    #[cfg(not(target_arch = "wasm32"))]
    let thread = Some(owner.spawn());
    #[cfg(target_arch = "wasm32")]
    let thread = {
        *PAGE_FRAMES.lock().unwrap_or_else(|e| e.into_inner()) = Some(owner.into_page());
        None
    };
    // While a load keeps the guest thread from sealing frames, the host
    // draws the loading screen (`crate::loading_host`). A run that
    // captures presents in order (captures, films) has none.
    #[cfg(not(target_arch = "wasm32"))]
    {
        if loading_screen {
            crate::loading_host::spawn(publish_host);
        }
    }
    if profile == film::RenderHooks::Gpu {
        crate::native_world_glue::install();
        crate::native_objects_glue::install();
        crate::native_decals_glue::install();
        crate::native_particles_glue::install();
        crate::native_first_person_glue::install();
        crate::native_targets_glue::install();
        // The present's blit over the frame (render_frame::publish).
        render_bridge::render_frame::publish::set_blit(crate::hud_overlay::place_blit);
        crate::native_flare_query_glue::install();
        crate::native_flare_draw_glue::install();
        crate::native_fog_fans_glue::install();
        crate::native_fog_quad_glue::install();
        crate::native_cinematic_glue::install();
    }
    Ok(Installed {
        vblank,
        ui_layout: Arc::new(UiLayout),
        _owner: thread,
        renderer: true,
    })
}

/// The renderer [`install_game`] built, for the page to drive (wasm32 has
/// no render thread; docs/apps/web-runtime/web-runtime.md, "The feature plan").
#[cfg(all(feature = "gpu", target_arch = "wasm32"))]
static PAGE_FRAMES: Mutex<Option<native_render::PageFrames>> = Mutex::new(None);

/// Takes the renderer [`install_game`] handed to the page, once.
#[cfg(all(feature = "gpu", target_arch = "wasm32"))]
pub fn take_page_frames() -> Option<native_render::PageFrames> {
    PAGE_FRAMES.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Where sealed frames go: the frame owner's mailbox.
#[cfg(feature = "gpu")]
static FRAMES: std::sync::OnceLock<frame_scene::mailbox::Publisher<native_render::Frame>> = std::sync::OnceLock::new();

/// A frame the host made itself (`crate::loading_host::Host`), to the frame
/// owner in the place of one it has not taken. False with no owner.
#[cfg(feature = "gpu")]
pub fn publish_host(frame: native_render::Frame) -> bool {
    FRAMES.get().is_some_and(|frames| frames.publish(frame).is_ok())
}

/// Where captures go: the frame owner's thread.
#[cfg(feature = "gpu")]
static CAPTURES: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<native_render::frame_owner::Capture>>> =
    std::sync::OnceLock::new();

/// The newest frame drawn at `size` on the frame owner's thread (screenshots,
/// film thumbnails, `render.capture`). `None` with no renderer or before
/// the first frame.
#[cfg(feature = "gpu")]
pub fn capture(size: (u32, u32)) -> Option<native_render::gpu::Image> {
    let (reply, answer) = std::sync::mpsc::channel();
    CAPTURES.get()?.lock().unwrap_or_else(|e| e.into_inner()).send(native_render::frame_owner::Capture { size, options: None, reply }).ok()?;
    answer.recv().ok().flatten()
}

/// [`capture`] drawn with `options` in place of the live ones
/// (`render.capture {options}`, docs/engine/native-render/post/graphics-options.md).
#[cfg(feature = "gpu")]
pub fn capture_with(size: (u32, u32), options: native_render::RenderOptions) -> Option<native_render::gpu::Image> {
    let (reply, answer) = std::sync::mpsc::channel();
    CAPTURES
        .get()?
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send(native_render::frame_owner::Capture { size, options: Some(options), reply })
        .ok()?;
    answer.recv().ok().flatten()
}

/// The frame step sealed `scene`: its frame, with the stages its glue
/// pushed, goes to the owner.
#[cfg(feature = "gpu")]
fn sealed(_: u64, scene: Arc<frame_scene::FrameScene>, particles: Vec<render_bridge::particle_births::Batch>) {
    crate::loading_host::note_guest_frame();
    let image = game_core::world_lines::take_mark_image().map(Arc::new);
    let present = gfx::present_camera::Present::Guest {
        image,
        reference: false,
    };
    crate::hud_overlay::incursion::draw(&scene);
    crate::hud_overlay::forge::draw();
    let mut frame = native_render::frame_builder().seal(scene, present);
    frame.particles = crate::native_particle_systems::seal(particles, &frame.scene);
    // The lens the frame's stages draw by, as this frame's views left it:
    // the next tick's views set it again while this frame is drawn.
    frame.projection_factor = Some(ui_state().projection_factor);
    crate::scene_glue::note_sealed(
        frame.scene.id,
        frame.ops.iter().filter_map(|op| match op {
            native_render::stage::FrameOp::Stage { stage, .. } => Some(stage.name()),
            // Planned on the render thread: named by what it plans.
            native_render::stage::FrameOp::Plan(plan) => Some(plan.name()),
            _ => None,
        }),
    );
    // A whole-frame `render.capture` or an `H2_BOOT_GFX` PNG of this present.
    let present = crate::presents::presents();
    frame.readback = crate::frame_sink::readback(present);
    // `render.frame` and `render.stats`: the render thread's walk of this frame.
    frame.observe = Some(crate::render_probe::frame::observe(present));
    if let Some(frames) = FRAMES.get() {
        let _ = frames.publish(frame);
    }
}

/// The scene timeline was cut: the frame being built is dropped.
#[cfg(feature = "gpu")]
fn reset() {
    native_render::frame_builder().discard();
    let _ = native_render::particle_set::publish(None);
}

impl Installed {
    /// Whether a renderer draws this run's frames.
    pub fn has_renderer(&self) -> bool {
        self.renderer
    }
}

/// The run report's render line.
pub fn describe(i: &Installed) -> String {
    format!(
        "render: {} guest D3D entries; {}; {} swaps",
        render_bridge::guest_entries::ENTRIES.len(),
        if i.renderer { "native renderer" } else { "no renderer" },
        render_bridge::frame_wait::swaps(),
    )
}

/// Where the retail UI callbacks (`crate::render_aspect`) put the layout:
/// the fit to `crate::hud_overlay::set_ui_fit`, the projection factors
/// here.
#[cfg(feature = "gpu")]
pub struct UiLayout;

/// [`UiLayout`]'s values.
#[cfg(feature = "gpu")]
#[derive(Clone, Copy, Debug, Default)]
pub struct UiState {
    pub projection_factor: f32,
    pub camera_projection_factor: f32,
}

#[cfg(feature = "gpu")]
static UI: Mutex<UiState> = Mutex::new(UiState { projection_factor: 1.0, camera_projection_factor: 1.0 });

/// The projection factors the retail callbacks last set.
#[cfg(feature = "gpu")]
pub fn ui_state() -> UiState {
    *UI.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(feature = "gpu")]
impl crate::render_aspect::UiLayoutSink for UiLayout {
    /// The display widens the retail lens by `factor`; the camera keeps
    /// the retail one.
    fn set_projection_factor(&self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            *UI.lock().unwrap_or_else(|e| e.into_inner()) = UiState { projection_factor: factor, camera_projection_factor: 1.0 };
        }
    }
    /// The camera already projects through `factor`'s lens: nothing is
    /// widened after it, and only screen-space offsets stored outside the
    /// projection take `factor`.
    fn set_camera_projection_factor(&self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            *UI.lock().unwrap_or_else(|e| e.into_inner()) = UiState { projection_factor: 1.0, camera_projection_factor: factor };
        }
    }
    fn set_fit(&self, _: &mut runtime::Guest, fit: Option<gfx::external::UiFit>) {
        crate::hud_overlay::set_ui_fit(fit);
    }
}

#[cfg(feature = "gpu")]
/// The frame-rate setting as a display rate, read at every present.
pub type FrameRate = Box<dyn Fn() -> frame_scene::pace::Rate + Send>;

#[cfg(feature = "gpu")]
/// The Graphics rows as the renderer's options, read at the start of each
/// render turn (`native_render::frame_owner::Options`).
pub type LiveOptions = native_render::frame_owner::Options;

#[cfg(feature = "gpu")]
/// The Graphics rows (`crate::graphics_options`, docs/engine/native-render/post/graphics-options.md)
/// for the frame owner: with a store, the rows' live values, so a change
/// lands between frames; without one, the variables read once. A value
/// a row does not know is the row's default (a bad variable is logged once). The relight review
/// values of `H2_LIGHTING` are launch values with no row, so they stay as
/// the launch set them. The knobs the `*.source` render params force go
/// over the rows last (`RenderOptions::with_forced_knobs`,
/// graphics-options.md, "Internal knobs").
pub fn render_options(settings: Option<&Arc<settings::Store>>) -> LiveOptions {
    let launch = native_render::RenderOptions::from_env();
    let Some(store) = settings else {
        crate::native_water_authored::note_lighting(launch.lighting);
        return Box::new(move || launch.with_forced_knobs());
    };
    crate::graphics_options::install(store);
    install_vr_world_scale(store);
    crate::auto_rebake::install_setting(store);
    install_vr_resolution(store);
    install_soft_flashes(store);
    let rows = graphics_rows(store);
    // Read once here, so the first world is loaded for the Lighting it is
    // drawn under (`native_water_authored::note_lighting`).
    rows(launch);
    Box::new(move || rows(launch).with_forced_knobs())
}

#[cfg(feature = "gpu")]
/// The VR world scale row (`crate::setting_defs::VR_WORLD_SCALE`, percent)
/// into `frame_types::world_scale`, now and on each change.
fn install_vr_world_scale(store: &Arc<settings::Store>) {
    use crate::setting_defs::VR_WORLD_SCALE as ROW;
    let apply = |v: &settings::Value| {
        if let Some(p) = v.as_int() {
            frame_types::world_scale::set(p as f32 / 100.0);
        }
    };
    if let Some(v) = store.get(ROW.key) {
        apply(&v);
    }
    store.on_change(ROW.key, move |v| apply(v));
}

#[cfg(feature = "gpu")]
/// The VR Resolution row (`crate::graphics_options::VR_RESOLUTION`, percent
/// of the headset's recommended eye) into `frame_types::vr_resolution`, now
/// and on each change; the stream's next eye size and rate follow it.
fn install_vr_resolution(store: &Arc<settings::Store>) {
    use crate::graphics_options::VR_RESOLUTION as ROW;
    let apply = |v: &settings::Value| {
        if let Some(p) = v.as_int() {
            frame_types::vr_resolution::set(p.max(0) as u32);
        }
    };
    if let Some(v) = store.get(ROW.key) {
        apply(&v);
    }
    store.on_change(ROW.key, move |v| apply(v));
}

#[cfg(feature = "gpu")]
/// The Soften Flashes row (`crate::setting_defs::SOFTEN_FLASHES`) into the
/// weather's lightning, now and on each change.
pub fn install_soft_flashes(store: &Arc<settings::Store>) {
    use crate::setting_defs::{SOFTEN_FLASHES as ROW, softens_flashes};
    use native_render::falling::soften_flashes;
    soften_flashes(softens_flashes(store.get(ROW.key).as_ref()));
    store.on_change(ROW.key, |v| soften_flashes(softens_flashes(Some(v))));
}

#[cfg(feature = "gpu")]
/// The Graphics rows of `store`, read live, over `launch` (the options a
/// host started with: the `H2_*` variables natively, the page's in the
/// browser, `web_runtime::services::draw`). A value a row does not know
/// is the row's default. The relight review values of `H2_LIGHTING` are
/// launch values with no row, so they stay as the launch set them. The
/// store's preset sync (`graphics_options::install`) is the caller's, once.
pub fn graphics_rows(
    store: &Arc<settings::Store>,
) -> impl Fn(native_render::RenderOptions) -> native_render::RenderOptions + Send + 'static {
    let rows: Vec<(&'static str, &'static settings::Def, settings::Setting<u32>)> = crate::graphics_options::ROWS
        .iter()
        .map(|(field, def)| (*field, *def, store.handle::<u32>(def.key)))
        .collect();
    move |launch| {
        let mut options = launch;
        for (field, def, value) in &rows {
            let value = i64::from(value.get());
            let name = crate::graphics_options::name_or_default(def, value);
            // The relight arms are launch values with no row: the Lighting
            // row stays at Retail beside them.
            if *field == "lighting" && launch.lighting.is_relight() {
                continue;
            }
            if let Err(e) = options.apply(field, name) {
                logging::error_once!(target: "graphics", "render options: {e}; the row runs its default");
            }
        }
        crate::native_water_authored::note_lighting(options.lighting);
        options
    }
}

#[cfg(feature = "gpu")]
/// The Frame Rate row (`graphics.fps`, `H2_FPS`, `--fps`) for the frame
/// owner's display-rate loop (docs/engine/frame-scene/frame-scene.md, section 7):
/// above 30 the owner draws display frames between scenes; 30 draws each
/// scene once. The setting is read live.
pub fn frame_rate(settings: Option<&Arc<settings::Store>>) -> FrameRate {
    use frame_scene::pace::Rate;
    match settings {
        Some(store) => {
            let fps = store.handle::<u32>(crate::setting_defs::FPS.key);
            Box::new(move || Rate::from_setting(fps.get()))
        }
        None => {
            let fps = fps_from(std::env::var("H2_FPS").ok().as_deref());
            Box::new(move || Rate::from_setting(fps))
        }
    }
}

#[cfg(feature = "gpu")]
/// `H2_FPS` as the setting stores it: 0 for uncapped, 30 when unset or
/// unreadable.
pub fn fps_from(value: Option<&str>) -> u32 {
    match value.map(str::trim) {
        Some("uncapped" | "unlimited" | "max") => 0,
        Some(v) => v.parse().unwrap_or(30),
        None => 30,
    }
}

#[cfg(feature = "gpu")]
/// Another handle to `ctx`'s device and queue.
pub fn share_context(ctx: &gfx::GfxContext) -> gfx::GfxContext {
    gfx::GfxContext {
        instance: ctx.instance.clone(),
        adapter: ctx.adapter.clone(),
        device: ctx.device.clone(),
        queue: ctx.queue.clone(),
        caps: ctx.caps,
    }
}

/// RGBA pixels to a PNG file.
pub fn write_png(path: &std::path::Path, px: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    let f = std::io::BufWriter::new(std::fs::File::create(path)?);
    encode_png(f, px, w, h)
}

pub(crate) use crate::png_out::encode_png;

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    #[test]
    fn fps_reads_uncapped_and_falls_back_to_30() {
        assert_eq!(fps_from(Some("uncapped")), 0);
        assert_eq!(fps_from(Some(" 60 ")), 60);
        assert_eq!(fps_from(Some("fast")), 30);
        assert_eq!(fps_from(None), 30);
    }

    /// The browser's draw reads the store's Graphics rows over the page's
    /// options (`web_runtime::services::draw`): a row set in the menu
    /// lands on the next read, the Lighting row with the knobs it drives.
    #[cfg(feature = "gpu")]
    #[test]
    fn graphics_rows_lay_the_store_over_the_launch_options() {
        let store = Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
        let rows = graphics_rows(&store);
        let launch = native_render::RenderOptions::default();
        let before = rows(launch);
        let mut dynamic = before;
        dynamic.apply("lighting", "dynamic").unwrap();
        assert_ne!(before, dynamic, "the Lighting row starts at Retail");
        store
            .set(crate::graphics_options::LIGHTING.key, settings::Value::Int(2))
            .unwrap();
        let now = rows(launch);
        assert_eq!(now, dynamic);
        assert_eq!(now.shadows, native_render::options::Shadows::Ultra);
    }
}

/// Xbox D3D addresses the same physical page three ways: the contiguous
/// window `0x80000000 | phys`, the GPU's `phys`, and the CPU write-combined
/// window `0xf0000000 | phys` (Halo's CPU blits use the last, e.g.
/// `or [esp+0Ch], 0xF0000000` at 0x13e4b). The runtime maps none of
/// 0xf0000000. Boot stopgap: alias `0xf0000000 | (va & 0x0fffffff)` onto
/// the physical pages behind `va` for the ranges the boot maps. Blocker:
/// runtime/kernel (the write-combined window over all contiguous memory).
pub const WC_BASE: u32 = 0xf000_0000;

/// The write-combined window of every physical reservation (the loader was
/// given `WC_BASE | start` as an extra alias).
pub fn map_reserved_write_combined(rt: &runtime::Runtime) -> anyhow::Result<()> {
    let mut mem = rt.memory();
    let rs: Vec<_> = mem
        .physical_reservations()
        .iter()
        .map(|r| (r.id, r.physical_start, r.len))
        .collect();
    for (id, start, len) in rs {
        mem.map_reserved(id, WC_BASE | start, len, runtime::guest::Permissions::RW)?;
    }
    Ok(())
}
