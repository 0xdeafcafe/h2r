//! Bitmap, model and sound previews shared by the tag form, the command pane
//! and the hover card ([`Card`]) every tag list and reference row offers to
//! (docs/apps/studio/frame.md, "Tag hover card").
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use tags::localization::StringId;
use tags::object::Context;
use tags::repo::TagKey;

use crate::App;
use crate::app::art_reads::is_reading;
use crate::app::attach;
use crate::app::edited_map::AnyMap;
use crate::app::flat_picture::{bitmap_picture, shrink};
use crate::app::map_pack::Picture;
use crate::app::model_view::framing;
use crate::app::object_picture::{Floor, ObjectPicture, Shot, Stood};
use crate::app::tag_api;
use crate::theme;
use crate::ui::kit::layout::{self, Area};
use crate::ui::kit::tokens::{density, size, space};
use crate::ui::kit::{card::picture, popup_anchor, tile::media_image};
use crate::viewport::Gpu;

use super::super::map_list::MapListUi;
use super::peek::{CARD_W, card_pos, key_text, words};
pub(crate) use super::peek::{PeekKind, offer, offer_keyboard, peek_kind};
#[cfg(test)]
use super::peek::place_line;

#[path = "tag_preview/sound.rs"]
mod sound;
pub(crate) use sound::{Heard, Sound};

/// Which files a preview is read from: the disc, a folder or a map.
#[cfg(feature = "native")]
type ReadFrom = Option<std::path::PathBuf>;
/// The map the page opened: each has its number.
#[cfg(not(feature = "native"))]
type ReadFrom = u64;

type PreviewKey = (ReadFrom, Option<String>, TagKey, u64, Option<u64>, bool);

#[cfg(feature = "native")]
fn read_from(app: &App) -> ReadFrom {
    app.source().map(|source| source.path().to_path_buf())
}

#[cfg(not(feature = "native"))]
fn read_from(app: &App) -> ReadFrom {
    app.level
}

#[cfg(feature = "native")]
fn pixel_doc<'a>(app: &'a App, key: &TagKey) -> Option<&'a ::workspace::pixels::Doc> {
    if key.group.0 != *b"bitm" || app.browsing().is_some() { return None; }
    app.pixels.doc.as_ref().filter(|_| app.pixels.tag.as_deref() == Some(key_text(key).as_str()))
}

/// The bitmap's Pixels draft as it is by now.
#[cfg(feature = "native")]
fn draft(app: &App, key: &TagKey) -> Option<Picture> {
    pixel_doc(app, key).map(|d| Picture { width: d.width(), height: d.height(), rgba: d.composite() })
}

/// The count of its changes.
#[cfg(feature = "native")]
fn draft_rev(app: &App, key: &TagKey) -> Option<u64> {
    pixel_doc(app, key).map(|d| d.rev())
}

/// A page draws no pixels of its own.
#[cfg(not(feature = "native"))]
fn draft(_: &App, _: &TagKey) -> Option<Picture> {
    None
}

#[cfg(not(feature = "native"))]
fn draft_rev(_: &App, _: &TagKey) -> Option<u64> {
    None
}

fn preview_key(app: &App, key: &TagKey, lit: bool) -> PreviewKey {
    (
        read_from(app),
        app.shown_map_name().map(str::to_owned),
        key.clone(),
        app.shown_tags().rev(),
        draft_rev(app, key),
        // A bitmap has no light to turn off.
        lit || key.group.0 == *b"bitm",
    )
}

