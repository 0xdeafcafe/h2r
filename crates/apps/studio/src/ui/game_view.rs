//! The Game panel's picture: the paired game's own frames, drawn above the
//! session controls (docs/apps/studio/game-view.md, "The connected game's
//! picture"). A surface frame is the game's shared surface itself, opened
//! as a texture once per pair and drawn with no copy; a ring frame is
//! uploaded to a texture of the panel's own (`play::picture`).
//!
//! With a pose Studio sent (Free and Editor cameras), the picture is
//! edited like the viewport: the viewport's toolbar sits over it, and its
//! tools (select, the gizmo, place, draw a trigger volume, delete,
//! duplicate, what is shown) take the picture's clicks through the same
//! code (`viewport::tools`) while the game does not hold the input
//! (docs/apps/studio/game-view.md, "Editing in the panel"). An armed Forge
//! palette item is one of those tools; without a pose (Player, or an
//! attached game) its ray comes from the game's camera sample for the
//! displayed frame instead.

use std::collections::BTreeSet;
use std::time::Instant;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use input::bindings::MouseButton as PadMouse;
use dear_imgui_wgpu::ExternalTextureId;
use scenario_edit::geometry::Camera;

use crate::app::App;
use crate::play::camera::Mode;
use crate::play::input::{Frame, PadSample};
use crate::play::picture::{Frame as PictureFrame, Picture, State, Stats, SurfaceFrame, SurfacePair};
use crate::theme;
use crate::viewport::{GizmoSurface, Gpu, Pointer, Press, ViewportView};

struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    size: (u32, u32),
    /// The frame's `rev` last uploaded.
    rev: u64,
    /// The picture ([`Picture::serial`]) the texture holds frames of.
    serial: u64,
}

/// A surface pair opened as this panel's two textures.
struct SurfaceTextures {
    serial: u64,
    pair: std::sync::Arc<SurfacePair>,
    ids: [ExternalTextureId; 2],
    _textures: [wgpu::Texture; 2],
}

/// The picture's UI-only state.
#[derive(Default)]
pub struct GameViewUi {
    texture: Option<Texture>,
    surface: Option<SurfaceTextures>,
    /// The line under the picture, as last drawn.
    pub line: String,
    /// The frame (`rev`, size) the texture holds.
    pub uploaded: Option<(u64, [u32; 2])>,
    /// The VR section's eye capture (`play::vr::Shot`).
    vr: Option<Texture>,
    /// The last frame drawn, its size and its level: the Render view keeps
    /// it, greyed, while no game is shown (`PlayUi::render_wait`).
    held: Option<(TextureId, [u32; 2], String)>,
}

