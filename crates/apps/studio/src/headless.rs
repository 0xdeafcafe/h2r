//! Real frames of the studio UI rendered offscreen with wgpu and written
//! as PNGs: the same [`Studio`] and [`App`] as the window, no window. The
//! guide's screenshots come from here (`h2studio --screenshot`), and a
//! test renders one frame of the invented test map.
use std::path::Path;

use anyhow::{Context as _, Result, anyhow};
use dear_imgui_rs::Context;
use dear_imgui_wgpu::{FramebufferExtent, GammaMode, WgpuInitInfo, WgpuRenderer};

use crate::app::App;
use crate::probe;
use crate::script::{Button, Scene, Step};
use crate::ui::Studio;
use crate::viewport::Gpu;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// An offscreen studio.
pub struct Headless {
    _census: mem_watch::gpu::DeviceRegistration,
    gfx: gfx::GfxContext,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: WgpuRenderer,
    pub studio: Box<Studio>,
    api: crate::api::Api,
    /// Logical size in points and the framebuffer scale (2 for a Retina
    /// look).
    size: [f32; 2],
    scale: f32,
    target: wgpu::Texture,
    /// What the last frame drew, to aim scripted input at.
    pub scene: Scene,
    /// The controls the last frame drew, with their kinds
    /// (docs/apps/studio/frame.md, "Controls").
    pub controls: Vec<crate::ui::kit::audit::Drawn>,
    /// The text the World overlay drew, with its rectangles.
    pub overlay: Vec<crate::ui::kit::overlay::OverlayText>,
    /// Duplicate IDs Dear ImGui counted under the mouse in any frame since
    /// the last [`crate::ui::kit::audit::check_id_conflicts`] gate took them.
    pub id_conflicts: Vec<String>,
    /// Numbered boxes drawn over the frame: (target, badge text).
    pub callouts: Vec<(String, String)>,
    /// Where the scripted mouse is, in points.
    mouse: [f32; 2],
    // Declared last: the renderer and studio must go before the context.
    ctx: Context,
}

impl Headless {
    /// A studio of `size` points at `scale` pixels per point. Errors when
    /// the machine has no wgpu adapter.
    pub fn new(size: [f32; 2], scale: f32) -> Result<Self> {
        // The process's one headless instance, as `view.*`'s renders use
        // (`api::view::Gpu`): devices of separate instances can compare
        // equal, and the viewport's per-device caches would mix them.
        Self::on(gfx::GfxContext::headless().map_err(|e| anyhow!("wgpu: {e}"))?, size, scale)
    }

    /// The same with no graphics card: each frame is built as in the window
    /// and given to a device that draws nothing, so what is read back is
    /// empty. For what a frame has on it, not how it looks
    /// (docs/apps/studio/ui-hits.md).
    #[cfg(test)]
    pub(crate) fn blind(size: [f32; 2]) -> Result<Self> {
        static NONE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        let instance = NONE.get_or_init(|| {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = wgpu::Backends::NOOP;
            desc.backend_options.noop = wgpu::NoopBackendOptions::enabled();
            wgpu::Instance::new(desc)
        });
        let gpu = pollster::block_on(gfx::GfxContext::new(instance.clone(), None)).map_err(|e| anyhow!("wgpu: {e}"))?;
        Self::on(gpu, size, 1.0)
    }

    /// What it draws with.
    #[cfg(test)]
    pub(crate) fn card(&self) -> (wgpu::Device, wgpu::Queue) {
        (self.device.clone(), self.queue.clone())
    }