enum Media {
    Image(Arc<Picture>),
    Model {
        id: ExternalTextureId,
        _texture: wgpu::Texture,
        /// The picture's pixel size, the well's when drawn in one.
        size: [u32; 2],
        camera: Camera,
        bounds: framing::Bounds,
        stood: Vec<Stood>,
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
    /// Whether this picture has the fixed light of a thumbnail.
    thumbnail: bool,
    /// The pixel size of the well being drawn.
    wanted: Option<[u32; 2]>,
    /// The model by the game's renderer, and its picture when it has one:
    /// shown in place of the plain one that was read.
    whole: ObjectPicture,
    lit: Option<TextureId>,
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
        thumbnail: bool,
    ) {
        self.thumbnail = thumbnail;
        self.well = Some(height);
        let well = Area::here(ui, [ui.content_region_avail()[0], height]);
        let scale = ui.io().display_framebuffer_scale();
        let wanted = [
            (well.width() * scale[0]).round().max(1.0) as u32,
            (well.height() * scale[1]).round().max(1.0) as u32,
        ];
        self.wanted = Some(wanted);
        self.draw(ui, app, key, gpu, pictures, slot, well.width());
        self.well = None;
        self.wanted = None;
    }

    /// Whether the picture for `key` is not read yet: the next `draw` reads
    /// it (a render takes a moment), so a caller can show [`Self::loading`]
    /// for a frame first.
    pub(in crate::ui) fn is_cold(&self, app: &App, key: &TagKey) -> bool {
        let cache_key = preview_key(app, key, true);
        self.current.as_ref().is_none_or(|(old, _)| old != &cache_key)
    }

    /// Use the tag field's image cache and draft handling without reserving
    /// any space while a bitmap is missing or still being read. Models use
    /// the Library worker so the command field never waits for a GPU render.
    pub(in crate::ui) fn hover_bitmap(&mut self, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str) -> Option<Arc<Picture>> {
        if key.group.0 != *b"bitm" { return None; }
        self.prepare(app, key, gpu, pictures, slot, HOVER_SIZE, true);
        match &self.current {
            Some((_, Ok(Media::Image(picture)))) => Some(picture.clone()),
            _ => None,
        }
    }

    /// Read the picture for `key` (rendered at `size` pixels) unless it is
    /// the one held. A render takes a moment: the frame it runs in stalls.
    fn prepare(&mut self, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str, size: [u32; 2], lit: bool) {
        if let Some(id) = self.retired.take() {
            gpu.retire(id);
        }
        let cache_key = preview_key(app, key, lit);
        if self.current.as_ref().is_none_or(|(old, _)| old != &cache_key) {
            if let Some((_, Ok(Media::Model { id, .. }))) = self.current.take() {
                gpu.retire(id);
            }
            pictures.forget(gpu, slot);
            self.resize = None;
            let bitmap = key.group.0 == *b"bitm";
            self.current = read(app, key, bitmap, gpu, size, lit).map(|media| (cache_key, media));
        }
    }

    /// The model of `key` as the game draws it, at the
    /// size of the plain one.
    fn light(&mut self, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, thumbnail: bool) {
        self.lit = None;
        let Some((_, Ok(Media::Model { size, camera, bounds, stood, .. }))) = &self.current else { return };
        // A picture from another map can use its quick preview. The full
        // renderer reads only the shown map, including the child objects.
        let Some(id) = tag_api::find_tag(app.shown_tags(), &key_text(key)) else { return };
        if stood.first().is_none_or(|model| model.object != id)
            || app.shown_tags().tag(id).is_some_and(|tag| matches!(tag.access, crate::app::tag_doc::Access::None(_)))
        {
            return;
        }
        let objects: Vec<_> = stood.iter().map(|one| one.object).collect();
        self.whole.follow(app, &objects, gpu.ctx);
        let shot = Shot {
            camera: *camera,
            size: *size,
            seconds: thumbnail.then_some(0.0),
            flat: !app.lit(),
            background: preview::WELL_BACKGROUND,
            floor: Floor::Fitted(*bounds),
            backdrop: Some(app.model_view.backdrop),
        };
        self.lit = if thumbnail {
            self.whole.draw_thumbnail(app, gpu, shot, stood)
        } else {
            self.whole.draw(app, gpu, shot, stood)
        };
    }