impl GameViewUi {
    /// Draws the picture, or why there is none. `header` is the game's map,
    /// phase and the link plate's state.
    /// `viewport` lends the picture its tools, its gizmo and its settings.
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        header: &str,
        gpu: &mut Gpu<'_>,
        viewport: &mut ViewportView,
        wipe: Option<&mut f32>,
        still: bool,
    ) {
        let now = Instant::now();
        if app.pairing.picture.is_none() {
            app.pairing.pane.want(None, now);
            self.line.clear();
            self.uploaded = None;
            ui.text_disabled("Start a game to see its picture.");
            return;
        }
        ui.text(header);
        let Some(picture) = app.pairing.picture.as_mut() else { return };
        picture.poll(now);
        let stats = picture.stats(now);
        self.line = line(&stats, still);
        match &stats.state {
            State::Failed(why) => {
                crate::ui::states::failed(ui, "The game's picture did not open", why);
                return;
            }
            State::Connecting => {
                crate::ui::states::loading_step(ui, "Opening the game's picture");
                return;
            }
            _ => {}
        }
        let texture = self.upload(picture, gpu);
        if let Some(texture) = texture {
            let frame = picture.frame().expect("uploaded frame");
            let (w, h) = (frame.width, frame.height);
            if let Some(level) = app.session.map_name() {
                self.held = Some((texture, [w, h], level.to_owned()));
            }
            let comparison = wipe.map(|wipe| (wipe, comparison_camera(app, stats.tick, [w, h])));
            let aligned = comparison.and_then(|(wipe, camera)| match camera {
                Ok(camera) => Some((wipe, camera)),
                Err(why) => {
                    ui.text_disabled(why);
                    None
                }
            });
            if aligned.is_some() {
                ui.text_disabled("Drag to wipe between Viewport (left) and Game (right)");
            }
            let avail = ui.content_region_avail();
            let info_height = ui.text_line_height_with_spacing() + super::tool_options::footer_height(app);
            let room = [avail[0].max(1.0), (avail[1] - info_height).max(1.0)];
            // The game renders at the pane's pixels and fills the pane;
            // until a frame of that size arrives the old one fills it
            // cropped to the pane's shape: square pixels, no bars, never
            // stretched (`pane_size::cover`).
            let scale = ui.io().display_framebuffer_scale();
            let pane_px = [(room[0] * scale[0]) as u32, (room[1] * scale[1]) as u32];
            app.pairing.pane.want(Some(pane_px), now);
            app.frame.world.drawn = Some(crate::play::pane_size::Drawn::of(pane_px, [w, h]));
            let size = room;
            let aspect = size[0] / size[1];
            let uv = crate::play::pane_size::cover(room, [w, h]);
            let origin = ui.cursor_screen_pos();
            let comparison_pose = aligned.as_ref().map(|(_, camera)| *camera);
            if let Some((wipe, camera)) = aligned {
                // Both textures have the frame's aspect; use one rectangle
                // for both even when the dock area letterboxes the picture.
                if let Some(editor) = viewport.comparison_texture(gpu, app, &camera, [w, h]) {
                    draw_wipe(ui, editor, texture, origin, size, wipe);
                } else {
                    ui.text_disabled("The viewport render is unavailable");
                    draw_picture(ui, texture, origin, size, uv);
                }
            } else {
                draw_picture(ui, texture, origin, size, uv);
            }
            let hovered = ui.is_item_hovered();
            let mouse = ui.io().mouse_pos();
            let uv = if hovered {
                [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]]
            } else {
                [0.5, 0.5]
            };
            let camera = comparison_pose.or_else(|| app.pairing.view.drawn().map(|p| p.camera(aspect)));
            let pointer = camera.map(|camera| Pointer::at(camera, uv, aspect))
                .or_else(|| sampled_pointer(app, stats.tick, uv, aspect).ok());
            app.tool_options.shown = Some(crate::viewport::placing::ViewportSample {
                pixels: [(size[0] * scale[0]).round() as u32, (size[1] * scale[1]).round() as u32],
                eye: pointer.map(|p| p.camera.eye()),
                hit: pointer.filter(|_| hovered && app.tool_options.readout)
                    .and_then(|p| app.session.surface_hit(&p.ray)),
            });
            if comparison_pose.is_none() && !play_input(ui, app, hovered, origin, size) {
                edit(ui, app, viewport, origin, size, hovered, stats.tick);
            }
        } else if stats.frames == 0 {
            crate::ui::states::loading_step(ui, "Waiting for the game's first frame");
        }
        let colour = match stats.state {
            State::Open => theme::OK,
            _ => theme::WARN,
        };
        if !self.line.is_empty() {
            ui.text_colored(colour, &self.line);
        }
    }

    /// The last frame drawn of `level`, and its size.
    pub fn held(&self, level: &str) -> Option<(TextureId, [u32; 2])> {
        self.held.as_ref().filter(|(_, _, l)| l == level).map(|(t, size, _)| (*t, *size))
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
        Some(t.id.texture_id())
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
            let mut ids = Vec::with_capacity(2);
            for (i, view) in views.iter().enumerate() {
                let id = match old {
                    Some(old) => gpu.renderer.update_external_texture(old[i], view).map(|()| old[i]),
                    None => gpu.renderer.register_external_texture(view),
                };
                match id {
                    Ok(id) => ids.push(id),
                    Err(e) => {
                        picture.import_failed(format!("registering the game's surface: {e}"));
                        return None;
                    }
                }
            }
            self.surface = Some(SurfaceTextures {
                serial: picture.serial(),
                pair: std::sync::Arc::clone(&surface.pair),
                ids: [ids[0], ids[1]],
                _textures: textures,
            });
        }
        let s = self.surface.as_ref()?;
        self.uploaded = Some((frame.rev, [frame.width, frame.height]));
        Some(s.ids[surface.slot].texture_id())
    }
}