    /// The same on the device of `gpu`.
    pub(crate) fn on(gpu: gfx::GfxContext, size: [f32; 2], scale: f32) -> Result<Self> {
        // The tests never find the user's running game (its socket in the
        // agents directory): discovery looks in an empty directory of its own.
        #[cfg(test)]
        crate::play::pair::isolate_discovery();
        let census = gpu.watch_resources();
        let gfx = gpu.clone();
        let (device, queue) = (gpu.device, gpu.queue);
        let (mut ctx, fonts) = crate::context(None);
        let io = ctx.io_mut();
        io.set_display_size(size);
        io.set_display_framebuffer_scale([scale, scale]);
        let mut renderer = WgpuRenderer::new(
            WgpuInitInfo::new(device.clone(), queue.clone(), FORMAT),
            &mut ctx,
        )
        .map_err(|e| anyhow!("imgui renderer: {e}"))?;
        renderer.set_gamma_mode(if FORMAT.is_srgb() { GammaMode::Srgb } else { GammaMode::Linear });
        let px = Self::pixels(size, scale);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("studio screenshot"),
            size: wgpu::Extent3d {
                width: px[0],
                height: px[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let studio = Self::studio(fonts);
        // Nor may a page reach for one itself (`ui::file_dialog`).
        crate::ui::file_dialog::set(false);
        // And every control at rest or fully hovered, never mid-ease: a test
        // of the motion itself turns it back on (`theme::motion::force_reduced`).
        crate::theme::motion::force_reduced(Some(true));
        #[cfg(test)]
        crate::ui::kit::keys::afresh();
        // Menu requests are serviced by the ImGui frame, just as in the window.
        let mut api = crate::api::Api::new();
        api.window = true;
        Ok(Self {
            _census: census,
            gfx,
            device,
            queue,
            renderer,
            studio,
            api,
            size,
            scale,
            target,
            scene: Scene::default(),
            controls: Vec::new(),
            overlay: Vec::new(),
            id_conflicts: Vec::new(),
            callouts: Vec::new(),
            mouse: [-1.0e4, -1.0e4],
            ctx,
        })
    }

    /// The interface as a frame with no window has it: no file dialogs, each
    /// command run in the frame it is given.
    fn studio(fonts: crate::theme::Fonts) -> Box<Studio> {
        let mut studio = Box::new(Studio::new(fonts));
        studio.can_read_picture();
        studio.dialogs = false;
        studio.play.dialogs = false;
        // A command runs in the frame it is given.
        studio.defer_slow = false;
        // Dear ImGui's errors fail the frame (`build`) rather than log.
        studio.log_imgui_errors = false;
        // Screenshots want the camera where it was put, not gliding there.
        studio.viewport.camera.smooth = false;
        studio
    }

    /// Resize the window to `size` points before the next frame, as a
    /// user dragging its edge does.
    pub fn resize(&mut self, size: [f32; 2]) {
        if size == self.size {
            return;
        }
        let px = Self::pixels(size, self.scale);
        self.target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("studio screenshot"),
            size: wgpu::Extent3d { width: px[0], height: px[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.size = size;
    }

    fn pixels(size: [f32; 2], scale: f32) -> [u32; 2] {
        [
            (size[0] * scale).round().max(1.0) as u32,
            (size[1] * scale).round().max(1.0) as u32,
        ]
    }

    /// Dear ImGui's own duplicate-ID count for the hovered item (the item
    /// under the mouse shares its ID with others), noted for the gate.
    fn note_id_conflict(found: &mut Vec<String>, scene: &Scene, at: [f32; 2]) {
        // SAFETY: the UI thread's context is only read.
        let n = unsafe {
            let ctx = dear_imgui_rs::sys::igGetCurrentContext();
            if ctx.is_null() { 0 } else { (*ctx).HoveredIdPreviousFrameItemCount }
        };
        if n > 1 {
            let under: Vec<_> = scene
                .items
                .iter()
                .filter(|i| at[0] >= i.rect[0] && at[0] < i.rect[2] && at[1] >= i.rect[1] && at[1] < i.rect[3])
                .map(|i| i.label.clone())
                .collect();
            let note = format!("{n} visible items share an ID under the mouse at {at:?}: {under:?}");
            if !found.contains(&note) {
                found.push(note);
            }
        }
    }

    /// Build and render one frame (`dt` seconds after the last).
    pub fn frame(&mut self, app: &mut App, dt: f32) -> Result<()> {
        self.ctx.io_mut().set_delta_time(dt.max(1e-4));
        let focus = probe::pose::reveal(app);
        self.build(|ui, studio, api, gpu| {
            studio.frame(ui, app, api, gpu);
            if let Some(rect) = focus {
                probe::pose::focus(ui, rect);
            }
        })
    }

    /// Build and render one frame of `widgets` alone, with no studio
    /// around them: the state widgets it drew (`ui::states`).
    pub fn draw(
        &mut self,
        widgets: impl FnOnce(&dear_imgui_rs::Ui),
    ) -> Result<Vec<crate::ui::states::Shown>> {
        let fonts = self.studio.fonts();
        let mut shown = Vec::new();
        self.build(|ui, studio, _, gpu| {
            crate::ui::kit::icon::upload(gpu, &mut studio.map_list);
            crate::ui::states::begin(fonts);
            widgets(ui);
            shown = crate::ui::states::end().0;
        })?;
        Ok(shown)
    }

    /// One frame: `build` draws it, then it is rendered to the target.
    fn build(
        &mut self,
        build: impl FnOnce(&dear_imgui_rs::Ui, &mut Studio, &mut crate::api::Api, &mut Gpu<'_>),
    ) -> Result<()> {
        crate::theme::refresh(self.ctx.style_mut());
        let ui = crate::theme::typography::frame(&mut self.ctx, [self.target.width(), self.target.height()], FORMAT);
        probe::begin();
        probe::pose::begin();
        crate::paint_probe::begin(self.size);
        crate::ui::kit::audit::begin();
        let mut gpu = Gpu {
            device: &self.device,
            queue: &self.queue,
            renderer: &mut self.renderer,
            ctx: Some(&self.gfx),
        };
        crate::perf::begin_frame();
        {
            let _t = crate::perf::span("ui.frame");
            build(&*ui, &mut self.studio, &mut self.api, &mut gpu);
        }
        crate::perf::end_frame();
        probe::pose::scroll();
        probe::pose::lights(ui);
        self.scene = Scene {
            items: probe::items(),
            windows: probe::windows(),
        };
        self.controls = crate::ui::kit::audit::drawn();
        self.overlay = crate::ui::kit::overlay::overlay_texts();
        Self::note_id_conflict(&mut self.id_conflicts, &self.scene, self.mouse);
        draw_callouts(ui, &self.scene, &self.callouts);
        let view = self.target.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio screenshot"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, a] = crate::theme::clear_colour(FORMAT.is_srgb());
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
            let consumer = self.renderer.renderer_consumer().map_err(|e| anyhow!("imgui renderer: {e}"))?;
            let pending = crate::theme::typography::finish(&mut self.ctx, consumer)
                .map_err(|e| anyhow!("imgui render: {e}"))?;
            self.renderer
                .render(
                    pending,
                    &mut pass,
                    FramebufferExtent::from_texture(&self.target),
                )
                .map_err(|e| anyhow!("imgui draw: {e}"))?;
        }
        self.queue.submit([enc.finish()]);
        if self.studio.wants_picture() {
            let read = self.read(&self.target).map(|rgba| (rgba, Self::pixels(self.size, self.scale)));
            self.studio.read_picture(read.map_err(|e| format!("{e:#}")));
        }
        // Dear ImGui's recoverable errors fail the frame, each naming its
        // window (docs/apps/studio/ui-quality-gate.md, "Dear ImGui errors").
        let errors = crate::imgui_errors::take();
        if !errors.is_empty() {
            let lines: Vec<String> = errors.iter().map(crate::imgui_errors::ImguiError::line).collect();
            return Err(anyhow!("{}", lines.join("\n")));
        }
        Ok(())
    }

    /// Run `frames` frames (layout settles over the first few) and return
    /// the last as tightly packed RGBA8 rows. With `H2_STUDIO_SHOT_DIR`
    /// set, the frame is also written there as a PNG ([`keep_shot`]).
    pub fn capture(&mut self, app: &mut App, frames: usize) -> Result<(Vec<u8>, [u32; 2])> {
        for _ in 0..frames.max(1) {
            self.frame(app, 1.0 / 60.0)?;
        }
        let size = Self::pixels(self.size, self.scale);
        let rgba = self.read(&self.target)?;
        keep_shot(&rgba, size);
        Ok((rgba, size))
    }

    /// The last [`Headless::draw`]'s frame as tightly packed RGBA8 rows,
    /// written to `H2_STUDIO_SHOT_DIR` as a PNG when it is set, as
    /// [`Headless::capture`] does for a whole Studio frame.
    pub fn shot(&self) -> Result<(Vec<u8>, [u32; 2])> {
        let size = Self::pixels(self.size, self.scale);
        let rgba = self.read(&self.target)?;
        keep_shot(&rgba, size);
        Ok((rgba, size))
    }

    /// A 2D RGBA8 texture's texels as tightly packed rows (the texture
    /// needs `COPY_SRC`).
    pub fn read(&self, texture: &wgpu::Texture) -> Result<Vec<u8>> {
        read_texture(&self.device, &self.queue, texture)
    }

    /// Render only the native kit. No app commands, live link or document
    /// state participate in this capture.
    pub(crate) fn components(&mut self, density: crate::ui::kit::tokens::density::Density, frames: usize, path: &Path) -> Result<()> {
        for _ in 0..frames {
            self.draw(|ui| crate::ui::kit::page::catalogue::draw(ui, density))?;
        }
        let [w, h] = Self::pixels(self.size, self.scale);
        write_png(path, &self.read(&self.target)?, w, h)
    }

    /// Write the frame [`Self::draw`] drew last to `path` as a PNG.
    pub(crate) fn save_drawn(&self, path: &Path) -> Result<()> {
        let [w, h] = Self::pixels(self.size, self.scale);
        write_png(path, &self.read(&self.target)?, w, h)
    }

    /// Add the last frame's native ImGui fills to the kit's measurements.
    pub(crate) fn measure_paint(&self) {
        crate::paint_probe::rendered_boxes(&self.ctx);
    }

    /// Render `frames` frames and write the last to `path` as a PNG.
    pub fn screenshot(&mut self, app: &mut App, frames: usize, path: &Path) -> Result<()> {
        let (rgba, [w, h]) = self.capture(app, frames)?;
        write_png(path, &rgba, w, h)
    }

    /// Settle for `frames` frames, play `steps`, then write the frame to
    /// `path`, cropped to the union of `crop` (grown by `pad` points; made
    /// `height` points tall from its top) when given.
    pub fn scripted(
        &mut self,
        app: &mut App,
        frames: usize,
        steps: &[Step],
        crop: &[String],
        pad: f32,
        height: Option<f32>,
        path: &Path,
    ) -> Result<()> {
        for _ in 0..frames.max(1) {
            self.frame(app, 1.0 / 60.0)?;
        }
        for step in steps {
            self.step(app, step)
                .with_context(|| format!("--do {step:?}"))?;
        }
        let (rgba, [w, h]) = self.capture(app, 2)?;
        // What a script can aim at, for writing one.
        if std::env::var_os("H2_EDITOR_PROBE").is_some() {
            for win in &self.scene.windows {
                eprintln!("window {:?} {:?}", win.name, win.rect);
            }
            for i in &self.scene.items {
                eprintln!("item {:?} in {:?} {:?}", i.label, i.window, i.rect);
            }
        }
        if crop.is_empty() {
            return write_png(path, &rgba, w, h);
        }
        let mut r = self.scene.union(crop)?;
        if let Some(h) = height {
            r[3] = r[1] + h;
        }
        let s = self.scale;
        let px = |v: f32, max: u32| ((v * s).round().max(0.0) as u32).min(max);
        let (x0, y0) = (px(r[0] - pad, w), px(r[1] - pad, h));
        let (x1, y1) = (px(r[2] + pad, w), px(r[3] + pad, h));
        if x1 <= x0 || y1 <= y0 {
            anyhow::bail!("--crop: an empty rectangle");
        }
        let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
        for y in y0..y1 {
            let row = (y * w * 4) as usize;
            out.extend_from_slice(&rgba[row + (x0 * 4) as usize..row + (x1 * 4) as usize]);
        }
        write_png(path, &out, x1 - x0, y1 - y0)
    }

    pub(crate) fn frames(&mut self, app: &mut App, n: usize) -> Result<()> {
        for _ in 0..n {
            self.frame(app, 1.0 / 60.0)?;
        }
        Ok(())
    }

    /// Draw until the command worker's answer reaches the actual window.
    #[cfg(test)]
    fn command_frame(&mut self, app: &mut App, target: &str, visible: bool) -> Result<()> {
        let start = std::time::Instant::now();
        while self.scene.find(target).is_ok() != visible {
            anyhow::ensure!(start.elapsed().as_secs() < 10, "command pane did not reach {target} (visible {visible})");
            self.frames(app, 1)?;
        }
        self.frames(app, 2)
    }

    fn aim(&mut self, target: &str) -> Result<()> {
        let (_, at) = self.scene.find(target)?;
        self.mouse = at;
        self.ctx.io_mut().add_mouse_pos_event(at);
        Ok(())
    }

    fn button(&mut self, b: dear_imgui_rs::MouseButton, down: bool) {
        self.ctx.io_mut().add_mouse_button_event(b, down);
    }

    /// What a press on `target` meets, for the words of a test that fails:
    /// its place, the windows and the parts there with the front-most last,
    /// which of them Dear ImGui has the mouse over, the part in hand and the
    /// one with the keyboard, the page in front and the log's last lines.
    /// Taken before the press too, it says what was there to be pressed.
    #[cfg(test)]
    pub(crate) fn account(&self, app: &App, target: &str) -> String {
        use std::fmt::Write as _;

        let mut out = match self.scene.find(target) {
            Ok((rect, [x, y])) => {
                let there = |r: &[f32; 4]| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
                let windows: Vec<_> = self.scene.windows.iter().filter(|w| there(&w.rect)).map(|w| (&w.name, w.inner)).collect();
                let parts: Vec<_> = self.scene.items.iter().filter(|i| there(&i.rect)).map(|i| (&i.label, &i.window, i.rect)).collect();
                format!("{target} is at {rect:?}\n  windows there: {windows:?}\n  parts there: {parts:?}")
            }
            Err(why) => format!("{target}: {why}"),
        };
        // SAFETY: reads this instance's context between two frames, on the
        // thread that draws it; a window's name lives as long as it does.
        let (over, hovered, active, keyboard) = unsafe {
            let name = |w: *mut dear_imgui_rs::sys::ImGuiWindow| {
                w.as_ref().map(|w| std::ffi::CStr::from_ptr(w.Name).to_string_lossy().into_owned())
            };
            match dear_imgui_rs::sys::igGetCurrentContext().as_ref() {
                Some(g) => (name(g.HoveredWindow), g.HoveredIdPreviousFrame, g.ActiveId, (name(g.NavWindow), g.NavId)),
                None => (None, 0, 0, (None, 0)),
            }
        };
        let _ = write!(
            out,
            "\n  the mouse is at {:?} over {over:?}, on part {hovered:#x}; part {active:#x} is held; the keyboard is in {keyboard:x?}\n  in front: {:?}",
            self.mouse, app.front_page(),
        );
        let log = app.log();
        for line in &log[log.len().saturating_sub(5)..] {
            let _ = write!(out, "\n  log: {}", line.status.text());
        }
        out
    }

    /// Turns the wheel over `pane` until `target` shows whole in the window
    /// that has it, as a person does before a press on it.
    #[cfg(test)]
    pub(crate) fn into_sight(&mut self, app: &mut App, pane: &str, target: &str) {
        for _ in 0..40 {
            let (rect, _) = self.scene.find(target).unwrap();
            let held = &self.scene.items.iter().find(|i| i.rect == rect).unwrap().window;
            let [_, top, _, foot] = self.scene.windows.iter().find(|w| w.name == *held).unwrap().inner;
            if rect[1] >= top && rect[3] <= foot {
                return;
            }
            self.step(app, &Step::Move(format!("win:{pane}"))).unwrap();
            self.step(app, &Step::Wheel(if rect[1] < top { 1.0 } else { -1.0 })).unwrap();
        }
        panic!("{target} never came into sight");
    }

    /// Puts the mouse at `at` with the left button `down`, for the next
    /// frame: a test that draws with [`Self::draw`] clicks a widget by
    /// moving there, pressing and releasing over three frames.
    pub fn mouse(&mut self, at: [f32; 2], down: bool) {
        self.mouse = at;
        self.ctx.io_mut().add_mouse_pos_event(at);
        self.button(dear_imgui_rs::MouseButton::Left, down);
    }

    /// Queue text for the next frame, as the platform's input does.
    pub(crate) fn type_text(&mut self, text: &str) {
        self.ctx.io_mut().add_input_characters_utf8(text);
    }

    /// Hold a key, or let it go, for the frames after: a modifier over a
    /// [`Step::Key`].
    #[cfg(test)]
    pub(crate) fn hold(&mut self, key: dear_imgui_rs::Key, down: bool) {
        self.ctx.io_mut().add_key_event(key, down);
    }

    /// Hold what a text box takes its shortcuts with, or let it go: Command
    /// on a Mac, whose boxes do not take Ctrl+A, and Ctrl elsewhere.
    #[cfg(test)]
    pub(crate) fn hold_command(&mut self, down: bool) {
        let key = if cfg!(target_os = "macos") { dear_imgui_rs::Key::ModSuper } else { dear_imgui_rs::Key::ModCtrl };
        self.hold(key, down);
    }

    /// Pick the menu item `id` as the system's menu does, with its key or
    /// with a click, for the next frame.
    #[cfg(test)]
    pub(crate) fn pick_menu_item(&mut self, app: &App, id: &str, key: bool) {
        self.studio.pick_menu_item(app, self.ctx.io_mut(), id, key);
    }

    /// Holds a controller's key `over` its way, 0 to 1, for the frames
    /// after, as `pads::Pads::feed` would.
    #[cfg(test)]
    pub(crate) fn stick(&mut self, key: dear_imgui_rs::Key, over: f32) {
        self.ctx.io_mut().add_key_analog_event(key, over >= 0.5, over);
    }

    /// Turns the wheel over the window that has `target` until it shows
    /// whole, as a person does before a press on it.
    fn reveal(&mut self, app: &mut App, target: &str) -> Result<()> {
        const TURNS: usize = 60;
        for _ in 0..TURNS {
            let (rect, _) = self.scene.find(target)?;
            let window = self.scene.items.iter().find(|i| i.rect == rect).map(|i| i.window.clone());
            let Some(held) = window.and_then(|name| self.scene.windows.iter().find(|w| w.name == name)) else {
                return Ok(());
            };
            let [left, top, right, foot] = held.inner;
            if rect[1] >= top && rect[3] <= foot {
                return Ok(());
            }
            let at = [(left + right) / 2.0, (top + foot) / 2.0];
            self.mouse = at;
            self.ctx.io_mut().add_mouse_pos_event(at);
            self.frames(app, 2)?;
            self.step(app, &Step::Wheel(if rect[1] < top { 1.0 } else { -1.0 }))?;
        }
        anyhow::bail!("{target} could not be scrolled into sight")
    }

    pub(crate) fn step(&mut self, app: &mut App, step: &Step) -> Result<()> {
        use dear_imgui_rs::MouseButton as M;
        match step {
            Step::Hover(t) => {
                self.aim(t)?;
                // Past the tooltip delay, with the mouse at rest.
                self.frames(app, 45)?;
            }
            Step::Click(t, b) => {
                self.aim(t)?;
                self.frames(app, 2)?;
                let (button, times) = match b {
                    Button::Left => (M::Left, 1),
                    Button::Right => (M::Right, 1),
                    Button::Double => (M::Left, 2),
                };
                for _ in 0..times {
                    self.button(button, true);
                    self.frames(app, 1)?;
                    self.button(button, false);
                    self.frames(app, 1)?;
                }
                self.frames(app, 3)?;
            }
            Step::Move(t) => {
                let (_, to) = self.scene.find(t)?;
                let from = if self.mouse[0] < -1.0e3 {
                    to
                } else {
                    self.mouse
                };
                for i in 1..=12 {
                    let k = i as f32 / 12.0;
                    let p = [
                        from[0] + (to[0] - from[0]) * k,
                        from[1] + (to[1] - from[1]) * k,
                    ];
                    self.ctx.io_mut().add_mouse_pos_event(p);
                    self.frames(app, 1)?;
                }
                self.mouse = to;
                self.frames(app, 3)?;
            }
            Step::Down => {
                self.button(M::Left, true);
                self.frames(app, 2)?;
            }
            Step::Up => {
                self.button(M::Left, false);
                self.frames(app, 3)?;
            }
            Step::Type(text) => {
                self.type_text(text);
                self.frames(app, 2)?;
            }
            Step::Key(k, n) => {
                for _ in 0..*n {
                    self.ctx.io_mut().add_key_event(*k, true);
                    self.frames(app, 1)?;
                    self.ctx.io_mut().add_key_event(*k, false);
                    self.frames(app, 1)?;
                }
            }
            Step::Wait(n) => self.frames(app, *n)?,
            Step::Sleep(ms) => {
                std::thread::sleep(std::time::Duration::from_millis(*ms));
                self.frames(app, 3)?;
            }
            Step::Wheel(dy) => {
                self.ctx.io_mut().add_mouse_wheel_event([0.0, *dy]);
                self.frames(app, 3)?;
            }
            Step::Hold(key, down) => {
                self.ctx.io_mut().add_key_event(*key, *down);
                self.frames(app, 1)?;
            }
            Step::Until(target, there) => {
                const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);
                let start = std::time::Instant::now();
                while self.scene.find(target).is_ok() != *there {
                    if start.elapsed() > LIMIT {
                        anyhow::bail!("{target} {} after 20 s", if *there { "was not drawn" } else { "was still drawn" });
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    self.frames(app, 1)?;
                }
                self.frames(app, 2)?;
            }
            Step::Reveal(target) => self.reveal(app, target)?,
        }
        Ok(())
    }
}

/// The callouts' one colour (an orange the theme never uses).
pub const CALLOUT: [f32; 4] = crate::theme::CALLOUT;

/// A box round each target and a numbered badge on it, over everything.
fn draw_callouts(ui: &dear_imgui_rs::Ui, scene: &Scene, callouts: &[(String, String)]) {
    if callouts.is_empty() {
        return;
    }
    let dl = ui.get_foreground_draw_list();
    for (target, badge) in callouts {
        let Ok((r, _)) = scene.find(target) else {
            continue;
        };
        let (p0, p1) = ([r[0] + 2.0, r[1] + 2.0], [r[2] - 2.0, r[3] - 2.0]);
        dl.add_rect(p0, p1, CALLOUT)
            .thickness(3.0)
            .rounding(crate::theme::CONTROL_R)
            .build();
        if badge.is_empty() {
            continue;
        }
        let size = ui.calc_text_size(badge);
        let rad = (size[0].max(size[1]) / 2.0 + 6.0).max(13.0);
        // Inside a panel's top left corner; left of a small widget, or
        // at its right end when that is off the frame (the menu bar).
        let mid = (r[1] + r[3]) / 2.0;
        let c = if r[3] - r[1] > 5.0 * rad {
            [p0[0] + rad + 6.0, p0[1] + rad + 6.0]
        } else if p0[0] - 2.0 * rad - 4.0 >= 0.0 {
            [p0[0] - rad - 4.0, mid]
        } else {
            [p1[0] - rad - 6.0, mid]
        };
        dl.add_circle(c, rad, CALLOUT).filled(true).build();
        dl.add_text(
            [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0],
            crate::theme::CALLOUT_INK,
            badge,
        );
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        let _ = self.ctx.end_frame();
        let _ = self.renderer.shutdown(&mut self.ctx);
    }
}

/// Write tightly packed RGBA8 rows as a PNG, with fast compression: at the
/// usual one a window's picture keeps the calling thread busy far longer than
/// drawing it did.
pub fn write_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    assets::png::write_rgba_fast(file, w, h, rgba)?;
    Ok(())
}

/// A 2D RGBA8 texture's texels as tightly packed rows (the texture needs
/// `COPY_SRC`).
pub fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>> {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| anyhow!("wgpu poll: {e}"))?;
    let data = buf
        .slice(..)
        .get_mapped_range()
        .map_err(|e| anyhow!("map the readback: {e}"))?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        let start = y * row as usize;
        out.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    Ok(out)
}

/// Dear ImGui allows one context at a time: the tests (and
/// `shell.capture`) take turns.
pub(crate) static ONE_CONTEXT: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod text_quality;

#[cfg(test)]
mod gate;

#[cfg(test)]
mod system_sheet;

#[cfg(all(test, feature = "native"))]
mod never_blocks;

#[cfg(all(test, unix))]
mod frame_shots;

#[cfg(all(test, unix, feature = "native"))]
mod assistant_layout;

#[cfg(all(test, unix))]
mod frame_sidebar_shots;

#[cfg(all(test, unix))]
mod depth_shots;

#[cfg(all(test, unix))]
mod game_type_shots;

#[cfg(all(test, unix))]
mod narrow_pages;

#[cfg(all(test, unix))]
mod pose_page;

#[cfg(all(test, unix))]
mod level_fly;

#[cfg(all(test, unix))]
mod world_alpha;

#[cfg(all(test, unix))]
mod tag_page;

#[cfg(all(test, unix))]
mod tag_search;

#[cfg(all(test, unix))]
mod tag_head_shots;

#[cfg(all(test, unix))]
mod hud_screen_shots;

#[cfg(all(test, unix))]
mod font_screen_shots;

#[cfg(all(test, unix))]
mod control_screen_shots;

#[cfg(all(test, unix))]
mod maker_shots;

#[cfg(all(test, unix))]
mod training_screen_shots;

#[cfg(all(test, unix))]
mod tag_fixes_shots;

#[cfg(all(test, unix))]
mod history_shots;

#[cfg(all(test, unix))]
mod past_shots;

#[cfg(all(test, unix))]
mod tag_types_shots;

#[cfg(all(test, unix))]
mod objects;

#[cfg(all(test, unix))]
mod tagdata_1;

#[cfg(all(test, unix))]
mod tagdata_3;

#[cfg(all(test, unix))]
mod tagdata_4;

#[cfg(all(test, unix))]
mod paint_disc;

#[cfg(all(test, unix))]
mod capture_disc;

#[cfg(all(test, unix))]
mod wrap_disc;

#[cfg(all(test, unix))]
mod held_disc;

#[cfg(all(test, unix))]
mod hits;

#[cfg(all(test, unix))]
mod walks;

#[cfg(all(test, unix))]
mod xbox_disc;

#[cfg(all(test, unix))]
mod bsp_disc;

#[cfg(all(test, unix))]
mod tag_bsp_shots;

#[cfg(all(test, unix))]
mod flicker;

#[cfg(all(test, unix))]
mod off_shots;

#[cfg(all(test, unix))]
mod imgui_clean;

#[cfg(all(test, unix))]
mod cine_shots;

#[cfg(all(test, unix))]
mod glyph_shots;

#[cfg(test)]
pub(crate) mod package_shots;

#[cfg(all(test, unix))]
mod package_page_shots;

#[cfg(all(test, unix))]
mod launch_shots;

#[cfg(all(test, unix))]
mod copy_shots;

/// Writes a captured frame to `$H2_STUDIO_SHOT_DIR` when it is set, as
/// `<test>-<n>.png` (the thread's name, which is the test's under a test
/// runner): a record of what each headless test drew, kept without
/// changing the test. A failure to write is logged and the test goes on.
fn keep_shot(rgba: &[u8], [w, h]: [u32; 2]) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let Some(dir) = std::env::var_os("H2_STUDIO_SHOT_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let path = dir.join(format!("{}-{}.png", who(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let written = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| bitmap_edit::encode_png(w, h, rgba).map_err(|e| e.to_string()))
        .and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
    if let Err(why) = written {
        eprintln!("H2_STUDIO_SHOT_DIR: {}: {why}", path.display());
    }
}

/// The thread's name, which is the test's under a test runner, as a file can
/// have it.
fn who() -> String {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("studio").replace("::", ".");
    name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect()
}

/// Prints a figure a test measured and keeps it as a line of `<test>.txt`,
/// since a runner drops what a test that passes prints: in
/// `$H2_STUDIO_SHOT_DIR` with the frames, else in `studio-figures` of
/// `$RUSH_KEEP` or of the temporary folder. Each run starts the file anew.
#[cfg(test)]
pub(crate) fn note(line: &str) {
    use std::io::Write as _;
    static BEGUN: std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    eprintln!("{line}");
    let var = |name| std::env::var_os(name).map(std::path::PathBuf::from);
    let dir = var("H2_STUDIO_SHOT_DIR").unwrap_or_else(|| var("RUSH_KEEP").unwrap_or_else(std::env::temp_dir).join("studio-figures"));
    let path = dir.join(format!("{}.txt", who()));
    let first = BEGUN.lock().unwrap_or_else(|e| e.into_inner()).insert(path.clone());
    let kept = std::fs::create_dir_all(&dir).and_then(|()| {
        let mut file = if first { std::fs::File::create(&path)? } else { std::fs::File::options().append(true).open(&path)? };
        writeln!(file, "{line}")
    });
    if let Err(why) = kept {
        eprintln!("{}: {why}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use scenario_edit::{BlockKind, fixture};

    /// The Game panel uploads the paired game's newest frame from its ring
    /// and says how long a ring has been still. The ring is written by the
    /// test, as the game would. Skipped without a wgpu adapter.
    #[cfg(unix)]
    #[test]
    fn the_game_panel_shows_the_picture_and_its_stall() {
        use crate::play::picture::Picture;
        use crate::play::testing::{Temp, fake};
        use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
        use agent_proto::sim::SessionKind;
        use std::time::{Duration, Instant};

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let mut app = App::new();
        let temp = Temp::new("game-panel");
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let game = fake::Game::start("game-panel", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);

        let path = temp.0.join("picture.ring");
        let writer = Ring::create(&path, (8, 8)).unwrap();
        let opened = Opened {
            id: 1,
            transport: Transport::Ring,
            path: Some(path.clone()),
            size: [8, 8],
            format: "rgba8".into(),
            fps: 60,
        };
        writer.publish(
            SlotMeta { camera: None, frame: 1, tick: Some(5), present: 1, time_us: 0, width: 4, height: 2 },
            &[120; 32],
        );
        let reader = || Ring::open(&path).unwrap();
        app.pairing.picture = Some(Picture::with_ring(reader(), opened.clone(), Instant::now()));
        // Here shows the game's picture once the game is asked to the front.
        app.preview.focus_game = true;
        h.frames(&mut app, 3).unwrap();
        let view = &h.studio.play.game_view;
        assert_eq!(view.uploaded, Some((1, [4, 2])), "the frame reached the texture");
        assert_eq!(view.line, "", "a ready picture has no feed notice");
        let stats = app.pairing.picture.as_ref().unwrap().stats(Instant::now());
        assert_eq!((stats.tick, stats.measuring), (Some(5), true));

        // A ring that has published nothing for longer than the stall says
        // so; with no frame the canvas keeps the Draft (`show_engine_picture`),
        // so the age is read through game.status.
        let old = Instant::now() - Duration::from_secs(6);
        let quiet = temp.0.join("quiet.ring");
        let _quiet_writer = Ring::create(&quiet, (8, 8)).unwrap();
        let opened = Opened { path: Some(quiet.clone()), ..opened };
        app.pairing.picture =
            Some(Picture::with_ring(Ring::open(&quiet).unwrap(), opened, old));
        h.frames(&mut app, 2).unwrap();
        let status = crate::api::Api::new()
            .call(&mut app, studio_proto::method::GAME_STATUS, serde_json::json!({}))
            .unwrap();
        assert_eq!(status["picture"]["state"], "stalled", "{status}");
        assert!(status["picture"]["age_ms"].as_u64().is_some_and(|ms| ms >= 6000), "{status}");
    }

    /// The picture is shown byte for byte: a flat frame of a known sRGB
    /// value reaches the screen as that value, through the texture and the
    /// renderer's sRGB handling (`GammaMode::Srgb` on an sRGB target).
    #[cfg(unix)]
    #[test]
    fn the_game_picture_reaches_the_screen_byte_exact() {
        use crate::app::world::Source;
        use crate::play::picture::Picture;
        use crate::play::testing::{Temp, fake};
        use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
        use agent_proto::sim::SessionKind;
        use std::time::Instant;

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let mut app = App::new();
        let temp = Temp::new("game-pixels");
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let game = fake::Game::start("game-pixels", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
        for value in [13u8, 64, 120, 187, 255] {
            let path = temp.0.join(format!("pixels-{value}.ring"));
            let writer = Ring::create(&path, (8, 8)).unwrap();
            let opened = Opened {
                id: 1,
                transport: Transport::Ring,
                path: Some(path.clone()),
                size: [8, 8],
                format: "rgba8".into(),
                fps: 60,
            };
            let mut pixels = vec![value; 8 * 8 * 4];
            pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            writer.publish(
                SlotMeta { camera: None, frame: 1, tick: Some(1), present: 1, time_us: 0, width: 8, height: 8 },
                &pixels,
            );
            app.pairing.picture =
                Some(Picture::with_ring(Ring::open(&path).unwrap(), opened, Instant::now()));
            app.frame.world.asked = Source::Game;
            let (shot, _) = h.capture(&mut app, 3).unwrap();
            let mut seen = std::collections::HashMap::<[u8; 3], usize>::new();
            for p in shot.chunks_exact(4) {
                *seen.entry([p[0], p[1], p[2]]).or_default() += 1;
            }
            // The picture is a square in the World's pane, letterboxed
            // (its frame is 8 by 8): the pane's own panel colour round it
            // can outnumber it, so the picture's colour is looked up, not
            // the most common one. A washed-out picture has none.
            let exact = seen.get(&[value; 3]).copied().unwrap_or(0);
            let (top, count) = seen
                .iter()
                .filter(|(c, _)| **c != [35; 3])
                .max_by_key(|(_, n)| **n)
                .map(|(c, n)| (*c, *n))
                .unwrap();
            assert!(
                exact > 10_000,
                "the stored {value} is shown as {top:?} ({count} px), {exact} px of it exact"
            );
        }
    }

    /// Run mission puts the game's picture where the map is, in the World;
    /// there is no Pop out and no separate game window to open, and Stop
    /// gives the World back to the map.
    #[cfg(unix)]
    #[test]
    fn the_game_picture_fills_the_world_and_stop_returns_the_map() {
        use crate::app::world::Source;
        use crate::play::picture::Picture;
        use crate::play::testing::{Temp, fake};
        use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
        use agent_proto::sim::SessionKind;
        use std::time::Instant;

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let mut app = App::new();
        let temp = Temp::new("embedded-world");
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let game = fake::Game::start("embedded-world", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
        let path = temp.0.join("picture.ring");
        let writer = Ring::create(&path, (8, 8)).unwrap();
        let opened = Opened {
            id: 1,
            transport: Transport::Ring,
            path: Some(path.clone()),
            size: [8, 8],
            format: "rgba8".into(),
            fps: 60,
        };
        writer.publish(
            SlotMeta { camera: None, frame: 1, tick: Some(5), present: 1, time_us: 0, width: 4, height: 2 },
            &[120; 32],
        );
        app.pairing.picture =
            Some(Picture::with_ring(Ring::open(&path).unwrap(), opened, Instant::now()));
        app.frame.world.asked = Source::Game;
        h.frames(&mut app, 3).unwrap();
        assert_eq!(h.studio.play.game_view.uploaded, Some((1, [4, 2])), "the picture is the World's");
        assert!(
            !h.scene.items.iter().any(|i| i.label.starts_with("Pop out") || i.label.starts_with("Snap game back")),
            "the game has no window of its own to open"
        );

        h.studio.play.play.request(crate::play::pair::Request::Stop);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.frame.world.asked, Source::Game, "Stop returns to editing over the game's picture");
    }

    #[cfg(unix)]
    #[test]
    fn the_world_distinguishes_another_map_from_a_separate_window() {
        use crate::play::testing::{Temp, fake};
        use agent_proto::{Endpoint, sim::SessionKind};

        let Some((_turn, mut h)) = headless() else { return };
        let temp = Temp::new("other-map");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let game = fake::Game::start("other-map", "zanzibar", SessionKind::Local);
        let play = &mut h.studio.play.play;
        play.pair(&mut app, Endpoint::Unix(game.path.clone()));
        fake::until(play, &mut app, "the other map", |p, _| p.map() == Some("zanzibar"));
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("###world-open-game-map").is_ok());
        assert!(h.scene.find("###enable-live-world").is_err());
        assert_eq!(app.loaded_map(), Some("example"), "no automatic document switch");
        app.game_window.opened();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("###world-snap-back").is_ok());
        assert!(h.scene.find("###world-open-game-map").is_err());
    }

    /// An open Halo 1 map read from its disc has no level the game runs:
    /// the World draws a card naming the way to its live view, never a
    /// blank pane or a button that cannot work (docs/apps/studio/frame-world.md,
    /// "A Halo 1 map read from its source"). Once the store holds the
    /// level, the card opens it.
    #[test]
    fn an_open_halo1_map_draws_a_card_in_the_world() {
        use std::path::Path;
        use h1_store::key::Game;
        struct Held;
        impl crate::app::store_levels::StoreLevels for Held {
            fn holds(&self, _: &Path, game: Game, stem: &str) -> bool {
                game == Game::Halo1 && stem == "bloodgulch"
            }
            fn store_file(&self, _: &Path, _: Game, stem: &str) -> Result<tags::repo::StoreFile, String> {
                Err(format!("{stem} is not built in this test"))
            }
        }

        let Some((_turn, mut h)) = headless() else { return };
        let t = crate::app::map_cards_tests::Temp::new("h1-world");
        let iso = t.0.join("halo1.iso");
        std::fs::write(&iso, h1_map::testing::campaign_disc()).unwrap();
        let empty = t.0.join("content");
        std::fs::create_dir_all(&empty).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        // No Halo 1 source in the content folder: nothing to import from.
        app.set_content_folder(empty);
        app.dispatch(Action::OpenSource(iso));
        app.dispatch(Action::SelectHalo1Map("bloodgulch".into()));
        h.frames(&mut app, 3).unwrap();
        let texts: Vec<&str> = h.overlay.iter().map(|o| o.text.as_str()).collect();
        assert!(texts.contains(&"Blood Gulch: read only"), "the World names the map: {texts:?}");
        assert!(texts.len() > 1, "and says why there is no picture: {texts:?}");
        assert!(h.scene.find("###enable-live-world").is_err(), "no live view can start on it");
        assert!(h.scene.find("###world-h1-open").is_err());

        app.set_store_levels(std::sync::Arc::new(Held));
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("###world-h1-open").is_ok(), "the imported level is the way to the live view");
    }

    #[cfg(unix)]
    #[test]
    fn the_game_link_shows_in_every_tool() {
        use crate::ToolKind;
        use crate::play::Play;
        use crate::play::testing::{Temp, fake};
        use agent_proto::sim::SessionKind;

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let mut app = App::new();
        // This test's link is independent of any real game on the machine.
        h.studio.play.play = Play::new();
        for tool in ToolKind::ALL {
            app.dispatch(Action::SetTool(tool));
            // With nothing open the window starts in Project, which has
            // no Game panel: the scenario tool's is Level's.
            if tool == ToolKind::Scenario {
                app.set_scope(crate::app::shell::Scope::Level);
            }
            h.frames(&mut app, 3).unwrap();
            assert!(
                h.scene
                    .items
                    .iter()
                    .any(|i| { i.window == "##status-row" && i.label.starts_with("Game not running") }),
                "game link missing in {tool:?}",
            );
            // No map is open, so F5 reaches Play and reports the missing map.
            // (The same refusal twice in a row is one log line, so the
            // status line is what shows it.)
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::F5, 1))
                .unwrap();
            assert!(
                app.status()
                    .is_some_and(|s| s.text().contains("open a scenario"))
            );
        }

        let temp = Temp::new("bar-link");
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let game = fake::Game::start("bar-link", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
        h.frames(&mut app, 3).unwrap();
        assert!(!h.studio.play.play.live_edits);
        assert!(
            h.scene
                .items
                .iter()
                .any(|i| { i.window == "##status-row" && i.label.starts_with("Game ") }),
        );
        // The edit switch is in the game's menu.
        h.step(&mut app, &Step::Click("##status-row>###link-pill".into(), Button::Left))
            .unwrap();
        h.step(&mut app, &Step::Click("Send edits to game###edit-switch".into(), Button::Left))
            .unwrap();
        assert!(h.studio.play.play.live_edits);
    }

    #[cfg(unix)]
    #[test]
    fn the_link_menu_connects_only_the_chosen_local_game_in_view_mode() {
        use crate::play::{pair::Finder, testing::fake};
        use agent_proto::{Endpoint, sim::SessionKind};
        use std::{sync::Arc, time::Duration};

        let Some((_turn, mut h)) = headless() else { return };
        let mut app = App::new();
        let first = fake::Game::start("pick-a", "example", SessionKind::Local);
        let second = fake::Game::start("pick-b", "example", SessionKind::Local);
        let paths = [first.path.clone(), second.path.clone()];
        let play = &mut h.studio.play.play;
        play.finder = Finder::with_scan(Arc::new(move || {
            agent_proto::discover::scan_paths(&paths, Duration::from_secs(5), false)
        }));
        fake::until(play, &mut app, "both games", |p, _| p.finder.running().len() == 2);
        h.frames(&mut app, 3).unwrap();
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.step(&mut app, &click("##status-row>###link-pill")).unwrap();
        h.step(&mut app, &click("###menu-pair-lab")).unwrap();
        assert!(h.scene.find("###lab-pair").is_ok());
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        assert!(h.studio.play.play.endpoint().is_none());
        h.step(&mut app, &click("##status-row>###link-pill")).unwrap();
        h.step(&mut app, &Step::Hover("###menu-pair-local".into())).unwrap();
        h.step(&mut app, &click("###menu-local-rescan")).unwrap();
        assert!(h.studio.play.play.endpoint().is_none());
        h.step(&mut app, &click(&format!("###menu-local-connect-{}", second.path.display()))).unwrap();
        let play = &mut h.studio.play.play;
        fake::until(play, &mut app, "chosen game", |p, _| p.map() == Some("example"));
        assert_eq!(play.endpoint(), Some(&Endpoint::Unix(second.path.clone())));
        assert!(!play.live_edits);
        assert!(!play.link_view(&app).can_stop);
    }

    /// The menus act as one menu bar: with one open the pointer over a
    /// sibling opens that one instead, Left and Right step to the
    /// neighbour, and with none open a hover opens nothing. F10 opens the
    /// first.
    #[test]
    fn the_menus_switch_on_hover_and_arrow_keys() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let mut app = App::new();
        h.frames(&mut app, 3).unwrap();
        let has = |h: &Headless, id: &str| h.scene.items.iter().any(|i| i.label.ends_with(id));
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        let (view, level) = ("##menu-row>###menus-head-2", "##menu-row>###menus-head-3");
        // With none open, a hover opens nothing.
        h.step(&mut app, &Step::Hover(level.into())).unwrap();
        assert!(!has(&h, "###menu-scripts"));
        // Open one; the pointer over the next opens it and closes the first.
        h.step(&mut app, &click(view)).unwrap();
        assert!(has(&h, "###menu-back") && !has(&h, "###menu-scripts"));
        h.step(&mut app, &Step::Move(level.into())).unwrap();
        assert!(has(&h, "###menu-scripts"), "the hovered menu did not open");
        assert!(!has(&h, "###menu-back"), "the first menu stayed open");
        // Left and Right move to the neighbour.
        h.step(&mut app, &Step::Key(Key::LeftArrow, 1)).unwrap();
        assert!(has(&h, "###menu-back") && !has(&h, "###menu-scripts"));
        h.step(&mut app, &Step::Key(Key::RightArrow, 1)).unwrap();
        assert!(has(&h, "###menu-scripts") && !has(&h, "###menu-back"));
        h.step(&mut app, &Step::Key(Key::Escape, 2)).unwrap();
        assert!(!has(&h, "###menu-scripts"), "Escape puts the menu away");
        h.step(&mut app, &Step::Key(Key::F10, 1)).unwrap();
        assert!(has(&h, "###menu-save"), "F10 opens File");
        h.step(&mut app, &Step::Key(Key::Escape, 2)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModAlt, true);
        h.step(&mut app, &Step::Key(Key::L, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModAlt, false);
        assert!(has(&h, "###menu-scripts"), "Option and its letter open Level");
    }

    /// Game > Game types (`game-content`) opens a page, not the Browse
    /// rules dialog it replaced
    /// (docs/apps/studio/game-setup.md, "Game content").
    #[test]
    fn game_content_opens_as_a_page_not_a_dialog() {
        let Some((_turn, mut h)) = headless() else { return };
        let mut app = App::new();
        h.frames(&mut app, 3).unwrap();
        let rows = crate::app::commands::menu_bar::entries(&app);
        assert!(rows.iter().any(|r| r.id == "menu:game-content" && r.label == "Game types"), "the Game menu names Game types");
        app.dispatch(crate::app::Action::GameSetup(crate::app::game_setup::SetupAction::Hub(true)));
        h.frames(&mut app, 4).unwrap();
        assert!(app.game_setup.hub);
        assert_eq!(app.front_doc(), Some(crate::app::Doc::GameContent));
        let modal = |w: &str| w.contains("game-modes-hub") || w.starts_with("Browse rules");
        assert!(!h.scene.windows.iter().any(|w| modal(&w.name)), "the old dialog is drawn");
        assert!(h.scene.find("win:screen-game-content").is_ok(), "the page is not drawn");
    }

    #[test]
    fn laptop_world_keeps_its_bar_in_one_row_and_its_right_end_whole() {
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = headless_sized([900.0, 740.0]) else { return };
        let source = crate::app::map_cards_tests::Temp::new("laptop-world");
        let path = source.0.join("invented.map");
        std::fs::write(&path, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        app.pairing.live_world = false;
        h.frames(&mut app, 4).unwrap();
        // Home is first until it is closed, and World just after it.
        let home = h.scene.find("##document-tabs>###page-home").unwrap().0;
        let world = h.scene.find("##document-tabs>###document-Map").unwrap().0;
        assert_eq!(home[0], h.scene.find("win:##document-tabs").unwrap().0[0]);
        assert!(home[2] <= world[0], "{home:?} {world:?}");
        assert!(h.scene.find("##document-tabs>###document-scripts").is_err(), "the level's scripts are a tab once opened");
        let row = ["##world-more", "###world-view", "###world-show", "##world-light", "###world-lighting"]
            .map(|id| h.scene.find(&format!("tools-world>{id}")).unwrap().0);
        let bar = h.scene.find("win:tools-world").unwrap().0;
        for pair in row.windows(2) {
            assert!(pair[0][2] <= pair[1][0], "{row:?}");
        }
        assert!(row[4][2] <= bar[2], "the right end of the bar is whole: {row:?} {bar:?}");
        // What has no room is under the arrow, and works there.
        assert!(h.scene.find("tools-world>###world-angle").is_err(), "no tool is cut in half");
        h.step(&mut app, &Step::Click("tools-world>##world-more".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        for id in ["###world-grid", "###world-angle", "###world-axes"] {
            assert!(h.scene.find(id).is_ok(), "{id} is not under the arrow");
        }
        h.step(&mut app, &Step::Click("##world-snap".into(), Button::Left)).unwrap();
        assert!(h.studio.viewport.snap.grid && h.studio.viewport.snap.angle);
    }

    #[test]
    fn the_viewport_mesh_tools_apply_an_extrude_to_the_open_bsp() {
        use crate::app::bsp_areas::AreaAction;
        use crate::script::{Button, Step};
        use geometry_edit::mesh_edit::{MeshOp, SelectMode};

        let Some((_turn, mut h)) = headless() else { return };
        let source = crate::app::map_cards_tests::Temp::new("viewport-mesh-tools");
        // A level with a collision of its own: what is pulled out has it rebuilt,
        // and one with none to rebuild refuses the pull.
        let path = source.0.join("invented.map");
        std::fs::write(&path, fixture::fixture_with_textured_level()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        app.open_page("world").unwrap();
        app.take_world_tool(crate::app::world_tool::WorldTool::Geometry).unwrap();
        let target = app.bsp_groups()[0].clusters[0].target;
        app.reads_for_call(false, |app| app.perform(Action::Area(AreaAction::Edit(target)), false)).unwrap();
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.frames(&mut app, 4).unwrap();
        h.step(&mut app, &click("tools-world>###geometry-pick-1")).unwrap();
        assert_eq!(app.modeling.session.mesh(target).unwrap().selection().mode(), SelectMode::Edge);
        h.step(&mut app, &click("tools-world>###geometry-pick-2")).unwrap();
        let mesh = app.modeling.session.mesh(target).unwrap();
        assert_eq!(mesh.selection().mode(), SelectMode::Face);
        let original = mesh.vert_count();
        for action in crate::app::modeling::step(target, vec![MeshOp::SelectAll]).map(Action::Model) {
            app.dispatch(action);
        }
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &click("tools-world>###pull")).unwrap();
        // One part is open, not the whole level: a press on Pull does it.
        let now = app.modeling.session.mesh(target).unwrap().vert_count();
        assert!(now > original, "{original} points, then {now}: {:?}", app.unseen_error());
    }

    /// An open level's World is the game's picture from the first frame
    /// (docs/apps/studio/frame.md, "One World").
    #[test]
    fn the_viewport_switches_to_game_when_the_own_game_starts() {
        let Some((_turn, mut h)) = headless() else { return };
        let source = crate::app::map_cards_tests::Temp::new("game-dock");
        let path = source.0.join("invented.map");
        std::fs::write(&path, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        h.frames(&mut app, 12).unwrap();
        assert_eq!(app.frame.world.asked, crate::app::world::Source::Game, "the World asks for the game");
        assert!(h.studio.level_shows_game());
    }

    /// Every character a string literal or const of `src` draws is in Inter
    /// or the icon font: a missing one shows as "?" (U+2025 did). Test code
    /// is skipped, and so are the console's terminal (its own symbols
    /// font), the AppKit menu and the game-screen arrow rule, whose chars
    /// are not drawn by Inter; `CHEVRON` is drawn as a shape.
    #[cfg(feature = "native")]
    #[test]
    fn ui_text_uses_only_glyphs_the_fonts_have() {
        fn literal_chars(code: &str) -> String {
            let mut out = String::new();
            let mut rest = code;
            while let Some(at) = rest.find("\\u{") {
                out.push_str(&rest[..at]);
                let tail = &rest[at + 3..];
                let end = tail.find('}').unwrap_or(0);
                if let Some(c) = u32::from_str_radix(&tail[..end], 16).ok().and_then(char::from_u32) {
                    out.push(c);
                }
                rest = &tail[end..];
            }
            out.push_str(rest);
            out
        }
        fn check(file: &Path, found: &mut Vec<String>) {
            let name = file.to_string_lossy().replace('\\', "/");
            if file.is_dir() {
                for entry in file.read_dir().unwrap() {
                    check(&entry.unwrap().path(), found);
                }
                return;
            }
            if file.extension().and_then(|e| e.to_str()) != Some("rs")
                // A file of tests draws nothing: one asks how long a face is.
                || name.ends_with("/tests.rs")
                || name.ends_with("_tests.rs")
                || name.contains("/tests/")
                || name.contains("/ui/console/terminal/")
                || name.ends_with("/ui/native_menu.rs")
                || name.ends_with("/api/ui_rules.rs")
                // Escapes line separators in a replay page's JSON; draws none.
                || name.ends_with("/director/replay.rs")
            {
                return;
            }
            let source = std::fs::read_to_string(file).unwrap();
            let source = source.split("#[cfg(test)]").next().unwrap();
            for (n, line) in source.lines().enumerate() {
                if name.ends_with("/ui/kit/audit.rs") && line.trim_start().starts_with("pub(crate) const CHEVRON: &str") {
                    continue;
                }
                // Cut a `//` comment that is not inside a string.
                let (mut quoted, mut end, mut prev) = (false, line.len(), ' ');
                for (i, c) in line.char_indices() {
                    if c == '"' && prev != '\\' {
                        quoted = !quoted;
                    }
                    if c == '/' && prev == '/' && !quoted {
                        end = i - 1;
                        break;
                    }
                    prev = c;
                }
                let missing = crate::theme::missing_glyphs(&literal_chars(&line[..end]));
                if !missing.is_empty() {
                    found.push(format!("{}:{}: {missing:?}", name, n + 1));
                }
            }
        }

        let mut found = Vec::new();
        check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "characters missing from the UI fonts:\n{}", found.join("\n"));
    }

    /// No file under `src/` but `theme.rs` and the kit's `tokens.rs` writes
    /// a colour literal (four float numbers in brackets, or an
    /// `rgb(`/`rgba(` call) for UI chrome, so a second theme stays possible:
    /// every colour is a token. Tests are left out, and the listed files, which
    /// hold the viewport overlay's colours or four floats that are not a
    /// colour.
    #[test]
    fn ui_colours_come_from_the_theme() {
        const EXCEPTIONS: &[(&str, &str)] = &[
            ("theme.rs", "the tokens"),
            ("theme/", "the tokens"),
            ("ui/kit/tokens.rs", "the kit's tokens"),
            ("app/rig.rs", "a quaternion"),
            ("app/training/watch.rs", "how fast a round is watched"),
            ("ui/screens/rig/bench.rs", "a quaternion"),
            ("viewport.rs", "the viewport overlay"),
            ("app/pose.rs", "a quaternion"),
            ("api/pose/mod.rs", "a quaternion"),
            ("app/extract/model.rs", "a matrix's rows"),
            ("app/pose_backdrop_gpu.rs", "a contact shadow's middle and radii"),
            ("ui/pose/stage.rs", "the alpha mask's clear value"),
            ("director/live/place/kit/human/yard.rs", "positions"),
            ("headless/", "the shots' widths and speeds"),
            ("viewport/", "the viewport overlay"),
            ("api/blockout.rs", "block-out material colours, content"),
            ("app/in_hands/fp_pose.rs", "a quaternion"),
            ("play/vr.rs", "a quaternion"),
            ("play/stage_act.rs", "time scales"),
            ("play/pane_size.rs", "texture coordinates"),
            ("play/apart.rs", "a sample frame's spheres"),
        ];
        fn check(src: &Path, file: &Path, found: &mut Vec<String>) {
            if file.is_dir() {
                for entry in file.read_dir().unwrap() {
                    check(src, &entry.unwrap().path(), found);
                }
                return;
            }
            let rel = file.strip_prefix(src).unwrap().to_string_lossy().replace('\\', "/");
            if file.extension().and_then(|e| e.to_str()) != Some("rs")
                || rel.ends_with("tests.rs")
                || rel.contains("tests/")
                || EXCEPTIONS.iter().any(|(path, _)| {
                    if path.ends_with('/') { rel.starts_with(path) } else { rel == *path }
                })
            {
                return;
            }
            let code = crate::source_scan::without_test_items(crate::source_scan::code(&std::fs::read_to_string(file).unwrap()));
            for value in code.split('[').filter_map(|s| s.split_once(']').map(|(v, _)| v)) {
                let numbers: Vec<_> = value.split(',').map(str::trim).filter(|v| !v.is_empty()).collect();
                let float = |n: &&str| n.contains('.') && n.trim_end_matches("_f32").parse::<f32>()
                    .is_ok_and(|value| (0.0..=1.0).contains(&value));
                if numbers.len() == 4 && numbers.iter().all(float) {
                    found.push(format!("{rel} has a colour literal [{value}]"));
                }
            }
            // A constructor called by name: `to_rgba(`, `.rgba(` and
            // `Canvas::from_rgba(` are pixel copies, not one.
            for constructor in ["rgb(", "rgba(", "from_rgb(", "from_rgba("] {
                let called = code.match_indices(constructor).any(|(at, _)| {
                    !code[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':'))
                });
                if called {
                    found.push(format!("{rel} calls {constructor}"));
                }
            }
        }

        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        check(&src, &src, &mut found);
        assert!(found.is_empty(), "colours outside theme.rs and kit/tokens.rs:\n{}", found.join("\n"));
    }

    /// `kit::disclosure::fold` owns the native header.
    #[test]
    fn folds_come_from_the_kit() {
        fn check(file: &Path) {
            if file.is_dir() {
                for entry in file.read_dir().unwrap() {
                    check(&entry.unwrap().path());
                }
                return;
            }
            if file.extension().and_then(|e| e.to_str()) != Some("rs")
                || file.ends_with("src/ui/kit/disclosure.rs")
            {
                return;
            }
            let code = crate::source_scan::code(&std::fs::read_to_string(file).unwrap());
            assert!(
                !code.contains("collapsing_header"),
                "{} calls collapsing_header; use ui::kit::disclosure::fold",
                file.display()
            );
        }

        check(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    }

    /// No `child_window` in `ui.rs`, `ui/`, `fields.rs` and `fields/`: a child
    /// window is the kit's (`kit::touch::scroll`, or `still` for a sheet that
    /// moves in its own way), or a child pane from `kit::pane::window`.
    #[test]
    fn child_windows_come_from_the_panel_helpers() {
        fn check(file: &Path, found: &mut Vec<String>) {
            if file.is_dir() {
                for entry in file.read_dir().unwrap() {
                    check(&entry.unwrap().path(), found);
                }
                return;
            }
            if file.extension().and_then(|e| e.to_str()) != Some("rs") {
                return;
            }
            // The helper itself.
            if file.ends_with("ui/kit/touch.rs") || file.ends_with("ui/kit/pane/window.rs") {
                return;
            }
            for (n, line) in crate::source_scan::code(&std::fs::read_to_string(file).unwrap()).lines().enumerate() {
                if line.contains("child_window(") {
                    found.push(format!("{}:{}", file.display(), n + 1));
                }
            }
        }

        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for part in ["ui.rs", "ui", "fields.rs", "fields"] {
            check(&src.join(part), &mut found);
        }
        found.sort();
        assert!(found.is_empty(), "these call child_window; use kit::touch or kit::pane::window:\n{}", found.join("\n"));
    }

    /// At 1000 by 420 every tool, and every document tab in front, draws
    /// no child window but a panel body or a bounded list, and the scene
    /// outliner's filter is above its body. Skipped without a wgpu adapter.
    #[test]
    fn every_panel_scrolls_as_a_whole_on_a_short_window() {
        use crate::ToolKind;
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = match Headless::new([1000.0, 420.0], 1.0) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let dir = std::env::temp_dir().join(format!("h2studio-short-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("example.map");
        std::fs::write(&map, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.dispatch(Action::OpenSource(map));
        // The ids of `crate::ui::kit::pane::window::body` and `crate::ui::kit::pane::window::bounded` callers
        // (and the empty card).
        const ALLOWED: &[&str] = &[
            "viewport-placement-picker",
            "##outliner-body",
            "##placement-hierarchy",
            // The scenario sidebar and the independently scrolling tag panes.
            "##tag-found",
            "##pane-library",
            "##pane-package",
            "##package-beside-rows",
            "##pane-level",
            "##pane-properties",
            "##pane-blockout",
            "##pane-firefight",
            "##pane-siege",
            "##pane-playtest",
            "##pane-sky",
            "##pane-light",
            "##level-rows",
            "##world-properties-level",
            "##world-properties-piece",
            "##world-properties-placed",
            "##world-properties-seen",
            "##world-properties-structure",
            "##world-properties-volume",
            "##water-pane",
            "##sky-pane",
            "##light-pane",
            "##path-pane",
            "##old-playtest",
            "##blockout-pane",
            "##mode-pane",
            "##pane-globals",
            // The Globals page: its tree of areas, and the page of one.
            "##globals-tree",
            "##globals-page",
            "##globals-lists",
            "##globals-four",
            "##globals-damages",
            "##globals-armour",
            "##globals-comes-to",
            "##pane-comes-to",
            "##pane-preview",
            "##pane-curve",
            "##pane-changes",
            "##pane-used-by",
            "##pane-uses",
            "##pane-history",
            "##tag-preview-materials",
            "##tag-preview-effect",
            "##tag-side-curve",
            "##tag-changes-rows",
            "##tag-used-by-rows",
            "##tag-uses-rows",
            "##tag-history-rows",
            "##tag-path-picker",
            // The Library's lists.
            "##library-tree-here",
            "##library-results-here",
            "##tag-form",
            "##tag-kind",
            "##tag-vr",
            "##tag-bytes-tree",
            "##tag-bytes-rows",
            "##tag-bytes-side",
            "##tag-live",
            "##instances",
            // The script editor's text scrolls on its own, as an editor does.
            "##rules-body",
            "##h1-outliner-body",
            "##log-lines",
            "##map-grid",
            "##variant-list",
            // The Playlists screen's list, its document and its two panes.
            "##playlist-list",
            "##playlist-entries",
            "##playlist-about",
            "##playlist-live",
            // The command pane's list and the argument form.
            "##command-pane-list",
            "##command-pane-fields",
            "##empty-card",
            "##browser-rows",
            // What starts a trial, over the picture of the Try tab: it never scrolls.
            "##tag-trial-foot",
            // The World's Playtest pane.
            "##world-playtest",
            // The foot panes' lists, each its own scroll, and the panes
            // themselves.
            "##pane-problems",
            "##pane-jobs",
            "##pane-patches",
            "##pane-changes",
            "##pane-review",
            "##review-drawer-queue",
            "##pane-assistant",
            "##pane-chat",
            "##assistant-list",
            "##assistant-said",
            "##assistant-first",
            "##assistant-composer",
            "##assistant-connect",
            "##pane-console",
            "##problems",
            "##problem-rows",
            "##output-list",
            "##output-steps",
            "##output-task",
            "##job-lines",
            "##waiting",
            "##director",
            "##waiting-game",
            "##review-rows",
            "##review-item",
            "##review-comment",
            "##review-prompt",
        ];
        let check = |h: &Headless, what: &str| {
            for window in &h.scene.windows {
                let Some((_, child)) = window.name.rsplit_once('/') else {
                    continue;
                };
                let id = child.rsplit_once('_').map_or(child, |(id, _)| id);
                assert!(
                    !id.starts_with("##") || ALLOWED.contains(&id) || id.starts_with("##Table"),
                    "{what} draws child window {:?}",
                    window.name
                );
            }
        };
        for tool in [
            ToolKind::Scenario,
            ToolKind::Tags,
            ToolKind::Playlists,
            ToolKind::UiScreens,
            ToolKind::Hud,
        ] {
            app.dispatch(Action::SetTool(tool));
            h.frames(&mut app, 4).unwrap();
            check(&h, &format!("{tool:?}"));
        }
        // Each document tab in front: the map, and a tag of each group.
        for slot in [0, 2, 3] {
            app.dispatch(Action::OpenDoc(crate::app::Doc::Tag(fixture::id(slot))));
        }
        let docs: Vec<_> = app.tabs().iter().map(|t| t.doc).collect();
        assert!(docs.len() >= 4, "{docs:?}");
        // The header has one structure: no item is listed twice, and no
        // opened document puts a tab outside the document row.
        h.frames(&mut app, 4).unwrap();
        let (strip, _) = h.scene.find("win:##document-tabs").expect("the document row");
        let row: Vec<_> = h.scene.items.iter().filter(|i| i.window == "##document-tabs").collect();
        for item in &row {
            assert!(
                item.rect[0] >= strip[0] - 0.5 && item.rect[2] <= strip[2] + 0.5,
                "{} is outside the document row {strip:?}: {:?}",
                item.label,
                item.rect
            );
        }
        let mut names: Vec<&str> = row.iter().map(|i| i.label.as_str()).collect();
        names.sort_unstable();
        assert!(names.windows(2).all(|w| w[0] != w[1]), "an item is listed twice: {names:?}");
        for doc in docs.iter().copied() {
            app.dispatch(Action::FocusDoc(doc));
            h.frames(&mut app, 4).unwrap();
            assert_eq!(app.front_doc(), Some(doc));
            assert!(h.scene.find(&format!("##document-tabs>###document-{doc:?}")).is_ok());
            check(&h, &app.doc_id(doc));
        }
        drop(turn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn following_a_link_and_back_restores_the_document_and_selection() {
        use crate::app::{Doc, NavAction, shell_tests, tag_tests};
        let dir = shell_tests::Temp::new("header-back");
        let mut app = shell_tests::app(&dir.0);
        let weapon = tag_tests::weap_id();
        let target = shell_tests::kit_id();
        app.dispatch(Action::OpenDoc(Doc::Tag(weapon)));
        app.dispatch(Action::Navigate(NavAction::Go {
            tag: weapon, path: Some("parts[0].item".into()), element: None,
        }));
        let selection = app.nav_location();
        let tag = app.tags.tag(target).unwrap();
        let id = format!("tag:{}:{}", tags::defs::fourcc_text(tag.group), tag.name);
        app.dispatch(Action::OpenAsset { asset: id, map: None });
        assert_eq!(app.front_doc(), Some(Doc::Tag(target)));
        app.dispatch(Action::Navigate(NavAction::Back));
        assert_eq!(app.front_doc(), Some(Doc::Tag(weapon)));
        assert_eq!(app.nav_location(), selection);
    }

    /// Opening a tag in the tree and switching to it in the document strip
    /// leaves the same open documents and editor as shell.open and shell.focus.
    /// Skipped without a wgpu adapter.
    #[test]
    fn the_tree_click_and_shell_calls_leave_the_same_state() {
        use crate::api::Api;
        use crate::app::{Doc, shell_tests, tag_tests};
        use studio_proto::method as m;

        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let (ta, tb) = (shell_tests::Temp::new("strip"), shell_tests::Temp::new("strip-api"));
        let mut window = shell_tests::app(&ta.0);
        let mut agent = shell_tests::app(&tb.0);
        let weap = Doc::Tag(tag_tests::weap_id());
        let kit = Doc::Tag(shell_tests::kit_id());
        h.frames(&mut window, 4).unwrap();
        pick_disc_blaster(&mut h, &mut window, Button::Double);
        assert_eq!(window.front_doc(), Some(weap), "a double-click opens the tag");
        window.dispatch(Action::OpenDoc(kit));
        h.frames(&mut window, 3).unwrap();
        assert!(h.scene.find("##document-tabs>###document-Map").is_ok());
        let weap_id = window.doc_id(weap);
        h.step(&mut window, &Step::Click(format!("##document-tabs>###document-{weap:?}"), Button::Left)).unwrap();
        assert_eq!(window.front_doc(), Some(weap));
        // Closing the front document shows the most recently used tab left
        // open, the kit (docs/apps/studio/frame.md, "Pages and focus").
        window.dispatch(Action::CloseDoc(weap));
        assert!(!window.tabs().iter().any(|t| t.doc == weap));
        assert_eq!(window.front_doc(), Some(kit));

        let mut api = Api::new();
        let mut call = |app: &mut App, method: &str, p: serde_json::Value| {
            api.call(app, method, p.clone())
                .unwrap_or_else(|e| panic!("{method} {p}: {e}"))
        };
        call(&mut agent, m::SHELL_OPEN, serde_json::json!({ "tag": weap_id }));
        call(&mut agent, m::SHELL_OPEN, serde_json::json!({ "tag": "itmc" }));
        call(&mut agent, m::SHELL_FOCUS, serde_json::json!({ "doc": weap_id }));
        call(&mut agent, m::SHELL_CLOSE, serde_json::json!({ "doc": weap_id }));
        let mut a = call(&mut window, m::SHELL_TABS, serde_json::Value::Null);
        let mut b = call(&mut agent, m::SHELL_TABS, serde_json::Value::Null);
        // `body` is what the last frame drew: only the window draws one.
        assert_eq!(a["body"], "dock");
        // So are the frame's `drawn` and whether it `agrees` with it.
        for v in [&mut a, &mut b] {
            v.as_object_mut().unwrap().remove("body");
            let frame = v["frame"].as_object_mut().unwrap();
            frame.remove("drawn");
            frame.remove("agrees");
        }
        assert_eq!(a, b);
        assert_eq!(window.tool, agent.tool);
    }

    /// One real frame of the shell over the invented test map, read back:
    /// the UI drew something other than the clear colour, and the PNG
    /// writes. Skipped when the machine has no wgpu adapter.
    #[test]
    fn renders_the_studio_offscreen() {
        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("example.map");
        std::fs::write(&map, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 1))));
        let (rgba, [w, hgt]) = h.capture(&mut app, 4).unwrap();
        assert_eq!(rgba.len(), (w * hgt * 4) as usize);
        let distinct: std::collections::HashSet<[u8; 4]> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(97)
            .copied()
            .collect();
        assert!(distinct.len() > 8, "the frame is nearly uniform");
        let out = dir.join("studio.png");
        write_png(&out, &rgba, w, hgt).unwrap();
        assert!(std::fs::metadata(&out).unwrap().len() > 1000);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The game type script editor shows its text: opening a script picks
    /// the window's tab and fills the widget's buffer, the text area has a
    /// size, and its first lines hold glyph pixels, not only the frame's
    /// colour. The text widget is a child window whose background is
    /// `FrameBg`, rendered after the panel's draw list: with an opaque
    /// `FrameBg` it covered the coloured text drawn under it, and the
    /// editor showed an empty box. Skipped without a wgpu adapter.
    #[test]
    fn the_script_editor_shows_its_text() {
        let Some((_turn, mut h)) = headless() else { return };
        let source = crate::app::map_cards_tests::Temp::new("script-editor");
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        // The script is a Bench document; at the default 75 % Here the
        // Bench is too narrow for its three columns, so the centre (the
        // text) has no width. Here at 20 % gives the Bench the window.
        app.rules.open_starter("slayer").unwrap();
        app.dispatch(Action::OpenDoc(crate::app::Doc::Rules));
        crate::app::bench_share::set_user(&mut app, crate::app::frame::Split::Narrow);
        let (rgba, [w, hgt]) = h.capture(&mut app, 6).unwrap();
        assert_eq!(app.rules.text, ::rules::builtin::SLAYER, "the buffer holds the script");
        let [x, y, rw, rh] = app.rules.drawn.expect("the text area was drawn");
        assert!(rw > 100.0 && rh > 100.0, "the text area is {rw} by {rh}");
        // The first lines, inside the frame: light glyph pixels (plain
        // text, keywords, strings), far more than a caret's.
        let (x0, y0) = ((x + 4.0).max(0.0) as u32, (y + 2.0).max(0.0) as u32);
        let (x1, y1) = (((x + rw.min(420.0)) as u32).min(w), ((y + rh.min(90.0)) as u32).min(hgt));
        let mut lit = 0;
        for py in y0..y1 {
            for px in x0..x1 {
                let i = ((py * w + px) * 4) as usize;
                let sum = rgba[i] as u32 + rgba[i + 1] as u32 + rgba[i + 2] as u32;
                if sum > 400 {
                    lit += 1;
                }
            }
        }
        assert!(lit > 200, "only {lit} light pixels where the script's first lines are");
    }

    /// A screen of ours as a person goes to it and through it: find the
    /// sign-in prompt among them all, pick its code page, open it, press Up
    /// and A on the pad. The page steps and its picture is on screen.
    /// Skipped without a wgpu adapter.
    #[test]
    fn a_screen_of_ours_is_found_opened_and_stepped_through() {
        use crate::app::{Doc, Pick};
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = headless_sized([1600.0, 1200.0]) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ui-screens-tool");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenPage("ui".into()));
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.visible_doc(), Some(Doc::Ui));
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        let code = crate::app::UiScreens::tree().into_iter().find(|(n, _)| *n == "signin-code").unwrap().1.iter().position(|s| s == "code").unwrap();
        let state = format!("pane-menus-properties>###ui-state-{code}");
        for step in [
            click("##menus-find"),
            Step::Type("signin-code".into()),
            click("pane-menus-screens>###menus-pick-signin-code"),
            click(&state),
            click("pane-menus-properties>###ui-about-open"),
        ] {
            h.step(&mut app, &step).unwrap_or_else(|e| panic!("{step:?}: {e}"));
            h.frames(&mut app, 3).unwrap();
        }
        assert_eq!(app.menus_view(), crate::app::menus::View::Design, "it opens in Design");
        for pad in ["###pad-Up", "###pad-Right", "###pad-Up"] {
            h.step(&mut app, &click(pad)).unwrap();
        }
        assert_eq!(
            app.ui_screens.pick,
            Some(Pick::Native {
                screen: "signin-code".into(),
                state: "code".into()
            })
        );
        assert_eq!(
            app.ui_screens.summary().as_deref(),
            Some("Sign in as Chief | 1 [1] 0 - 0 0 0 | -")
        );
        h.step(&mut app, &click("###pad-A")).unwrap();
        assert_eq!(
            app.ui_screens.last.as_deref(),
            Some("A: Submit(\"110000\")")
        );
        assert!(app.ui_screens.widget_json("title").is_some());
        let (rgba, _) = h.capture(&mut app, 2).unwrap();
        let distinct: std::collections::HashSet<[u8; 4]> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(97)
            .copied()
            .collect();
        assert!(distinct.len() > 8);
    }

    #[test]
    fn run_job_docks_the_output_pane_even_with_no_previous_jobs() {
        use crate::app::frame::Drawer;
        use dear_imgui_rs::Key;

        let Some((_turn, mut h)) = headless() else { return };
        let mut app = App::new();
        app.frame.drawer = None;
        h.frames(&mut app, 3).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::R, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.frame.drawer, Some(Drawer::Jobs));
        h.scene.find("win:###console-run-job").unwrap();
        h.step(&mut app, &Step::Click("###job-cancel".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("###console-view-0").is_err(), "the Console's views are not the Output pane's");
        h.scene.find("###console-run-job").unwrap();
        assert!(h.scene.find("win:##studio-pty").is_err());
        assert!(h.scene.find("win:###console-run-job").is_err());
    }

    #[test]
    fn command_bar_runs_the_selected_menu_command() {
        use dear_imgui_rs::Key;

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("palette-ui");
        let map = t.0.join("example.map");
        std::fs::write(&map, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        for x in [7.0, 9.0] {
            app.dispatch(Action::MovePlacement {
                block: BlockKind::NetgameFlags,
                index: 0,
                position: [x, 3.0, 3.0],
                ypr: None,
            });
        }
        app.dispatch(Action::Undo);
        assert!(app.can_undo() && app.can_redo());
        h.frames(&mut app, 3).unwrap();

        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::K, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        let (panel, _) = h.scene.find("win:###palette").unwrap();
        let (field, _) = h.scene.find("##command-pane-search").unwrap();
        assert!(field[0] > panel[0] && field[1] >= panel[1] && field[2] < panel[2]);
        h.step(&mut app, &Step::Type(">Redo".into())).unwrap();
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.command_frame(&mut app, "win:###palette", false).unwrap();
        assert!(!app.can_redo());
        assert!(h.scene.find("win:###palette").is_err());
    }

    #[test]
    fn command_pane_pages_and_reaches_the_last_row_without_laying_out_the_middle() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let t = crate::app::map_cards_tests::Temp::new("command-paging");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        h.frames(&mut app, 3).unwrap();
        app.dialog_set("command-bar", true, &serde_json::json!({"query":"?"}), true).ok().unwrap();
        let first = "###command-pane-0";
        let last = "Ask the assistant###command-pane-";
        h.command_frame(&mut app, first, true).unwrap();
        assert!(h.scene.find("###command-pane-30").is_err());
        assert!(h.scene.find(last).is_err());
        for (key, target, visible) in [
            (Key::End, last, true),
            (Key::PageUp, last, false),
            (Key::Home, first, true),
            (Key::PageDown, "###command-pane-20", true),
            (Key::Escape, "win:###palette", false),
        ] {
            h.step(&mut app, &Step::Key(key, 1)).unwrap();
            h.command_frame(&mut app, target, visible).unwrap();
        }
    }

    #[test]
    fn cmd_p_opens_the_same_pane_and_a_method_asks_for_its_arguments() {
        use dear_imgui_rs::Key;

        let Some((_turn, mut h)) = headless() else { return };
        let t = crate::app::map_cards_tests::Temp::new("command-arguments");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        h.frames(&mut app, 3).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::P, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Type(">shell.front".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        // Return on a method with arguments opens their form.
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.command_frame(&mut app, "###command-pane-run", true).unwrap();
        let (form, _) = h.scene.find("win:###palette").unwrap();
        let (run, _) = h.scene.find("###command-pane-run").unwrap();
        let (back, _) = h.scene.find("###command-pane-back").unwrap();
        assert!(back[2] < run[0] && back[3].max(run[3]) <= form[3]);
        h.scene.find("arg-tab").expect("the form is the typed method's");
        h.step(&mut app, &Step::Click("###command-pane-back".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("##command-pane-search").is_ok());
        assert!(h.scene.find("###command-pane-run").is_err());
        // Escape steps back too, with the words and the pick kept: Return
        // opens the same form again.
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        h.scene.find("###command-pane-run").unwrap();
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("##command-pane-search").is_ok());
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        h.scene.find("###command-pane-run").unwrap();
        h.step(&mut app, &Step::Type("home".into())).unwrap();
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(app.home_front());
        assert!(h.scene.find("win:###palette").is_err());
    }

    /// What was copied is searched for from the find box's menu: the first
    /// line of it.
    #[test]
    fn the_find_box_pastes_and_searches() {
        let Some((_turn, mut h)) = headless() else { return };
        let mut app = App::new();
        h.frames(&mut app, 3).unwrap();
        struct Copied;
        impl dear_imgui_rs::ClipboardBackend for Copied {
            fn get(&mut self) -> Option<String> {
                Some(">shell.front\nand more".to_owned())
            }
            fn set(&mut self, _: &str) {}
        }
        h.ctx.set_clipboard_backend(Copied);
        h.step(&mut app, &Step::Click("##title-row>###bar-studio".into(), Button::Right)).unwrap();
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Click("###menu-paste-search".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        // Return runs the first row of that search: the method's form.
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Enter, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        h.scene.find("arg-tab").expect("it searched for the first line");
    }

    #[test]
    fn cmd_s_rewrites_an_open_package_without_a_dialog() {
        use dear_imgui_rs::Key;

        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("save-package-ui");
        let map = t.0.join("example.map");
        std::fs::write(&map, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        let form = app.session.form_defaults();
        app.save_map_package(&form);
        app.dispatch(Action::SelectMap("example".into()));
        app.dispatch(Action::OpenPackageEntry("example-edit".into()));
        let manifest = app.session.maps_dir().join("example-edit/manifest.toml");
        let first = std::fs::read(&manifest).unwrap();
        app.dispatch(Action::MovePlacement {
            block: BlockKind::NetgameFlags,
            index: 0,
            position: [7.0, 3.0, 3.0],
            ypr: None,
        });
        assert!(app.is_dirty());
        h.frames(&mut app, 3).unwrap();

        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::S, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        assert!(!app.is_dirty());
        assert_ne!(std::fs::read(manifest).unwrap(), first);
    }

    fn pick_disc_blaster(h: &mut Headless, app: &mut App, button: Button) {
        // A hop to the weapon from Here: the Bench shows its fields.
        let _ = button;
        let key = ::tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
        app.frame.chain.restore(None);
        app.frame.chain.hop(crate::app::frame::Link {
            address: crate::app::graph::Address::tag(&key),
            lens: "data".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
        h.frames(app, 2).unwrap();
        let weapon = crate::app::Doc::Tag(crate::app::tag_tests::weap_id());
        if app.front_doc() != Some(weapon) {
            app.dispatch(Action::OpenDoc(weapon));
        }
        h.frames(app, 3).unwrap();
    }

    /// The Tags tool through its widgets: open the weapon folder in the
    /// tree, pick the weapon, tick a flag and pick an enum value in the
    /// field panel. The edits land in the document, as undo steps, and
    /// a click on a row selects it for the Bytes lens, which keeps it while
    /// the mouse moves. Skipped without a wgpu adapter.
    #[test]
    fn the_tags_tool_edits_a_field_through_its_widgets() {
        use crate::app::tag_tests;
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-tags-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.tags.selected, Some(tag_tests::weap_id()));
        // The bar says which levels an edit reaches and has the whole
        // tag's menu.
        // Its views are a choice where the bar has no room for their tabs.
        for part in ["tools-tag>###tag-reach", "tools-tag>###tag-lens", "tools-tag>##tag-head-more"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        // The named flags show at once.
        h.step(&mut app, &click("Quiet###flags-")).unwrap();
        h.frames(&mut app, 2).unwrap();
        let flags = app
            .tags
            .read(tag_tests::weap_id(), tag_tests::WEAP + 4, 2)
            .unwrap();
        assert_eq!(flags, [3, 0], "both flags set");
        assert!(app.tags.is_changed(tag_tests::weap_id()));
        // One line per row: labels in words, the changed row dotted, the
        // list's size beside its name.
        assert!(h.scene.items.iter().any(|i| i.label.starts_with("Parts###list-")));
        let drawn = &h.studio.tags.panel.drawn;
        let flags = drawn.iter().find(|d| d.path == "flags").unwrap();
        assert_eq!((flags.label.as_str(), flags.edited), ("Flags", true));
        let parts = drawn.iter().find(|d| d.path == "parts").unwrap();
        assert_eq!(parts.summary.as_deref(), Some("2 items"));
        // A click on a label selects the row; the Bytes lens follows the
        // selection, not the mouse.
        h.step(&mut app, &click("###speed-name")).unwrap();
        let selected = |h: &Headless, app: &App| {
            h.studio
                .tags
                .panel
                .selected_row(&app.tags, tag_tests::weap_id())
                .map(|r| r.path)
        };
        assert_eq!(selected(&h, &app).as_deref(), Some("speed"));
        h.step(&mut app, &Step::Hover("Loud###flags-".into())).unwrap();
        h.step(&mut app, &Step::Move("Parts###list-".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(selected(&h, &app).as_deref(), Some("speed"), "the mouse moving keeps it");
        h.step(&mut app, &click("Loud###flags-")).unwrap();
        assert_eq!(selected(&h, &app).as_deref(), Some("flags"));
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert_eq!(
            app.tags
                .read(tag_tests::weap_id(), tag_tests::WEAP + 4, 2)
                .unwrap(),
            [1, 0]
        );
        let (rgba, _) = h.capture(&mut app, 2).unwrap();
        let distinct: std::collections::HashSet<[u8; 4]> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(97)
            .copied()
            .collect();
        assert!(distinct.len() > 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The field controls through their widgets: a choice, a number
    /// outside the names, a reference's No tag and then a tag, and an
    /// unnamed bit. Each pick is one undo step, and the dialog lists what
    /// `tag.choices` returns. Skipped without a wgpu adapter.
    #[test]
    fn the_pick_dialog_sets_choices_references_and_unnamed_bits() {
        use crate::app::tag_tests;
        use crate::script::{Button, Step};
        use studio_proto::method as m;
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-pick-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let weap = tag_tests::weap_id();
        let id = format!("{:#010x}", weap.0);
        let mut api = crate::api::Api::new();
        let names = |v: &serde_json::Value, list: &str| -> Vec<String> {
            v[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let bytes_at = |app: &App, at: u32, n: u32| app.tags.read(weap, at, n).unwrap();

        // A choice lists the same names as the API.
        let mode = api
            .call(&mut app, m::TAG_CHOICES, serde_json::json!({"tag": id, "path": "mode"}))
            .unwrap();
        h.step(&mut app, &click("###choice")).unwrap();
        h.frames(&mut app, 2).unwrap();
        let listed: Vec<_> = h.scene.items.iter().filter_map(|i| i.label.split_once("###menu-choice-").map(|(name, _)| name)).collect();
        assert_eq!(listed, names(&mode, "values"));
        assert_eq!(listed, ["Off", "On", "Auto"]);
        h.step(&mut app, &click("On###menu-choice-1")).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::WEAP + 6, 2), [1, 0]);
        assert!(h.studio.tags.panel.listed.is_empty(), "a choice needs no dialog");

        // A right-click on the name opens the field's menu.
        h.step(&mut app, &Step::Click("###mode-name".into(), Button::Right)).unwrap();
        h.scene.find("###menu-revert").unwrap();
        h.scene.find("###menu-copy-value").unwrap();
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        // An unnamed number from a tag edit survives the choice.
        let edit = crate::app::tag_api::set_field(&app.tags, weap, "mode", &serde_json::json!(9)).unwrap();
        app.dispatch(Action::Tag(edit));
        app.dispatch(Action::Tag(crate::app::TagAction::Seal));
        h.frames(&mut app, 2).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::WEAP + 6, 2), [9, 0]);
        let drawn = &h.studio.tags.panel.drawn;
        let mode_row = drawn.iter().find(|d| d.path == "mode").unwrap();
        assert_eq!(mode_row.summary.as_deref(), Some("Value 9 (not named)"));

        // A reference in the list's first element: No tag, then the kit
        // again.
        h.step(&mut app, &click("Parts###list-")).unwrap();
        h.step(&mut app, &click("##ref-pick")).unwrap();
        let item = api
            .call(&mut app, m::TAG_CHOICES, serde_json::json!({"tag": id, "path": "parts[0].item"}))
            .unwrap();
        assert_eq!(h.studio.tags.panel.listed, names(&item, "tags"));
        assert_eq!(h.studio.tags.panel.listed, ["objects\\test\\kit"]);
        h.step(&mut app, &click("No tag##pick-none")).unwrap();
        h.step(&mut app, &click("###pick-use")).unwrap();
        let none = bytes_at(&app, tag_tests::PARTS, 8);
        assert_eq!(none[..4], map::FourCC(*b"itmc").as_u32().to_le_bytes(), "No tag keeps the kind");
        assert_eq!(none[4..], u32::MAX.to_le_bytes());
        // An empty one offers its likely tags under it, with no dialog.
        h.step(&mut app, &click("##ref-pick")).unwrap();
        h.step(&mut app, &click(&format!("###link-choice-{}", fixture::id(3).0))).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::PARTS + 4, 4), fixture::id(3).0.to_le_bytes());

        // Clear in the row menu preserves the tag kind and is one undo step.
        h.step(&mut app, &Step::Click("Item###parts[0].item-name".into(), Button::Right)).unwrap();
        h.step(&mut app, &click("###menu-ref-clear")).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::PARTS, 8), none);
        app.dispatch(Action::Undo);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::PARTS + 4, 4), fixture::id(3).0.to_le_bytes());

        // An unnamed bit, in the folded group.
        h.step(&mut app, &click("Show unnamed (14)###flags-")).unwrap();
        h.step(&mut app, &click("Bit 5###flags-")).unwrap();
        assert_eq!(bytes_at(&app, tag_tests::WEAP + 4, 2), [0x21, 0]);
        let drawn = &h.studio.tags.panel.drawn;
        let flags = drawn.iter().find(|d| d.path == "flags").unwrap();
        assert_eq!(flags.summary.as_deref(), Some("1 of 2 on: Loud, Bit 5"));

        // One undo step each.
        app.dispatch(Action::Undo);
        assert_eq!(bytes_at(&app, tag_tests::WEAP + 4, 2), [1, 0]);
        app.dispatch(Action::Undo);
        assert_eq!(bytes_at(&app, tag_tests::PARTS + 4, 4), u32::MAX.to_le_bytes());
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert_eq!(bytes_at(&app, tag_tests::WEAP + 6, 2), [1, 0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Tags tool draws exactly the rows `tag.data` returns, and a row
    /// shows when a change takes effect only with a game connected: none
    /// unpaired; with the fake game viewing, the list's `After reload`.
    #[cfg(unix)]
    #[test]
    fn tag_rows_match_tag_fields_and_chips_need_a_game() {
        use crate::app::tag_tests;
        use crate::play::Play;
        use crate::play::testing::{Temp, fake};
        use agent_proto::sim::SessionKind;
        use studio_proto::method as m;
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let t = Temp::new("tag-rows-chips");
        let (mut app, ..) = tag_tests::app(&t.0);
        h.studio.play.play = Play::new();
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let mut api = crate::api::Api::new();
        let weap = format!("{:#010x}", tag_tests::weap_id().0);
        let mut same_rows = |h: &Headless, app: &mut App| {
            let fields = api
                .call(app, m::TAG_DATA, serde_json::json!({ "tag": weap }))
                .unwrap();
            let rows = fields["fields"].as_array().unwrap().clone();
            let drawn = &h.studio.tags.panel.drawn;
            assert_eq!(drawn.len(), rows.len(), "one drawn row per tag.data row");
            for (d, r) in drawn.iter().zip(&rows) {
                assert_eq!(r["path"], d.path.as_str());
                assert_eq!(r["label"], d.label.as_str());
                assert_eq!(r["edited"], d.edited);
                assert_eq!(r["chip"], serde_json::json!(d.chip));
                assert_eq!(r["summary"], serde_json::json!(d.summary));
            }
            rows
        };
        let unpaired = same_rows(&h, &mut app);
        assert!(unpaired.iter().all(|r| r["chip"].is_null()), "no chip unpaired");
        assert!(h.studio.tags.panel.drawn.iter().all(|d| d.chip.is_none()));

        let game = fake::Game::start("tag-rows-chips", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(h.studio.tags.panel.link, crate::fields::Link::Viewing);
        let viewing = same_rows(&h, &mut app);
        let parts = viewing.iter().find(|r| r["path"] == "parts").unwrap();
        assert!(parts["chip"].is_null(), "an unchanged list has no chip");
        assert_eq!(parts["effect"]["id"], "reload");
        let speed = viewing.iter().find(|r| r["path"] == "speed").unwrap();
        assert!(speed["chip"].is_null(), "an unchanged not_known field has no chip");
        assert_eq!(speed["effect"]["id"], "not_known");
    }

    /// A list opens on the fields of one entry.
    /// Open alone from its menu shows that entry under
    /// breadcrumbs, a crumb returns to the root, and Back restores the
    /// entry. Skipped without a wgpu adapter.
    #[test]
    fn a_list_opens_one_element_and_shows_it_alone() {
        use crate::app::{NavAction, tag_tests};
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-lists-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let drawn = |h: &Headless| -> Vec<String> {
            h.studio.tags.panel.drawn.iter().map(|d| d.path.clone()).collect()
        };
        let list = format!("list-{:x}-{:x}", tag_tests::weap_id().0, tag_tests::WEAP + 8);
        let part = |id: &str| format!("###{list}{id}");
        let tool = |n: u32| format!("##{list}-tool-{n}");
        assert!(!drawn(&h).iter().any(|p| p.starts_with("parts[")), "folded at first");
        // The full list shows Add while folded. A press on it must leave the
        // count and the fold alone.
        h.step(&mut app, &click(&tool(0))).unwrap();
        assert_eq!(crate::app::tag_structure::list(&app.tags, tag_tests::weap_id(), "parts").unwrap().count, 2);
        assert!(!drawn(&h).iter().any(|p| p.starts_with("parts[")));
        h.step(&mut app, &click(&format!("Parts{}", part("")))).unwrap();
        let find = |id: &str| h.scene.items.iter().find(|i| i.label.ends_with(id)).unwrap_or_else(|| panic!("{id}")).rect;
        let (head, add, more) = (find(&part("")), find(&tool(0)), find(&format!("##{list}-more")));
        assert!(add[0] >= head[2] - 0.5 && add[1] >= head[1] && more[3] <= head[3] + 0.5, "{head:?} {add:?} {more:?}");
        let rows = |h: &mut Headless, app: &mut App| {
            if h.scene.find(&part("-0")).is_err() {
                h.step(app, &click(&part("-pick"))).unwrap();
                h.frames(app, 2).unwrap();
            }
        };
        let open = drawn(&h);
        assert!(open.contains(&"parts[0].item".to_owned()), "{open:?}");

        // A press on a row shows its entry instead.
        rows(&mut h, &mut app);
        h.step(&mut app, &click(&part("-1"))).unwrap();
        h.frames(&mut app, 2).unwrap();
        let open = drawn(&h);
        assert!(open.contains(&"parts[1].item".to_owned()), "{open:?}");
        assert!(!open.iter().any(|p| p.starts_with("parts[0]")), "one entry shown");
        rows(&mut h, &mut app);
        h.step(&mut app, &Step::Click(part("-0"), Button::Right)).unwrap();
        for row in ["###menu-entry-over", "###menu-entry-compare", "###menu-entry-cut", "###menu-Insert above"] {
            assert!(h.scene.items.iter().any(|i| i.label.contains(row)), "{row} in the entry's menu");
        }
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        rows(&mut h, &mut app);
        h.step(&mut app, &click(&part("-1"))).unwrap();
        h.step(&mut app, &Step::Click(format!("Parts{}", part("")), Button::Right)).unwrap();
        for row in ["###menu-list-bytes", "###menu-list-copy", "###menu-list-paste", "###menu-list-table"] {
            assert!(h.scene.items.iter().any(|i| i.label.contains(row)), "{row} in the list's menu");
        }
        h.step(&mut app, &click("###menu-list-alone")).unwrap();
        assert_eq!(app.nav_location().element.as_deref(), Some("parts[1]"));
        assert_eq!(drawn(&h), ["parts[1].item", "parts[1].value"]);
        h.step(&mut app, &click("###tag-element-path-crumb-0")).unwrap();
        assert_eq!(app.nav_location().element, None);
        assert!(drawn(&h).contains(&"parts".to_owned()), "back at the root");

        app.dispatch(Action::Navigate(NavAction::Back));
        h.frames(&mut app, 3).unwrap();
        assert_eq!(drawn(&h), ["parts[1].item", "parts[1].value"], "Back restores the element");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A list shown as a table has a grip and a menu for each entry.
    #[test]
    fn a_table_has_one_menu_a_row() {
        use crate::app::{BlockOp, tag_structure, tag_tests};
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = tags_headless() else { return };
        let dir = crate::app::shell_tests::Temp::new("table-menus");
        let (mut app, ..) = tag_tests::app_with_registry(&dir.0, tag_tests::map_at_end(), tag_tests::registry());
        let tag = tag_tests::weap_id();
        app.dispatch(Action::SetAllowGrowth(true));
        let list = tag_structure::list(&app.tags, tag, "parts").unwrap();
        for _ in list.count..9 {
            app.tags.block_op(tag, list.pair, &list.child, &BlockOp::Add).unwrap();
        }
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.step(&mut app, &click("Parts###list-")).unwrap();
        h.step(&mut app, &Step::Click("Parts###list-".into(), Button::Right)).unwrap();
        crate::probe::want(vec!["##table-filter".into(), "##cell0-8".into()]);
        h.step(&mut app, &click("###menu-list-table")).unwrap();
        h.frames(&mut app, 2).unwrap();
        crate::probe::want(Vec::new());
        h.scene.find("##table-filter").unwrap();
        h.scene.find("##cell0-8").unwrap();
        // The number a part's id ends in after `lead`.
        let of = |label: &str, lead: &str| label.rsplit_once(lead).and_then(|(_, n)| n.parse::<u32>().ok());
        let items = &h.scene.items;
        let grips: Vec<_> = items.iter().filter_map(|i| Some((of(&i.label, "grip")?, i.rect))).collect();
        assert!(grips.len() >= 2, "{grips:?}");
        for (index, grip) in grips {
            let menus: Vec<_> = items
                .iter()
                .filter_map(|i| Some((of(&i.label, "element-more-")?, i.rect)))
                .filter(|(_, r)| r[1] < grip[3] && r[3] > grip[1])
                .map(|(n, _)| n)
                .collect();
            assert_eq!(menus, [index]);
        }
        // The second row's menu targets that row even while the first is shown.
        let (more, _) = h.scene.find("element-more-1").unwrap();
        let form = h.scene.windows.iter().find(|w| w.name.rsplit('/').next().is_some_and(|n| n.contains("##tag-form_"))).unwrap().rect;
        assert!(more[1] >= form[1] && more[3] <= form[3], "the second row {more:?} is in sight in {form:?}");
        h.step(&mut app, &click("element-more-1")).unwrap();
        let menu: Vec<_> = h.scene.items.iter().map(|i| i.label.as_str()).filter(|l| l.contains("###menu-")).collect();
        assert!(menu.iter().any(|l| l.contains("###menu-entry-compare")), "the row's menu has {menu:?}");
        h.step(&mut app, &click("###menu-entry-compare")).unwrap();
        assert_eq!(app.tag_fields.form.table(tag, "parts").compare, Some(1));
    }

    #[test]
    fn shift_picking_and_deleting_two_entries_is_one_undo() {
        use crate::app::{tag_structure, tag_tests};
        use crate::script::{Button, Step};
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = tags_headless() else { return };
        let dir = crate::app::shell_tests::Temp::new("pick-delete");
        let (mut app, ..) = tag_tests::app(&dir.0);
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let id = format!("list-{:x}-{:x}", tag_tests::weap_id().0, tag_tests::WEAP + 8);
        let row = format!("###{id}-1");
        h.step(&mut app, &click("Parts###list-")).unwrap();
        let popup = h.scene.find(&row).is_err();
        if popup {
            h.step(&mut app, &click(&format!("###{id}-pick"))).unwrap();
            h.frames(&mut app, 2).unwrap();
        }
        h.hold(Key::ModShift, true);
        h.step(&mut app, &click(&row)).unwrap();
        h.hold(Key::ModShift, false);
        h.frames(&mut app, 2).unwrap();
        h.scene.find(&row).unwrap();
        h.scene.find("2 picked###entry-").unwrap();
        if popup {
            h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        }
        h.step(&mut app, &click(&format!("##{id}-more"))).unwrap();
        h.step(&mut app, &click("###menu-Delete")).unwrap();
        let count = |app: &App| tag_structure::list(&app.tags, tag_tests::weap_id(), "parts").unwrap().count;
        assert_eq!(count(&app), 0);
        app.dispatch(Action::Undo);
        assert_eq!(count(&app), 2);
    }

    /// The list's menu and tools: copy all, take an entry away, delete all,
    /// and paste the copies back into the empty list, each one undo step.
    #[test]
    fn a_list_copies_deletes_and_pastes_into_an_empty_list() {
        use crate::app::tag_tests;
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = tags_headless() else { return };
        let dir = crate::app::shell_tests::Temp::new("block-toolbar");
        let (mut app, ..) = tag_tests::app(&dir.0);
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let menu = Step::Click("Parts###list-".into(), Button::Right);
        h.step(&mut app, &click("Parts###list-")).unwrap();
        h.step(&mut app, &menu).unwrap();
        h.step(&mut app, &click("###menu-list-copy")).unwrap();
        let values = |app: &App| {
            let tag = tag_tests::weap_id();
            let fields = crate::app::tag_api::read_tag(&app.tags, tag).unwrap();
            fields["fields"]["parts"].clone()
        };
        let original = values(&app);
        assert!(original.is_array(), "{original:?}");
        h.step(&mut app, &click(&format!("list-{:x}-{:x}-more", tag_tests::weap_id().0, tag_tests::WEAP + 8))).unwrap();
        h.step(&mut app, &click("###menu-Delete")).unwrap();
        assert_eq!(values(&app).as_array().unwrap().len(), 1);
        app.dispatch(Action::Undo);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(values(&app), original);
        h.step(&mut app, &menu).unwrap();
        h.step(&mut app, &click("###menu-list-clear")).unwrap();
        h.step(&mut app, &menu).unwrap();
        h.step(&mut app, &click("###menu-list-paste")).unwrap();
        assert_eq!(values(&app), original);
    }

    /// The tag page at the reference size (1280×800,
    /// docs/apps/studio/design/tags.md): the bar, then the section's title
    /// lead straight to Speed.
    #[test]
    fn the_tag_page_starts_its_form_near_the_top_at_the_reference_size() {
        use crate::app::tag_tests;
        use crate::script::Button;
        use crate::ui::kit::tokens::size;
        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-tag-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.tags.selected, Some(tag_tests::weap_id()));
        let drawn = h.studio.tags.drawn.clone();
        let bar = h.scene.find("win:###tools-tag").expect("the bar").0;
        let page = h.scene.find("win:###screen-tag").expect("the document").0;
        assert!((drawn.top - page[1]).abs() <= 0.5 && bar[3] <= page[1] + 0.5, "the bar, then the page: {bar:?} {page:?}");
        let first_row = drawn.first_row.expect("the form drew its rows");
        assert_eq!(h.scene.items.iter().filter(|i| i.label == "##field-search").count(), 1);
        let panes = &app.tag_views.live.drawn;
        let path = panes.path_bar.expect("the bar's parts");
        for part in ["###tag-path-crumb-0", "###tag-reach", "##field-search", "##tag-view", "##tag-head-more"] {
            let r = h.scene.find(part).unwrap_or_else(|_| panic!("{part} on the bar")).0;
            assert!(r[1] >= path[1] - 0.5 && r[3] <= path[3] + 0.5, "{part}: {r:?} {path:?}");
            assert!(r[0] >= bar[0] - 0.5 && r[2] <= bar[2] + 0.5, "{part} runs past the bar: {r:?} {bar:?}");
        }
        assert!(first_row >= path[3] - 0.5, "the form is under the path bar: {first_row} {path:?}");
        let fold = h.scene.find("Weapon###section-").expect("the first section").0;
        let first = *h.studio.tags.panel.drawn_y.first().expect("a field in the section");
        assert!((first - fold[3]).abs() <= 4.0, "Speed is the section's first line: {first} {fold:?}");
        let speed = h.scene.find("###speed-name").expect("the first field's row").0;
        let form = panes.form.expect("the form pane");
        assert!(form[2] - form[0] >= 368.0, "room for a number beside its label: {form:?}");
        let centre = first + size::FORM_ROW * 0.5;
        assert!(speed[1] <= centre && centre <= speed[3], "Speed is outside the first row: {speed:?}");
        let number = h.scene.find("##tag-form>##v-0").expect("Speed's control").0;
        assert!(number[1] < speed[3] && number[3] > speed[1], "{speed:?} {number:?}");
        assert!(number[0] >= speed[2], "Speed fits beside its label: {speed:?} {number:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Tags header says how a change reaches the game in each link
    /// state, counts unsaved changes and shows no datum or address; a
    /// changed field reads `Waiting` while viewing and `Sent · Not known`
    /// with Edit on. `tag.view`'s `header` is the drawn lines.
    #[cfg(unix)]
    #[test]
    fn the_tags_header_says_how_changes_reach_the_game() {
        use crate::app::tag_tests;
        use crate::fields::Link;
        use crate::play::Play;
        use crate::play::testing::{Temp, fake};
        use agent_proto::sim::SessionKind;
        use studio_proto::method as m;
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let t = Temp::new("tag-header-link");
        let (mut app, ..) = tag_tests::app(&t.0);
        h.studio.play.play = Play::new();
        h.frames(&mut app, 4).unwrap();
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let mut api = crate::api::Api::new();
        let _weap = format!("{:#010x}", tag_tests::weap_id().0);
        let header = |api: &mut crate::api::Api, h: &Headless, app: &mut App| {
            let view = api.call(app, m::TAG_VIEW, serde_json::json!({})).unwrap();
            let drawn = h.studio.tags.header.clone();
            assert_eq!(
                view["header"],
                serde_json::json!(drawn),
                "tag.view's header is the drawn lines"
            );
            assert!(
                drawn.iter().all(|l| !l.contains("0x")),
                "no datum or address in the header: {drawn:?}"
            );
            drawn
        };
        let chip = |h: &Headless, path: &str| {
            h.studio.tags.panel.drawn.iter().find(|d| d.path == path).and_then(|d| d.chip)
        };

        let set_speed = |app: &mut App, v: f32| {
            app.dispatch(Action::Tag(crate::app::TagAction::Write(crate::app::TagWrite {
                tag: tag_tests::weap_id(),
                address: tag_tests::WEAP,
                bytes: v.to_le_bytes().to_vec(),
                label: "speed".into(),
                merge: None,
            })));
            app.dispatch(Action::Tag(crate::app::TagAction::Seal));
        };

        let off = header(&mut api, &h, &mut app);
        assert_eq!(off[..2], ["weap  blaster", "objects\\test\\blaster"]);
        assert_eq!(off[2..], ["Changes are saved with the map."]);
        set_speed(&mut app, 3.0);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(
            header(&mut api, &h, &mut app)[1],
            "objects\\test\\blaster · 1 unsaved change"
        );
        assert_eq!(chip(&h, "speed"), None, "no chip with no game");
        app.dispatch(Action::Undo);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(header(&mut api, &h, &mut app)[1], "objects\\test\\blaster");

        let game = fake::Game::start("tag-header-link", "example", SessionKind::Local);
        fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(h.studio.tags.panel.link, Link::Viewing);
        let viewing = header(&mut api, &h, &mut app);
        assert_eq!(
            viewing[2..],
            ["Game connected, viewing. Changes wait in Patches until you turn Edit on."]
        );
        assert_eq!(chip(&h, "speed"), None, "an unchanged not_known field has no chip");
        set_speed(&mut app, 3.0);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(chip(&h, "speed"), Some("Waiting"));

        api.call(&mut app, m::GAME_EDIT, serde_json::json!({"enabled": true}))
            .unwrap();
        fake::until(&mut h.studio.play.play, &mut app, "Edit on", |_, a| {
            Link::of(a) == Link::Editing
        });
        h.frames(&mut app, 3).unwrap();
        // A change made with Edit on is sent as it is made.
        set_speed(&mut app, 4.0);
        h.frames(&mut app, 3).unwrap();
        let editing = header(&mut api, &h, &mut app);
        assert_eq!(
            editing[2..],
            [
                "Game connected. Changes are sent as you make them.",
                "Fields with no mark are sent at once; when the game reads them is not known. \
                 Reload the map to be sure.",
            ]
        );
        assert_eq!(chip(&h, "speed"), Some("Sent · Not known"));
    }

    /// Unnamed fields sit in a folded group under the named ones; focusing
    /// one (`tag.view field`) opens it, and so does changing one after the
    /// group was folded by hand. The drawn rows are `tag.view`'s.
    #[test]
    fn the_unnamed_fields_group_folds_and_opens_on_focus_and_change() {
        use crate::app::tag_tests;
        use crate::script::{Button, Step};
        use studio_proto::method as m;
        let Some((_turn, mut h)) = tags_headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-unnamed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_partial(&dir);
        h.frames(&mut app, 4).unwrap();
        let click = |t: &str| Step::Click(t.into(), Button::Left);
        pick_disc_blaster(&mut h, &mut app, Button::Left);
        h.frames(&mut app, 2).unwrap();
        let drawn = |h: &Headless| -> Vec<String> {
            h.studio.tags.panel.drawn.iter().map(|d| d.path.clone()).collect()
        };
        assert!(h.scene.items.iter().any(|i| i.label.starts_with("Unnamed fields (1)")));
        assert_eq!(drawn(&h), ["speed", "flags", "parts"], "folded");
        let mut api = crate::api::Api::new();
        let view = api.call(&mut app, m::TAG_VIEW, serde_json::json!({})).unwrap();
        let rows: Vec<_> = view["rows"].as_array().unwrap().iter().map(|r| r["path"].clone()).collect();
        assert_eq!(serde_json::json!(drawn(&h)), serde_json::json!(rows));

        api.call(&mut app, m::TAG_VIEW, serde_json::json!({"field": "+0x6"}))
            .unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(drawn(&h), ["speed", "flags", "parts", "+0x6"], "open on focus");

        // On its chevron: the fold's row spans the form, its summary in
        // the middle.
        h.step(&mut app, &click("Unnamed fields (1)@8,8")).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(drawn(&h), ["speed", "flags", "parts"], "folded by hand");
        let weap = format!("{:#010x}", tag_tests::weap_id().0);
        api.call(
            &mut app,
            m::TAG_SET,
            serde_json::json!({"tag": weap, "path": "+0x6", "value": 5}),
        )
        .unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(drawn(&h), ["speed", "flags", "parts", "+0x6"], "open on change");
        let edited = h.studio.tags.panel.drawn.iter().find(|d| d.path == "+0x6").unwrap();
        assert!(edited.edited);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The map grid, shown while no map is open, names and pictures a
    /// folder's maps through its widgets (`app::map_cards_tests`' invented
    /// files): selecting a named level and pressing Open loads it. Skipped without a wgpu
    /// adapter.
    #[test]
    fn the_map_grid_opens_a_named_map() {
        use crate::app::map_cards_tests::{Temp, maps_folder, package_with_picture};
        use crate::script::{Button, Step};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = match Headless::new([1280.0, 1600.0], 1.0) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let t = Temp::new("headless");
        let maps = maps_folder(&t.0);
        package_with_picture(&t.0.join("data"));
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(maps));
        app.wait_cards();
        h.frames(&mut app, 3).unwrap();
        // The toolbar's Open works before there is a map on the strip.
        assert!(h.scene.find("##document-tabs>###document-Map").is_err());
        for target in ["##studio-bar>##bar-maps", "###here-h2-02_pier", "###open-selection-ok"] {
            h.step(&mut app, &Step::Click(target.into(), Button::Left)).unwrap();
        }
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.loaded_map(), Some("02_pier"));
        assert!(app.session.is_open());
        // The pick selects the level's scenario in the tree, the root of the level.
        let scenario = app.scenario_key().expect("the level's scenario");
        h.frames(&mut app, 2).unwrap();
        assert_eq!(
            h.studio.library.selected(),
            Some(crate::app::graph::Address::tag(&scenario).to_string().as_str()),
            "the picked level's scenario is the tree's selection"
        );
    }

    /// The World over the open map's game at rest: Studio's own invented
    /// game paired as the World's (`fake::own_at_rest`), and a flat frame of
    /// its picture published, so the World draws over the game's picture
    /// from the editor camera's pose. Keep the returned game, temp dir and
    /// ring alive for the test.
    #[cfg(unix)]
    pub(super) fn world_picture(
        h: &mut Headless,
        app: &mut App,
        tag: &str,
    ) -> (crate::play::testing::fake::Game, crate::play::testing::Temp, agent_proto::picture::Ring) {
        let picture = publish_world_picture(h, app, tag);
        h.frames(app, 3).unwrap();
        assert!(h.studio.level_shows_game(), "the World shows the game's picture");
        assert!(h.studio.viewport.shown().is_some(), "the World draws over the game's picture");
        picture
    }

    /// The comparison checks the viewport after saving its PNG.
    #[cfg(unix)]
    pub(super) fn publish_world_picture(
        h: &mut Headless,
        app: &mut App,
        tag: &str,
    ) -> (crate::play::testing::fake::Game, crate::play::testing::Temp, agent_proto::picture::Ring) {
        use crate::play::picture::Picture;
        use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
        let game = crate::play::testing::fake::own_at_rest(&mut h.studio.play.play, app, tag);
        let temp = crate::play::testing::Temp::new(&format!("{tag}-picture"));
        let path = temp.0.join("picture.ring");
        let writer = Ring::create(&path, (64, 64)).unwrap();
        let opened = Opened { id: 1, transport: Transport::Ring, path: Some(path.clone()), size: [64, 64], format: "rgba8".into(), fps: 60 };
        let mut pixels = vec![90u8; 64 * 64 * 4];
        pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        writer.publish(SlotMeta { camera: None, frame: 1, tick: Some(1), present: 1, time_us: 0, width: 64, height: 64 }, &pixels);
        app.pairing.picture = Some(Picture::with_ring(Ring::open(&path).unwrap(), opened, std::time::Instant::now()));
        app.preview.focus_game = true;
        (game, temp, writer)
    }

    /// Draws until the game at rest has loaded the level `times` over and the
    /// World shows it again. An edit that changes how many of a thing there
    /// are is taken by the game only at a load, and the World shows no frame
    /// from before it (`play::world_cut`).
    #[cfg(unix)]
    fn game_loaded_again(h: &mut Headless, app: &mut App, game: &crate::play::testing::fake::Game, times: usize) {
        let start = std::time::Instant::now();
        loop {
            let asked = game.calls(agent_proto::sim::method::MAP_RELOAD).len() >= times;
            h.frames(app, 1).unwrap();
            if asked && h.studio.viewport.shown().is_some() {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 25,
                "the level is not shown after load {times}: asked {asked}, log {:?}",
                app.log().iter().map(|l| &l.status).collect::<Vec<_>>()
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The World's middle as a `Step` target.
    #[cfg(unix)]
    fn world_middle(h: &Headless) -> String {
        let r = h.studio.viewport.shown().expect("the World drew");
        format!("{},{}", r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
    }

    /// The example level open with `select` picked, over the game's picture
    /// at rest, the pointer resting in the World's middle.
    #[cfg(unix)]
    fn over_the_world(
        h: &mut Headless,
        tag: &str,
        select: Option<(BlockKind, usize)>,
    ) -> (App, crate::play::testing::Temp, (crate::play::testing::fake::Game, crate::play::testing::Temp, agent_proto::picture::Ring)) {
        let dir = crate::play::testing::Temp::new(tag);
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        app.dispatch(Action::Select(select));
        if select.is_some() {
            app.dispatch(Action::FocusSelected);
        }
        let world = world_picture(h, &mut app, tag);
        let middle = world_middle(h);
        h.step(&mut app, &Step::Move(middle)).unwrap();
        (app, dir, world)
    }

    /// The keys that work here and that are not on screen, with Option held
    /// for longer than the labels take.
    #[cfg(unix)]
    fn keys_option_leaves_out(h: &mut Headless, app: &mut App) -> (crate::app::shortcuts::Context, Vec<String>) {
        use crate::app::shortcuts;
        use crate::ui::interact;
        use dear_imgui_rs::Key;
        h.hold(Key::ModAlt, true);
        h.frames(app, 30).unwrap();
        let (at, drawn) = (interact::context(), crate::ui::kit::keys::drawn());
        h.hold(Key::ModAlt, false);
        h.frames(app, 2).unwrap();
        assert!(crate::ui::kit::keys::drawn().is_empty(), "letting go takes them away");
        let rows = shortcuts::here(at, shortcuts::Typing::No, |_, _| true).into_iter().flat_map(|(_, rows)| rows);
        (at, rows.map(|(keys, _)| host_shell::words::keys(&keys)).filter(|k| !drawn.contains(k)).collect())
    }

    /// Option held shows every key that works where the keyboard is: on the
    /// parts that have one, and the rest on the card
    /// (docs/apps/studio/component-kit.md, "Hold ⌥ for shortcuts").
    #[cfg(unix)]
    #[test]
    fn option_shows_every_key_that_works_here() {
        use crate::app::shortcuts::Context;
        let Some((_turn, mut h)) = headless_sized([1440.0, 900.0]) else { return };
        let mut app = App::new();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(keys_option_leaves_out(&mut h, &mut app), (Context::Home, Vec::new()), "the start page");
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-option", None);
        assert_eq!(keys_option_leaves_out(&mut h, &mut app), (Context::Viewport, Vec::new()), "the World");
    }

    /// Cmd and ; types into the Level pane's search, from folded away too.
    #[cfg(unix)]
    #[test]
    fn the_left_panes_search_has_a_key() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless_sized([1440.0, 900.0]) else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-seek", None);
        h.step(&mut app, &Step::Key(Key::F11, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.find("##find-in-level").is_err(), "F11 folds it away");
        h.hold(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::Semicolon, 1)).unwrap();
        h.hold(Key::ModCtrl, false);
        h.frames(&mut app, 6).unwrap();
        h.step(&mut app, &Step::Type("crate".into())).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.filter, "crate");
    }

    /// G, R and S begin their run at once over the game's picture
    /// (`viewport/modal.rs`), and an axis key keeps it to a line: a click
    /// keeps a move, Esc takes a turn back. With the pointer off the picture
    /// they begin nothing.
    #[cfg(unix)]
    #[test]
    fn g_r_and_s_run_over_the_game_picture() {
        use crate::app::world_tool::WorldTool;
        use crate::viewport::modal::Kind;
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-grs", Some((BlockKind::Scenery, 0)));
        let start = app.session.selected_transform().expect("a scenery transform");
        h.step(&mut app, &Step::Key(Key::G, 1)).unwrap();
        assert!(
            matches!(h.studio.viewport.modal.as_ref().map(|m| m.kind), Some(Kind::Grab)),
            "G moves it at once over the game's picture"
        );
        assert_eq!((app.world_tool(), app.world_tool_pressed()), (WorldTool::Move, None), "Move stays in hand after the key");
        h.step(&mut app, &Step::Key(Key::X, 1)).unwrap();
        assert!(h.studio.viewport.modal.as_ref().is_some_and(|m| m.hint().contains(" X ·")), "X keeps it to a line");
        let r = h.studio.viewport.shown().unwrap();
        let aside = format!("{},{}", r[0] + r[2] * 0.7, r[1] + r[3] * 0.6);
        h.step(&mut app, &Step::Move(aside.clone())).unwrap();
        h.step(&mut app, &Step::Click(aside, Button::Left)).unwrap();
        assert!(h.studio.viewport.modal.is_none(), "the click keeps the grab");
        let moved = app.session.selected_transform().unwrap();
        assert_ne!(moved.position, start.position, "the grab moved the scenery");

        assert_eq!((moved.position[1], moved.position[2]), (start.position[1], start.position[2]), "along X alone");

        h.step(&mut app, &Step::Key(Key::R, 1)).unwrap();
        assert!(matches!(h.studio.viewport.modal.as_ref().map(|m| m.kind), Some(Kind::Rotate)));
        h.step(&mut app, &Step::Key(Key::Z, 1)).unwrap();
        h.step(&mut app, &Step::Move(world_middle(&h))).unwrap();
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(h.studio.viewport.modal.is_none(), "Esc ends the rotate");
        assert_eq!(app.session.selected_transform().unwrap().ypr(), moved.ypr(), "and takes it back");

        h.step(&mut app, &Step::Key(Key::S, 1)).unwrap();
        assert!(matches!(h.studio.viewport.modal.as_ref().map(|m| m.kind), Some(Kind::Scale)));
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(h.studio.viewport.modal.is_none());

        h.step(&mut app, &Step::Move("2,2".into())).unwrap();
        h.step(&mut app, &Step::Key(Key::G, 1)).unwrap();
        assert!(h.studio.viewport.modal.is_none(), "nothing begins with the pointer off the picture");
    }

    /// The pie's Move, Rotate and Scale are G, R and S: the same tool in
    /// hand and the same run.
    #[cfg(unix)]
    #[test]
    fn the_pies_move_rotate_and_scale_are_their_keys() {
        use crate::app::world_tool::WorldTool;
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-pie-runs", Some((BlockKind::Scenery, 0)));
        for (key, slot, tool) in [(Key::G, "###pie-move", WorldTool::Move), (Key::R, "###pie-rotate", WorldTool::Rotate), (Key::S, "###pie-scale", WorldTool::Scale)] {
            let mut runs = Vec::new();
            for pie in [false, true] {
                app.take_world_tool(WorldTool::Select).unwrap();
                h.step(&mut app, &Step::Move(world_middle(&h))).unwrap();
                if pie {
                    h.button(dear_imgui_rs::MouseButton::Middle, true);
                    h.frames(&mut app, 1).unwrap();
                    h.button(dear_imgui_rs::MouseButton::Middle, false);
                    // The pie stands round the pointer once it has been
                    // measured, which takes a frame it is not seen in.
                    h.frames(&mut app, 5).unwrap();
                    h.step(&mut app, &Step::Click(slot.into(), Button::Left)).unwrap();
                } else {
                    h.step(&mut app, &Step::Key(key, 1)).unwrap();
                }
                runs.push((h.studio.viewport.modal.as_ref().map(|m| m.kind), app.world_tool()));
                h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
                assert!(h.studio.viewport.modal.is_none(), "{slot}: Esc ends the run");
            }
            assert!(runs[0].0.is_some(), "{tool:?} began a run");
            assert_eq!(runs[0].1, tool);
            assert_eq!(runs[0], runs[1], "{slot} and its key");
        }
    }

    /// **Steer in 3D** flies a placement through the level: a controller
    /// moves it with the camera, B puts both back, and A keeps it in one
    /// undo step.
    #[cfg(unix)]
    #[test]
    fn a_placement_is_steered_through_the_level() {
        use crate::ui::kit::pad::{Has, give};
        use crate::viewport::modal::Kind;
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-steer", Some((BlockKind::Scenery, 0)));
        h.frames(&mut app, 60).unwrap();
        let place = |app: &App| app.session.selected_transform().expect("a scenery transform");
        let start = place(&app);
        let begin = |h: &mut Headless, app: &mut App| {
            h.step(app, &Step::Click("##placed-tools".into(), Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
            h.step(app, &Step::Click("###placed-steer".into(), Button::Left)).unwrap();
            h.frames(app, 60).unwrap();
            assert!(matches!(h.studio.viewport.modal.as_ref().map(|m| m.kind), Some(Kind::Steer)), "it is steered");
        };
        let fly = |h: &mut Headless, app: &mut App| {
            give(Has::Studio);
            h.stick(Key::GamepadLStickUp, 1.0);
            h.stick(Key::GamepadR2, 1.0);
            h.frames(app, 8).unwrap();
            h.stick(Key::GamepadLStickUp, 0.0);
            h.stick(Key::GamepadR2, 0.0);
            h.frames(app, 3).unwrap();
        };
        let press = |h: &mut Headless, app: &mut App, key: Key| {
            h.stick(key, 1.0);
            h.frames(app, 2).unwrap();
            h.stick(key, 0.0);
            h.frames(app, 3).unwrap();
            assert!(h.studio.viewport.modal.is_none(), "{key:?} ends it");
        };

        begin(&mut h, &mut app);
        let looked = app.session.camera().target;
        fly(&mut h, &mut app);
        let moved = place(&app);
        assert!(moved.position[2] > start.position[2], "the right trigger lifts it: {moved:?}");
        let went = |i: usize| moved.position[i] - start.position[i];
        assert!(went(0).hypot(went(1)) > 0.01, "the left stick takes it ahead: {moved:?}");
        let target = app.session.camera().target;
        assert!((0..3).all(|i| (target[i] - looked[i] - went(i)).abs() < 0.01), "the camera goes along: {looked:?} {target:?}");
        let shots = frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        h.screenshot(&mut app, 2, &shots.join("world-steer.png")).unwrap();
        press(&mut h, &mut app, Key::GamepadFaceRight);
        assert_eq!(place(&app).position, start.position, "B puts it back");

        begin(&mut h, &mut app);
        fly(&mut h, &mut app);
        press(&mut h, &mut app, Key::GamepadFaceDown);
        assert_ne!(place(&app).position, start.position, "A keeps it");
        app.dispatch(Action::Undo);
        assert_eq!(place(&app).position, start.position, "in one undo step");
        give(Has::Nobody);
    }

    /// Over a game that is played the card says who has the controller: the
    /// sticks fly the camera only while it is the camera's.
    #[cfg(unix)]
    #[test]
    fn the_world_says_who_has_the_controller() {
        use crate::ui::kit::pad::{Has, give, share};
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-controller", None);
        let shots = frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        let stood = app.session.camera().eye();
        share(true);
        give(Has::Game);
        h.stick(Key::GamepadLStickUp, 1.0);
        h.frames(&mut app, 6).unwrap();
        assert_eq!(app.session.camera().eye(), stood, "the game has it");
        h.screenshot(&mut app, 2, &shots.join("world-controller-game.png")).unwrap();
        give(Has::Studio);
        h.frames(&mut app, 6).unwrap();
        assert_ne!(app.session.camera().eye(), stood, "the camera has it");
        h.screenshot(&mut app, 2, &shots.join("world-controller-camera.png")).unwrap();
        h.stick(Key::GamepadLStickUp, 0.0);
        h.frames(&mut app, 2).unwrap();
        share(false);
        give(Has::Nobody);
    }

    /// Shift+A opens the Add menu and a middle click the pie at the cursor over the
    /// game's picture; Esc closes them.
    #[cfg(unix)]
    #[test]
    fn the_add_and_pie_menus_open_over_the_game_picture() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-menus", Some((BlockKind::Scenery, 0)));
        // The ask is taken as the menu opens (`viewport_menus::draw`): the
        // menu's popup window is what shows.
        let open = |h: &Headless, id: &str| h.scene.windows.iter().any(|w| w.name.contains(id));
        h.ctx.io_mut().add_key_event(Key::ModShift, true);
        h.step(&mut app, &Step::Key(Key::A, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModShift, false);
        h.frames(&mut app, 2).unwrap();
        assert!(open(&h, "##viewport-add"), "Shift+A over the game's picture");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(!open(&h, "##viewport-add"));
        h.step(&mut app, &Step::Move(world_middle(&h))).unwrap();
        h.button(dear_imgui_rs::MouseButton::Middle, true);
        h.frames(&mut app, 1).unwrap();
        h.button(dear_imgui_rs::MouseButton::Middle, false);
        h.frames(&mut app, 2).unwrap();
        // The pie's slots are its popup's items.
        assert!(h.scene.find("###pie-move").is_ok(), "a middle click over the game's picture");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(h.scene.find("###pie-move").is_err());
    }

    /// An armed place tool shows the palette over the game's picture, and
    /// Esc there puts it down.
    #[cfg(unix)]
    #[test]
    fn esc_over_the_game_picture_puts_the_armed_tool_down() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-esc", None);
        h.studio.viewport.arm_place(BlockKind::Scenery, None);
        h.frames(&mut app, 2).unwrap();
        assert!(h.studio.viewport.tool_armed());
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        assert!(!h.studio.viewport.tool_armed(), "Esc over the game's picture disarms");
    }

    /// Block-out takes the pointer over the game's picture: a click on a
    /// brush picks it, a click on bare ground drops the pick.
    #[cfg(unix)]
    #[test]
    fn a_block_out_click_on_the_game_picture_picks_a_brush() {
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-blockout", None);
        let doc = blockout_build::Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: a, shape: block, size: [400, 400, 100], at: [0, 0, 0]}\n",
        )
        .unwrap();
        app.blockout.open_in_memory("yard", doc, None);
        app.blockout.tool = "select".into();
        // Over the brush's middle (it runs 0 to 4 on x and y), not its
        // corner, so the click is inside it whatever the picture's rounding.
        *app.session.camera_mut() = scenario_edit::geometry::Camera {
            target: [2.0, 2.0, 1.0],
            yaw: 0.0,
            pitch: 1.5,
            distance: 12.0,
            ..*app.session.camera()
        };
        h.frames(&mut app, 6).unwrap();
        h.step(&mut app, &Step::Click(world_middle(&h), Button::Left)).unwrap();
        assert_eq!(app.blockout.selected.as_deref(), Some("a"), "the click picks the brush under it");
        let r = h.studio.viewport.shown().unwrap();
        let bare = format!("{},{}", r[0] + r[2] * 0.95, r[1] + r[3] * 0.1);
        h.step(&mut app, &Step::Click(bare, Button::Left)).unwrap();
        assert_ne!(app.blockout.selected.as_deref(), Some("a"), "a click off it drops the pick");
    }

    /// Draws until a light is picked, and answers where it is. A second of
    /// frames without one fails with what the tool holds.
    #[cfg(unix)]
    fn picked_light(h: &mut Headless, app: &mut App, when: &str) -> [f32; 3] {
        for _ in 0..60 {
            if let Some(at) = app.light_picked().and_then(|r| r.position) {
                return at;
            }
            h.frames(app, 1).unwrap();
        }
        let tool = &app.lighting_tool;
        let lights: Vec<_> = tool.rows.iter().filter(|r| r.placement.is_some()).map(|r| (&r.id, r.position)).collect();
        panic!(
            "no light is picked {when}: selected {:?}, the level's {:?}, grab {:?}, said {:?}, tab {:?}, pointer over the World {}, World {:?}, lights {lights:?}",
            tool.selected,
            app.session.selected(),
            tool.grab,
            tool.said,
            app.level_tab(),
            h.studio.viewport.hovered(),
            h.studio.viewport.shown(),
        );
    }

    /// Draws until the World draws a light's dot, and answers its corners. A
    /// second of frames without one fails with what was drawn.
    #[cfg(unix)]
    fn light_dot(h: &mut Headless, app: &mut App) -> [f32; 4] {
        for _ in 0..60 {
            if let Some(dot) = h.overlay.iter().find(|o| o.text == "\u{1}light") {
                return dot.rect;
            }
            h.frames(app, 1).unwrap();
        }
        let lights: Vec<_> = app.lighting_tool.rows.iter().map(|r| (&r.id, r.kind(), r.position)).collect();
        let drawn: Vec<_> = h.overlay.iter().map(|o| (&o.text, o.rect)).collect();
        panic!(
            "no light has a dot: tab {:?}, World {:?}, camera {:?}, lights {lights:?}, drawn {drawn:?}",
            app.level_tab(),
            h.studio.viewport.shown(),
            app.session.camera(),
        );
    }

    /// A press on the ground puts a light there and a press on it picks it.
    /// A drag of it moves it once.
    #[cfg(unix)]
    #[test]
    fn a_press_on_the_ground_is_a_light_and_a_drag_of_it_moves_it() {
        use scenario_edit::geometry::Tri;
        let Some((_turn, mut h)) = headless() else { return };
        let dir = crate::play::testing::Temp::new("world-light-press");
        let map = dir.map("example");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_spare(*b"ligh")).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        let [a, b, c, d] = [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]);
        *app.session.camera_mut() = scenario_edit::geometry::Camera { target: [0.0; 3], yaw: 0.0, pitch: 1.5, distance: 20.0, ..*app.session.camera() };
        app.take_world_tool(crate::app::world_tool::WorldTool::Light).unwrap();
        app.lighting_tool.next.like = Some(r"ligh:objects\test\kit".into());
        // The game is of the level the light goes into.
        let world = world_picture(&mut h, &mut app, "world-light-press");
        h.frames(&mut app, 3).unwrap();
        let r = h.studio.viewport.shown().unwrap();
        let at = |x: f32, y: f32| Step::Move(format!("{},{}", r[0] + r[2] * x, r[1] + r[3] * y));
        for step in [at(0.3, 0.3), Step::Down, Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 3).unwrap();
        let was = picked_light(&mut h, &mut app, "once it is laid");
        assert_eq!(app.lighting_tool.selected.as_deref(), Some("placed:0"));
        // Let go of, so that its arrows are not over its dot.
        app.light_pick(None);
        game_loaded_again(&mut h, &mut app, &world.0, 1);
        // Its dot, where the World draws it.
        let dot = light_dot(&mut h, &mut app);
        h.step(&mut app, &Step::Move(format!("{},{}", (dot[0] + dot[2]) / 2.0, (dot[1] + dot[3]) / 2.0))).unwrap();
        h.step(&mut app, &Step::Down).unwrap();
        assert_eq!(picked_light(&mut h, &mut app, "by a press on its dot"), was, "a press alone moves nothing");
        for step in [at(0.4, 0.4), at(0.6, 0.6), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        let now = picked_light(&mut h, &mut app, "after the drag");
        assert_eq!(app.lighting_tool.rows.iter().filter(|r| r.placement.is_some()).count(), 1, "the drag lays no other");
        assert!((now[0] - was[0]).hypot(now[1] - was[1]) > 1.0 && now[2] == was[2], "{was:?} {now:?}");
        app.dispatch(Action::Undo);
        app.light_frame(false);
        let back = app.lighting_tool.rows.iter().find(|r| r.placement.is_some()).and_then(|r| r.position);
        assert_eq!(back, Some(was), "the whole drag is one step of Undo");
    }

    /// A press on a camera of the level's picks it. Looked through, the wheel
    /// moves it with the view, as one step of Undo.
    #[cfg(unix)]
    #[test]
    fn a_press_picks_a_camera_of_the_level_and_looked_through_it_goes_with_the_view() {
        use crate::app::world_tool::WorldTool;
        let Some((_turn, mut h)) = headless() else { return };
        let dir = crate::play::testing::Temp::new("world-camera");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(crate::app::cinematics::tests::own_camera_source(&dir.0)));
        // The game publishes the view of this level. The camera point is
        // centred, so it stays there when the square frame is cropped.
        *app.session.camera_mut() = scenario_edit::geometry::Camera { target: [0.0; 3], yaw: 0.0, pitch: 0.8, distance: 6.0, ..Default::default() };
        app.take_world_tool(WorldTool::Camera).unwrap();
        let _world = world_picture(&mut h, &mut app, "world-camera");
        for step in [Step::Move(world_middle(&h)), Step::Down, Step::Up, Step::Wait(3)] {
            h.step(&mut app, &step).unwrap();
        }
        assert_eq!(app.cinematics.point, Some(0));
        let was = app.level_camera().unwrap().1.clone();
        app.look_through_camera(true);
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Wheel(2.0)).unwrap();
        h.frames(&mut app, 60).unwrap();
        let now = app.level_camera().unwrap().1.clone();
        assert!(now.position != was.position, "{now:?}");
        assert!(!app.cinematics.in_gesture(), "it is at rest, so the step is done");
        assert_eq!(app.session.camera().eye(), now.position, "the view and the camera are one");
        app.dispatch(Action::Undo);
        assert_eq!(app.level_camera().unwrap().1.position, was.position);
    }

    /// Two presses on the ground are a line, which stays with another tool in
    /// hand. Escape clears it before it does anything else.
    #[cfg(unix)]
    #[test]
    fn two_presses_on_the_ground_are_measured_until_escape() {
        use crate::app::world_tool::WorldTool;
        use dear_imgui_rs::Key;
        use scenario_edit::geometry::Tri;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-measure", None);
        let [a, b, c, d] = [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]);
        *app.session.camera_mut() = scenario_edit::geometry::Camera { target: [0.0; 3], yaw: 0.0, pitch: 1.5, distance: 20.0, ..*app.session.camera() };
        app.take_world_tool(WorldTool::Measure).unwrap();
        h.frames(&mut app, 6).unwrap();
        assert!(h.scene.find("tools-world>##measure-clear").is_ok(), "its bar");
        let r = h.studio.viewport.shown().unwrap();
        let at = |x: f32, y: f32| Step::Move(format!("{},{}", r[0] + r[2] * x, r[1] + r[3] * y));
        for step in [at(0.3, 0.3), Step::Down, Step::Up, Step::Wait(30), at(0.6, 0.6), Step::Down, Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 2).unwrap();
        let lines = h.studio.viewport.tools.measure.lines().to_vec();
        let [[from, to]] = lines[..] else { panic!("{lines:?}") };
        assert!((from[0] - to[0]).hypot(from[1] - to[1]) > 1.0 && from[2].abs() < 1e-3 && to[2].abs() < 1e-3, "{lines:?}");
        assert!(app.session.selection().is_empty(), "a press with it selects nothing");
        app.take_world_tool(WorldTool::Light).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(h.studio.viewport.tools.measure.lines().len(), 1, "it stays with another tool");
        app.take_world_tool(WorldTool::Measure).unwrap();
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(h.studio.viewport.tools.measure.is_empty());
        assert_eq!(app.world_tool(), WorldTool::Measure, "the lines first, then the tool");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.world_tool(), WorldTool::Select);
    }

    /// Each press with a decal in hand puts one down where it meets the
    /// level, and it stays in hand. Each is a step of Undo.
    #[cfg(unix)]
    #[test]
    fn each_press_with_a_decal_in_hand_puts_one_down() {
        use crate::app::world_tool::WorldTool;
        use scenario_edit::geometry::Tri;
        let Some((_turn, mut h)) = headless() else { return };
        let dir = crate::play::testing::Temp::new("world-decals");
        let map = dir.0.join("example.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_decals().0).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        let [a, b, c, d] = [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]);
        *app.session.camera_mut() = scenario_edit::geometry::Camera { target: [0.0; 3], yaw: 0.0, pitch: 1.5, distance: 20.0, ..*app.session.camera() };
        let laid = |app: &App| app.session.scenario().unwrap().block(BlockKind::Decals).len();
        let before = laid(&app);
        app.take_world_tool(WorldTool::Decal).unwrap();
        app.world.piece = Some(r"tag:deca:invented\mark".into());
        let world = world_picture(&mut h, &mut app, "world-decals");
        let r = h.studio.viewport.shown().unwrap();
        let at = |x: f32, y: f32| Step::Move(format!("{},{}", r[0] + r[2] * x, r[1] + r[3] * y));
        for step in [at(0.3, 0.3), Step::Down, Step::Up, Step::Wait(3)] {
            h.step(&mut app, &step).unwrap();
        }
        assert_eq!(laid(&app), before + 1, "the first press");
        game_loaded_again(&mut h, &mut app, &world.0, 1);
        for step in [at(0.6, 0.6), Step::Down, Step::Up, Step::Wait(3)] {
            h.step(&mut app, &step).unwrap();
        }
        assert_eq!(laid(&app), before + 2);
        assert_eq!(app.world_tool(), WorldTool::Decal, "it stays in hand");
        app.dispatch(Action::Undo);
        assert_eq!(laid(&app), before + 1);
    }

    /// With the Sky tool in hand a drag over the open sky turns what its bar
    /// says, and Escape puts a drag back.
    #[cfg(unix)]
    #[test]
    fn one_drag_over_the_sky_turns_it_and_escape_puts_it_back() {
        use dear_imgui_rs::Key;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-sky-drag", None);
        *app.session.camera_mut() =
            scenario_edit::geometry::Camera { target: [0.0, 0.0, 40.0], yaw: 0.0, pitch: -0.7, distance: 5.0, ..*app.session.camera() };
        app.level_sky_start(Some("clear day")).unwrap();
        app.sky_list.turns = crate::app::sky_list::Turns::Sky;
        app.take_world_tool(crate::app::world_tool::WorldTool::Sky).unwrap();
        h.frames(&mut app, 6).unwrap();
        let r = h.studio.viewport.shown().unwrap();
        let at = |x: f32| Step::Move(format!("{},{}", r[0] + r[2] * x, r[1] + r[3] * 0.4));
        let turn = |app: &App| app.level_sky().unwrap().turn;
        let was = turn(&app);
        for step in [at(0.3), Step::Down, at(0.5), at(0.7)] {
            h.step(&mut app, &step).unwrap();
        }
        assert_ne!(turn(&app), was, "it goes with the pointer");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.step(&mut app, &Step::Up).unwrap();
        assert!((turn(&app) - was).abs() < 0.01 && !app.sky_turning(), "Escape puts it back");
        app.take_world_tool(crate::app::world_tool::WorldTool::Sky).unwrap();
        for step in [at(0.3), Step::Down, at(0.5), at(0.7), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        let now = turn(&app);
        assert!((now - was).abs() > 1.0 && !app.sky_turning(), "{was} to {now}");
        app.dispatch(Action::Undo);
        assert!((turn(&app) - was).abs() < 0.01, "the whole drag is one step");
    }

    /// "Put down a flat plane of water" is one drag, and its pane is there.
    #[cfg(unix)]
    #[test]
    fn one_drag_on_the_ground_is_a_sheet_of_water() {
        use scenario_edit::geometry::Tri;
        let Some((_turn, mut h)) = headless() else { return };
        let (mut app, _dir, _world) = over_the_world(&mut h, "world-water", None);
        let [a, b, c, d] = [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]];
        let n = [0.0, 0.0, 1.0];
        app.session.set_world_for_tests(vec![Tri { p: [a, b, c], n }, Tri { p: [a, c, d], n }]);
        *app.session.camera_mut() = scenario_edit::geometry::Camera {
            target: [0.0, 0.0, 0.0],
            yaw: 0.0,
            pitch: 1.5,
            distance: 20.0,
            ..*app.session.camera()
        };
        app.take_world_tool(crate::app::world_tool::WorldTool::Water).unwrap();
        h.frames(&mut app, 6).unwrap();
        let r = h.studio.viewport.shown().unwrap();
        let at = |x: f32, y: f32| Step::Move(format!("{},{}", r[0] + r[2] * x, r[1] + r[3] * y));
        for step in [at(0.4, 0.4), Step::Down, at(0.5, 0.5), at(0.6, 0.6), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 3).unwrap();
        let body = app.pool().cloned().expect("it is laid, and picked");
        assert_eq!(body.shape.z(), Some(crate::app::pools::LIFT), "just over the ground");
        assert!(h.scene.find("pane-world-water>###water-look-sea").is_ok());
        h.step(&mut app, &at(0.5, 0.5)).unwrap();
        for step in [Step::Down, at(0.55, 0.5), at(0.6, 0.5), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.pool_count(), 1, "a drag of the picked water moves it and lays no other");
        assert_ne!(app.pool().map(|b| b.shape.clone()), Some(body.shape), "and it did move");
    }

    /// P8: a click on a trigger volume in the viewport selects it in
    /// place of the placements, the Scene tab lists the volumes and the
    /// inspector shows the box; a click on nothing clears it. Skipped
    /// when the machine has no wgpu adapter.
    #[cfg(unix)]
    #[test]
    fn a_click_on_a_volume_selects_it() {
        let Some((_turn, mut h)) = headless() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-volumes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = dir.join("volumes.map");
        std::fs::write(&map, fixture::fixture_with_volumes()).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
        h.frames(&mut app, 4).unwrap();
        // Coming back from the Tags tab brings the Scene tab to the front
        // of the left dock, whichever tab the first frames left there.
        app.dispatch(Action::SetTool(crate::ToolKind::Tags));
        h.frames(&mut app, 2).unwrap();
        app.dispatch(Action::SetTool(crate::ToolKind::Scenario));
        h.frames(&mut app, 2).unwrap();
        // The volume layers start hidden; show them to pick the box.
        for id in scenario_edit::layers::LayerId::VOLUMES {
            app.layers.set(id, true);
        }
        // Look straight down on the kill box, far from every placement.
        let centre = app.session.volumes().unwrap().triggers[1]
            .frame
            .center()
            .unwrap();
        *app.session.camera_mut() = scenario_edit::geometry::Camera {
            target: centre,
            yaw: 0.0,
            pitch: 1.5,
            distance: 20.0,
            ..*app.session.camera()
        };
        let _world = world_picture(&mut h, &mut app, "volumes");
        h.frames(&mut app, 2).unwrap();
        let rect = h.studio.viewport.shown().unwrap();
        let middle = format!("{},{}", rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        h.step(&mut app, &Step::Click(middle, Button::Left))
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(app.session.selected_volume(), Some(1));
        assert_eq!(app.session.selected(), None);
        // The Level pane opens the way to it.
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("pane-world-level>###volume-1").is_ok(), "the picked volume is in view");
        assert!(
            h.scene
                .items
                .iter()
                .any(|i| i.window.contains("pane-world-properties") && i.label.ends_with("###volume-go")),
            "Properties shows the volume"
        );
        // The right edge, mid-height: the bottom corners hold the Daylight bar.
        let corner = format!("{},{}", rect[0] + rect[2] - 12.0, rect[1] + rect[3] * 0.5);
        h.step(&mut app, &Step::Click(corner, Button::Left))
            .unwrap();
        assert_eq!(app.session.selected_volume(), None);
    }

    #[test]
    fn a_double_click_in_the_level_pane_selects_and_goes_to_it_beside_its_properties() {
        let Some((_turn, mut h)) = headless_sized([1440.0, 900.0]) else { return };
        let dir = crate::play::testing::Temp::new("hierarchy-selection");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        app.dispatch(Action::Select(None));
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("pane-world-properties>##placed-position-0").is_err());
        let row = "pane-world-level>###place:scenery:0";
        h.step(&mut app, &Step::Click(row.into(), Button::Double)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.session.selected(), Some((BlockKind::Scenery, 0)));
        assert_eq!(app.session.camera().target, app.session.selection_sphere().unwrap().0);
        assert!(h.scene.find("pane-world-properties>##placed-position-0").is_ok());
        assert!(h.scene.find("win:screen-world").is_ok());
    }

    /// The menus stand under the title and its find box. Opening a level
    /// adds its tab to the strip immediately below the toolbar.
    #[test]
    fn opening_a_level_adds_a_tab_to_the_document_strip() {
        let Some((_turn, mut h)) = headless() else { return };
        let dir = crate::play::testing::Temp::new("home-bar");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        let check = |h: &Headless| {
            let (search, _) = h.scene.find("##title-row>###bar-studio").expect("the find box");
            let (menu, _) = h.scene.find("##menu-row>###menus-head-0").expect("File");
            let (tool, _) = h.scene.find("##studio-bar>##bar-maps").expect("Open");
            assert!(search[2] > search[0] && search[3] <= menu[1] && menu[3] <= tool[1], "{search:?} {menu:?} {tool:?}");
        };
        h.frames(&mut app, 4).unwrap();
        check(&h);
        let map_tab = "##document-tabs>###document-Map";
        // Open is on the toolbar; the strip under it has the homes.
        let opener = "##studio-bar>##bar-maps";
        let (bar, _) = h.scene.find("win:studio-bar").unwrap();
        assert!(h.scene.find(opener).is_ok());
        assert!(h.scene.find(map_tab).is_err());
        app.dispatch(Action::OpenSource(dir.map("example")));
        h.frames(&mut app, 4).unwrap();
        check(&h);
        let (tab, _) = h.scene.find(map_tab).unwrap();
        assert!(h.scene.find(opener).is_ok());
        assert!(tab[1] >= bar[3]);
        app.dispatch(Action::ShowHome);
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Click(map_tab.into(), Button::Left)).unwrap();
        assert!(!app.home_front());
        assert_eq!(app.front_doc(), Some(crate::app::Doc::Map));
    }

    /// docs/apps/studio/studio-redesign.md, "States": with nothing open, no
    /// panel of any scope is blank. Each panel on show draws the state
    /// `App::panel_state` gives it (what `shell.state` answers), and one
    /// that is ready has widgets of its own. Skipped without a wgpu
    /// adapter.
    #[test]
    fn with_nothing_open_every_panel_draws_its_state() {
        use crate::app::panel_state::{Panel, State};
        use crate::app::shell::Scope;
        use crate::ui::states::window_id;
        let Some((_turn, mut h)) = headless() else { return };
        let dir = crate::app::map_cards_tests::Temp::new("states");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        // An empty store still leaves Home in front.
        std::fs::create_dir_all(app.tags_root()).unwrap();
        std::fs::write(app.tags_root().join("repo.txt"), "").unwrap();
        let check_panels = |app: &App, h: &Headless| {
            // The scope the frames drew.
            let scope = app.scope();
            for panel in app.panels_shown() {
                let id = panel.window_id(scope);
                let suffix = format!("###{id}");
                // Behind another tab of its node: not drawn this frame.
                if !h.scene.windows.iter().any(|w| w.name.ends_with(&suffix)) {
                    continue;
                }
                // The Disc's asset preview says "Choose an asset in Content"
                // in a card of its own, not the viewport's state.
                if scope == Scope::Disc && panel == Panel::Viewport {
                    continue;
                }
                let state = app.panel_state(panel);
                let drawn: Vec<_> = h.studio.states.iter().filter(|s| s.window == id).collect();
                if state == State::Ready {
                    let widgets = h.scene.items.iter().any(|i| window_id(&i.window) == id);
                    assert!(
                        widgets || !drawn.is_empty(),
                        "{id} is blank in {}",
                        scope.id()
                    );
                    continue;
                }
                assert!(
                    drawn.iter().any(|s| s.kind == state.kind() && s.text == state.text()),
                    "{id} in {} should say {:?}, and drew {drawn:?}",
                    scope.id(),
                    state.text()
                );
            }
        };
        for scope in Scope::ALL {
            app.set_scope(scope);
            h.frames(&mut app, 6).unwrap();
            assert!(app.home_front());
            assert_eq!(app.frame.body_drawn, Some("page:home"));
            h.scene.find("##document-tabs>###page-home").unwrap();
            h.scene.find("win:screen-home").unwrap();
            h.scene.find("###get-started-open").unwrap();
            // Closing the library puts it away, on Home as anywhere.
            let beside = |h: &Headless| h.scene.windows.iter().any(|w| w.name.contains("pane-home-library"));
            app.open_library();
            h.frames(&mut app, 2).unwrap();
            assert!(beside(&h), "the library stands beside Home");
            app.close_library();
            h.frames(&mut app, 2).unwrap();
            assert!(!beside(&h), "closed, it is put away");
            app.show_library(None);
            h.frames(&mut app, 2).unwrap();
            h.scene.find("##library-filter").unwrap();
            assert!(app.home_front(), "showing the library changes no page");
            app.close_library();
            h.frames(&mut app, 1).unwrap();
            assert!(h.scene.find("win:bench-empty").is_err());
            assert!(h.scene.find("win:bench-head").is_err());
            check_panels(&app, &h);
        }
    }

    /// A command that stops the window (a source read from disk) is held
    /// a frame behind a notice saying what is opening, then runs. Skipped
    /// without a wgpu adapter.
    #[test]
    fn a_slow_command_runs_a_frame_after_its_notice_shows() {
        use crate::app::panel_state::Kind;
        let Some((_turn, mut h)) = headless() else { return };
        let source = crate::app::map_cards_tests::Temp::new("held");
        let path = source.0.join("invented.map");
        std::fs::write(&path, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        h.studio.defer_slow = true;
        h.frames(&mut app, 2).unwrap();
        h.studio.finish_actions(&mut app, vec![Action::OpenSource(path)]);
        assert!(app.source().is_none(), "the command is held");
        assert_eq!(h.studio.held_step(), Some("Opening invented.map"));
        // The notice draws, and the command has still not run.
        h.frames(&mut app, 1).unwrap();
        assert!(app.source().is_none());
        assert!(
            h.studio.states.iter().any(|s| {
                s.window == "##status-row"
                    && s.kind == Kind::Loading
                    && s.text == "Opening invented.map"
            }),
            "{:?}",
            h.studio.states
        );
        // The next frame runs it.
        h.frames(&mut app, 1).unwrap();
        assert!(app.source().is_some());
        assert_eq!(h.studio.held_step(), None);
    }

    /// Tooltips in `ui.rs`, `ui/`, `fields.rs` and `fields/` are one line
    /// in plain words: no line break in the text, no full stop at its
    /// end, and short enough to read at a glance. Help that needs more is
    /// behind a **?** (`ui::kit::words::help`). Data, one value a line (a path,
    /// then what it holds), goes through `crate::ui::kit::tips::tooltip_data`, which this
    /// leaves alone.
    #[test]
    fn tooltips_are_one_plain_line() {
        /// The longest tooltip, in characters.
        const LIMIT: usize = 90;
        fn literals(args: &str) -> Vec<String> {
            let mut out = Vec::new();
            let mut chars = args.chars();
            while let Some(c) = chars.next() {
                if c != '"' {
                    continue;
                }
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => {
                            text.push('\\');
                            text.extend(chars.next());
                        }
                        c => text.push(c),
                    }
                }
                out.push(text);
            }
            out
        }
        fn check(file: &Path, found: &mut Vec<String>) {
            if file.is_dir() {
                for entry in file.read_dir().unwrap() {
                    check(&entry.unwrap().path(), found);
                }
                return;
            }
            if file.extension().and_then(|e| e.to_str()) != Some("rs") {
                return;
            }
            let source = std::fs::read_to_string(file).unwrap();
            let code = crate::source_scan::code(&source);
            for call in ["tips::now(", "tips::on_last(", "tips::says(", "tips::told(", "tips::says_key(", "tips::told_key("] {
                for (at, _) in code.match_indices(call) {
                    // The call's arguments, to its closing bracket.
                    let rest = &source[at + call.len()..];
                    let mut depth = 1;
                    let mut end = rest.len();
                    for (i, c) in code[at + call.len()..].char_indices() {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => {}
                        }
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    for text in literals(&rest[..end]) {
                        // A literal continued over lines: the break and
                        // the indent after it are not in the text.
                        let text = text
                            .split("\\\n")
                            .map(str::trim_start)
                            .collect::<String>();
                        let where_ = format!("{}: tooltip {text:?}", file.display());
                        if text.contains("\\n") {
                            found.push(format!("{where_} has a line break"));
                        }
                        if text.ends_with('.') && !text.ends_with("...") {
                            found.push(format!("{where_} ends in a full stop"));
                        }
                        if text.chars().count() > LIMIT {
                            found.push(format!("{where_} is over {LIMIT} characters"));
                        }
                    }
                }
            }
        }

        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for part in ["ui.rs", "ui", "fields.rs", "fields"] {
            check(&src.join(part), &mut found);
        }
        found.sort();
        assert!(found.is_empty(), "{} tooltips are not one plain line:\n{}", found.len(), found.join("\n"));
    }

    fn headless() -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
        headless_sized([1280.0, 800.0])
    }

    /// Tall enough that the Tags tree's last group (`weap`) opens above
    /// the Game panel docked under the left column.
    fn tags_headless() -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
        headless_sized([1280.0, 1100.0])
    }

    fn headless_sized(size: [f32; 2]) -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        match Headless::new(size, 1.0) {
            Ok(h) => Some((turn, h)),
            Err(e) => {
                eprintln!("skipping: {e}");
                None
            }
        }
    }

    /// An invented tags tree for the browser: the maps `example` (the
    /// fixture's own name) and `other` share a rifle and each hold their
    /// own bitmap named `objects\\pixels` (a variant of it), and a local
    /// package `kit-test` edits the rifle. Placeholder bytes: the browser
    /// never decodes them.
    pub(super) fn browser_tree(data: &std::path::Path) -> std::path::PathBuf {
        use map::FourCC;
        use tags::repo::store::Manifest;
        use tags::repo::{TagKey, TagRepo};
        let mut repo = TagRepo::create(data.join("tags")).unwrap();
        let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
        let place = |repo: &TagRepo, k: &TagKey, v: Option<&str>| {
            let p = repo.path_of(k, v);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"placeholder").unwrap();
        };
        let rifle = key(b"weap", "objects\\weapons\\rifle");
        let pixels = key(b"bitm", "objects\\pixels");
        let (se, so) = (key(b"scnr", "scenarios\\example"), key(b"scnr", "scenarios\\other"));
        for k in [&rifle, &pixels, &se, &so] {
            place(&repo, k, None);
        }
        place(&repo, &pixels, Some("v2"));
        for (map, scenario, variant) in [("example", &se, None), ("other", &so, Some("v2"))] {
            repo.put_manifest(
                &Manifest {
                    map: map.to_owned(),
                    name: map.to_owned(),
                    scenario: Some(scenario.clone()),
                    tags: vec![
                        (rifle.clone(), None),
                        (pixels.clone(), variant.map(str::to_owned)),
                        (scenario.clone(), None),
                    ],
                    ..Default::default()
                },
                b"header",
            )
            .unwrap();
        }
        let pkg = data.join("packages/kit-test");
        std::fs::create_dir_all(pkg.join("edits")).unwrap();
        std::fs::write(
            pkg.join("package.toml"),
            "[package]\nformat = 1\nid = \"kit-test\"\nname = \"Kit test\"\nspace = \"kit-test-00000001\"\n\n[[item]]\nkind = \"edits\"\nsource = \"edits/kit.yaml\"\n",
        )
        .unwrap();
        std::fs::write(
            pkg.join("edits/kit.yaml"),
            "- tag: 'weap:objects\\weapons\\rifle'\n  set:\n    - {path: x, value: 1}\n",
        )
        .unwrap();
        pkg
    }

    /// The rows shown, bar the baked packages' own tags (the Pogo Stick's
    /// weapons are in every tree), sorted.
    fn shown(h: &Headless) -> Vec<String> {
        let mut v = h.studio.library.shown();
        v.retain(|row| !row.contains("\\multiplayer\\pogo\\"));
        v.sort();
        v
    }

    /// The tag tree holds the invented tree's tags on the Repository (one
    /// for a shared tag, one for a tag the maps hold differently). Words in
    /// folder order (In folders) keep the tree to the matches with their
    /// folders open, and clearing them gives back the folders; by default,
    /// and by class, they list ranked hits flat. A click opens the result
    /// as fields, and Go to the open tag opens its folders in the tree and
    /// selects it.
    #[test]
    fn the_library_lists_the_tree_and_a_click_hops_to_a_row() {
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = headless_sized([1280.0, 1100.0]) else { return };
        let t = crate::app::map_cards_tests::Temp::new("library-panel");
        let data = t.0.join("data");
        browser_tree(&data);
        let mut app = App::new();
        app.set_data_root(data);
        app.start_index();
        app.wait_index();
        // Nothing is open, so Home is in front, with the Library
        // beside it only while it is asked for.
        app.show_library(None);
        h.frames(&mut app, 4).unwrap();
        h.scene.find("win:pane-home-library").unwrap();
        assert_eq!(
            shown(&h),
            [
                "tag:bitm:objects\\pixels",
                "tag:scnr:scenarios\\example",
                "tag:scnr:scenarios\\other",
                "tag:weap:objects\\weapons\\rifle",
            ]
        );
        let row = "##lib-here-tag:weap:objects\\weapons\\rifle";
        let result = "###library-result-tag:weap:objects\\weapons\\rifle";
        // A search lists its matches flat by default: no folder rows.
        h.step(&mut app, &Step::Click("##library-text-here".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Type("rif".into())).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(shown(&h), ["tag:weap:objects\\weapons\\rifle"]);
        assert!(h.scene.items.iter().any(|i| i.label.contains(result)), "the flat result is drawn");
        assert!(!h.scene.items.iter().any(|i| i.label.contains("##lib-here-dir-objects")), "no folder rows");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Backspace, 3)).unwrap();
        h.frames(&mut app, 3).unwrap();
        // In folders, a partial name keeps the tree to its
        // match, the match's folders open; clearing it gives back the
        // closed folders.
        app.frame.tags_home.search_tree = true;
        assert!(!h.studio.library.is_open("objects"));
        assert!(!h.scene.items.iter().any(|i| i.label.contains(row)));
        h.step(&mut app, &Step::Click("##library-text-here".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Type("rif".into())).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(shown(&h), ["tag:weap:objects\\weapons\\rifle"]);
        assert!(h.studio.library.is_open("objects") && h.studio.library.is_open("objects\\weapons"));
        assert!(h.scene.items.iter().any(|i| i.label.contains(row)), "the match is drawn in the tree");
        assert!(!h.scene.items.iter().any(|i| i.label.contains("##lib-here-dir-scenarios")), "no match under it");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Backspace, 3)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(shown(&h).len(), 4);
        assert!(!h.studio.library.is_open("objects"), "the user's folders come back");
        // By class, a search lists the ranked results instead.
        app.frame.tags_home.by_type = true;
        h.step(&mut app, &Step::Click("##library-text-here".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Type("rif".into())).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(shown(&h), ["tag:weap:objects\\weapons\\rifle"]);
        assert!(!h.studio.library.is_open("objects"));
        assert!(h.scene.items.iter().any(|i| i.label.contains(result)), "the result is drawn");
        h.step(&mut app, &Step::Click(result.into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        let link = app.frame.chain.current().expect("a link in front");
        assert_eq!(link.address.to_string(), "tag:weap:objects\\weapons\\rifle");
        assert_eq!(link.scope, crate::app::frame::Scope::Everywhere);
        // A plain click opens the primary editor. Here that editor is the field form.
        assert_eq!(link.lens, "primary");
        // The filter's menu goes to the open tag, from any page.
        app.dispatch(Action::ShowHome);
        app.show_library(None);
        h.frames(&mut app, 4).unwrap();
        h.step(&mut app, &Step::Click("##library-filter".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Click("###menu-library-reveal".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(!app.frame.tags_home.by_type, "the tree it reveals in is by folder");
        assert!(h.studio.library.is_open("objects") && h.studio.library.is_open("objects\\weapons"));
        assert!(h.scene.items.iter().any(|i| i.label.contains(row)), "the tree row is drawn");
    }

    /// The Problems panel lists the rows it was given, and a double-click
    /// on a row opens what it is about: the tool of a HUD finding, and the
    /// package of a package finding in the browser. Skipped without a wgpu
    /// adapter.
    #[test]
    fn the_problems_panel_lists_rows_and_a_double_click_opens_them() {
        use crate::api::checks::Severity;
        use crate::app::problems::{Problem, Problems, SOURCES};
        use crate::script::{Button, Step};
        let Some((_turn, mut h)) = headless_sized([1280.0, 1100.0]) else { return };
        let t = crate::app::map_cards_tests::Temp::new("problems-panel");
        let data = t.0.join("data");
        browser_tree(&data);
        let mut app = App::new();
        app.set_data_root(data);
        let row = |source: &'static str, message: &str| Problem {
            source,
            area: source.to_owned(),
            code: format!("{source}.invented"),
            severity: Severity::Error,
            message: message.to_owned(),
            target: String::new(),
            path: None,
            asset: None,
            tool: None,
            field: None,
            at: None,
        };
        let hud = Problem {
            tool: Some(crate::ToolKind::Hud),
            ..row("hud", "a HUD finding")
        };
        let package = Problem {
            asset: Some("item:pogo:0".into()),
            ..row("package", "a package finding")
        };
        app.problems.merge(
            Problems {
                rows: vec![package, hud],
                ..Default::default()
            },
            &SOURCES,
        );
        app.frame.drawer = Some(crate::app::frame::Drawer::Problems);
        // Tall enough to show a row.
        app.frame.widths.drawer = Some(360.0);
        h.frames(&mut app, 6).unwrap();
        assert_eq!(h.studio.problems.shown, [0, 1]);
        // The list is worst first, then by source: the HUD's row is first.
        h.step(&mut app, &Step::Click("###problem-0".into(), Button::Double))
            .unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.tool, crate::ToolKind::Hud);
        // Past the double-click time: the rows moved a few points, and a
        // click this soon after would count as the third.
        h.frames(&mut app, 30).unwrap();
        h.step(&mut app, &Step::Click("###problem-1".into(), Button::Double))
            .unwrap();
        h.frames(&mut app, 3).unwrap();
        // A package finding names its item: the Library holds tags only. The
        // package is one of the game's own, which every build has.
        assert!(app.problems.reveal.is_none());
        assert_eq!(app.front_doc(), Some(crate::app::Doc::Package), "{}", h.account(&app, "###problem-1"));
        assert_eq!(app.package_document.id(), Some("pogo"));
    }

    /// New from this with no edit target makes the copy in Unsorted
    /// (`scratch`) without asking, and opens it.
    #[test]
    fn new_from_this_with_no_edit_target_copies_into_unsorted() {
        let t = crate::app::map_cards_tests::Temp::new("browser-copy");
        let data = t.0.join("data");
        browser_tree(&data);
        let pkg = data.join("packages/scratch");
        let mut app = App::new();
        app.set_data_root(data);
        app.dispatch(Action::CreateAsset(crate::app::assets::CreateAsset::Copy {
            asset: "tag:weap:objects\\weapons\\rifle".into(),
            to: None,
        }));
        assert!(app.edits.picker.is_none(), "nothing asks");
        let doc = app.front_doc().unwrap();
        assert!(matches!(doc, crate::app::Doc::SourceAsset(_)));
        assert_eq!(app.doc_asset(doc).as_deref(), Some("tag:weap:halo2\\user\\unsorted-00000001\\objects\\weapons\\rifle_copy"));
        let like = pkg.join("tags/objects/weapons/rifle_copy.weap.yaml");
        assert_eq!(
            std::fs::read_to_string(like).unwrap(),
            "like: 'weap:objects\\weapons\\rifle'\n"
        );
        let manifest = std::fs::read_to_string(pkg.join("package.toml")).unwrap();
        assert!(manifest.contains("rifle_copy"), "{manifest}");
        // A tag the tree lacks is a refusal in the log, not a file.
        let before = app.log().len();
        app.dispatch(Action::CreateAsset(crate::app::assets::CreateAsset::Copy {
            asset: "tag:weap:objects\\nothing".into(),
            to: None,
        }));
        assert!(app.log().len() > before);
        assert!(!pkg.join("tags/objects/nothing_copy.weap.yaml").exists());
    }
}
