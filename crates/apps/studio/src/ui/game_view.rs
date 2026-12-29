//! The Game panel's picture: the paired game's own frames, drawn above the
//! session controls (docs/apps/studio/game-view.md, "The connected game's
//! picture"). A surface frame is the game's shared surface itself, opened
//! as a texture once per pair and drawn with no copy; a ring frame is
//! uploaded to a texture of the panel's own (`play::picture`).
//!
//! With a pose Studio sent (the Placed and Free cams), the picture is the
//! World's one editing surface: `ViewportView::draw` draws every overlay
//! over it with the displayed frame's camera and runs every tool's input on it while
//! the game does not hold the input (docs/apps/studio/game-view.md,
//! "Editing in the panel"). An armed Forge
//! palette item is one of those tools; without a pose (Player, or an
//! attached game) its ray comes from the game's camera sample for the
//! displayed frame instead.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use input::bindings::MouseButton as PadMouse;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::Camera;

use crate::app::App;
use crate::play::camera::Mode;
use crate::play::input::{Frame, PadSample};
use crate::play::picture::{Frame as PictureFrame, OwnFrame, Picture, State, Stats, SurfaceFrame, SurfacePair};
use crate::play::possession;
use crate::theme;
use crate::ui::kit::{card::picture, feedback::{self, PictureNotice}, layout::{Area, Stick}, tips, touch};
use crate::viewport::{GizmoSurface, Gpu, Pointer, Press, ViewportView, World};

struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    size: (u32, u32),
    /// The frame's `rev` last uploaded.
    rev: u64,
    /// The picture ([`Picture::serial`]) the texture holds frames of.
    serial: u64,
}

/// The three textures imported for one surface generation.
struct SurfaceTextures {
    serial: u64,
    pair: std::sync::Arc<SurfacePair>,
    ids: [ExternalTextureId; 3],
    _textures: [wgpu::Texture; 3],
}

/// The texture of a level ick drew itself, which its renderer keeps: only
/// its id is this panel's.
struct OwnTexture {
    serial: u64,
    texture: wgpu::Texture,
    id: ExternalTextureId,
}

/// The picture's UI-only state.
#[derive(Default)]
pub struct GameViewUi {
    wait: FrameWait,
    texture: Option<Texture>,
    surface: Option<SurfaceTextures>,
    own: Option<OwnTexture>,
    /// What the last frame said about the feed.
    pub line: String,
    /// The frame (`rev`, size) the texture holds.
    pub uploaded: Option<(u64, [u32; 2])>,
    /// The texture that frame is in.
    last: Option<TextureId>,
    /// The VR section's eye capture (`play::vr::Shot`).
    vr: Option<Texture>,
}

/// One measurement for both the launch and later resize requests.
pub(super) fn pane(ui: &Ui) -> ([f32; 2], [u32; 2]) {
    let room = ui.content_region_avail().map(|side| side.max(1.0));
    let scale = ui.io().display_framebuffer_scale();
    (room, std::array::from_fn(|i| (room[i] * scale[i]).round() as u32))
}

/// Keep a fitted game frame centred, or use the whole pane.
pub(super) fn fitted_area(pane: Area, size: [f32; 2]) -> Area {
    if size == pane.size() {
        pane
    } else {
        pane.stick(Stick::Centre, size)
    }
}

pub(super) fn picture_rect(area: Area) -> [f32; 4] {
    let ([x, y], _) = area.corners();
    let [w, h] = area.size();
    [x, y, w, h]
}

pub(super) fn waiting(ui: &Ui, area: Area, line: &str) {
    feedback::picture_notice(ui, picture_rect(area), line, PictureNotice::Waiting);
}

impl GameViewUi {
    /// Run before drawing, even with World hidden. The renderer keeps a
    /// reference of its own to every registered GPU texture. Dropping only
    /// the panel's handle would keep all three surfaces alive after Stop.
    pub(super) fn retain_feed(&mut self, picture: Option<&Picture>, gpu: &mut Gpu<'_>) {
        let serial = picture.map(Picture::serial);
        let surface_frame = picture.and_then(Picture::frame).map(|f| f.surface.is_some());
        if self.surface.as_ref().is_some_and(|s| Some(s.serial) != serial || surface_frame == Some(false))
            && let Some(old) = self.surface.take()
        {
            for id in old.ids {
                gpu.retire(id);
            }
            self.uploaded = None;
        }
        if self.texture.as_ref().is_some_and(|t| Some(t.serial) != serial || surface_frame == Some(true))
            && let Some(old) = self.texture.take()
        {
            gpu.retire(old.id);
            self.uploaded = None;
        }
        if self.own.as_ref().is_some_and(|t| Some(t.serial) != serial)
            && let Some(old) = self.own.take()
        {
            gpu.retire(old.id);
            self.uploaded = None;
        }
    }

