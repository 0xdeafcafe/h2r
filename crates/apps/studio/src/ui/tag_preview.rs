//! Bitmap, model and sound previews shared by the tag form, the command bar
//! and the hover card ([`Card`]) every tag list and reference row offers to
//! (docs/apps/studio/frame.md, "Tag hover card").
use std::cell::RefCell;
use std::sync::Arc;

use dear_imgui_rs::{ItemHoveredFlags, Key, MouseButton, Ui};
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

type PreviewKey = (Option<std::path::PathBuf>, Option<String>, TagKey, u64, Option<u64>);

fn pixel_doc<'a>(app: &'a App, key: &TagKey) -> Option<&'a ::workspace::pixels::Doc> {
    if key.group.0 != *b"bitm" || app.browsing().is_some() { return None; }
    app.pixels.doc.as_ref().filter(|_| app.pixels.tag.as_deref() == Some(::workspace::edits::key_text(key).as_str()))
}

fn preview_key(app: &App, key: &TagKey) -> PreviewKey {
    (
        app.source().map(|source| source.path().to_path_buf()),
        app.shown_map_name().map(str::to_owned),
        key.clone(),
        app.shown_tags().rev(),
        pixel_doc(app, key).map(|d| d.rev()),
    )
}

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
    /// A resize can replace a texture the summary already drew this frame.
    retired: Option<ExternalTextureId>,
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
    /// Borrow the aside's model for this frame. Without an aside, populate
    /// the same cache at thumbnail size so the page needs no second render.
    pub(super) fn summary_model(
        &mut self, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, aside: bool,
    ) -> Option<(dear_imgui_rs::TextureId, [u32; 2])> {
        if !aside {
            self.prepare(app, key, gpu, pictures, "tag-form", HOVER_SIZE);
        }
        if self.is_cold(app, key) {
            return None;
        }
        match &self.current {
            Some((_, Ok(Media::Model { id, size, .. }))) => Some((id.texture_id(), *size)),
            _ => None,
        }
    }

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
        // The picture follows the draft but for a list grown since the last
        // save: a Stale band says so over it.
        let doc = app.shown_tags();
        let behind = tag_api::find_tag(doc, &::workspace::edits::key_text(key))
            .filter(|&id| doc.is_changed(id))
            .and_then(|id| doc.tag(id))
            .is_some_and(|t| {
                let grown: Vec<u32> = doc.grown().iter().map(|g| g.root).collect();
                behind_draft(&grown, t.address, t.size)
            });
        if behind {
            crate::ui::controls::view_state(
                ui,
                crate::ui::controls::ViewState::Stale,
                "Behind the draft",
                "A list grown since the last save is drawn once it is saved.",
                None,
            );
        }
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
        let cache_key = preview_key(app, key);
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

    /// The well with no picture: its title and the reason in it.
    fn unavailable(ui: &Ui, height: f32, title: &str, hint: &str) {
        let width = ui.content_region_avail()[0];
        let origin = ui.cursor_screen_pos();
        Self::well_box(ui, origin, width, height);
        theme::empty_state_in(ui, theme::icon::PACKAGE, title, hint, height);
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
            .rounding(theme::container_r(6.0))
            .filled(true)
            .build();
        dl.add_rect(
            [origin[0] + 0.5, origin[1] + 0.5],
            [origin[0] + width - 0.5, origin[1] + height - 0.5],
            theme::RULE,
        )
        .rounding(theme::container_r(6.0))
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

    /// Read the picture for `key` (rendered at `size` pixels) unless it is
    /// the one held. A render takes a moment: the frame it runs in stalls.
    fn prepare(&mut self, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str, size: [u32; 2]) {
        if let Some(id) = self.retired.take() {
            let _ = gpu.renderer.unregister_external_texture(id);
        }
        let cache_key = preview_key(app, key);
        if self.current.as_ref().is_none_or(|(old, _)| old != &cache_key) {
            if let Some((_, Ok(Media::Model { id, .. }))) = self.current.take() {
                let _ = gpu.renderer.unregister_external_texture(id);
            }
            pictures.forget(gpu, slot);
            self.resize = None;
            let bitmap = key.group.0 == *b"bitm";
            self.current = Some((cache_key, read(app, key, bitmap, gpu, size)));
        }
    }

    /// The held picture fitted and centred in `a`..`b` at `alpha` (a
    /// [`theme::preview_slot`]'s fill); a failed one says why there.
    fn paint_into(&self, ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str, a: [f32; 2], b: [f32; 2], alpha: f32) {
        let dl = ui.get_window_draw_list();
        let fitted = |w: f32, h: f32| {
            let fit = ((b[0] - a[0]) / w.max(1.0)).min((b[1] - a[1]) / h.max(1.0)).min(1.0);
            let (sw, sh) = (w * fit, h * fit);
            let p0 = [(a[0] + (b[0] - a[0] - sw) * 0.5).round(), (a[1] + (b[1] - a[1] - sh) * 0.5).round()];
            (p0, [p0[0] + sw, p0[1] + sh])
        };
        let tint = theme::faded(theme::IMAGE, alpha);
        match self.current.as_ref().map(|(_, value)| value) {
            Some(Ok(Media::Image(pic))) => {
                if let Some(tex) = pictures.picture(gpu, slot, pic) {
                    let (p0, p1) = fitted(pic.width as f32, pic.height as f32);
                    dl.add_image_rounded(tex, p0, p1, [0.0, 0.0], [1.0, 1.0], tint, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
                }
            }
            Some(Ok(Media::Model { id, size, .. })) => {
                let (p0, p1) = fitted(size[0] as f32, size[1] as f32);
                dl.add_image_rounded(id.texture_id(), p0, p1, [0.0, 0.0], [1.0, 1.0], tint, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL);
            }
            Some(Err(message)) => {
                let (title, hint) = no_preview(message);
                dl.add_rect(a, b, theme::faded(theme::INPUT, alpha)).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
                let line = ui.text_line_height();
                let mid = ((a[1] + b[1]) * 0.5 - line).round();
                let room = b[0] - a[0] - 16.0;
                dl.add_text([a[0] + 8.0, mid], theme::faded(theme::DIM, alpha), title);
                dl.add_text([a[0] + 8.0, mid + line + 2.0], theme::faded(theme::FAINT, alpha), theme::fit(ui, &hint, room));
            }
            None => {}
        }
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
        self.prepare(app, key, gpu, pictures, slot, self.wanted.unwrap_or(HOVER_SIZE));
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
                        self.retired = Some(id);
                        self.current = Some((cache_key, read(app, key, bitmap, gpu, wanted)));
                    }
                    self.resize = None;
                } else {
                    crate::perf::keep_drawing("tag preview resize");
                }
            }
        }
        // What the picture draws and what it does not, under it in a well.
        let _image = ui.push_style_var(dear_imgui_rs::StyleVar::ImageRounding(theme::container_r(0.0)));
        let covers = coverage(key.group, pixel_doc(app, key).is_some());
        match self.current.as_ref().map(|(_, value)| value) {
            Some(Ok(Media::Image(pic))) => {
                if let Some(tex) = pictures.picture(gpu, slot, pic) {
                    if let Some(height) = self.well {
                        Self::well_frame(ui, height, [pic.width as f32, pic.height as f32], |size| ui.image(tex, size));
                        crate::ui::controls::note(ui, covers, None);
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
                    crate::ui::controls::note(ui, covers, None);
                    return;
                }
                let width = edge.min(ui.content_region_avail()[0]);
                ui.image(id.texture_id(), [width, width * 0.75]);
            }
            // A preview that failed says why where the picture goes, never
            // an empty box; the inspection under it stays.
            Some(Err(message)) => {
                let (title, hint) = no_preview(message);
                match self.well {
                    Some(height) => Self::unavailable(ui, height, title, &hint),
                    None => crate::theme::empty_state(ui, crate::theme::icon::PACKAGE, title, &hint),
                }
            }
            None => {}
        }
    }
}

