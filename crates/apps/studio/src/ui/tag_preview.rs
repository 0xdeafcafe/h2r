//! Bitmap and model previews shared by the library hover and tag form.
use std::sync::Arc;

use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::localization::StringId;
use tags::object::Context;
use tags::repo::TagKey;

use crate::App;
use crate::app::map_pack::Picture;
use crate::app::{tag_api, tag_browse};
use crate::theme;
use crate::viewport::Gpu;

use super::super::map_list::MapListUi;

type PreviewKey = (Option<std::path::PathBuf>, Option<String>, TagKey);

enum Media {
    Image(Arc<Picture>),
    Model {
        id: ExternalTextureId,
        _texture: wgpu::Texture,
        /// The picture's pixel size, the well's when drawn in one.
        size: [u32; 2],
    },
}

#[derive(Default)]
pub(in crate::ui) struct Visual {
    current: Option<(PreviewKey, Result<Media, String>)>,
    /// The height of the well the picture is centred in, while one is drawn.
    well: Option<f32>,
    /// The well's pixel size the picture is not yet rendered at, and how
    /// long it has held (the picture is redrawn once it settles).
    resize: Option<([u32; 2], f32)>,
    /// The pixel size of the well being drawn.
    wanted: Option<[u32; 2]>,
}

/// The picture's size outside a well (the library hover).
const HOVER_SIZE: [u32; 2] = [384, 288];
/// How long a well keeps one size before the picture is redrawn at it.
const RESIZE_DEBOUNCE: f32 = 0.2;