    /// Draws the picture, or its loading or failure state.
    /// `viewport` lends the picture its tools, its gizmo and its settings.
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        play: &crate::play::Play,
        cancel: bool,
        actions: &mut Vec<crate::app::Action>,
    ) {
        let now = Instant::now();
        let (room, pane_px) = pane(ui);
        let pane = Area::here(ui, room);
        let screen = app.xbox_picture();
        let pane_px = screen.unwrap_or(pane_px);
        let still = intentionally_still(app, play);
        let Some(picture) = app.pairing.picture.as_mut() else {
            self.line.clear();
            viewport.hide_surface();
            return;
        };
        picture.show(now);
        picture.poll(now);
        let stats = picture.stats(now);
        self.line = self.frame_line(picture.serial(), &stats, still, play.game_load(), now);
        match &stats.state {
            State::Failed(why) => {
                viewport.hide_surface();
                crate::ui::kit::feedback::empty(ui, "world-picture-failed", crate::ui::kit::icon::Icon::Warning,
                    "The game's picture did not open", &crate::plain::said(why), None, room);
                self.line.clear();
                return;
            }
            State::Connecting => {
                viewport.hide_surface();
                waiting(ui, pane, &self.line);
                self.line.clear();
                return;
            }
            _ => {}
        }
        let texture = self.upload(picture, gpu);
        if let Some(texture) = texture {
            let frame = picture.frame().expect("uploaded frame");
            let (w, h) = (frame.width, frame.height);
            // What drew the frame: copied out, so the frame's borrow of the
            // picture ends here.
            let drawn_cam = frame.camera;
            // Ask for the pane's pixels even while fitting an old frame.
            // The bars change as frames arrive, without feeding back into
            // the resize request or cutting off the HUD. A frame of another
            // shape is shown whole: it is never stretched and never cut.
            use crate::play::pane_size;
            app.pairing.pane.want(Some(pane_px), now);
            let size = pane_size::letterbox(room, [w, h]);
            app.frame.world.drawn = Some(pane_size::Drawn::cropped(pane_px, [w, h], pane_size::WHOLE));
            if size != room {
                let (min, max) = pane.corners();
                picture::frame(ui, [min, max], theme::PICTURE_BACKING, None);
            }
            let view = fitted_area(pane, size);
            if view.draw(ui, |view| {
                let (origin, _) = view.corners();
                let size = view.size();
                let aspect = size[0] / size[1];
                let tip = (!viewport.on_handle()).then(|| picture_tip(app, true));
                draw_picture(ui, texture, view, pane_size::WHOLE, tip);
                let hovered = ui.is_item_hovered();
                let mouse = ui.io().mouse_pos();
                let uv = if hovered {
                    [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]]
                } else {
                    [0.5, 0.5]
                };
                // The overlays and the tools draw and pick with the camera
                // the frame was drawn from.
                let camera = app.pairing.view.drawn().map(|pose| picture_camera(pose, drawn_cam, [w, h], pane_size::WHOLE));
                let pointer = camera.map(|camera| Pointer::at(camera, uv, aspect))
                    .or_else(|| sampled_pointer(app, stats.tick, uv, aspect).ok());
                app.tool_options.shown = Some(crate::viewport::placing::ViewportSample {
                    pixels: pane_px,
                    eye: pointer.map(|p| p.camera.eye()),
                    hit: pointer.filter(|_| hovered && app.tool_options.readout)
                        .and_then(|p| app.session.surface_hit(&p.ray)),
                });
                let before = *app.session.camera();
                let drew = !input_with_camera(ui, app, hovered, origin, size, camera.as_ref())
                    && edit(ui, app, gpu, viewport, origin, size, hovered, stats.tick, camera, cancel, actions);
                if drew && before != *app.session.camera() && (viewport.steering() || ui.io().mouse_wheel() != 0.) {
                    play.camera_moved(app);
                }
                if !drew {
                    viewport.hide_surface();
                }
            }).is_none() {
                if app.pairing.input.captured() {
                    let (origin, _) = view.corners();
                    play_input(ui, app, false, origin, view.size());
                }
                viewport.hide_surface();
            }
        } else {
            viewport.hide_surface();
            if stats.frames == 0 {
                crate::ui::states::loading_step(ui, "Waiting for the game's first frame");
            }
        }
    }

    /// The open level's picture, drawn by ick for this very frame from the
    /// session's camera as it is now (`play::level_view`), with the tools and
    /// the overlays over the same camera. What they do to the camera is the
    /// next frame's. Returns the size drawn once there is a frame.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_level(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        play: &crate::play::Play,
        cancel: bool,
        actions: &mut Vec<crate::app::Action>,
    ) -> Option<[f32; 2]> {
        use crate::play::pane_size;
        let (size, pane_px) = pane(ui);
        let view = Area::here(ui, size);
        let camera = *app.session.camera();
        let now = Instant::now();
        app.pairing.level_view.draw_from(&camera, pane_px, now);
        // A game at rest behind it has the pane's shape already when Play
        // shows it, and picks by the same fractions until then.
        app.pairing.pane.want(Some(app.xbox_picture().unwrap_or(pane_px)), now);
        // The VR page's lenses are out of a rebuilt renderer's a frame or two
        // after the page.
        let picture = app.pairing.level_view.picture().filter(|_| app.pairing.level_view.by_camera())?;
        let texture = self.upload(picture, gpu)?;
        let frame = picture.frame()?;
        let (w, h, drawn_cam) = (frame.width, frame.height, frame.camera);
        let crop = pane_size::cover(size, [w, h]);
        app.frame.world.drawn = Some(pane_size::Drawn::cropped(pane_px, [w, h], crop));
        let (origin, _) = view.corners();
        let aspect = size[0] / size[1];
        view.draw(ui, |view| {
            let tip = (!viewport.on_handle()).then(|| picture_tip(app, false));
            draw_picture(ui, texture, view, crop, tip);
            if app.pairing.input.captured() {
                viewport.hide_surface();
                return Some(size);
            }
            let hovered = ui.is_item_hovered();
            let Some(pose) = crate::play::camera::Pose::of(app.session.camera(), aspect) else { return Some(size) };
            let camera = picture_camera(pose, drawn_cam, [w, h], crop);
            let mouse = ui.io().mouse_pos();
            let uv = if hovered {
                [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]]
            } else {
                [0.5, 0.5]
            };
            let pointer = Pointer::at(camera, uv, aspect);
            app.tool_options.shown = Some(crate::viewport::placing::ViewportSample {
                pixels: pane_px,
                eye: Some(pointer.camera.eye()),
                hit: (hovered && app.tool_options.readout).then(|| app.session.surface_hit(&pointer.ray)).flatten(),
            });
            let before = *app.session.camera();
            // A game behind this picture may already draw the marks and the
            // gizmo in its own: here they are Studio's.
            let world = World { origin, size, camera, steer: true, cancel, marks_by_game: false, gizmo_by_game: false };
            let mut asked = Vec::new();
            let edge = app.pairing.inspect.on && hovered && !ui.io().key_shift()
                && ui.is_mouse_clicked(MouseButton::Left)
                && super::inspect::click_edge(app, view, &camera, mouse);
            if !edge {
                viewport.draw(ui, app, gpu, &world, &mut asked);
            }
            if app.pairing.inspect.on {
                super::inspect::overlay(ui, app, view, Some(&camera));
            }
            actions.extend(crate::viewport::action::queued(asked));
            if before != *app.session.camera() {
                // A game at rest follows, so Play takes over from the same
                // place, and so does a renderer in another process.
                let camera = *app.session.camera();
                app.pairing.level_view.look_from(&camera, Instant::now());
                play.camera_moved(app);
            }
            Some(size)
        }).flatten()
    }

    /// The newest eye capture as a texture, uploaded when its `rev` changes.
    pub fn vr_shot(&mut self, shot: &crate::play::vr::Shot, gpu: &mut Gpu<'_>) -> Option<dear_imgui_rs::TextureId> {
        let size = (shot.size[0], shot.size[1]);
        if size.0 == 0 || size.1 == 0 || shot.rgba.len() != (size.0 * size.1 * 4) as usize {
            return None;
        }
        if self.vr.as_ref().is_none_or(|t| t.size != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vr eyes"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let id = match self.vr.as_ref().map(|t| t.id) {
                Some(id) => gpu.renderer.update_external_texture(id, &view).map(|()| id),
                None => gpu.renderer.register_external_texture(&view),
            };
            let id = match id {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("vr eyes texture: {e}");
                    return None;
                }
            };
            self.vr = Some(Texture { texture, id, size, rev: u64::MAX, serial: 0 });
        }
        let t = self.vr.as_mut()?;
        if t.rev != shot.rev {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &t.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &shot.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * size.0), rows_per_image: Some(size.1) },
                wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            );
            t.rev = shot.rev;
        }
        Some(t.id.texture_id())
    }

    pub(super) fn upload(&mut self, picture: &Picture, gpu: &mut Gpu<'_>) -> Option<dear_imgui_rs::TextureId> {
        let frame = picture.frame()?;
        let size = (frame.width, frame.height);
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        if let Some(surface) = &frame.surface {
            return self.surface_texture(picture, frame, surface, gpu);
        }
        if let Some(own) = &frame.own {
            return self.own_texture(picture, frame, own, gpu);
        }
        if self.texture.as_ref().is_none_or(|t| t.size != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("game picture"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            // A new size keeps the registered id and swaps its view.
            let id = match self.texture.as_ref().map(|t| t.id) {
                Some(id) => gpu.renderer.update_external_texture(id, &view).map(|()| id),
                None => gpu.renderer.register_external_texture(&view),
            };
            let id = match id {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("game picture texture: {e}");
                    return None;
                }
            };
            self.texture = Some(Texture {
                texture,
                id,
                size,
                rev: 0,
                serial: picture.serial(),
            });
        }
        let t = self.texture.as_mut()?;
        if t.rev != frame.rev || t.serial != picture.serial() {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &t.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size.0),
                    rows_per_image: Some(size.1),
                },
                wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
            );
            t.rev = frame.rev;
            t.serial = picture.serial();
        }
        self.uploaded = Some((t.rev, [size.0, size.1]));
        self.last = Some(t.id.texture_id());
        self.last
    }

    /// The texture of a level ick drew itself, sampled as it is: the frame in
    /// it was submitted before the one that shows it.
    fn own_texture(
        &mut self,
        picture: &Picture,
        frame: &PictureFrame,
        own: &OwnFrame,
        gpu: &mut Gpu<'_>,
    ) -> Option<TextureId> {
        if own.ctx.device != *gpu.device {
            // Drawn before the window had this device: the next is on it.
            return None;
        }
        if self.own.as_ref().is_none_or(|had| had.texture != own.texture) {
            let view = own.texture.create_view(&Default::default());
            let id = match self.own.as_ref().map(|had| had.id) {
                Some(id) => gpu.renderer.update_external_texture(id, &view).map(|()| id),
                None => gpu.renderer.register_external_texture(&view),
            };
            match id {
                Ok(id) => self.own = Some(OwnTexture { serial: picture.serial(), texture: own.texture.clone(), id }),
                Err(e) => {
                    eprintln!("the level's texture: {e}");
                    return None;
                }
            }
        }
        let own = self.own.as_mut()?;
        own.serial = picture.serial();
        self.uploaded = Some((frame.rev, [frame.width, frame.height]));
        self.last = Some(own.id.texture_id());
        self.last
    }

    /// A surface frame's texture: its pair opened as two textures once
    /// (per picture and pair), the frame's slot drawn. A surface Metal
    /// refuses is told to the picture, which opens the ring instead.
    fn surface_texture(
        &mut self,
        picture: &Picture,
        frame: &PictureFrame,
        surface: &SurfaceFrame,
        gpu: &mut Gpu<'_>,
    ) -> Option<dear_imgui_rs::TextureId> {
        let fresh = self
            .surface
            .as_ref()
            .is_some_and(|s| s.serial == picture.serial() && std::sync::Arc::ptr_eq(&s.pair, &surface.pair));
        if !fresh {
            let textures = match surface_textures(&surface.pair, gpu.device) {
                Ok(t) => t,
                Err(why) => {
                    picture.import_failed(why);
                    return None;
                }
            };
            let views = textures.each_ref().map(|t| t.create_view(&Default::default()));
            let old = self.surface.take().map(|s| s.ids);
            let mut ids = Vec::with_capacity(3);
            for (i, view) in views.iter().enumerate() {
                let id = match old {
                    Some(old) => gpu.renderer.update_external_texture(old[i], view).map(|()| old[i]),
                    None => gpu.renderer.register_external_texture(view),
                };
                match id {
                    Ok(id) => ids.push(id),
                    Err(e) => {
                        // A partially updated set must leave no IDs behind.
                        let registered = old.as_ref().map_or(ids.as_slice(), |a| a.as_slice());
                        for &registered_id in registered {
                            gpu.retire(registered_id);
                        }
                        picture.import_failed(format!("registering the game's surface: {e}"));
                        return None;
                    }
                }
            }
            self.surface = Some(SurfaceTextures {
                serial: picture.serial(),
                pair: std::sync::Arc::clone(&surface.pair),
                ids: [ids[0], ids[1], ids[2]],
                _textures: textures,
            });
        }
        let s = self.surface.as_ref()?;
        self.uploaded = Some((frame.rev, [frame.width, frame.height]));
        self.last = Some(s.ids[surface.slot].texture_id());
        self.last
    }

    /// The frame it drew last and its size, while its texture is there: for
    /// a page that shows the picture as it was and asks for no more.
    pub(super) fn last_picture(&self) -> Option<(TextureId, [u32; 2])> {
        self.last.zip(self.uploaded.map(|(_, size)| size))
    }
}