/// What a preview of a `group` tag draws and what it does not: the line
/// under the picture (docs/apps/studio/editor-tags.md, "The side").
/// `draft` is a bitmap shown from its Pixels draft.
pub(crate) fn coverage(group: map::FourCC, draft: bool) -> &'static str {
    match &group.0 {
        b"bitm" if draft => "Shows the draft's first image, its layers flattened. Mips and the other images are in Pixels.",
        b"bitm" => "Shows the first image at its top mip. Mips and the other images are in Pixels.",
        b"mode" => "Shows the render model's default permutations. No shader animation.",
        b"hlmt" => "Shows the model, default variant. No shader animation.",
        _ => "Shows the object's model, default variant. No shader animation.",
    }
}

/// A count of what draws a tag with its scope named, so it is never read
/// as another count (placed, referenced): `Drawn by 3 objects in
/// ascension`, `Drawn by no object in ascension`. `noun` is the singular
/// and the plural.
pub(crate) fn drawn_by(n: usize, (one, many): (&str, &str), map: Option<&str>) -> String {
    let scope = map.map_or_else(|| "this map".to_owned(), str::to_owned);
    match n {
        0 => format!("Drawn by no {one} in {scope}"),
        1 => format!("Drawn by 1 {one} in {scope}"),
        n => format!("Drawn by {n} {many} in {scope}"),
    }
}