/// The pair's surfaces as textures Studio samples.
#[cfg(target_os = "macos")]
fn surface_textures(pair: &SurfacePair, device: &wgpu::Device) -> Result<[wgpu::Texture; 2], String> {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING;
    Ok([
        pair.surfaces[0].texture(device, "game picture surface 0", usage)?,
        pair.surfaces[1].texture(device, "game picture surface 1", usage)?,
    ])
}

#[cfg(not(target_os = "macos"))]
fn surface_textures(_: &SurfacePair, _: &wgpu::Device) -> Result<[wgpu::Texture; 2], String> {
    Err("shared surfaces are macOS only".into())
}

/// The stream names the tick and camera rectangle in guest pixels. Only a
/// single full-frame world view has the same normalized image coordinates.
fn comparison_camera(app: &App, tick: Option<u64>, size: [u32; 2]) -> Result<Camera, &'static str> {
    let sample = tick
        .and_then(|tick| app.pairing.mirror.as_ref()?.at_tick(tick))
        .ok_or("Waiting for the camera sample for this game frame")?;
    if !app.pairing.matches_sample(app, &sample) {
        return Err("Open the paired game's level to compare");
    }
    let mut world = sample.cameras.iter().filter(|v| {
        agent_proto::live::VIEW_KINDS.get((v.key >> 16) as usize) != Some(&"first_person")
    });
    let view = world.next().ok_or("Waiting for a world camera")?;
    if world.next().is_some() || !view.is_game() || Some(u64::from(view.scene_tick)) != tick {
        return Err("Compare needs one matching game camera");
    }
    // The guest raster is 640 × 480 (native-render frame_graph::targets::GUEST).
    // Require its whole rect and the same aspect in the captured picture.
    let [x0, y0, x1, y1] = view.viewport;
    if (x0, y0, x1, y1) != (0, 0, 480, 640) || u64::from(size[0]) * 3 != u64::from(size[1]) * 4 {
        return Err("Compare needs a full-frame game view");
    }
    let mut camera = *app.session.camera();
    crate::play::presence::game_view(&mut camera, view);
    Ok(camera)
}

/// The game's picture filling `size` at `origin`: the frame's part `uv`
/// (`pane_size::cover`), as one item the pointer hovers.
fn draw_picture(ui: &Ui, texture: TextureId, origin: [f32; 2], size: [f32; 2], uv: [f32; 4]) {
    ui.invisible_button("##game-view-picture", size);
    let end = [origin[0] + size[0], origin[1] + size[1]];
    ui.get_window_draw_list().add_image(texture, origin, end, [uv[0], uv[1]], [uv[2], uv[3]], theme::IMAGE);
}