/// The pair's surfaces as textures Studio samples.
#[cfg(any(target_os = "macos", windows))]
fn surface_textures(pair: &SurfacePair, device: &wgpu::Device) -> Result<[wgpu::Texture; 3], String> {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING;
    Ok([
        pair.surfaces[0].texture(device, "game picture surface 0", usage)?,
        pair.surfaces[1].texture(device, "game picture surface 1", usage)?,
        pair.surfaces[2].texture(device, "game picture surface 2", usage)?,
    ])
}

#[cfg(not(any(target_os = "macos", windows)))]
fn surface_textures(_: &SurfacePair, _: &wgpu::Device) -> Result<[wgpu::Texture; 3], String> {
    Err("no surface can be shared on this system".into())
}

/// Only a press that would actually take the controls should offer to play.
fn click_plays(app: &App) -> bool {
    app.pairing.view.mode() == Mode::Player
        && !app.pairing.input.captured()
        && !app.pairing.inspect.on
        && !palette_on_game(app)
}

pub(super) fn picture_tip(app: &App, feeds_game: bool) -> tips::Tip<'static> {
    if app.pairing.input.captured() {
        tips::Tip::new("Game", "Escape gives ick the mouse and keys back")
    } else if app.pairing.inspect.on {
        tips::Tip::new("Inspect", "Click to inspect what is under the pointer")
    } else if feeds_game && click_plays(app) {
        let help = match app.pairing.link.as_deref() {
            Some(link) if link.own.is_some() && link.can_stop => {
                "Click the picture to play. Esc gives ick the keys. F6 switches Edit and Play. Shift F5 stops."
            }
            Some(link) if link.paired && !link.lab_read_only && link.own.is_none() => {
                "Click the picture to play. Esc gives ick the keys. F6 pauses or resumes."
            }
            _ => "Click the picture to play. Esc gives ick the keys.",
        };
        tips::Tip::new("Game", help)
    } else {
        tips::Tip::new("World", "Use the selected tool in the picture")
    }
}