/// Whether a preview is behind the draft: it reads the map with the
/// draft's edits laid over (`App::open_shown_map_edited`), all but a list
/// grown since the last save, which has no place in the file yet. `grown`
/// are the grown lists' pairs; the tag spans `address` for `size` bytes.
pub(crate) fn behind_draft(grown: &[u32], address: u32, size: u32) -> bool {
    grown.iter().any(|&pair| pair >= address && pair - address < size)
}

/// An unavailable preview's title and its reason as a sentence: a reason
/// always, never an empty well.
pub(crate) fn no_preview(reason: &str) -> (&'static str, String) {
    let r = reason.trim().trim_end_matches('.');
    let mut c = r.chars();
    let hint = match c.next() {
        None => "The preview could not be drawn.".to_owned(),
        Some(first) => format!("{}{}.", first.to_uppercase(), c.as_str()),
    };
    ("No preview", hint)
}

fn read(app: &mut App, key: &TagKey, bitmap: bool, gpu: &mut Gpu<'_>, size: [u32; 2]) -> Result<Media, String> {
    if let Some(draft) = pixel_doc(app, key) {
        let picture = Picture { width: draft.width(), height: draft.height(), rgba: draft.composite() };
        return Ok(Media::Image(Arc::new(crate::app::assets::shrink(&picture, 480))));
    }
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

type SoundKey = (Option<std::path::PathBuf>, Option<String>, TagId, u64);

fn sound_key(app: &App, id: TagId) -> SoundKey {
    (app.source().map(|source| source.path().to_path_buf()), app.shown_map_name().map(str::to_owned), id, app.shown_tags().rev())
}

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
        let key = sound_key(app, id);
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

    /// Read the sound `id` if it is not the one held.
    pub(super) fn load(&mut self, app: &mut App, id: TagId, looping: bool) {
        if self.is_cold(app, id) {
            let key = sound_key(app, id);
            self.current = Some((key, audio(app, id, looping)));
        }
    }

    /// The player with its waveform (the command bar's preview).
    pub(crate) fn draw(&mut self, ui: &Ui, app: &mut App, id: TagId, looping: bool) {
        self.draw_with(ui, app, id, looping, true);
    }

    /// The player alone: the play toggle and the length, no waveform (the
    /// tag page's aside, beside the Wave tab that draws it whole).
    pub(crate) fn draw_compact(&mut self, ui: &Ui, app: &mut App, id: TagId, looping: bool) {
        self.draw_with(ui, app, id, looping, false);
    }

    fn draw_with(&mut self, ui: &Ui, app: &mut App, id: TagId, looping: bool, wave: bool) {
        // The read runs on a worker (`App::sound_read`), shared with the
        // Wave tab: while it runs this says so rather than wait on it.
        if !looping && self.is_cold(app, id) {
            match app.sound_read(id) {
                crate::app::audition::SoundRead::Reading { .. } => {
                    crate::ui::states::loading_step(ui, "Reading the sound");
                    return;
                }
                crate::app::audition::SoundRead::Failed(e) => {
                    ui.text_wrapped(e.to_string());
                    return;
                }
                crate::app::audition::SoundRead::Ready { .. } => {}
            }
        }
        self.load(app, id, looping);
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
        ui.text_disabled(seconds(audio.duration));
        if wave {
            waveform(ui, &audio.waveform, ui.content_region_avail()[0].clamp(1.0, 480.0), 96.0);
        }
    }

    /// The waveform and length with no button: the hover card takes no
    /// clicks. The band is laid out at its final height before the sound
    /// is read (a skeleton with `glyph` faint), the waveform fades in over
    /// it, and the caption line is there from the first frame.
    fn still(&self, ui: &Ui, id: TagId, app: &App, width: f32, playing: bool, glyph: (&str, [f32; 4])) {
        let read = !self.is_cold(app, id);
        let current = self.current.as_ref().map(|(_, value)| value).filter(|_| read);
        theme::preview_slot(ui, "##peek-wave", [width, WAVE_H], glyph, current.is_some(), |a, b, alpha| match current {
            Some(Ok(audio)) => wave_at(&ui.get_window_draw_list(), &audio.waveform, a, [b[0] - a[0], b[1] - a[1]], alpha),
            Some(Err(message)) => {
                let dl = ui.get_window_draw_list();
                dl.add_rect(a, b, theme::faded(theme::INPUT, alpha)).rounding(theme::container_r(6.0)).filled(true).build();
                let ty = ((a[1] + b[1] - ui.text_line_height()) * 0.5).round();
                dl.add_text([a[0] + 8.0, ty], theme::faded(theme::DIM, alpha), theme::fit(ui, message, width - 16.0));
            }
            None => {}
        });
        let state = if ui.io().want_text_input() {
            "Leave search to use Space"
        } else if playing { "Playing · Space stops" } else { "Space plays" };
        let length = match current {
            Some(Ok(audio)) => seconds(audio.duration),
            _ => "\u{2013}.\u{2013}\u{2013} s".to_owned(),
        };
        ui.text_disabled(format!("{length}  {state}"));
    }
}