    /// The held picture fitted and centred in `a`..`b` at `alpha` (a
    /// [`crate::ui::kit::card::picture::preview_slot`]'s fill); a failed one says why there.
    fn paint_into(&self, ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str, a: [f32; 2], b: [f32; 2], alpha: f32) {
        let room = [b[0] - a[0], b[1] - a[1]];
        let tint = theme::faded(theme::IMAGE, alpha);
        match self.current.as_ref().map(|(_, value)| value) {
            Some(Ok(Media::Image(pic))) => {
                if let Some(tex) = pictures.picture(gpu, slot, pic) {
                    picture::fitted(ui, tex, [pic.width as f32, pic.height as f32], [a, room], 1.0, tint);
                }
            }
            Some(Ok(Media::Model { id, size, .. })) => {
                picture::fitted(ui, self.lit.unwrap_or(id.texture_id()), size.map(|v| v as f32), [a, room], 1.0, tint);
            }
            Some(Err(message)) => {
                let (title, hint) = no_preview(message);
                picture::unavailable_at(ui, [a, b], alpha, title, &hint);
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
        let thumbnail = self.thumbnail || self.well.is_none();
        let lit = thumbnail || app.lit();
        self.prepare(app, key, gpu, pictures, slot, self.wanted.unwrap_or(HOVER_SIZE), lit);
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
                        self.current = read(app, key, bitmap, gpu, wanted, lit).map(|media| (cache_key, media));
                    }
                    self.resize = None;
                } else {
                    crate::perf::keep_drawing("tag preview resize");
                }
            }
        }
        self.light(app, key, gpu, thumbnail);
        let covers = coverage(key.group, draft_rev(app, key).is_some());
        self.show_media(ui, gpu, pictures, slot, edge, covers);
    }

    fn show_media(&self, ui: &Ui, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, slot: &str, edge: f32, covers: &str) {
        let media = self.current.as_ref().map(|(_, value)| value);
        let width = edge.min(ui.content_region_avail()[0]);
        if let Some(height) = self.well {
            let image = match media {
                Some(Ok(Media::Image(pic))) => pictures.picture(gpu, slot, pic).map(|tex| (tex, [pic.width as f32, pic.height as f32])),
                Some(Ok(Media::Model { id, size, .. })) => Some((self.lit.unwrap_or(id.texture_id()), size.map(|v| v as f32))),
                _ => None,
            };
            if image.is_none() && matches!(media, Some(Ok(_))) {
                return;
            }
            layout::column_wide(ui, width, |column| {
                column.gap(density::space().item_spacing[1]);
                column.band(height, |area| {
                    match (media, image) {
                        (_, Some((tex, pixels))) => picture::in_well(ui, area.height(), pixels, tex),
                        (Some(Err(message)), _) => {
                            let (title, hint) = no_preview(message);
                            picture::unavailable(ui, area.height(), title, &hint);
                        }
                        (None, _) => picture::loading(ui, area.height()),
                        _ => {}
                    }
                });
                if image.is_some() {
                    column.put(|_| crate::ui::kit::words::note(ui, covers, None));
                }
            });
            return;
        }
        let (tex, shown) = match media {
            Some(Ok(Media::Image(pic))) => {
                let Some(tex) = pictures.picture(gpu, slot, pic) else { return };
                let scale = (width / pic.width.max(pic.height).max(1) as f32).min(1.0);
                (tex, [pic.width as f32 * scale, pic.height as f32 * scale])
            }
            Some(Ok(Media::Model { id, .. })) => (self.lit.unwrap_or(id.texture_id()), [width, width * 0.75]),
            Some(Err(message)) => {
                let (title, hint) = no_preview(message);
                crate::ui::kit::feedback::empty_state(ui, crate::theme::icon::PACKAGE, title, &hint);
                return;
            }
            None => return,
        };
        Area::here(ui, shown).draw(ui, |area| media_image(ui, tex, area.size()));
    }
}