/// A picture filling `area`: the frame's part `uv` (`pane_size::cover`), as
/// one item the pointer hovers. With no `tip` the pointer is on a handle in
/// it (`ViewportView::on_handle`), and it is no part of its own: a handle
/// takes no press while anything else is under the pointer.
pub(super) fn draw_picture(ui: &Ui, texture: TextureId, area: Area, uv: [f32; 4], tip: Option<tips::Tip<'_>>) {
    let size = area.size();
    let (origin, end) = area.corners();
    picture_item(ui, size, tip);
    picture::part(ui, texture, [origin, end], [[uv[0], uv[1]], [uv[2], uv[3]]], theme::IMAGE);
}

/// The item of [`draw_picture`].
fn picture_item(ui: &Ui, size: [f32; 2], tip: Option<tips::Tip<'_>>) {
    match tip {
        Some(tip) => _ = touch::aside(ui, || touch::touch(ui, "##game-view-picture", size, &tip)),
        None => ui.dummy(size),
    }
}

/// The keys the captured panel reads, by the W3C `code` the game's bindings
/// use. Escape is not here (it releases) and neither are the Cmd keys.
const KEYS: &[(Key, &str)] = &[
    (Key::A, "KeyA"), (Key::B, "KeyB"), (Key::C, "KeyC"), (Key::D, "KeyD"),
    (Key::E, "KeyE"), (Key::F, "KeyF"), (Key::G, "KeyG"), (Key::H, "KeyH"),
    (Key::I, "KeyI"), (Key::J, "KeyJ"), (Key::K, "KeyK"), (Key::L, "KeyL"),
    (Key::M, "KeyM"), (Key::N, "KeyN"), (Key::O, "KeyO"), (Key::P, "KeyP"),
    (Key::Q, "KeyQ"), (Key::R, "KeyR"), (Key::S, "KeyS"), (Key::T, "KeyT"),
    (Key::U, "KeyU"), (Key::V, "KeyV"), (Key::W, "KeyW"), (Key::X, "KeyX"),
    (Key::Y, "KeyY"), (Key::Z, "KeyZ"),
    (Key::Key0, "Digit0"), (Key::Key1, "Digit1"), (Key::Key2, "Digit2"),
    (Key::Key3, "Digit3"), (Key::Key4, "Digit4"), (Key::Key5, "Digit5"),
    (Key::Key6, "Digit6"), (Key::Key7, "Digit7"), (Key::Key8, "Digit8"),
    (Key::Key9, "Digit9"),
    (Key::Space, "Space"), (Key::Enter, "Enter"), (Key::Tab, "Tab"),
    (Key::Backspace, "Backspace"),
    (Key::UpArrow, "ArrowUp"), (Key::DownArrow, "ArrowDown"),
    (Key::LeftArrow, "ArrowLeft"), (Key::RightArrow, "ArrowRight"),
    (Key::LeftShift, "ShiftLeft"), (Key::RightShift, "ShiftRight"),
    (Key::LeftCtrl, "ControlLeft"), (Key::RightCtrl, "ControlRight"),
    (Key::LeftAlt, "AltLeft"), (Key::RightAlt, "AltRight"),
    (Key::Comma, "Comma"), (Key::Period, "Period"), (Key::Slash, "Slash"),
    (Key::Semicolon, "Semicolon"), (Key::Apostrophe, "Quote"),
    (Key::LeftBracket, "BracketLeft"), (Key::RightBracket, "BracketRight"),
    (Key::Backslash, "Backslash"), (Key::Minus, "Minus"), (Key::Equal, "Equal"),
    (Key::GraveAccent, "Backquote"),
];