impl Visual {
    /// The picture in a well as wide as the pane and `height` high: filled,
    /// rounded, the picture centred and fitted (the stacked sheet's preview).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn draw_in_well(
        &mut self,
        ui: &Ui,
        app: &mut App,
        key: &TagKey,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
        slot: &str,
        height: f32,
    ) {
        self.well = Some(height);
        let edge = ui.content_region_avail()[0];
        let scale = ui.io().display_framebuffer_scale();
        let wanted = [
            (edge * scale[0]).round().max(1.0) as u32,
            (height * scale[1]).round().max(1.0) as u32,
        ];
        self.wanted = Some(wanted);
        self.draw(ui, app, key, gpu, pictures, slot, edge);
        self.well = None;
        self.wanted = None;
    }

    /// Whether the picture for `key` is not read yet: the next `draw` reads
    /// it (a render takes a moment), so a caller can show [`Self::loading`]
    /// for a frame first.
    pub(in crate::ui) fn is_cold(&self, app: &App, key: &TagKey) -> bool {
        let cache_key = (
            app.source().map(|source| source.path().to_path_buf()),
            app.shown_map_name().map(str::to_owned),
            key.clone(),
        );
        self.current.as_ref().is_none_or(|(old, _)| old != &cache_key)
    }

    /// An empty well with a dim "Loading preview" in it, `height` high.
    pub(in crate::ui) fn loading(ui: &Ui, height: f32) {
        let width = ui.content_region_avail()[0];
        let origin = ui.cursor_screen_pos();
        Self::well_box(ui, origin, width, height);
        let text = "Loading preview\u{2026}";
        let size = ui.calc_text_size(text);
        ui.set_cursor_screen_pos([origin[0] + (width - size[0]) * 0.5, origin[1] + (height - size[1]) * 0.5]);
        ui.text_disabled(text);
        ui.set_cursor_screen_pos([origin[0], origin[1] + height]);
        ui.dummy([width, 0.0]);
    }

    /// A well's height for a pane `width` wide: a third of it and a bit,
    /// 160 to 260 points.
    pub(in crate::ui) fn well_height(width: f32) -> f32 {
        (width * 0.35).clamp(160.0, 260.0)
    }

    /// The well's fill and its 1 pt rule border.
    fn well_box(ui: &Ui, origin: [f32; 2], width: f32, height: f32) {
        let dl = ui.get_window_draw_list();
        dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::INPUT)
            .rounding(6.0)
            .filled(true)
            .build();
        dl.add_rect(
            [origin[0] + 0.5, origin[1] + 0.5],
            [origin[0] + width - 0.5, origin[1] + height - 0.5],
            theme::RULE,
        )
        .rounding(6.0)
        .build();
    }

    /// Draw the well's fill and place the cursor for a picture of `size`
    /// fitted inside it; the cursor goes under the well after the picture.
    fn well_frame(ui: &Ui, height: f32, size: [f32; 2], image: impl FnOnce([f32; 2])) {
        let width = ui.content_region_avail()[0];
        let origin = ui.cursor_screen_pos();
        Self::well_box(ui, origin, width, height);
        let fit = (width / size[0].max(1.0)).min(height / size[1].max(1.0));
        let shown = [size[0] * fit, size[1] * fit];
        ui.set_cursor_screen_pos([origin[0] + (width - shown[0]) * 0.5, origin[1] + (height - shown[1]) * 0.5]);
        image(shown);
        ui.set_cursor_screen_pos([origin[0], origin[1] + height]);
        ui.dummy([width, 0.0]);
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        key: &TagKey,
        gpu: &mut Gpu<'_>,
        pictures: &mut MapListUi,
        slot: &str,
        edge: f32,
    ) {
        let kind = crate::app::kinds::kind(key.group);
        let bitmap = key.group.0 == *b"bitm";
        if !bitmap
            && key.group.0 != *b"mode"
            && kind.preview != crate::app::kinds::Preview::ModelRender
        {
            return;
        }
        let cache_key = (
            app.source().map(|source| source.path().to_path_buf()),
            app.shown_map_name().map(str::to_owned),
            key.clone(),
        );
        if self
            .current
            .as_ref()
            .is_none_or(|(old, _)| old != &cache_key)
        {
            if let Some((_, Ok(Media::Model { id, .. }))) = self.current.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            pictures.forget(gpu, slot);
            self.resize = None;
            let size = self.wanted.unwrap_or(HOVER_SIZE);
            self.current = Some((cache_key, read(app, key, bitmap, gpu, size)));
        }
        // The well changed size: once it holds still, the picture is drawn
        // again at the new pixel size.
        if let (Some(wanted), Some((_, Ok(Media::Model { size, .. })))) = (self.wanted, self.current.as_ref()) {
            if wanted == *size {
                self.resize = None;
            } else {
                let held = match self.resize {
                    Some((pending, held)) if pending == wanted => held + ui.io().delta_time(),
                    _ => 0.0,
                };
                self.resize = Some((wanted, held));
                if held >= RESIZE_DEBOUNCE {
                    if let Some((cache_key, Ok(Media::Model { id, .. }))) = self.current.take() {
                        let _ = gpu.renderer.unregister_external_texture(id);
                        self.current = Some((cache_key, read(app, key, bitmap, gpu, wanted)));
                    }
                    self.resize = None;
                }
            }
        }
        match self.current.as_ref().map(|(_, value)| value) {
            Some(Ok(Media::Image(pic))) => {
                if let Some(tex) = pictures.picture(gpu, slot, pic) {
                    if let Some(height) = self.well {
                        Self::well_frame(ui, height, [pic.width as f32, pic.height as f32], |size| ui.image(tex, size));
                        return;
                    }
                    let scale = edge.min(ui.content_region_avail()[0])
                        / pic.width.max(pic.height).max(1) as f32;
                    let scale = scale.min(1.0);
                    ui.image(tex, [pic.width as f32 * scale, pic.height as f32 * scale]);
                }
            }
            Some(Ok(Media::Model { id, size: picture, .. })) => {
                if let Some(height) = self.well {
                    Self::well_frame(ui, height, [picture[0] as f32, picture[1] as f32], |size| ui.image(id.texture_id(), size));
                    return;
                }
                let width = edge.min(ui.content_region_avail()[0]);
                ui.image(id.texture_id(), [width, width * 0.75]);
            }
            // A preview that failed is a well with a reason, not a bare line.
            Some(Err(message)) => {
                let hint = message.as_str();
                match self.well {
                    // No picture, no box: a dim line with the reason.
                    Some(_) => {
                        ui.text_disabled("No preview");
                        ui.set_item_tooltip(hint);
                    }
                    None => crate::theme::empty_state(ui, crate::theme::icon::PACKAGE, "No preview", hint),
                }
            }
            None => {}
        }
    }
}

