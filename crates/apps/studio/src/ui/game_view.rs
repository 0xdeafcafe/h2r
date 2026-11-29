//! The Game panel's picture: the paired game's own frames, uploaded from
//! the picture ring (`play::picture`) to a texture and drawn above the
//! session controls (docs/editor/game-view.md, "Attached mode").
//!
//! The game keeps its window and input. A Forge placement click picks a
//! surface using the paired camera for the displayed frame.

use std::time::Instant;

use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;

use crate::app::App;
use crate::play::picture::{Picture, State, Stats};
use crate::theme;
use crate::viewport::Gpu;

struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    size: (u32, u32),
    /// The frame's `rev` last uploaded.
    rev: u64,
}

/// The picture's UI-only state.
#[derive(Default)]
pub struct GameViewUi {
    texture: Option<Texture>,
    /// The line under the picture, as last drawn.
    pub line: String,
    /// The frame (`rev`, size) the texture holds.
    pub uploaded: Option<(u64, [u32; 2])>,
}

impl GameViewUi {
    /// Draws the picture, or why there is none. `header` is the game's map,
    /// phase and the link plate's state.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, header: &str, gpu: &mut Gpu<'_>) {
        let now = Instant::now();
        let Some(picture) = app.pairing.picture.as_mut() else {
            self.line.clear();
            self.uploaded = None;
            ui.text_disabled("Pair with a game to see its picture.");
            return;
        };
        picture.poll(now);
        let stats = picture.stats(now);
        self.line = line(&stats);
        ui.text(header);
        match &stats.state {
            State::Failed(why) => {
                ui.text_colored(theme::WARN, "No picture");
                ui.text_wrapped(why);
                return;
            }
            State::Connecting => {
                ui.text_disabled("Opening the game's picture...");
                return;
            }
            _ => {}
        }
        if let Some(texture) = self.upload(picture, gpu) {
            let (w, h) = self.texture.as_ref().map_or((1, 1), |t| t.size);
            let wide = ui.content_region_avail()[0].max(64.0);
            let size = [wide, wide * h as f32 / w as f32];
            let origin = ui.cursor_screen_pos();
            ui.image(texture, size);
            if app.forge_game()
                && super::forge_palette::armed(app)
                && ui.is_item_hovered()
                && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Left)
            {
                let m = ui.io().mouse_pos();
                let uv = [(m[0] - origin[0]) / size[0], (m[1] - origin[1]) / size[1]];
                match game_hit(app, stats.tick, uv, size[0] / size[1]) {
                    Ok(hit) => super::forge_palette::place_at_hit(app, hit),
                    Err(e) => app.error(e),
                }
            }
        } else if stats.frames == 0 {
            ui.text_disabled("Waiting for the first frame...");
        }
        let colour = match stats.state {
            State::Open => theme::OK,
            _ => theme::WARN,
        };
        ui.text_colored(colour, &self.line);
    }

    fn upload(&mut self, picture: &Picture, gpu: &mut Gpu<'_>) -> Option<dear_imgui_rs::TextureId> {
        let frame = picture.frame()?;
        let size = (frame.width, frame.height);
        if size.0 == 0 || size.1 == 0 {
            return None;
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
            });
        }
        let t = self.texture.as_mut()?;
        if t.rev != frame.rev {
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
        }
        self.uploaded = Some((t.rev, [size.0, size.1]));
        Some(t.id.texture_id())
    }
}

/// The line under the picture: its size and rate, or how long it has been
/// still.
pub fn line(stats: &Stats) -> String {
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

/// Ray through the clicked player's portion of the paired picture.
fn game_hit(
    app: &App,
    tick: Option<u64>,
    uv: [f32; 2],
    aspect: f32,
) -> Result<Option<[f32; 3]>, &'static str> {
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
    let ray = camera.ray(
        (x - l) / (r - l),
        (y - t) / (b - t),
        aspect * ((r - l) / width) / ((b - t) / height),
    );
    Ok(app.session.surface_hit_visible(&ray, &app.layers))
}