/// The devices this frame, for `play::input`. The controller is not Dear
/// ImGui's: [`crate::pads::held`] has how far its sticks are over.
fn sample(ui: &Ui) -> Frame {
    let io = ui.io();
    let down = |k: Key| ui.is_key_down(k);
    let mouse = [
        (MouseButton::Left, PadMouse::Left),
        (MouseButton::Right, PadMouse::Right),
        (MouseButton::Middle, PadMouse::Middle),
        (MouseButton::Extra1, PadMouse::Back),
        (MouseButton::Extra2, PadMouse::Forward),
    ];
    let delta = io.mouse_delta();
    Frame {
        keys: KEYS.iter().filter(|(k, _)| down(*k)).map(|(_, name)| *name).collect(),
        mouse: mouse.iter().filter(|(b, _)| ui.is_mouse_down(*b)).map(|(_, m)| *m).collect(),
        look: (f64::from(delta[0]), f64::from(delta[1])),
        pad: PadSample::of(&crate::pads::held()),
    }
}

/// Playing in the picture (docs/apps/studio/game-view.md, "Input"). While the
/// panel holds the input it feeds the devices. Escape gives back a vehicle
/// or a character that was taken over (`play::possession`), and with none
/// releases, as losing the window's focus does; released, a click on a
/// Player picture (which has no pose to edit from) captures. Start on a
/// controller, which the game never gets, takes over and gives back. Returns
/// true when the input is held, so the picture is not also edited.
pub(super) fn play_input(ui: &Ui, app: &mut App, hovered: bool, origin: [f32; 2], size: [f32; 2]) -> bool {
    input_with_camera(ui, app, hovered, origin, size, None)
}