fn read(app: &mut App, key: &TagKey, bitmap: bool, gpu: &mut Gpu<'_>, size: [u32; 2]) -> Result<Media, String> {
    let (mut map, mut files, id) = app.tag_preview_source(key)?;
    if bitmap {
        let picture = tag_browse::bitmap_picture(&mut map, &mut files, id, 0)?;
        return Ok(Media::Image(Arc::new(crate::app::assets::shrink(
            &picture, 480,
        ))));
    }
    let piece = piece_of(&mut map, &mut files, key.group, id)?;
    let bounds = piece.bounds().ok_or("This model has no visible bounds")?;
    let camera = preview::framing_fill(bounds, 0.8, 0.45, size, 0.7);
    let texture = preview::render(
        gpu.device,
        gpu.queue,
        &[(&piece, Matrix::IDENTITY)],
        &camera,
        size,
        preview::WELL_BACKGROUND,
    );
    let view = texture.create_view(&Default::default());
    let id = gpu
        .renderer
        .register_external_texture(&view)
        .map_err(|e| e.to_string())?;
    Ok(Media::Model {
        id,
        _texture: texture,
        size,
    })
}

/// The model piece a render model, a model tag or any object tag stands for.
fn piece_of(
    map: &mut tag_browse::AnyMap,
    files: &mut ::assets::ResourceFiles,
    group: map::FourCC,
    id: TagId,
) -> Result<Piece, String> {
    match &group.0 {
        b"mode" => preview::render_model(map, files, id),
        b"hlmt" => {
            let ctx = Context::read(map).map_err(|e| e.to_string())?;
            let resolved = ctx
                .resolve_model(id, StringId(0))
                .map_err(|e| e.to_string())?;
            let model = resolved
                .render_model
                .ok_or("This tag has no render model")?;
            preview::render_model(map, files, model.id)
        }
        _ => {
            let ctx = Context::read(map).map_err(|e| e.to_string())?;
            preview::object(map, &ctx, files, id, None)
        }
    }
}

/// A model tag drawn on `device` at `size` and read back, as the Tags
/// gallery's thumbnail (the same framing and background as the preview).
/// It runs on a worker thread: it touches no ImGui or texture registry.
pub(in crate::ui) fn model_thumbnail(
    map: &mut tag_browse::AnyMap,
    files: &mut ::assets::ResourceFiles,
    group: map::FourCC,
    id: TagId,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
) -> Result<Picture, String> {
    let piece = piece_of(map, files, group, id)?;
    let bounds = piece.bounds().ok_or("This model has no visible bounds")?;
    let camera = preview::framing_fill(bounds, 0.8, 0.45, size, 0.7);
    let texture = preview::render(device, queue, &[(&piece, Matrix::IDENTITY)], &camera, size, preview::WELL_BACKGROUND);
    let rgba = crate::headless::read_texture(device, queue, &texture).map_err(|e| format!("{e:#}"))?;
    Ok(Picture { width: texture.width(), height: texture.height(), rgba })
}

type SoundKey = (Option<String>, TagId, u64);

struct Audio {
    id: TagId,
    range: usize,
    duration: u64,
    waveform: Vec<[i16; 2]>,
}

#[derive(Default)]
pub(crate) struct Sound {
    current: Option<(SoundKey, Result<Audio, String>)>,
}

impl Sound {
    /// Whether the sound `id` is not read yet.
    pub(crate) fn is_cold(&self, app: &App, id: TagId) -> bool {
        let key = (app.shown_map_name().map(str::to_owned), id, app.shown_tags().rev());
        self.current.as_ref().is_none_or(|(old, _)| old != &key)
    }