fn seconds(ms: u64) -> String {
    format!("{:.2} s", ms as f64 / 1000.0)
}

fn waveform(ui: &Ui, peaks: &[[i16; 2]], width: f32, height: f32) {
    let origin = ui.cursor_screen_pos();
    ui.dummy([width, height]);
    wave_at(&ui.get_window_draw_list(), peaks, origin, [width, height], 1.0);
}

/// A waveform's band at `origin`, `width` by `height`, at `alpha`.
fn wave_at(dl: &dear_imgui_rs::DrawListMut<'_>, peaks: &[[i16; 2]], origin: [f32; 2], [width, height]: [f32; 2], alpha: f32) {
    let mid = origin[1] + height * 0.5;
    let step = width / peaks.len().max(1) as f32;
    dl.add_rect(origin, [origin[0] + width, origin[1] + height], theme::faded(theme::INPUT, alpha))
        .rounding(theme::container_r(6.0))
        .filled(true)
        .build();
    dl.add_line([origin[0], mid.round() + 0.5], [origin[0] + width, mid.round() + 0.5], theme::faded(theme::RULE, alpha)).build();
    for (i, [lo, hi]) in peaks.iter().enumerate() {
        let x = origin[0] + i as f32 * step;
        let top = mid - f32::from(*hi) / 32768.0 * height * 0.5;
        let bottom = mid - f32::from(*lo) / 32768.0 * height * 0.5;
        dl.add_rect([x, top], [x + step, bottom.max(top + 1.0)], theme::faded(theme::DIM, alpha))
            .filled(true)
            .build();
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

// ---- the hover card ----

/// How long the pointer (or a list's cursor) rests on a tag before its
/// picture or waveform is read. Its identity shows at once.
pub(crate) const PEEK_DELAY: f32 = 0.27;
/// The card's content width.
const CARD_W: f32 = 320.0;
/// The card's picture slot: the card's width at the 4:3 the model renders
/// take ([`HOVER_SIZE`]); a bitmap is fitted and centred in it.
const CARD_SLOT: [f32; 2] = [CARD_W, CARD_W * 0.75];
/// The card's waveform band.
const WAVE_H: f32 = 56.0;
/// The most tags walked, and hops, to find the bitmap an effect or decal uses.
const TEXTURE_BUDGET: usize = 48;
const TEXTURE_DEPTH: usize = 3;

/// What the card can show for a tag of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekKind {
    /// A bitmap or a framed model.
    Picture,
    /// A waveform, silent until Space.
    Sound { looping: bool },
    Stage,
    /// The first bitmap a shader or legacy particle reaches, labelled as
    /// such: it is not the rendered result.
    Texture,
    /// Identity only.
    Info,
}

pub(crate) fn peek_kind(group: map::FourCC) -> PeekKind {
    match &group.0 {
        b"bitm" | b"mode" => PeekKind::Picture,
        b"snd!" => PeekKind::Sound { looping: false },
        b"lsnd" => PeekKind::Sound { looping: true },
        b"deca" | b"effe" | b"prt3" => PeekKind::Stage,
        b"PRTM" | b"shad" => PeekKind::Texture,
        _ if crate::app::kinds::kind(group).preview == crate::app::kinds::Preview::ModelRender => PeekKind::Picture,
        _ => PeekKind::Info,
    }
}

#[derive(Clone)]
struct Offer {
    key: TagKey,
    /// The row's screen rectangle: the card stands beside it.
    min: [f32; 2],
    max: [f32; 2],
    /// Lines under the identity (what a click does, what a field takes).
    note: String,
}

thread_local! {
    static OFFER: RefCell<Option<Offer>> = const { RefCell::new(None) };
}

fn put(ui: &Ui, key: &TagKey, note: &str) {
    let offer = Offer { key: key.clone(), min: ui.item_rect_min(), max: ui.item_rect_max(), note: note.to_owned() };
    OFFER.with(|o| *o.borrow_mut() = Some(offer));
}

/// Call right after an item that names the tag `key`: while the pointer is on
/// it the card shows beside it. It never takes focus or a click.
pub(crate) fn offer(ui: &Ui, key: &TagKey, note: &str) {
    if ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        put(ui, key, note);
    }
}