fn input_with_camera(ui: &Ui, app: &mut App, hovered: bool, origin: [f32; 2], size: [f32; 2], camera: Option<&Camera>) -> bool {
    // The Inspect tool: a click picks what is under it, in any camera.
    if app.pairing.inspect.on && !app.pairing.input.captured() {
        super::inspect::overlay(ui, app, Area::new(origin, size), camera);
        if hovered && ui.is_mouse_clicked(MouseButton::Left) {
            let m = ui.io().mouse_pos();
            let uv = [(m[0] - origin[0]) / size[0].max(1.0), (m[1] - origin[1]) / size[1].max(1.0)];
            let shift = ui.io().key_shift();
            let edge = !shift && camera.is_some_and(|camera| {
                super::inspect::click_edge(app, Area::new(origin, size), camera, m)
            });
            if !edge {
                super::inspect::click(app, uv, shift);
            }
        } else if hovered && ui.is_window_focused() && !ui.is_any_item_active() {
            super::inspect::keys(ui, app);
        }
        return true;
    }
    let player = click_plays(app);
    let input = &mut app.pairing.input;
    if input.captured() {
        let frame = sample(ui);
        let start = input.presses(&frame, "start");
        let escape = ui.is_key_pressed_with_repeat(Key::Escape, false);
        if !ui.is_window_focused() || (escape && !possession::give_back(app)) {
            app.pairing.input.request_release();
            return true;
        }
        app.pairing.input.feed(&frame);
        if start {
            possession::controller(app);
        }
        super::play::possession::shortcuts(ui, app);
        return true;
    }
    if hovered && player && ui.is_mouse_clicked(MouseButton::Left) {
        input.request_capture();
        return true;
    }
    false
}

/// Whether a Forge palette item is armed for the paired Forge game: a
/// click on the picture places it, even with no pose to edit from.
fn palette_on_game(app: &App) -> bool {
    app.forge_game() && super::forge_palette::armed(app)
}

pub(in crate::ui) const CAPTURED_REASON: &str = "The game has the mouse and keys. Press Escape to release them";

/// Choose a Play camera once the game has released the mouse and keys.
pub(in crate::ui) fn choose_play_camera(app: &mut App, mode: Mode) -> bool {
    if app.pairing.input.captured() || app.pairing.view.mode() == mode {
        return false;
    }
    app.pairing.view.choose(mode, None);
    true
}

/// Whether the picture's tools act: captured play keeps the mouse and
/// keys, and only a pose Studio sent has a camera to aim them with.
pub(crate) fn editable(captured: bool, posed: bool) -> bool {
    !captured && posed
}

/// Editing in the picture, drawn from the pose Studio last sent: the World's
/// one draw path (`ViewportView::draw`) over the game's frame, with every
/// overlay and tool. In Player there is no pose to draw from, so the
/// picture is only shown, bar an armed Forge palette item, whose ray comes
/// from the game's camera sample for the displayed frame (`tick`). Whether
/// the World drew over the picture.
#[allow(clippy::too_many_arguments)]
fn edit(
    ui: &Ui,
    app: &mut App,
    gpu: &mut Gpu<'_>,
    viewport: &mut ViewportView,
    origin: [f32; 2],
    size: [f32; 2],
    hovered: bool,
    tick: Option<u64>,
    camera: Option<Camera>,
    cancel: bool,
    actions: &mut Vec<crate::app::Action>,
) -> bool {
    let Some(camera) = camera else {
        // The Spartan's own view: Bot superbounce spots stay on the picture.
        if let Some(eye) = crate::play::spartan_eye(app) {
            let camera = eye.camera(size[0] / size[1].max(1.0));
            viewport.picture_spots(ui, app, &camera, origin, size);
        }
        if palette_on_game(app) {
            if cancel {
                app.forge_variants.armed = None;
                return false;
            }
            if hovered && ui.is_mouse_clicked(MouseButton::Left) {
                let m = ui.io().mouse_pos();
                let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
                match sampled_pointer(app, tick, uv, size[0] / size[1].max(1.0)) {
                    Ok(pointer) => {
                        let repeat = ui.io().key_ctrl() || ui.io().key_super();
                        press_pointer(app, viewport, &pointer, Press::click(repeat));
                    }
                    Err(e) => app.error(e),
                }
            }
            return false;
        }
        if hovered {
            match app.pairing.view.mode() {
                Mode::Editor => tips::says(ui, "Waiting for Free cam"),
                Mode::Player | Mode::Free => {}
            }
        }
        return false;
    };
    let world = World {
        origin,
        size,
        camera,
        // The Free cam flies, orbits and pans over the game's picture:
        // the moved eye goes to the game before this frame is submitted.
        steer: app.pairing.view.mode() == Mode::Editor,
        cancel,
        marks_by_game: app.pairing.placements.drawn_by_game(),
        gizmo_by_game: app.pairing.gizmo.drawn_by_game(),
    };
    let mut asked = Vec::new();
    viewport.draw(ui, app, gpu, &world, &mut asked);
    actions.extend(crate::viewport::action::queued(asked));
    true
}