/// What a preview of a `group` tag draws and what it does not: the line
/// under the picture (docs/apps/studio/editor-tags.md, "The side").
/// `draft` is a bitmap shown from its Pixels draft.
pub(crate) fn coverage(group: map::FourCC, draft: bool) -> &'static str {
    match &group.0 {
        b"bitm" if draft => "Shows the draft's first image, its layers flattened. Its smaller copies and the other images are in Picture.",
        b"bitm" => "Shows the first image at its full size. Its smaller copies and the other images are in Picture.",
        b"mode" => "Shows the render model's default permutations. The others are in Preview.",
        b"hlmt" => "Shows the model, default variant. The others are in Preview.",
        _ => "Shows the object's model, default variant. The others are in Preview.",
    }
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

/// What a preview is made of, as it is read from the map.
enum Source {
    Image(Picture),
    Model(TagId, Vec<(Piece, Matrix)>),
}

/// The preview of `key`, or why there is none. None while it is on its way
/// from the disc.
fn read(app: &mut App, key: &TagKey, bitmap: bool, gpu: &mut Gpu<'_>, size: [u32; 2], lit: bool) -> Option<Result<Media, String>> {
    if let Some(picture) = draft(app, key) {
        return Some(Ok(Media::Image(Arc::new(shrink(&picture, 480)))));
    }
    let mut what = std::hash::DefaultHasher::new();
    key.hash(&mut what);
    let source = app.disc().read(("tag preview", what.finish()), || {
        let (mut map, mut files, id) = app.tag_preview_source(key)?;
        if bitmap {
            return bitmap_picture(&mut map, &mut files, id, 0).map(Source::Image);
        }
        pieces_of(&mut map, &mut files, key.group, id).map(|pieces| Source::Model(id, pieces))
    });
    match source {
        Err(why) if is_reading(&why) => None,
        Err(why) => Some(Err(why)),
        Ok(Source::Image(picture)) => Some(Ok(Media::Image(Arc::new(shrink(&picture, 480))))),
        Ok(Source::Model(id, pieces)) => Some(model(id, key, &pieces, gpu, size, lit)),
    }
}

fn model(id: TagId, key: &TagKey, pieces: &[(Piece, Matrix)], gpu: &mut Gpu<'_>, size: [u32; 2], lit: bool) -> Result<Media, String> {
    let places: Vec<_> = pieces.iter().map(|(piece, place)| (piece, *place)).collect();
    let mut points = Vec::new();
    let hilt = places.first().is_some_and(|(piece, _)| framing::sword_at_rest(&key.path, piece));
    let collect = if hilt { framing::visible_opaque } else { framing::visible };
    for (piece, place) in &places {
        let nodes = scenario_edit::native_view::rest_nodes(&piece.model.model, place);
        collect(piece, &nodes, &mut points);
    }
    let bounds = framing::bounds(&points).ok_or("This model has no visible bounds")?;
    let camera = framing::fit(bounds, &points, framing::angles(key.group.0, bounds), size, 0.0);
    let texture = preview::render(gpu.device, gpu.queue, &places, &camera, size, preview::WELL_BACKGROUND, lit);
    let view = texture.create_view(&Default::default());
    let texture_id = gpu
        .renderer
        .register_external_texture(&view)
        .map_err(|e| e.to_string())?;
    let stood = places.into_iter().enumerate().map(|(n, (piece, place))| {
        let mut stood = Stood::of(piece);
        if n == 0 {
            stood.object = id;
        }
        Stood { place, ..stood }
    }).collect();
    Ok(Media::Model { id: texture_id, _texture: texture, size, camera, bounds, stood })
}

/// An object with the children of its variant, or a render model drawn alone.
fn pieces_of(
    map: &mut AnyMap,
    files: &mut ::assets::ResourceFiles,
    group: map::FourCC,
    id: TagId,
) -> Result<Vec<(Piece, Matrix)>, String> {
    let alone = |piece| vec![(piece, Matrix::IDENTITY)];
    match &group.0 {
        b"mode" => preview::render_model(map, files, id).map(alone),
        b"hlmt" => {
            let ctx = Context::read(map).map_err(|e| e.to_string())?;
            let resolved = ctx.resolve_model(id, StringId(0)).map_err(|e| e.to_string())?;
            let model = resolved.render_model.ok_or("This tag has no render model")?;
            preview::render_model(map, files, model.id).map(alone)
        }
        _ => {
            let ctx = Context::read(map).map_err(|e| e.to_string())?;
            attach::object_at_rest(map, &ctx, files, id, None, &mut Vec::new())
        }
    }
}