/// The same for the row a list's own keyboard cursor is on; the pointer wins
/// when it offered first this frame.
pub(crate) fn offer_keyboard(ui: &Ui, key: &TagKey, note: &str) {
    if OFFER.with(|o| o.borrow().is_none()) {
        put(ui, key, note);
    }
}

/// Where the card stands: right of the row, else left of it, else inside the
/// screen's left edge; raised as far as it must be to end on screen.
fn card_pos(min: [f32; 2], max: [f32; 2], card: [f32; 2], origin: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    const GAP: f32 = 12.0;
    let right = origin[0] + screen[0];
    let x = if max[0] + GAP + card[0] <= right {
        max[0] + GAP
    } else if min[0] - GAP - card[0] >= origin[0] {
        min[0] - GAP - card[0]
    } else {
        (right - card[0]).max(origin[0])
    };
    let y = min[1].min(origin[1] + screen[1] - card[1]).max(origin[1]);
    [x, y]
}

/// The first of the tags `start` reaches, breadth first in reference order,
/// that `hit` accepts; `start` itself is not asked.
fn first_reached<T: Copy + Eq + std::hash::Hash>(
    start: T,
    refs: impl Fn(T) -> Vec<T>,
    hit: impl Fn(T) -> bool,
) -> Option<T> {
    let mut seen = std::collections::HashSet::from([start]);
    let mut level = vec![start];
    for _ in 0..TEXTURE_DEPTH {
        let mut next = Vec::new();
        for tag in level {
            for to in refs(tag) {
                if seen.len() >= TEXTURE_BUDGET {
                    return None;
                }
                if !seen.insert(to) {
                    continue;
                }
                if hit(to) {
                    return Some(to);
                }
                next.push(to);
            }
        }
        level = next;
    }
    None
}

/// The bitmap the shown map's `key` draws with, if it reaches one.
pub(crate) fn texture_of(app: &App, key: &TagKey) -> Option<TagKey> {
    let doc = app.shown_tags();
    let id = tag_api::find_tag(doc, &::workspace::edits::key_text(key))?;
    let bitmap = first_reached(
        id,
        |tag| doc.tag_refs(tag, app.session.scenario()).links.iter().map(|l| l.tag).collect(),
        |tag| doc.tag(tag).is_some_and(|t| t.group.0 == *b"bitm"),
    )?;
    doc.tag(bitmap).map(|t| TagKey::new(t.group, &t.name))
}