/// Project and pick through the same frame, including the centre crop
/// while the game is resizing. Steering still writes to the editor's
/// independent camera. A legacy feed has only the last requested pose.
pub(super) fn picture_camera(
    requested: crate::play::camera::Pose,
    drawn: Option<agent_proto::picture::PictureCamera>,
    frame: [u32; 2],
    [_, top, _, bottom]: [f32; 4],
) -> Camera {
    use scenario_edit::geometry::{Exact, add, cross, dot, normalize};
    let aspect = frame[0].max(1) as f32 / frame[1].max(1) as f32;
    let mut camera = requested.camera(aspect);
    if let Some(c) = drawn {
        let axis = cross(c.forward, c.up);
        if c.position.into_iter().chain(c.forward).chain(c.up).all(f32::is_finite)
            && dot(axis, axis) > 1e-10
            && c.fov > 0.0 && c.fov < std::f32::consts::PI
            && c.near > 0.0 && c.far.is_finite() && c.far > c.near
        {
            let forward = normalize(c.forward);
            camera.target = add(c.position, forward);
            camera.yaw = forward[1].atan2(forward[0]) + std::f32::consts::PI;
            camera.pitch = -forward[2].clamp(-1.0, 1.0).asin();
            camera.fov_y = c.fov;
            camera.exact = Some(Exact {
                eye: c.position, forward, up: c.up, near: c.near, far: c.far,
            });
        }
    }
    if bottom - top < 1.0 {
        camera.fov_y = 2.0 * ((camera.fov_y * 0.5).tan() * (bottom - top)).atan();
    }
    camera
}

/// The left button on the picture at `uv` (0..1, x right, y down), drawn
/// by `camera` at `aspect`: what the same press in the viewport does
/// with the viewport's armed tool, through the same
/// [`ViewportView::tool_input`].
#[cfg(test)]
pub(crate) fn press_picture(
    app: &mut App,
    viewport: &mut ViewportView,
    camera: &Camera,
    uv: [f32; 2],
    aspect: f32,
    press: Press,
) {
    press_pointer(app, viewport, &Pointer::at(*camera, uv, aspect), press);
}

/// A press on the picture at `pointer`, through the viewport's tools.
fn press_pointer(app: &mut App, viewport: &mut ViewportView, pointer: &Pointer, press: Press) {
    let mut actions = Vec::new();
    // The game draws every placement itself: none is drawn by a live
    // object in Studio's place.
    viewport.tool_input(app, GizmoSurface::Picture, pointer, press, &BTreeSet::new(), &mut actions);
    super::dispatch_actions(app, actions);
}

pub(super) fn intentionally_still(app: &App, play: &crate::play::Play) -> bool {
    app.pairing.held
        || app.pairing.play_state == crate::play::warm::PlayState::Warm
        || play.displayed_link(app).paused
        || play.status.as_ref().is_some_and(|s| s.at.paused)
}

/// The transport measures the age of the image even when the game was
/// deliberately held. Only count time when the pane expected a new frame.
#[derive(Default)]
struct FrameWait {
    serial: Option<u64>,
    quiet_until: Option<Instant>,
    load_sample: Option<(u64, Instant)>,
}

pub(super) fn load_progress(load: &agent_proto::LoadState) -> String {
    let stage = match load.stage.as_str() {
        "copy" => "Copying map",
        "activate" => "Opening level",
        "sets" => "Preparing graphics",
        _ => "Loading level",
    };
    format!("{stage} · {:.0}%", load.fraction.clamp(0.0, 1.0) * 100.0)
}

impl FrameWait {
    fn observe(&mut self, serial: u64, still: bool, load: Option<&agent_proto::LoadState>, now: Instant) -> Option<String> {
        if self.serial != Some(serial) {
            *self = Self { serial: Some(serial), ..Self::default() };
        }
        if let Some(load) = load {
            // The last status can outlive the connection. Only a game
            // still reporting its load gets the progress indicator.
            let sample = self.load_sample.get_or_insert((load.elapsed_ms, now));
            if sample.0 != load.elapsed_ms {
                *sample = (load.elapsed_ms, now);
            }
            if now.saturating_duration_since(sample.1) <= crate::play::picture::STALL {
                self.quiet_until = Some(sample.1);
                return Some(load_progress(load));
            }
        } else {
            self.load_sample = None;
            if still {
                self.quiet_until = Some(now);
                return Some(String::new());
            }
        }
        None
    }

    fn age(&self, raw: Duration, now: Instant) -> Duration {
        self.quiet_until.map_or(raw, |t| raw.min(now.saturating_duration_since(t)))
    }
}

impl GameViewUi {
    pub(super) fn frame_line(&mut self, serial: u64, stats: &Stats, still: bool, load: Option<&agent_proto::LoadState>, now: Instant) -> String {
        if matches!(stats.state, State::Open | State::Stalled)
            && let Some(line) = self.wait.observe(serial, still, load, now)
        {
            return line;
        }
        let age = self.wait.age(stats.age.unwrap_or_default(), now);
        if stats.state == State::Stalled && age <= crate::play::picture::STALL {
            return String::new();
        }
        line(stats, age)
    }
}