// ---- the hover card ----

/// How long the pointer (or a list's cursor) rests on a tag before its
/// picture or waveform is read. Its identity shows at once.
pub(crate) const PEEK_DELAY: f32 = 0.27;
/// The card's picture slot: the card's width at the 4:3 the model renders
/// take ([`HOVER_SIZE`]); a bitmap is fitted and centred in it.
const CARD_SLOT: [f32; 2] = [CARD_W, CARD_W * 0.75];
/// The card's waveform band.
const WAVE_H: f32 = size::WAVE_TRACK + 2.0 * space::EDGE;
/// The most tags walked, and hops, to find the bitmap an effect or decal uses.
const TEXTURE_BUDGET: usize = 48;
const TEXTURE_DEPTH: usize = 3;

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
    let id = tag_api::find_tag(doc, &key_text(key))?;
    let bitmap = first_reached(
        id,
        |tag| doc.tag_refs(tag, app.session.scenario()).links.iter().map(|l| l.tag).collect(),
        |tag| doc.tag(tag).is_some_and(|t| t.group.0 == *b"bitm"),
    )?;
    doc.tag(bitmap).map(|t| TagKey::new(t.group, &t.name))
}

/// What a page says where `h2studio` draws an effect.
#[cfg(not(feature = "native"))]
pub(crate) const NO_EFFECT: &str = "Not in the browser: an effect is drawn in h2studio";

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
    #[cfg(feature = "native")]
    fx: crate::fields::fx::FxUi,
    /// The last shader shown, on its ball.
    material: Box<crate::ui::screens::material::disc::Disc>,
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
        let (offer, forced) = super::peek::offered(ui, app);
        if self.auditioning.as_ref().is_some_and(|key| offer.as_ref().is_none_or(|o| o.key != *key)) {
            Sound::stop(app);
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
            && !forced
            && !ui.io().want_text_input()
            && ui.is_key_pressed(Key::Space)
        {
            self.audition(app, &offer.key, looping);
        }
        let viewport = ui.main_viewport();
        let pos = card_pos(
            offer.min,
            offer.max,
            [CARD_W + 2.0 * space::EDGE, self.height],
            viewport.work_pos(),
            viewport.work_size(),
        );
        popup_anchor::next_at(pos);
        let Some(_tip) = ui.begin_tooltip() else { return };
        ui.dummy([CARD_W, 0.0]);
        words(ui, app, &offer);
        // The picture's or waveform's place is laid out from the first
        // frame at its final size, a skeleton in it until it is read, so the
        // card never changes shape when it arrives (`crate::ui::kit::card::picture::preview_slot`).
        let ready = forced || held >= PEEK_DELAY;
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
            #[cfg(not(feature = "native"))]
            PeekKind::Stage => {
                crate::ui::kit::words::muted(ui, NO_EFFECT);
                return;
            }
            #[cfg(feature = "native")]
            PeekKind::Stage => {
                match tag_api::find_tag(app.shown_tags(), &key_text(key)) {
                    Some(id) => self.fx.hover(ui, app, id, gpu, pictures, CARD_W),
                    None => crate::ui::kit::words::muted(ui, OPEN_TO_PREVIEW),
                }
                return;
            }
            PeekKind::Material => {
                if self.material(ui, app, key, gpu, ready) {
                    return;
                }
                let Some(bitmap) = self.used_texture(ui, app, key) else { return };
                bitmap
            }
            PeekKind::Texture => {
                let Some(bitmap) = self.used_texture(ui, app, key) else { return };
                bitmap
            }
            PeekKind::Sound { looping } => {
                match tag_api::find_tag(app.shown_tags(), &key_text(key)) {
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
                        let playing = self.auditioning.as_ref() == Some(key) && Sound::playing(app);
                        self.sound.still(ui, id, app, CARD_W, playing, theme::type_glyph::tag(key.group));
                    }
                    None => crate::ui::kit::words::muted(ui, "Open the tag to hear it"),
                }
                return;
            }
            PeekKind::Info => return,
        };
        // A render stalls the frame it runs in: the skeleton shows a frame
        // first, then the picture fades in over it in the same rectangle.
        if ready && self.visual.is_cold(app, &picture) {
            if self.loading.as_ref() == Some(&picture) {
                self.visual.prepare(app, &picture, gpu, pictures, "tag-peek-card", HOVER_SIZE, true);
            } else {
                self.loading = Some(picture.clone());
                crate::perf::keep_drawing("tag preview loading");
            }
        }
        let shown = !self.visual.is_cold(app, &picture);
        if shown {
            self.visual.light(app, &picture, gpu, true);
        }
        let visual = &self.visual;
        Area::here(ui, CARD_SLOT).draw(ui, |area| {
            picture::preview_slot(ui, "##peek-picture", area.size(), theme::type_glyph::tag(picture.group), shown, |a, b, alpha| {
                visual.paint_into(ui, gpu, pictures, "tag-peek-card", a, b, alpha);
            });
        });
    }

    /// The texture a tag draws with, for one that has no picture of its own.
    fn used_texture(&mut self, ui: &Ui, app: &App, key: &TagKey) -> Option<TagKey> {
        let cache_key = preview_key(app, key, true);
        if self.texture.as_ref().is_none_or(|(old, _)| *old != cache_key) {
            self.texture = Some((cache_key, texture_of(app, key)));
        }
        let Some((_, Some(bitmap))) = &self.texture else {
            crate::ui::kit::words::muted(ui, "No preview: no bitmap found in the shown map");
            return None;
        };
        crate::ui::kit::words::muted(ui, "A texture it uses, not the rendered result");
        Some(bitmap.clone())
    }

    /// A shader on a ball, or why there is none. False for one which draws
    /// nothing there, as a particle's.
    fn material(&mut self, ui: &Ui, app: &mut App, key: &TagKey, gpu: &mut Gpu<'_>, ready: bool) -> bool {
        let Some(id) = tag_api::find_tag(app.shown_tags(), &key_text(key)) else {
            crate::ui::kit::words::muted(ui, OPEN_TO_PREVIEW);
            return true;
        };
        let read = if ready { self.material.ball(app, gpu, id, HOVER_SIZE) } else { None };
        if matches!(read, Some(Ok(_))) && self.material.is_blank() {
            return false;
        }
        if ready && read.is_none() {
            crate::perf::keep_drawing("tag preview loading");
        }
        Area::here(ui, CARD_SLOT).draw(ui, |area| {
            picture::preview_slot(ui, "##peek-material", area.size(), theme::type_glyph::tag(key.group), read.is_some(), |a, b, alpha| match &read {
                Some(Ok(texture)) => {
                    let tint = theme::ink(theme::white(alpha));
                    picture::fitted(ui, *texture, HOVER_SIZE.map(|n| n as f32), [a, [b[0] - a[0], b[1] - a[1]]], f32::INFINITY, tint);
                }
                Some(Err(why)) => {
                    let (title, hint) = no_preview(why);
                    picture::unavailable_at(ui, [a, b], alpha, title, &hint);
                }
                None => {}
            });
        });
        true
    }

    /// Space on an offered sound: play it, or stop it.
    fn audition(&mut self, app: &mut App, key: &TagKey, looping: bool) {
        // Space is Studio's peek key too; on a sound it auditions only.
        app.frame.peek = None;
        let Some(id) = tag_api::find_tag(app.shown_tags(), &key_text(key)) else {
            return;
        };
        self.sound.load(app, id, looping);
        self.sound.toggle(app);
        self.auditioning = Sound::playing(app).then(|| key.clone());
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
        assert_eq!(kind(b"shad"), PeekKind::Material);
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
}