    /// Play the sound last drawn, or stop it while it plays (the
    /// preview's play button, for a caller with a button of its own).
    /// Does nothing before the sound is read.
    pub(crate) fn toggle(&mut self, app: &mut App) {
        let Some((_, Ok(audio))) = self.current.as_ref() else {
            return;
        };
        if app.audition.state().playing {
            app.sound_stop();
        } else if let Err(error) = app.sound_play(audio.id, audio.range, 0, 0) {
            app.error(error.to_string());
        }
    }

    pub(crate) fn draw(&mut self, ui: &Ui, app: &mut App, id: TagId, looping: bool) {
        let key = (
            app.shown_map_name().map(str::to_owned),
            id,
            app.shown_tags().rev(),
        );
        if self.current.as_ref().is_none_or(|(old, _)| old != &key) {
            self.current = Some((key, audio(app, id, looping)));
        }
        let Some((_, current)) = self.current.as_ref() else {
            return;
        };
        let audio = match current {
            Ok(audio) => audio,
            Err(message) => {
                ui.text_wrapped(message);
                return;
            }
        };
        // One toggle: play, then stop while it plays; the length is a caption.
        let playing = app.audition.state().playing;
        let (glyph, tip) = match (playing, looping) {
            (true, _) => (crate::theme::icon::STOP, "Stop the sound"),
            (false, true) => (crate::theme::icon::PLAY, "Play the loop sample"),
            (false, false) => (crate::theme::icon::PLAY, "Play the preview"),
        };
        if crate::theme::icon_button(ui, glyph, "sound-toggle", tip, playing) {
            if playing {
                app.sound_stop();
            } else if let Err(error) = app.sound_play(audio.id, audio.range, 0, 0) {
                app.error(error.to_string());
            }
        }
        ui.same_line();
        ui.align_text_to_frame_padding();
        ui.text_disabled(format!("{:.2} s", audio.duration as f64 / 1000.0));
        let width = ui.content_region_avail()[0].clamp(1.0, 480.0);
        let origin = ui.cursor_screen_pos();
        let height = 96.0;
        ui.dummy([width, height]);
        let dl = ui.get_window_draw_list();
        let mid = origin[1] + height * 0.5;
        let step = width / audio.waveform.len().max(1) as f32;
        dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::INPUT)
            .rounding(6.0)
            .filled(true)
            .build();
        dl.add_line([origin[0], mid.round() + 0.5], [origin[0] + width, mid.round() + 0.5], theme::RULE).build();
        for (i, [lo, hi]) in audio.waveform.iter().enumerate() {
            let x = origin[0] + i as f32 * step;
            let top = mid - f32::from(*hi) / 32768.0 * height * 0.5;
            let bottom = mid - f32::from(*lo) / 32768.0 * height * 0.5;
            dl.add_rect([x, top], [x + step, bottom.max(top + 1.0)], theme::DIM)
                .filled(true)
                .build();
        }
    }
}

fn audio(app: &mut App, id: TagId, looping: bool) -> Result<Audio, String> {
    let id = if looping {
        let fields = tag_api::read_tag(app.shown_tags(), id)?;
        fields["fields"]["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|track| {
                ["sound_loop", "sound_in", "sound_out"]
                    .into_iter()
                    .filter_map(|field| track[field].as_str())
            })
            .find_map(|reference| tag_api::find_tag(app.shown_tags(), reference))
            .ok_or("This looping sound has no sound on its tracks")?
    } else {
        id
    };
    let info = app.sound_info(id).map_err(|error| error.to_string())?;
    let range = info
        .ranges
        .iter()
        .position(|permutations| !permutations.is_empty())
        .ok_or("No sound permutations")?;
    let clip = app
        .sound_clip(id, range, 0)
        .map_err(|error| error.to_string())?;
    Ok(Audio {
        id,
        range,
        duration: clip.duration_ms(),
        waveform: clip.peaks(192),
    })
}