fn line(stats: &Stats, age: Duration) -> String {
    match &stats.state {
        State::Stalled => format!("No new frame for {:.1} s", age.as_secs_f64()),
        State::Closed => "The game closed its picture".to_owned(),
        State::Failed(why) => why.clone(),
        State::Connecting => "Opening the game's picture…".to_owned(),
        State::Open => String::new(),
    }
}

pub(super) fn notice(ui: &Ui, rect: [f32; 4], line: &str, captured: bool) {
    let message = if !line.is_empty() {
        line
    } else if captured {
        "You have the controls. Esc gives them back. Shift+F5 stops the game."
    } else {
        return;
    };
    crate::ui::kit::feedback::picture_notice(ui, rect, message, crate::ui::kit::feedback::PictureNotice::Busy);
}

#[cfg(test)]
#[test]
fn game_picture_calls_out_controls_or_feed_status_once() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
    for (line, captured, expected) in [
        ("", false, None),
        ("", true, Some("You have the controls.")),
        ("No new frame for 2.0 s", true, Some("No new frame for 2.0 s")),
    ] {
        h.draw(|ui| {
            ui.window("World###picture-notice-test").size([600.0, 400.0], Condition::Always)
                .build(|| notice(ui, [0.0, 0.0, 600.0, 400.0], line, captured));
        }).unwrap();
        assert_eq!(h.overlay.len(), usize::from(expected.is_some()));
        if let Some(expected) = expected {
            assert!(h.overlay[0].text.starts_with(expected));
        }
    }
}

/// The pointer through the clicked player's part of the paired picture,
/// from the game's camera sample for the displayed frame: the palette
/// tool's ray source when Studio sent no pose to draw from (Player, or
/// an attached game).
fn sampled_pointer(
    app: &App,
    tick: Option<u64>,
    uv: [f32; 2],
    aspect: f32,
) -> Result<Pointer, &'static str> {
    if !crate::play::select::matching(app) {
        return Err("Open the paired game's map to place a Forge item");
    }
    let tick = tick.ok_or("The displayed game frame has no tick")?;
    let exact = app.pairing.mirror.as_ref().and_then(|s| s.at_tick(tick));
    let sample = exact
        .as_ref()
        .or(app.pairing.shown.as_ref())
        .ok_or("Waiting for the game's camera")?;
    let cameras = &sample.cameras;
    let views = || cameras.iter().filter(|v| v.is_game());
    let width = views()
        .map(|v| f32::from(v.viewport[3]))
        .reduce(f32::max)
        .ok_or("The game hasn't supplied a world camera")?;
    let height = views()
        .map(|v| f32::from(v.viewport[2]))
        .reduce(f32::max)
        .ok_or("The game hasn't supplied a world camera")?;
    let [x, y] = [uv[0] * width, uv[1] * height];
    let view = views()
        .find(|v| {
            let [t, l, b, r] = v.viewport.map(f32::from);
            l <= x && x < r && t <= y && y < b
        })
        .ok_or("Click inside a player's view")?;
    if sample.tick != tick && u64::from(view.scene_tick) != tick {
        return Err("No camera sample for this frame. Pause the game to place precisely");
    }
    let [t, l, b, r] = view.viewport.map(f32::from);
    let mut camera = *app.session.camera();
    crate::play::presence::game_view(&mut camera, view);
    Ok(Pointer::at(
        camera,
        [(x - l) / (r - l), (y - t) / (b - t)],
        aspect * ((r - l) / width) / ((b - t) / height),
    ))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn player_layout_fits_the_whole_hud_in_tall_and_wide_panes() {
    use crate::play::pane_size::{Drawn, WHOLE, letterbox};

    let frame = [1280, 720];
    for (room, expected) in [
        ([640.0, 800.0], [640.0, 360.0]),
        ([1200.0, 360.0], [640.0, 360.0]),
        ([1280.0, 720.0], [1280.0, 720.0]),
    ] {
        assert_eq!(letterbox(room, frame), expected);
        assert!(Drawn::cropped(room.map(|side| side as u32), frame, WHOLE).fits());
    }
}

#[cfg(test)]
#[test]
fn the_game_frame_stays_centred_inside_its_pane() {
    use crate::headless::{Headless, ONE_CONTEXT};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
    h.draw(|ui| {
        ui.window("Game###fitted-picture-test").build(|| {
            for room in [[320.0, 400.0], [600.0, 180.0], [320.0, 180.0]] {
                let pane = Area::here(ui, room);
                let size = crate::play::pane_size::letterbox(room, [1280, 720]);
                let view = fitted_area(pane, size);
                let (outer_min, outer_max) = pane.corners();
                let (min, max) = view.corners();
                assert_eq!(view.size(), size);
                for axis in 0..2 {
                    let before = min[axis] - outer_min[axis];
                    let after = outer_max[axis] - max[axis];
                    assert!(before >= 0.0 && after >= 0.0);
                    assert!((before - after).abs() <= 1.0);
                }
            }
        });
    }).unwrap();
}