/// What the card says at once: leaf, type and game, the literal path, and
/// whether the shown map holds it.
fn identity(app: &App, key: &TagKey) -> [String; 4] {
    let leaf = crate::app::tag_tree::leaf(&key.path).to_owned();
    let kind = crate::app::kinds::group_word(key.group)
        .map_or_else(|| crate::app::kinds::group_id(key.group), str::to_owned);
    let here = tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(key)).is_some();
    let maps = app
        .index_now()
        .and_then(|ix| ix.reach(&crate::app::graph::Address::tag(key)))
        .map_or(0, |maps| maps.len());
    let place = place_line(app.shown_map_name(), here, maps);
    [leaf, format!("{kind} · Halo 2"), key.path.clone(), place]
}

/// Where the card says the tag is: its map count, and whether the map
/// the Tags tool shows (`shown`, the one the scope chip names) holds it
/// (`In 32 maps, not 00a_introduction`).
pub(crate) fn place_line(shown: Option<&str>, here: bool, maps: usize) -> String {
    let count = match maps {
        0 => None,
        1 => Some("In 1 map".to_owned()),
        n => Some(format!("In {n} maps")),
    };
    match (shown, count) {
        (Some(map), Some(count)) if here => format!("{count}, {map} among them"),
        (Some(map), Some(count)) => format!("{count}, not {map}"),
        (Some(map), None) if here => format!("In {map}"),
        (Some(map), None) => format!("Not in {map}"),
        (None, Some(count)) => count,
        (None, None) => "In no map read yet".to_owned(),
    }
}

/// What a card or pane says in place of a preview it cannot show: the
/// shown map lacks the tag, and opening the tag shows one of its maps.
pub(crate) const OPEN_TO_PREVIEW: &str = "Open the tag to preview it";

/// The one hover card. [`Card::draw`] runs once a frame, after every window
/// has had its chance to [`offer`].
#[derive(Default)]
pub(crate) struct Card {
    /// The tag offered and how long (s) it has been.
    held: Option<(TagKey, f32)>,
    visual: Visual,
    sound: Sound,
    fx: crate::fields::fx::FxUi,
    /// The bitmap found for a [`PeekKind::Texture`] tag.
    texture: Option<(PreviewKey, Option<TagKey>)>,
    /// The tag whose picture has had its "Loading" frame.
    loading: Option<TagKey>,
    /// The tag Space started a sound for; leaving it stops the sound.
    auditioning: Option<TagKey>,
    /// The card's height last frame, to keep it on screen.
    height: f32,
}