fn draw_wipe(
    ui: &Ui,
    editor: TextureId,
    game: TextureId,
    origin: [f32; 2],
    size: [f32; 2],
    wipe: &mut f32,
) {
    ui.invisible_button("##game-view-wipe", size);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        *wipe = ((ui.io().mouse_pos()[0] - origin[0]) / size[0]).clamp(0.0, 1.0);
    }
    let end = [origin[0] + size[0], origin[1] + size[1]];
    let split = origin[0] + size[0] * *wipe;
    let draw = ui.get_window_draw_list();
    draw.add_image(game, origin, end, [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
    {
        let _clip = draw.push_clip_rect(origin, [split, end[1]], true);
        draw.add_image(editor, origin, end, [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
    }
    draw.add_line([split, origin[1]], [split, end[1]], theme::IMAGE)
        .thickness(2.0)
        .build();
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

/// The first gamepad's buttons as the window reports them: imgui folds the
/// platform's pads into its gamepad keys (the sticks and triggers lean on
/// or off: they are digital here).
const PAD_KEYS: &[(Key, &str)] = &[
    (Key::GamepadFaceDown, "a"), (Key::GamepadFaceRight, "b"),
    (Key::GamepadFaceLeft, "x"), (Key::GamepadFaceUp, "y"),
    (Key::GamepadR1, "black"), (Key::GamepadL1, "white"),
    (Key::GamepadL2, "lt"), (Key::GamepadR2, "rt"),
    (Key::GamepadDpadUp, "up"), (Key::GamepadDpadDown, "down"),
    (Key::GamepadDpadLeft, "left"), (Key::GamepadDpadRight, "right"),
    (Key::GamepadStart, "start"), (Key::GamepadBack, "back"),
    (Key::GamepadL3, "ls"), (Key::GamepadR3, "rs"),
];

/// The devices this frame, for `play::input`.
fn sample(ui: &Ui) -> Frame {
    let io = ui.io();
    let down = |k: Key| ui.is_key_down(k);
    let axis = |neg: Key, pos: Key| f32::from(u8::from(down(pos))) - f32::from(u8::from(down(neg)));
    let mouse = [
        (MouseButton::Left, PadMouse::Left),
        (MouseButton::Right, PadMouse::Right),
        (MouseButton::Middle, PadMouse::Middle),
        (MouseButton::Extra1, PadMouse::Back),
        (MouseButton::Extra2, PadMouse::Forward),
    ];
    let delta = io.mouse_delta();
    let buttons: Vec<&'static str> = PAD_KEYS
        .iter()
        .filter(|(k, name)| down(*k) && !matches!(*name, "lt" | "rt"))
        .map(|(_, name)| *name)
        .collect();
    Frame {
        keys: KEYS.iter().filter(|(k, _)| down(*k)).map(|(_, name)| *name).collect(),
        mouse: mouse.iter().filter(|(b, _)| ui.is_mouse_down(*b)).map(|(_, m)| *m).collect(),
        look: (f64::from(delta[0]), f64::from(delta[1])),
        pad: PadSample {
            buttons,
            left: [
                axis(Key::GamepadLStickLeft, Key::GamepadLStickRight),
                axis(Key::GamepadLStickDown, Key::GamepadLStickUp),
            ],
            right: [
                axis(Key::GamepadRStickLeft, Key::GamepadRStickRight),
                axis(Key::GamepadRStickDown, Key::GamepadRStickUp),
            ],
            lt: f32::from(u8::from(down(Key::GamepadL2))),
            rt: f32::from(u8::from(down(Key::GamepadR2))),
        },
    }
}

/// Playing in the picture (docs/apps/studio/game-view.md, "Input"). While the
/// panel holds the input it feeds the devices, and Escape (or losing the
/// window's focus) releases; released, a click on a Player picture (which
/// has no pose to edit from) captures. Returns true when the input is held,
/// so the picture is not also edited.
pub(super) fn play_input(ui: &Ui, app: &mut App, hovered: bool, origin: [f32; 2], size: [f32; 2]) -> bool {
    // The Inspect tool: a click picks what is under it, in any camera.
    if app.pairing.inspect.on && !app.pairing.input.captured() {
        if hovered && ui.is_mouse_clicked(MouseButton::Left) {
            let m = ui.io().mouse_pos();
            let uv = [(m[0] - origin[0]) / size[0].max(1.0), (m[1] - origin[1]) / size[1].max(1.0)];
            super::inspect::click(app, uv, ui.io().key_shift());
        }
        return true;
    }
    let player = app.pairing.view.mode() == Mode::Player && !palette_on_game(app);
    let input = &mut app.pairing.input;
    if input.captured() {
        if ui.is_key_pressed_with_repeat(Key::Escape, false) || !ui.is_window_focused() {
            input.request_release();
        } else {
            input.feed(&sample(ui));
        }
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

/// Whether the picture's tools act: captured play keeps the mouse and
/// keys, and only a pose Studio sent has a camera to aim them with.
pub(crate) fn editable(captured: bool, posed: bool) -> bool {
    !captured && posed
}

/// Editing in the picture, drawn from the pose Studio last sent: the
/// placements' captions (hidden behind the level), the gizmo and the
/// selection's bracket and label over the selection, and the tools'
/// presses. In Player there is
/// no pose to draw from, so the picture is only shown, bar an armed Forge
/// palette item, whose ray comes from the game's camera sample for the
/// displayed frame (`tick`).
fn edit(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    origin: [f32; 2],
    size: [f32; 2],
    hovered: bool,
    tick: Option<u64>,
) {
    let Some(pose) = app.pairing.view.drawn() else {
        // The Spartan's own view: Bot superbounce spots stay on the picture.
        if let Some(eye) = crate::play::spartan_eye(app) {
            let camera = eye.camera(size[0] / size[1].max(1.0));
            viewport.picture_spots(ui, app, &camera, origin, size);
        }
        if palette_on_game(app) {
            if hovered && ui.is_mouse_clicked(MouseButton::Left) {
                let m = ui.io().mouse_pos();
                let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
                match sampled_pointer(app, tick, uv, size[0] / size[1].max(1.0)) {
                    Ok(pointer) => press_pointer(app, viewport, &pointer, Press::click(false)),
                    Err(e) => app.error(e),
                }
            }
            return;
        }
        if hovered {
            ui.set_item_tooltip("Choose Free cam in the Camera menu to edit in the picture");
        }
        return;
    };
    let aspect = size[0] / size[1].max(1.0);
    let camera = pose.camera(aspect);
    viewport.picture_overlays(ui, app, &camera, origin, size);
    let captions = viewport.picture_labels(ui, app, &camera, origin, size);
    let (over, using) = viewport.picture_gizmo(ui, app, &camera, origin, size);
    viewport.picture_selection(ui, app, &camera, origin, size, &captions);
    // Edit mode's wire and selection, over the game's picture.
    viewport.mesh_overlay(ui, app, GizmoSurface::Picture, &camera, origin, size);
    let io = ui.io();
    let m = io.mouse_pos();
    let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
    let press = Press {
        pressed: hovered
            && !over
            && !using
            && !io.key_alt()
            && ui.is_mouse_clicked(MouseButton::Left),
        released: ui.is_mouse_released(MouseButton::Left),
        extend: io.key_ctrl() || io.key_super(),
        cancel: hovered && ui.is_key_pressed(Key::Escape),
        double: hovered
            && !over
            && !using
            && !io.key_alt()
            && ui.is_mouse_double_clicked(MouseButton::Left),
    };
    // The Editor camera flies, orbits and pans over the game's picture as
    // over Studio's: the moved eye goes to the game at the next frame
    // (`Play::drive_camera`).
    if app.pairing.view.mode() == crate::play::camera::Mode::Editor {
        let at = crate::viewport::CameraPointer {
            hovered,
            alt: io.key_alt(),
            using_gizmo: using,
            mouse: m,
            ray: camera.ray(uv[0], uv[1], aspect),
            height: size[1],
        };
        viewport.camera_input(ui, app, at);
    }
    press_picture(app, viewport, &camera, uv, aspect, press);
}

/// The left button on the picture at `uv` (0..1, x right, y down), drawn
/// by `camera` at `aspect`: what the same press in the viewport does
/// with the viewport's armed tool, through the same
/// [`ViewportView::tool_input`].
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

/// The line under the picture: its size and rate, or how long it has been
/// still. A game that is `still` (paused, or kept warm) shows its last frame
/// and says nothing: no frames are meant to come.
pub fn line(stats: &Stats, still: bool) -> String {
    if still && matches!(stats.state, State::Open | State::Stalled) {
        return String::new();
    }
    let size = stats
        .size
        .map_or_else(String::new, |[w, h]| format!("{w}x{h} · "));
    match &stats.state {
        State::Stalled => format!(
            "{size}no new frame for {:.1} s",
            stats.age.map_or(0.0, |a| a.as_secs_f64())
        ),
        State::Closed => "the game closed its picture".to_owned(),
        State::Failed(why) => why.clone(),
        State::Connecting => "opening the picture".to_owned(),
        State::Open => format!(
            "{size}{:.0} fps · {} dropped{}",
            stats.fps,
            stats.dropped,
            stats
                .tick
                .map_or_else(String::new, |t| format!(" · tick {t}")),
        ),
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