impl Card {
    pub(crate) fn draw(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        let offer = OFFER
            .with(|o| o.borrow_mut().take())
            .filter(|_| !ui.is_mouse_down(MouseButton::Left) && !ui.is_key_pressed(Key::Escape));
        if self.auditioning.as_ref().is_some_and(|key| offer.as_ref().is_none_or(|o| o.key != *key)) {
            app.sound_stop();
            self.auditioning = None;
        }
        let Some(offer) = offer else {
            self.held = None;
            return;
        };
        let held = match &mut self.held {
            Some((key, held)) if *key == offer.key => {
                *held += ui.io().delta_time();
                *held
            }
            _ => {
                self.held = Some((offer.key.clone(), 0.0));
                0.0
            }
        };
        let kind = peek_kind(offer.key.group);
        if let PeekKind::Sound { looping } = kind
            && !ui.io().want_text_input()
            && ui.is_key_pressed(Key::Space)
        {
            self.audition(app, &offer.key, looping);
        }
        let viewport = ui.main_viewport();
        let pos = card_pos(
            offer.min,
            offer.max,
            [CARD_W + 16.0, self.height],
            viewport.work_pos(),
            viewport.work_size(),
        );
        // SAFETY: a plain next-window request on the UI thread, read by the
        // tooltip begun next (condition 1 is Always).
        unsafe {
            use dear_imgui_rs::sys;
            sys::igSetNextWindowPos(sys::ImVec2 { x: pos[0], y: pos[1] }, 1, sys::ImVec2 { x: 0.0, y: 0.0 });
        }
        let Some(_tip) = ui.begin_tooltip() else { return };
        ui.dummy([CARD_W, 0.0]);
        let [leaf, kind_line, path, place] = identity(app, &offer.key);
        let (glyph, colour) = theme::type_glyph::tag(offer.key.group);
        ui.text_colored(colour, glyph);
        ui.same_line();
        ui.text(leaf);
        ui.text_disabled(kind_line);
        {
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + CARD_W);
            ui.text_wrapped(path);
            ui.text_disabled(place);
            if !offer.note.is_empty() {
                ui.text_disabled(&offer.note);
            }
        }
        // The picture's or waveform's place is laid out from the first
        // frame at its final size, a skeleton in it until it is read, so the
        // card never changes shape when it arrives (`theme::preview_slot`).
        let ready = held >= PEEK_DELAY;
        if !ready && kind != PeekKind::Info {
            crate::perf::keep_drawing("tag hover delay");
        }
        self.media(ui, app, &offer.key, kind, gpu, pictures, ready);
        self.height = ui.window_size()[1];
    }

    /// The card's media under its identity. `ready`: the peek delay has
    /// passed, so the picture or sound may be read.
    #[allow(clippy::too_many_arguments)]
    fn media(&mut self, ui: &Ui, app: &mut App, key: &TagKey, kind: PeekKind, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, ready: bool) {
        let picture = match kind {
            PeekKind::Picture => key.clone(),
            PeekKind::Stage if !ready => return,
            PeekKind::Stage => {
                match tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(key)) {
                    Some(id) => self.fx.hover(ui, app, id, gpu, pictures, CARD_W),
                    None => ui.text_disabled(OPEN_TO_PREVIEW),
                }
                return;
            }
            PeekKind::Texture => {
                let cache_key = preview_key(app, key);
                if self.texture.as_ref().is_none_or(|(old, _)| *old != cache_key) {
                    self.texture = Some((cache_key, texture_of(app, key)));
                }
                let Some((_, Some(bitmap))) = &self.texture else {
                    ui.text_disabled("No preview: no bitmap found in the shown map");
                    return;
                };
                ui.text_disabled("A texture it uses, not the rendered result");
                bitmap.clone()
            }
            PeekKind::Sound { looping } => {
                match tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(key)) {
                    Some(id) => {
                        if ready && self.sound.is_cold(app, id) {
                            // The read stalls its frame: the skeleton shows a frame first.
                            if self.loading.as_ref() == Some(key) {
                                self.sound.load(app, id, looping);
                            } else {
                                self.loading = Some(key.clone());
                                crate::perf::keep_drawing("tag preview loading");
                            }
                        }
                        let playing = self.auditioning.as_ref() == Some(key) && app.audition.state().playing;
                        self.sound.still(ui, id, app, CARD_W, playing, theme::type_glyph::tag(key.group));
                    }
                    None => ui.text_disabled("Open the tag to hear it"),
                }
                return;
            }
            PeekKind::Info => return,
        };
        // A render stalls the frame it runs in: the skeleton shows a frame
        // first, then the picture fades in over it in the same rectangle.
        if ready && self.visual.is_cold(app, &picture) {
            if self.loading.as_ref() == Some(&picture) {
                self.visual.prepare(app, &picture, gpu, pictures, "tag-peek-card", HOVER_SIZE);
            } else {
                self.loading = Some(picture.clone());
                crate::perf::keep_drawing("tag preview loading");
            }
        }
        let shown = !self.visual.is_cold(app, &picture);
        let visual = &self.visual;
        theme::preview_slot(ui, "##peek-picture", CARD_SLOT, theme::type_glyph::tag(picture.group), shown, |a, b, alpha| {
            visual.paint_into(ui, gpu, pictures, "tag-peek-card", a, b, alpha);
        });
    }

    /// Space on an offered sound: play it, or stop it.
    fn audition(&mut self, app: &mut App, key: &TagKey, looping: bool) {
        // Space is Studio's peek key too; on a sound it auditions only.
        app.frame.peek = None;
        let Some(id) = tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(key)) else {
            return;
        };
        self.sound.load(app, id, looping);
        self.sound.toggle(app);
        self.auditioning = app.audition.state().playing.then(|| key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card names the map the scope chip names, never a scenario
    /// nobody opened, and leads with where the tag is.
    #[test]
    fn the_card_says_where_the_tag_is_as_the_scope_chip_does() {
        assert_eq!(place_line(Some("00a_introduction"), false, 32), "In 32 maps, not 00a_introduction");
        assert_eq!(place_line(Some("01a_tutorial"), true, 37), "In 37 maps, 01a_tutorial among them");
        assert_eq!(place_line(Some("01a_tutorial"), true, 0), "In 01a_tutorial");
        assert_eq!(place_line(None, false, 1), "In 1 map");
        assert!(!OPEN_TO_PREVIEW.contains("scenario"));
    }

    #[test]
    fn each_group_previews_as_what_it_can_show() {
        let kind = |g: &[u8; 4]| peek_kind(map::FourCC(*g));
        assert_eq!(kind(b"bitm"), PeekKind::Picture);
        assert_eq!(kind(b"mode"), PeekKind::Picture);
        assert_eq!(kind(b"snd!"), PeekKind::Sound { looping: false });
        assert_eq!(kind(b"lsnd"), PeekKind::Sound { looping: true });
        assert_eq!(kind(b"deca"), PeekKind::Stage);
        assert_eq!(kind(b"effe"), PeekKind::Stage);
        assert_eq!(kind(b"prt3"), PeekKind::Stage);
        assert_eq!(kind(b"unic"), PeekKind::Info);
    }

    #[test]
    fn the_card_stands_beside_the_row_and_on_screen() {
        let screen = [1000.0, 700.0];
        let at = |min: [f32; 2], max: [f32; 2]| card_pos(min, max, [300.0, 400.0], [0.0, 0.0], screen);
        // Room at the right.
        assert_eq!(at([0.0, 100.0], [200.0, 120.0]), [212.0, 100.0]);
        // Only room at the left; raised to end on screen.
        assert_eq!(at([700.0, 600.0], [990.0, 620.0]), [388.0, 300.0]);
        // Neither: inside the screen, never off it.
        assert_eq!(at([100.0, 10.0], [900.0, 30.0]), [700.0, 10.0]);
    }

    #[test]
    fn a_texture_is_found_breadth_first_within_its_bounds() {
        let graph = |n: u32| match n {
            0 => vec![1, 2],
            1 => vec![3, 0],
            2 => vec![10],
            3 => vec![4],
            4 => vec![11],
            _ => Vec::new(),
        };
        assert_eq!(first_reached(0, graph, |n| n >= 10), Some(10));
        // Four hops is past the depth, and the start is never a hit.
        assert_eq!(first_reached(0, graph, |n| n == 11), None);
        assert_eq!(first_reached(0, graph, |n| n == 0), None);
    }

    #[test]
    fn texture_walk_stops_at_its_tag_budget() {
        let refs = |n: usize| if n == 0 { (1..=TEXTURE_BUDGET).collect() } else { vec![] };
        assert_eq!(first_reached(0, refs, |n| n == TEXTURE_BUDGET - 1), Some(TEXTURE_BUDGET - 1));
        assert_eq!(first_reached(0, refs, |n| n == TEXTURE_BUDGET), None);
    }

    /// Every preview says what it draws and what it does not, and a
    /// failed one says why: a reason always, as a sentence.
    #[test]
    fn a_preview_says_what_it_covers_and_why_it_failed() {
        let g = |s: &[u8; 4]| map::FourCC(*s);
        for group in [b"bitm", b"mode", b"hlmt", b"weap"] {
            let line = coverage(g(group), false);
            assert!(line.starts_with("Shows ") && line.contains(". "), "{line}");
        }
        assert_ne!(coverage(g(b"bitm"), true), coverage(g(b"bitm"), false), "a draft says so");
        assert_eq!(no_preview("this model has no visible bounds"), ("No preview", "This model has no visible bounds.".to_owned()));
        assert_eq!(no_preview("Layer 3 uses object animation.").1, "Layer 3 uses object animation.");
        assert_eq!(no_preview("  ").1, "The preview could not be drawn.");
    }

    /// A count names its scope, and a preview is behind the draft only
    /// for a list grown in its own tag.
    #[test]
    fn a_count_names_its_scope_and_a_grown_list_makes_the_preview_stale() {
        let objects = ("object", "objects");
        assert_eq!(drawn_by(3, objects, Some("ascension")), "Drawn by 3 objects in ascension");
        assert_eq!(drawn_by(1, objects, Some("ascension")), "Drawn by 1 object in ascension");
        assert_eq!(drawn_by(0, objects, None), "Drawn by no object in this map");
        assert!(behind_draft(&[0x1010], 0x1000, 0x40));
        assert!(!behind_draft(&[0x1040], 0x1000, 0x40), "the next tag's");
        assert!(!behind_draft(&[], 0x1000, 0x40));
    }
}
