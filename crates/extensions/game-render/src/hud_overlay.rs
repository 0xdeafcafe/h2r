//! The overlay's stages: the HUD's and the menus' runs, movies, the
//! present's blit and the frame tail, each placed at its point in the
//! frame (docs/engine/native-render/post/native-post-hud.md, "The HUD on the overlay") with
//! the UI fit the layout rule sets there ([`set_ui_fit`]).
//!
//! The overlay's glyphs are every list's to share: [`fonts`] is the disc's fonts
//! as the game serves them, [`assets`] the loaded map's overlay assets and
//! [`fill_glyphs`] puts a list's glyphs into their pages, each decoded once;
//! [`place_menu`] fills before it places. [`menu_text`] shapes a menu label from
//! the same fonts.

pub mod map_glyphs;
pub(crate) mod menu_text;
pub(crate) mod widen;

pub(crate) mod forge;
mod canvas;
pub(crate) mod incursion;
pub(crate) mod maps_coming;
mod pogo_icon;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use guest_layout::memory::GuestMemory;
use frame_scene::{Overlay, OverlayKind, OverlayTexture, ViewSlot};
use frame_types::Slot as FrameSlot;
use gfx::external::{ExternalAttachments, UiFit};
use hud_edit::render::{Art, Fonts};
use map::TagId;
use native_render::overlay::{GlyphPages, NoGlyphs, OverlayAssets, OverlayImage, OverlayPlan};
use native_render::program::ViewInputs;
use native_render::ui_gpu::{OverlayGpu, OverlayResidency, OverlayTextures};
use native_render::{Stage, StageWork};

use crate::native_map::NativeMap;

/// A map read for the menus' bitmap images: the map and its decoded
/// bitmaps.
struct MenuArt {
    map: NativeMap,
    art: Art,
    /// The loaded map's name, for [`game_core::hires`].
    name: String,
}

/// The map whose overlay assets are held, the assets (one generation a
/// map, so the resident textures are not replaced between passes), and the
/// map read for the menus' images.
#[derive(Default)]
struct Slot {
    map: Option<(String, u64)>,
    art: Option<Arc<Mutex<MenuArt>>>,
    assets: Arc<Mutex<OverlayAssets>>,
}

static SLOT: LazyLock<Mutex<Slot>> = LazyLock::new(Mutex::default);

/// The GPU cache keys both bitmaps and glyph pages by this stamp.
fn asset_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The map's overlay assets, shared by the menus' passes; `None` with no
/// map loaded.
pub fn assets(mem: &dyn GuestMemory) -> Option<Arc<Mutex<OverlayAssets>>> {
    slot(mem).map(|(_, assets)| assets)
}

/// The slot for the loaded map: its read for the menus' images and its
/// overlay assets; `None` with no map loaded. The first ask on a map reads
/// it on the calling thread, as the game has its bitmaps once the map is
/// loaded: the first frame that draws the map's widgets has their images.
/// A failed open logs the map's name and leaves the pass empty.
fn slot(mem: &dyn GuestMemory) -> Option<(Arc<Mutex<MenuArt>>, Arc<Mutex<OverlayAssets>>)> {
    let name = crate::health::loaded_map_name(mem).ok().filter(|n| !n.is_empty())?;
    let generation = render_bridge::native_map_work::generation();
    let mut slot = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if slot.art.is_none() || slot.map.as_ref().is_none_or(|(n, g)| *n != name || *g != generation) {
        let art = match crate::native_map::open(&name) {
            Ok((map, files)) => MenuArt { map, art: Art::new(files), name: name.clone() },
            Err(e) => {
                render_bridge::gap::once(format_args!("menu overlay: {name}: the loaded map does not open ({e}); menus draw as nothing"));
                return None;
            }
        };
        slot.map = Some((name, generation));
        slot.art = Some(Arc::new(Mutex::new(art)));
        slot.assets = Arc::new(Mutex::new(OverlayAssets { generation: asset_generation(), ..OverlayAssets::default() }));
    }
    let art = slot.art.clone()?;
    Some((art, slot.assets.clone()))
}

/// Runs `f` on the map read for the overlay's images (the loaded map's):
/// `None` with no map loaded.
pub(crate) fn with_art_map<T>(mem: &dyn GuestMemory, f: impl FnOnce(&mut NativeMap) -> T) -> Option<T> {
    let (art, _) = slot(mem)?;
    let mut a = art.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(&mut a.map))
}

/// Places `part` (HUD quads whose stages name bitmap images), tagged
/// [`ViewSlot::Hud`], at this
/// point in the frame with the map's assets, its images decoded first:
/// whether it was placed. With no map loaded, or when an image does not
/// decode, nothing is placed.
pub(crate) fn place_hud(mem: &mut dyn GuestMemory, part: Overlay) -> bool {
    place_slotted(mem, part, ViewSlot::Hud, None)
}

/// [`place_hud`] for a menu's quad (a shader bitmap widget's), tagged
/// [`ViewSlot::Ui`].
pub(crate) fn place_ui(mem: &mut dyn GuestMemory, part: Overlay) -> bool {
    place_slotted(mem, part, ViewSlot::Ui, None)
}

pub(crate) fn place_widget(mem: &mut dyn GuestMemory, part: Overlay, source: Option<u32>) -> bool {
    place_slotted(mem, part, ViewSlot::Hud, source)
}

fn place_slotted(mem: &mut dyn GuestMemory, mut part: Overlay, view: ViewSlot, source: Option<u32>) -> bool {
    part.set_slot(view);
    let Some((art, assets)) = slot(mem) else { return false };
    {
        let mut a = art.lock().unwrap_or_else(|e| e.into_inner());
        let mut assets = assets.lock().unwrap_or_else(|e| e.into_inner());
        if !decode_images(&mut a, &part, &mut assets) {
            return false;
        }
        if let Some(source) = source {
            pogo_icon::apply(&a.map, &mut assets, &mut part, source);
        }
    }
    let _ = render_bridge::scene_step::with_overlay(|o| o.append(&part));
    place(mem, Arc::new(part), assets)
}

/// Places `part` (a string's runs over the glyph pages), tagged `slot`
/// (the HUD's or the UI's), at this point in the frame, every glyph of
/// it in the pages first: whether it was placed. A glyph the fonts do
/// not give places nothing.
pub(crate) fn place_text(
    mem: &mut dyn GuestMemory,
    mut part: Overlay,
    view: ViewSlot,
) -> bool {
    part.set_slot(view);
    let Some((_, assets)) = slot(mem) else { return false };
    let Some(fonts) = fonts() else { return false };
    let glyphs = map_glyphs::current(mem);
    {
        // The pages at the display's density, as `place_menu` keeps them.
        let (scale, side) = atlas_for(crate::render_aspect::layout_output());
        let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
        fit_glyph_pages(&mut a, scale, side);
        if fill_with_map(&mut a.glyphs, &part, &fonts, scale, glyphs.as_deref()).is_err() {
            return false;
        }
    }
    let _ = render_bridge::scene_step::with_overlay(|o| o.append(&part));
    place(mem, Arc::new(part), assets)
}

/// Glyph pages for text before the game publishes a map.
static NO_MAP_ASSETS: LazyLock<Arc<Mutex<OverlayAssets>>> = LazyLock::new(Default::default);

/// A string's runs (`hud_native::draw_string`) placed like [`place_text`],
/// but a string always draws: with no map loaded it uses glyph pages of
/// its own, and full pages are cleared and filled again. `Err` names what
/// stopped it.
pub(crate) fn place_string(mem: &mut dyn GuestMemory, mut part: Overlay, view: ViewSlot) -> Result<(), String> {
    part.set_slot(view);
    let assets = slot(mem).map_or_else(|| Arc::clone(&NO_MAP_ASSETS), |(_, a)| a);
    let fonts = fonts().ok_or("the disc's fonts are not readable yet")?;
    let glyphs = map_glyphs::current(mem);
    {
        let (scale, side) = atlas_for(crate::render_aspect::layout_output());
        let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
        fit_glyph_pages(&mut a, scale, side);
        match fill_with_map(&mut a.glyphs, &part, &fonts, scale, glyphs.as_deref()) {
            Ok(()) => {}
            Err(MissingGlyph { why: GlyphMissing::Room, .. }) => {
                a.glyphs = GlyphPages::new(side);
                a.generation = asset_generation();
                fill_with_map(&mut a.glyphs, &part, &fonts, scale, glyphs.as_deref())
                    .map_err(|m| format!("font {} glyph {}: {:?} in empty pages", m.font, m.index, m.why))?;
            }
            Err(m) => return Err(format!("font {} glyph {}: {:?}", m.font, m.index, m.why)),
        }
    }
    let _ = render_bridge::scene_step::with_overlay(|o| o.append(&part));
    place(mem, Arc::new(part), assets);
    Ok(())
}

/// Decodes the images `part`'s quads name into `assets`, their material's
/// and their shader stages': whether each did.
/// [`decode_images`], naming the image that did not decode.
fn decode_named(a: &mut MenuArt, part: &Overlay, assets: &mut OverlayAssets) -> Result<(), String> {
    // An offscreen's items too: the motion sensor's blips and passes.
    for texture in part.textures() {
        let OverlayTexture::Bitmap { tag, image } = texture else { continue };
        if assets.images.contains_key(&(tag, image)) {
            continue;
        }
        let picked = pick(a, tag, image)
            .map_err(|e| format!("bitmap {tag:#010x} image {image} did not decode: {e:?}"))?;
        assets.images.insert((tag, image), picked);
    }
    Ok(())
}

/// The menu cards have first choice. Other images use the local pack only
/// when the pixels match the current map. All UVs keep their guest basis.
fn pick(a: &mut MenuArt, tag: u32, image: u16) -> Result<OverlayImage, String> {
    let card = crate::hires::lookup(&a.name, tag, image);
    let original = pick_from(&card, || a.art.image(&mut a.map, TagId(tag), usize::from(image)))?;
    #[cfg(not(target_arch = "wasm32"))]
    if card.is_none()
        && let Some(large) = crate::upscale::overlay(&a.map, TagId(tag), image, original.width, original.height, &original.rgba)
    {
        return Ok(large);
    }
    Ok(original)
}

fn pick_from<'a, E>(
    substitute: &Option<crate::hires::Picture>,
    decode: impl FnOnce() -> Result<(u32, u32, &'a [u8]), E>,
) -> Result<OverlayImage, E> {
    if let Some(p) = substitute {
        return Ok(OverlayImage { width: p.width, height: p.height, rgba: p.rgba.clone() });
    }
    let (width, height, rgba) = decode()?;
    Ok(OverlayImage { width, height, rgba: rgba.into() })
}

fn decode_images(a: &mut MenuArt, part: &Overlay, assets: &mut OverlayAssets) -> bool {
    // An offscreen's items too: the motion sensor's blips and passes.
    for texture in part.textures() {
        let OverlayTexture::Bitmap { tag, image } = texture else { continue };
        if assets.images.contains_key(&(tag, image)) {
            continue;
        }
        let Ok(picked) = pick(a, tag, image) else {
            return false;
        };
        assets.images.insert((tag, image), picked);
    }
    true
}

/// Why a font did not give a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphMissing {
    /// No such font: a line the table lacks, or a file not read.
    Font,
    /// The glyph's record is out of range or its pixel stream is malformed.
    Decode,
    /// Its page has no room for it.
    Room,
}

/// A glyph a list's text run draws that its font did not give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingGlyph {
    /// The engine font, as the run's material names it.
    pub font: u16,
    /// The font's glyph record.
    pub index: u32,
    pub why: GlyphMissing,
}

/// The largest scale the glyph pages rasterise at: past it a page's side
/// stops holding a screen's glyphs, and the remainder over the cap
/// magnifies a glyph rasterised at the cap (a fraction over 1 at 8K).
pub const MAX_ATLAS_SCALE: u32 = 8;

/// The glyph pages' rasterisation scale and page side for a window
/// `output`: the guest canvas's exact uniform fit scale (device pixels per
/// guest pixel, 4.5 at 3840x2160), so a glyph texel is one device pixel
/// when the glyph is drawn on a whole pixel (the plan snaps it, and
/// [`font::coverage::scaled_size`] rounds its size to whole pixels).
/// Capped at [`MAX_ATLAS_SCALE`], 1 with no window worth fitting. The page
/// side doubles past scale 1, so a page still holds a screen's glyphs; the
/// pages' RGBA texels are 16 MB at most per font.
pub fn atlas_for(output: (u32, u32)) -> (f32, u32) {
    let scale = if output.0 == 0 || output.1 == 0 {
        1.0
    } else {
        render_bridge::ui_layout::uniform_scale(output).max(1.0).min(MAX_ATLAS_SCALE as f32)
    };
    let side = if scale > 1.0 { GlyphPages::PAGE * 2 } else { GlyphPages::PAGE };
    (scale, side)
}

/// The glyph pages' rasterisation scale and page side as the last
/// `place_menu` left them (0, 0 before the first one): `render.stats`'s
/// `ui` (docs/extensions/agent/agent-api.md).
/// The scale is an `f32`'s bits.
static ATLAS_SCALE: AtomicU32 = AtomicU32::new(0);
static ATLAS_SIDE: AtomicU32 = AtomicU32::new(0);

/// Resize the glyph pages when their owning atlas first draws at a new density.
fn fit_glyph_pages(assets: &mut OverlayAssets, scale: f32, side: u32) {
    if assets.glyph_scale != scale || assets.glyphs.side() != side {
        assets.glyphs = GlyphPages::new(side);
        assets.glyph_scale = scale;
        assets.generation = asset_generation();
    }
    ATLAS_SCALE.store(scale.to_bits(), Ordering::Relaxed);
    ATLAS_SIDE.store(side, Ordering::Relaxed);
}

/// The glyph pages' rasterisation scale (rounded to whole, for the
/// report) and page side now.
pub fn atlas_state() -> (u32, u32) {
    let scale = f32::from_bits(ATLAS_SCALE.load(Ordering::Relaxed));
    (scale.round() as u32, ATLAS_SIDE.load(Ordering::Relaxed))
}

/// A coloured glyph's page texels: each texel of the `wide` page copy
/// takes the colour of the ARGB4444 pixel its centre lies in (`pixels`,
/// `width` to a row, each nibble times 17, the page copy at any ratio to
/// the glyph) and its own byte of `coverage`.
fn coloured(pixels: &[u16], width: u16, coverage: &[u8], wide: u16) -> Vec<u8> {
    let (width, wide) = (usize::from(width), usize::from(wide).max(1));
    let (rows, tall) = (coverage.len() / wide, (pixels.len() / width.max(1)).max(1));
    let mut rgba = Vec::with_capacity(coverage.len() * 4);
    for (at, &alpha) in coverage.iter().enumerate() {
        let (row, col) = ((2 * (at / wide) + 1) * tall / (2 * rows.max(1)), (2 * (at % wide) + 1) * width / (2 * wide));
        let px = pixels.get(row * width + col).copied().unwrap_or(0xfff);
        let channel = |shift: u16| ((px >> shift & 0xf) * 17) as u8;
        rgba.extend([channel(8), channel(4), channel(0), alpha]);
    }
    rgba
}

/// Puts every glyph of `overlay`'s text runs into their pages at
/// `atlas_scale` times its size: for each engine font (the run's
/// material's) and glyph index not in its page, the glyph decoded from
/// `fonts` once, its ARGB4444 alpha times 17 resampled to the page's
/// density ([`font::coverage::upsample`], the display side of the glyph
/// filter: the edge on the half-brightness contour, so a stroke has the
/// weight it shows at 480p), white with that coverage. A glyph already in a page is not
/// decoded again, so a list filled again costs nothing, and `Ok(())` says
/// every glyph of the list is in the pages: the call is a list's preflight
/// too. A glyph missing at plan time makes the plan drop its run
/// (`refused_glyph`). `Err` is the first glyph not put in. A glyph with
/// colours of its own (a medal, a button icon) keeps them in its page;
/// the text material multiplies the texel by the run's colour.
pub fn fill_glyphs(
    pages: &mut GlyphPages,
    overlay: &Overlay,
    fonts: &Fonts,
    atlas_scale: f32,
) -> Result<(), MissingGlyph> {
    fill_with_map(pages, overlay, fonts, atlas_scale, None)
}

fn fill_with_map(
    pages: &mut GlyphPages,
    overlay: &Overlay,
    fonts: &Fonts,
    atlas_scale: f32,
    map: Option<&map_glyphs::Glyphs>,
) -> Result<(), MissingGlyph> {
    // What is not in a page yet, by engine font, in the order first drawn.
    let mut wanted: BTreeMap<u16, BTreeSet<u32>> = BTreeMap::new();
    for item in &overlay.items {
        if item.kind != OverlayKind::TextRun {
            continue;
        }
        let OverlayTexture::Glyphs { font } = item.material.texture else { continue };
        for g in overlay.glyphs_of(item) {
            if !pages.has(font, g.index) {
                wanted.entry(font).or_default().insert(g.index);
            }
        }
    }
    for (font, indices) in wanted {
        let parsed = i16::try_from(font).ok().and_then(|i| fonts.font(i));
        for index in indices {
            let missing = |why| MissingGlyph { font, index, why };
            let Some(f) = parsed.as_ref() else {
                return Err(missing(GlyphMissing::Font));
            };
            let decoded;
            let glyph = if let Some(sprite) = map.and_then(|m| map_glyphs::lookup(m, index)) {
                sprite
            } else {
                decoded = f.glyph_by_index(index).map_err(|_| missing(GlyphMissing::Decode))?;
                &decoded
            };
            let alpha: Vec<u8> = glyph.pixels.iter().map(|&px| ((px >> 12) * 17) as u8).collect();
            let coverage = font::coverage::upsample_to_scale(&alpha, glyph.record.width, glyph.record.height, atlas_scale);
            let (width, height) = font::coverage::scaled_size(glyph.record.width, glyph.record.height, atlas_scale);
            // The decoder's colour is white until a glyph sets its own.
            let placed = if glyph.pixels.iter().all(|&px| px & 0xfff == 0xfff) {
                pages.insert(font, index, width, height, &coverage)
            } else {
                pages.insert_rgba(font, index, width, height, &coloured(&glyph.pixels, glyph.record.width, &coverage, width))
            };
            if !placed {
                return Err(missing(GlyphMissing::Room));
            }
        }
    }
    Ok(())
}

/// The zoom label's glyph run, laid out in the HUD font and placed in the
/// lens's lower-right (`immersive::Scope::label_box`) on an overlay of
/// `size`: one text run in the HUD slot, in the HUD text colour (white
/// when the guest's is unread). `None` without the disc's fonts or for a
/// label the font cannot lay out.
fn scope_label(scope: &native_render::immersive::Scope, size: [f32; 2]) -> Option<Overlay> {
    use native_render::immersive as im;
    let fonts = fonts()?;
    let text = im::zoom_label(scope.zoom);
    let (laid, line) = fonts.layout(vr_tuning::get().scope.label_font, &text)?;
    let ([right, bottom], height) = scope.label_box(size);
    let k = height / line.max(1) as f32;
    let (left, top) = (right - laid.width as f32 * k, bottom - height);
    let glyphs = laid
        .glyphs
        .iter()
        .filter(|g| g.width != 0 && g.height != 0)
        .map(|g| frame_scene::OverlayGlyph {
            index: g.index,
            rect: [
                left + g.x as f32 * k,
                top + g.y as f32 * k,
                left + (g.x + i64::from(g.width)) as f32 * k,
                top + (g.y + i64::from(g.height)) as f32 * k,
            ],
        })
        .collect::<Vec<_>>();
    let [r, g, b] = im::hud_colour().unwrap_or([1.0; 3]);
    let mut overlay = Overlay::new([size[0] as u32, size[1] as u32]);
    let all = frame_scene::ClipRect::full(overlay.size);
    overlay.push_text_run(frame_scene::OverlayMaterial::text(vr_tuning::get().scope.label_font as u16), all, [r, g, b, 1.0], &glyphs).ok()?;
    overlay.set_slot(ViewSlot::Hud);
    Some(overlay)
}

/// Puts `label`'s glyphs in the pages and its run after `overlay`'s items
/// (they stand in the eye's pixels, after the plane's fit).
fn add_scope_label(overlay: &mut Overlay, assets: &Arc<Mutex<OverlayAssets>>, label: Overlay) -> Option<usize> {
    let fonts = fonts()?;
    let (scale, side) = atlas_for(crate::render_aspect::layout_output());
    {
        let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
        fit_glyph_pages(&mut a, scale, side);
        if fill_glyphs(&mut a.glyphs, &label, &fonts, scale).is_err() {
            return None;
        }
    }
    let first = overlay.items.len();
    overlay.append(&label).ok().map(|_| first)
}

/// The pickup bracket's height and the gap between its halves, canvas
/// pixels (the 640 by 480 canvas): a pair of the HUD font's brackets
/// around the item's centre.
pub const PICKUP_BRACKET_HEIGHT: f32 = 36.0;
pub const PICKUP_BRACKET_GAP: f32 = 44.0;
/// The label's glyph height and its gap under the bracket, canvas pixels.
pub const PICKUP_LABEL_HEIGHT: f32 = 20.0;
pub const PICKUP_LABEL_GAP: f32 = 6.0;

/// The pickup's bracket, `[` and `]` of the HUD font about `at` (canvas
/// pixels), in the HUD text colour: one text run in the HUD slot on an
/// overlay of `size`. `None` without the disc's fonts.
fn pickup_bracket(at: [f32; 2], size: [f32; 2], label: Option<&str>) -> Option<Overlay> {
    use native_render::immersive as im;
    let fonts = fonts()?;
    let (open, line) = fonts.layout(vr_tuning::get().scope.label_font, "[")?;
    let (close, _) = fonts.layout(vr_tuning::get().scope.label_font, "]")?;
    let k = PICKUP_BRACKET_HEIGHT / line.max(1) as f32;
    let half = PICKUP_BRACKET_GAP * 0.5;
    let top = at[1] - PICKUP_BRACKET_HEIGHT * 0.5;
    let mut glyphs = Vec::new();
    for (laid, left) in [(&open, at[0] - half - open.width as f32 * k), (&close, at[0] + half)] {
        glyphs.extend(laid.glyphs.iter().filter(|g| g.width != 0 && g.height != 0).map(|g| frame_scene::OverlayGlyph {
            index: g.index,
            rect: [
                left + g.x as f32 * k,
                top + g.y as f32 * k,
                left + (g.x + i64::from(g.width)) as f32 * k,
                top + (g.y + i64::from(g.height)) as f32 * k,
            ],
        }));
    }
    // The label stands centred under the bracket, in the same font.
    if let Some((laid, line)) = label.and_then(|text| fonts.layout(vr_tuning::get().scope.label_font, text)) {
        let k = PICKUP_LABEL_HEIGHT / line.max(1) as f32;
        let left = at[0] - laid.width as f32 * k * 0.5;
        let top = at[1] + PICKUP_BRACKET_HEIGHT * 0.5 + PICKUP_LABEL_GAP;
        glyphs.extend(laid.glyphs.iter().filter(|g| g.width != 0 && g.height != 0).map(|g| frame_scene::OverlayGlyph {
            index: g.index,
            rect: [
                left + g.x as f32 * k,
                top + g.y as f32 * k,
                left + (g.x + i64::from(g.width)) as f32 * k,
                top + (g.y + i64::from(g.height)) as f32 * k,
            ],
        }));
    }
    let [r, g, b] = im::hud_colour().unwrap_or([1.0; 3]);
    let mut overlay = Overlay::new([size[0] as u32, size[1] as u32]);
    let all = frame_scene::ClipRect::full(overlay.size);
    overlay.push_text_run(frame_scene::OverlayMaterial::text(vr_tuning::get().scope.label_font as u16), all, [r, g, b, 1.0], &glyphs).ok()?;
    overlay.set_slot(ViewSlot::Hud);
    Some(overlay)
}

/// Puts the pickup's bracket after `overlay`'s items, marked as a tracked
/// marker so a layered frame's eye pass keeps it (the HUD layer has none).
fn add_pickup_bracket(overlay: &mut Overlay, assets: &Arc<Mutex<OverlayAssets>>, bracket: Overlay) {
    if let Some(first) = add_scope_label(overlay, assets, bracket) {
        for item in &mut overlay.items[first..] {
            item.marker = true;
        }
    }
}

/// The disc's fonts once read ([`fonts`]).
static FONTS: Mutex<Option<Arc<Fonts>>> = Mutex::new(None);

/// The disc's fonts as the game serves them: `font_table.txt` and the
/// font files it names, by engine font index (a line of the table), read
/// through the VFS with the game's font rewrites. Read once, the first
/// ask (the HUDs' load thread asks first), and shared by every list drawn
/// from the overlay. `None` while they cannot be read: no VFS mounted or
/// no table on the disc, asked for again next time.
pub fn fonts() -> Option<Arc<Fonts>> {
    let mut cached = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    if cached.is_none() {
        let read = read_fonts();
        if read.table.is_empty() {
            return None;
        }
        *cached = Some(Arc::new(read));
    }
    cached.clone()
}

/// The font table and every font it names, as the guest reads them.
fn read_fonts() -> Fonts {
    let dir = format!("{}\\maps\\fonts", vfs::CDROM_DEVICE);
    let Some(table) = crate::native_map::guest_file(&format!("{dir}\\font_table.txt")) else {
        return Fonts::served(b"", []);
    };
    // The table names some fonts more than once: each file is read once.
    let mut names = Fonts::served(&table, []).table;
    names.sort();
    names.dedup();
    let files = names
        .into_iter()
        .filter_map(|name| {
            crate::native_map::guest_file(&format!("{dir}\\{name}")).map(|bytes| (name, bytes))
        })
        .collect::<Vec<_>>();
    Fonts::served(&table, files)
}

/// The UI fit the layout rule sets for the draws at this point in the
/// frame (`render_bridge::ui_layout`); `None` draws unfitted.
static UI_FIT: Mutex<Option<UiFit>> = Mutex::new(None);

/// Sets the UI fit the overlay stages placed from here on draw with.
pub fn set_ui_fit(fit: Option<UiFit>) {
    *UI_FIT.lock().unwrap_or_else(|e| e.into_inner()) = fit;
}

/// The UI fit set now ([`set_ui_fit`]).
pub fn ui_fit() -> Option<UiFit> {
    *UI_FIT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Places a stage drawing `overlay` from `assets` at this point in the
/// frame, in the UI fit set here: whether it was placed.
pub fn place(mem: &mut dyn GuestMemory, overlay: Arc<Overlay>, assets: Arc<Mutex<OverlayAssets>>) -> bool {
    place_with(mem, overlay, assets, false)
}

/// [`place`], with `widen` for a menu's list: its pieces on a canvas edge
/// grow to the window's edge ([`widen`]).
fn place_with(mem: &mut dyn GuestMemory, overlay: Arc<Overlay>, assets: Arc<Mutex<OverlayAssets>>, widen: bool) -> bool {
    // The loading fans sample framebuffer coordinates. Keep their geometry
    // and their offscreen passes in the same rasterizer pixel space.
    // Only the loading screen samples the back buffer; menus with offscreen
    // passes (blurs, model views) keep the UI fit and widen.
    let raster_space = is_loading(&overlay);
    let fit = if raster_space { None } else { ui_fit().map(|f| f.transform) };
    let objects = model_view_objects(&*mem, &overlay);
    let pass = OverlayPass { history: Default::default(), overlay, assets: Some(assets), movie: None, objects, fit, tail: false, widen };
    crate::native_targets_glue::push(&*mem, FrameSlot::Overlay, pass);
    true
}

/// The objects of `overlay`'s model views, planned here, at the hook
/// (`native_objects_glue::model_view`); `None` for a list with no model
/// view.
fn model_view_objects(mem: &dyn GuestMemory, overlay: &Overlay) -> Option<crate::native_objects_glue::model_view::Planned> {
    if overlay.model_views.is_empty() {
        return None;
    }
    let handles: Vec<u32> = overlay.model_views.iter().flat_map(|v| v.objects.iter().copied()).collect();
    // The objects are the sim's (`render_bridge::sim_view`), not the
    // guest's arena, which the World's rows leave stale.
    Some(render_bridge::sim_view::with_sim_owned(mem, |mem| crate::native_objects_glue::model_view::plan(mem, &handles)))
}

/// A movie's frame (`render_bridge::native_movie`): its overlay placed at
/// this point in the frame in the UI fit set here, `movie` uploaded as
/// the stage records. Whether it was placed.
pub fn place_movie(mem: &mut dyn GuestMemory, overlay: Overlay, movie: native_render::overlay::MovieImage) -> bool {
    let fit = ui_fit().map(|f| f.transform);
    let pass = OverlayPass { history: Default::default(), overlay: Arc::new(overlay), assets: None, movie: Some(movie), objects: None, fit, tail: false, widen: false };
    crate::native_targets_glue::push(&*mem, FrameSlot::Overlay, pass);
    true
}

/// The present's back-buffer blit (`render_bridge::render_frame::blit`):
/// its picture uploaded and drawn over the bound target, unfitted (the
/// guest writes the back buffer's own pixels).
pub fn place_blit(mem: &mut dyn GuestMemory, blit: &render_bridge::render_frame::blit::Blit) -> Result<(), &'static str> {
    use render_bridge::render_frame::blit;
    let picture = native_render::overlay::MovieImage {
        movie: blit::PICTURE,
        frame: blit.frame(),
        width: blit.size[0],
        height: blit.size[1],
        bgra: Arc::from(blit.bgra.as_slice()),
    };
    let pass = OverlayPass { history: Default::default(), overlay: Arc::new(blit::overlay(blit)), assets: None, movie: Some(picture), objects: None, fit: None, tail: false, widen: false };
    crate::native_targets_glue::push(&*mem, FrameSlot::Outside, pass);
    Ok(())
}

/// The frame tail's freeze frame (`render_bridge::frame_tail`): its hold
/// and composite placed at this point in the frame over the bound target,
/// unfitted (the guest's quads are the window's, in the target's pixels).
/// Whether it was placed.
pub fn place_tail(mem: &mut dyn GuestMemory, overlay: Overlay) -> bool {
    let pass = OverlayPass { history: Default::default(), overlay: Arc::new(overlay), assets: None, movie: None, objects: None, fit: None, tail: true, widen: false };
    let (colour, depth) = native_render::frame_graph::FRAME_TARGETS;
    native_render::frame_builder().push(native_render::FrameOp::Bind { colour, depth });
    crate::native_targets_glue::push(&*mem, FrameSlot::Outside, pass);
    true
}

/// A run of menu widgets (`render_bridge::native_hud::ui_overlay`), drawn
/// from the overlay at this point in the frame with the map's assets:
/// whether it was placed. The bitmap images its quads name are decoded
/// first from the loaded map. A failed decode logs the cause and skips the pass.
pub fn place_menu(
    mem: &mut dyn GuestMemory,
    part: &Arc<Overlay>,
) -> bool {
    if crate::incursion_menu::private_loading() {
        incursion::observe_menu(mem, is_loading(part));
    }
    if game_core::maps_coming::on() {
        maps_coming::observe_menu(mem, is_loading(part));
    }
    let map = slot(mem);
    let assets = if part.textures().any(|t| matches!(t, OverlayTexture::Bitmap { .. })) {
        // A draw gap, not a stop: the pass is not placed and the cause is
        // named once (`render_bridge::gap`).
        let Some((art, assets)) = map else {
            render_bridge::gap::once("menus: a bitmap draw with no loaded map; it draws as nothing");
            return false;
        };
        let mut a = art.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(why) = decode_named(&mut a, part, &mut assets.lock().unwrap_or_else(|e| e.into_inner())) {
            render_bridge::gap::once(format_args!("menus: pass: {why}"));
            return false;
        }
        drop(a);
        assets
    } else {
        map.map_or_else(|| Arc::clone(&NO_MAP_ASSETS), |(_, assets)| assets)
    };
    // The pages hold the glyphs at the display's density, so text draws
    // near its texels 1:1. A window of another size rasterises them again;
    // the residency drops the old pages with the assets' generation.
    let (scale, side) = atlas_for(crate::render_aspect::layout_output());
    let mut a = assets.lock().unwrap_or_else(|e| e.into_inner());
    fit_glyph_pages(&mut a, scale, side);
    // A glyph the fonts do not give leaves its run out of the plan
    // (`refused_glyph`); the rest of the list still draws.
    if let Some(fonts) = fonts() {
        let _ = fill_glyphs(&mut a.glyphs, part, &fonts, scale);
    }
    drop(a);
    if is_loading(part) {
        // The host's redraws of the loading screen while the guest is away
        // (`crate::loading_host`) draw from these assets.
        crate::loading_host::keep_assets(&assets);
    }
    place_with(mem, Arc::clone(part), assets, true)
}

/// Whether `overlay` is the loading screen's: only it samples the back
/// buffer's hold.
fn is_loading(overlay: &Overlay) -> bool {
    let back_buffer = OverlayTexture::Held { hold: render_bridge::native_hud::loading::BACK_BUFFER };
    overlay.textures().any(|t| t == back_buffer)
}

/// An unfitted pass for a host screen (loading or Forge) whose overlay
/// already accounts for the display aspect ratio.
pub(crate) fn screen_stage(overlay: Arc<Overlay>, assets: Arc<Mutex<OverlayAssets>>) -> native_render::FrameOp {
    let pass = OverlayPass { history: Default::default(), overlay, assets: Some(assets), movie: None, objects: None, fit: None, tail: false, widen: false };
    native_render::FrameOp::Stage { slot: frame_types::SlotAt { slot: FrameSlot::Overlay, view: 0 }, stage: Box::new(pass) }
}

/// Whether every bitmap image `overlay` names is decoded in `assets`.
pub(crate) fn images_ready(overlay: &Overlay, assets: &Mutex<OverlayAssets>) -> bool {
    let a = assets.lock().unwrap_or_else(|e| e.into_inner());
    overlay.textures().all(|t| match t {
        OverlayTexture::Bitmap { tag, image } => a.images.contains_key(&(tag, image)),
        _ => true,
    })
}

/// The renderer's overlay programs and resident textures, on the device
/// last drawn with.
static RENDERER: LazyLock<Mutex<Option<(wgpu::Device, OverlayGpu, OverlayResidency)>>> =
    LazyLock::new(|| Mutex::new(None));

/// Places a run's positions and clips in the placed draw's UI fit
/// ([`render_bridge::ui_layout`]): what the pass draws when the guest's
/// own draws at this point in the frame are fitted the same way.
fn fit_overlay(overlay: &mut Overlay, fit: Option<[f32; 4]>) {
    if let Some(fit) = fit {
        native_render::ui_fit::fit_overlay(overlay, fit);
    }
}

/// `overlay` placed in `fit`; with `widen` (a menu's list) the frame's
/// pieces on a canvas edge grow to the window's edge, and its marks near
/// an edge keep their distance from the window's ([`widen`]).
pub(crate) fn fitted(overlay: &Overlay, fit: [f32; 4], widen: bool) -> Overlay {
    let mut placed = overlay.clone();
    let (strips, moves) = if widen {
        (widen::extensions(&placed, fit), widen::anchors(&placed, fit))
    } else {
        (Vec::new(), Vec::new())
    };
    fit_overlay(&mut placed, Some(fit));
    widen::shift(&mut placed, &moves);
    widen::splice(&mut placed, strips);
    placed
}

/// An overlay's items, drawn where the pass was placed in the frame, with
/// the placed draw's UI fit ([`render_bridge::ui_layout`]): the same
/// placement the guest's own draws carry at this point in the frame.
struct OverlayPass {
    history: native_render::ui_gpu::OverlayHistory,
    overlay: Arc<Overlay>,
    /// The map's images and glyph pages; `None` for a list that names
    /// neither (a movie's frame).
    assets: Option<Arc<Mutex<OverlayAssets>>>,
    /// The movie frame the list's movie item shows, uploaded first.
    movie: Option<native_render::overlay::MovieImage>,
    /// The model views' objects, planned at the hook; `None` for a list
    /// with no model view, which draws with no object stage.
    objects: Option<crate::native_objects_glue::model_view::Planned>,
    fit: Option<[f32; 4]>,
    /// A menu's list: a piece on the canvas's edge grows to the window's
    /// ([`widen`]).
    widen: bool,
    /// The frame tail's: its refusals are counted as the tail's.
    tail: bool,
}

/// The map textures and the display surface pinned for this stage by the graph.
struct FrameTextures<'a> {
    assets: &'a OverlayResidency,
    previous: Option<&'a wgpu::TextureView>,
}

impl OverlayTextures for FrameTextures<'_> {
    fn view(&self, texture: OverlayTexture) -> Option<&wgpu::TextureView> {
        if texture == OverlayTexture::PreviousDisplay {
            self.previous
        } else {
            self.assets.view(texture)
        }
    }

    fn held(&self, hold: u32, size: wgpu::Extent3d, format: wgpu::TextureFormat) -> Option<&wgpu::TextureView> {
        self.assets.held(hold, size, format)
    }
}

impl Stage for OverlayPass {
    fn samples(&self) -> Vec<frame_types::TargetRef> {
        if self.overlay.textures().any(|texture| texture == OverlayTexture::PreviousDisplay) {
            vec![frame_types::TargetRef::PreviousDisplay]
        } else {
            Vec::new()
        }
    }

    fn name(&self) -> &'static str {
        if self.tail { "frame tail overlay" } else { "overlay" }
    }

    fn overlay(&self) -> Option<&Overlay> {
        Some(&self.overlay)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let mut r = RENDERER.lock().unwrap_or_else(|e| e.into_inner());
        if r.as_ref().is_none_or(|(d, _, _)| *d != t.device) {
            *r = Some((t.device.clone(), OverlayGpu::new(&t.device, &t.queue), OverlayResidency::default()));
        }
        let Some((_, gpu, residency)) = r.as_mut() else { unreachable!() };
        if let Some(movie) = &self.movie {
            // A frame that does not upload leaves its item refused
            // (`refused_movie`).
            residency.sync_movie(&t.device, &t.queue, movie);
        }
        // A hold copies into a texture of the target's size and format,
        // made the first time; what it holds stays for later frames.
        let target = t.color.texture();
        for item in &self.overlay.items {
            if let Some(hold) = self.overlay.hold_of(item) {
                residency.hold(&t.device, hold, target.size(), target.format());
            }
        }
        // Only a fitted pass moves its items: an unfitted one plans the
        // shared items as they are, with no copy a frame.
        // In the headset the HUD slot's items go on the head-locked plane
        // of the eye being drawn, the crosshair to the firing ray's world
        // point ("HUD in the headset"); outside an immersive walk there is
        // no placement and the pass is exactly as above.
        let plane = native_render::immersive::hud_placement()
            .filter(|_| self.overlay.items.iter().any(|i| i.slot == frame_scene::ViewSlot::Hud));
        // A layered frame ("HUD in the headset") draws the HUD's panels on
        // the HUD layer, once, on the first eye; each eye keeps only the
        // reticle and the tracked markers on its plane.
        let layered = plane.is_some() && native_render::immersive::layered().hud;
        // A labelled pickup whose bracket stands in an eye names itself:
        // the retail prompt line is not drawn beside it.
        let label = native_render::immersive::pickup().and_then(|c| c.label);
        let labelled = plane.is_some() && label.is_some() && {
            let drawn = native_render::immersive::pickup_drawn();
            drawn.hidden.is_none() && drawn.ndc.iter().any(Option::is_some)
        };
        let fitted_overlay = |layer: bool| {
            let mut overlay = match self.fit {
                Some(fit) => fitted(&self.overlay, fit, self.widen),
                None => (*self.overlay).clone(),
            };
            if layer {
                // The canvas as it is: the layer's target is the plane.
                native_render::ui_fit::place_hud(&mut overlay, [1.0, 1.0, 0.0, 0.0], [0.0; 2], &|_| None);
                native_render::ui_fit::only_for(&mut overlay, native_render::ui_fit::HudPass::Layer);
            } else if let Some(plane) = plane {
                let canvas = overlay.size.map(|v| v as f32);
                native_render::ui_fit::place_hud(&mut overlay, plane.fit(canvas), plane.reticle_shift(canvas), &|centre| plane.marker_shift(canvas, centre));
                // Zoomed: the scope's art stands in and around the lens,
                // never over the whole view.
                if let Some(scope) = native_render::immersive::eye_scope() {
                    native_render::ui_fit::confine_scope_art(&mut overlay, scope.art_half(canvas));
                    if let (Some(label), Some(assets)) = (scope_label(&scope, canvas), &self.assets) {
                        add_scope_label(&mut overlay, assets, label);
                    }
                }
                // Dual wield: the left weapon's reticle at its own landing point.
                if let Some(by) = plane.left_reticle_offset(canvas) {
                    native_render::ui_fit::add_second_reticle(&mut overlay, by);
                }
                // The retail action's pickup: a bracket where this eye sees it.
                if let (Some(at), Some(assets)) = (plane.pickup_at(canvas), &self.assets)
                    && let Some(bracket) = pickup_bracket(at, canvas, label.as_deref())
                {
                    add_pickup_bracket(&mut overlay, assets, bracket);
                }
                if layered {
                    native_render::ui_fit::only_for(&mut overlay, native_render::ui_fit::HudPass::Eye);
                }
            }
            // After the placement: it sets a lifted line's clip whole.
            if labelled {
                native_render::ui_fit::hide_prompt(&mut overlay);
            }
            overlay
        };
        let fitted = (self.fit.is_some() || plane.is_some()).then(|| fitted_overlay(false));
        let layer = (layered && native_render::immersive::hud_layer_eye()).then(|| fitted_overlay(true));
        let overlay: &Overlay = fitted.as_ref().unwrap_or(&*self.overlay);
        let size = target.size();
        let plan = match &self.assets {
            Some(assets) => {
                let assets = assets.lock().unwrap_or_else(|e| e.into_inner());
                residency.sync(&t.device, &t.queue, &assets);
                OverlayPlan::new(overlay, [size.width, size.height], &assets.glyphs)
            }
            None => OverlayPlan::new(overlay, [size.width, size.height], &NoGlyphs),
        };
        let previous = t.sampled.first().and_then(Option::as_ref).map(|sample| &sample.view);
        if !t.sampled.is_empty() && previous.is_none() {
            render_bridge::gap::once("loading: the previous display buffer is unavailable");
        }
        let textures = FrameTextures { assets: residency, previous };
        let prepared = match &self.objects {
            Some(planned) => {
                let mut objects = crate::native_objects_glue::model_view::Objects { planned, t };
                gpu.prepare_frame(&t.device, &t.color, &plan, &textures, &mut objects, Some(&mut self.history))
            }
            None => gpu.prepare_frame(&t.device, &t.color, &plan, &textures, &mut native_render::ui_gpu::NoObjects, Some(&mut self.history)),
        };
        let (encoded, stats) = match prepared {
            Ok(result) => result,
            Err(why) => {
                render_bridge::gap::once(format_args!("overlay: {why}"));
                return StageWork::Encoded(gfx::external::ExternalEncoded {
                    ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}),
                });
            }
        };
        native_render::ui_gpu::count_overlay(&stats);
        if !t.sampled.is_empty() {
            if stats.refused_material != 0 {
                render_bridge::gap::once("loading: the overlay could not translate a fan's shader");
            }
            if stats.refused_texture > u32::from(previous.is_none()) {
                render_bridge::gap::once("loading: the overlay could not bind a fan's texture or blend");
            }
        }
        if self.tail && stats.refused_hold != 0 {
            render_bridge::frame_tail::refused("hold");
        }
        if self.tail && stats.refused_texture + stats.refused_material != 0 {
            render_bridge::frame_tail::refused("held");
        }
        // The HUD layer: the panels drawn into its target with coverage as
        // alpha, in the same submission.
        let encoded = match layer {
            Some(layer) => {
                let size = native_render::hud_layer::SIZE;
                let plan = match &self.assets {
                    Some(assets) => {
                        let assets = assets.lock().unwrap_or_else(|e| e.into_inner());
                        OverlayPlan::new(&layer, [size.0, size.1], &assets.glyphs)
                    }
                    None => OverlayPlan::new(&layer, [size.0, size.1], &NoGlyphs),
                };
                let view = native_render::hud_layer::view(&t.device);
                let textures = FrameTextures { assets: residency, previous };
                gpu.set_coverage_alpha(true);
                let drawn = gpu.prepare_frame(&t.device, &view, &plan, &textures, &mut native_render::ui_gpu::NoObjects, None);
                gpu.set_coverage_alpha(false);
                match drawn {
                    Ok((hud, _)) => merged(encoded, hud),
                    Err(why) => {
                        render_bridge::gap::once(format_args!("hud layer: {why}"));
                        encoded
                    }
                }
            }
            None => encoded,
        };
        StageWork::Encoded(encoded)
    }
}

/// `a`'s commands, then `b`'s, as one submission's.
fn merged(a: gfx::external::ExternalEncoded, b: gfx::external::ExternalEncoded) -> gfx::external::ExternalEncoded {
    let (first, second) = (a.commands, b.commands);
    gfx::external::ExternalEncoded {
        ranges: a.ranges + b.ranges,
        draws: a.draws + b.draws,
        passes: a.passes + b.passes,
        commands: Box::new(move |encoder| {
            first(encoder);
            second(encoder);
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::ClipRect;
    use frame_scene::OverlayBlend;

    #[test]
    fn a_registered_datums_substitute_is_chosen_over_the_decode() {
        let big = crate::hires::Picture { width: 8, height: 4, rgba: vec![9; 8 * 4 * 4].into() };
        let got = pick_from::<()>(&Some(big), || panic!("the decode is skipped")).unwrap();
        assert_eq!((got.width, got.height), (8, 4));
        assert_eq!(got.rgba.len(), 8 * 4 * 4);
    }

    #[test]
    fn an_unregistered_datum_decodes_as_before() {
        let got = pick_from::<()>(&None, || Ok((2, 1, &[1u8; 8][..]))).unwrap();
        assert_eq!((got.width, got.height, &*got.rgba), (2, 1, &[1u8; 8][..]));
        assert_eq!(pick_from::<&str>(&None, || Err("no")).unwrap_err(), "no");
    }

    #[test]
    fn a_coloured_glyphs_texels_take_their_pixels_colour_and_their_own_coverage() {
        // A green pixel beside a red one, two texels to a pixel.
        let coverage = [255, 200, 100, 0, 255, 200, 100, 0];
        let rgba = coloured(&[0xf0f0, 0x7f00], 2, &coverage, 4);
        assert_eq!(rgba.len(), 32);
        assert_eq!(rgba[..8], [0, 255, 0, 255, 0, 255, 0, 200]);
        assert_eq!(rgba[8..16], [255, 0, 0, 100, 255, 0, 0, 0]);
        assert_eq!(rgba[16..24], rgba[..8], "the second row of the same pixels");
    }

    /// An invented font: a blank record every unit maps to, with a glyph
    /// of its own for each `(unit, width, height, alpha over 15)`, in the
    /// font's ascent of 12.
    pub(super) fn invented_font(glyphs: &[(u16, u16, u16, u16)]) -> Vec<u8> {
        let mut base = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
        let mut put = |at: usize, bytes: &[u8]| base[at..at + bytes.len()].copy_from_slice(bytes);
        put(font::HEADER_OFFSET, &font::MAGIC.to_le_bytes());
        put(font::HEADER_OFFSET + 4, &12u16.to_le_bytes());
        put(font::HEADER_OFFSET + 0xc, &1u32.to_le_bytes());
        let added = glyphs
            .iter()
            .map(|&(unit, width, height, alpha)| font::patch::Replacement {
                unit,
                width,
                height,
                advance: width as i16 + 1,
                x_offset: 0,
                y_offset: None,
                pixels: vec![(alpha << 12) | 0x0fff; usize::from(width) * usize::from(height)],
            })
            .collect::<Vec<_>>();
        font::patch::apply(&base, &added).unwrap()
    }

    /// A text run of `text` in engine font `font`, laid out as the walk
    /// lays one out ([`Fonts::layout`]).
    fn run(overlay: &mut Overlay, fonts: &Fonts, font: u16, text: &str) {
        let (laid, _) = fonts.layout(font as i16, text).unwrap();
        let glyphs = laid
            .glyphs
            .iter()
            .filter(|g| g.width != 0 && g.height != 0)
            .map(|g| frame_scene::OverlayGlyph {
                index: g.index,
                rect: [
                    g.x as f32,
                    g.y as f32,
                    (g.x + i64::from(g.width)) as f32,
                    (g.y + i64::from(g.height)) as f32,
                ],
            })
            .collect::<Vec<_>>();
        let all = frame_scene::ClipRect::full([640, 480]);
        overlay.push_text_run(frame_scene::OverlayMaterial::text(font), all, [1.0; 4], &glyphs).unwrap();
    }

    #[test]
    fn a_map_glyph_advances_inline_and_draws_from_its_own_pixels() {
        use render_bridge::native_hud::ui_overlay::{Justify, UiText};

        let x = u16::from(b'x');
        let unit = 0xe500;
        let file = invented_font(&[(x, 2, 2, 15), (0xe700, 3, 1, 15)]);
        let fonts = Arc::new(Fonts::served(b"one", [("one".to_owned(), file)]));
        let sprite = font::Glyph {
            record: font::GlyphRecord {
                width: 2, height: 1, advance: 5, x_offset: -1, y_offset: 2, data_len: 0, data_offset: 0,
            },
            pixels: vec![0xf0f0, 0x8f00],
        };
        let sprites = Arc::new(map_glyphs::Glyphs::from([(unit, sprite)]));
        let text = menu_text::MenuText { fonts: Arc::clone(&fonts), sprites: Some(Arc::clone(&sprites)) };
        let rect = [10., 20., 110., 40.];
        let units = [x, unit, x];
        let laid = text.shape_buttons(0, &units, rect, Justify::Left).unwrap();
        assert_eq!(laid, text.shape_unwrapped(0, &units, rect, Justify::Left).unwrap());
        assert_eq!(laid.len(), 3);
        assert_eq!(laid[1].index, map_glyphs::index(unit));
        assert_eq!(laid[1].rect, [12., 30., 14., 31.]);
        assert_eq!(laid[2].rect[0], 17., "advance includes the sprite's signed offset");
        // The string scanner (`0x0013f5a0`) draws every unit: one with no
        // sprite and no glyph of its own takes the font's stand-in.
        assert!(text.shape_buttons(0, &[unit + 1], rect, Justify::Left).is_some());
        let installed = text.shape_buttons(0, &[0xe700], rect, Justify::Left).unwrap();
        assert_eq!(installed[0].index, fonts.font(0).unwrap().glyph_index(0xe700));
        assert!(text.shape_buttons(0, &[0xe701], rect, Justify::Left).is_some());

        let mut overlay = Overlay::new([640, 480]);
        overlay.push_text_run(frame_scene::OverlayMaterial::text(0), ClipRect::full(overlay.size), [1.; 4], &laid).unwrap();
        let mut pages = GlyphPages::new(16);
        fill_with_map(&mut pages, &overlay, &fonts, 1.0, Some(&sprites)).unwrap();
        assert!(pages.has(0, laid[1].index));
        let (_, rgba, _) = pages.page(0).unwrap();
        assert!(rgba.windows(8).any(|p| p == [0, 255, 0, 255, 255, 0, 0, 136]));
        let plan = OverlayPlan::new(&overlay, [640, 480], &pages);
        assert_eq!((plan.stats.refused_glyph, plan.stats.glyphs), (0, 3));
    }

    /// The filler decodes each glyph of a list's text runs once, from the
    /// run's font, and the filled list's runs draw: the plan, which
    /// refuses a run over an empty atlas, refuses none of them.
    #[test]
    fn the_filler_decodes_each_glyph_once_and_the_runs_draw() {
        let (a, one, b) = (u16::from(b'A'), u16::from(b'1'), u16::from(b'B'));
        let fonts = Fonts::served(
            b"one\r\ntwo",
            [
                ("one".to_owned(), invented_font(&[(a, 2, 2, 15), (one, 3, 1, 8)])),
                ("two".to_owned(), invented_font(&[(b, 1, 1, 4)])),
            ],
        );
        let mut overlay = Overlay::new([640, 480]);
        run(&mut overlay, &fonts, 0, "A1A");
        run(&mut overlay, &fonts, 1, "BB");
        let index = |font: i16, unit: u16| fonts.font(font).unwrap().glyph_index(unit);
        let refused = OverlayPlan::new(&overlay, [640, 480], &GlyphPages::default());
        assert_eq!((refused.batches.len(), refused.stats.refused_glyph), (0, 2), "over an empty atlas");
        let mut pages = GlyphPages::new(16);
        fill_glyphs(&mut pages, &overlay, &fonts, 1.0).unwrap();
        assert!(pages.has(0, index(0, a)) && pages.has(0, index(0, one)));
        assert!(pages.has(1, index(1, b)));
        assert_eq!(pages.fonts().collect::<Vec<_>>(), [0, 1]);
        let (side, rgba, version) = pages.page(0).unwrap();
        assert_eq!((side, version), (16, 2), "three glyphs of two");
        let texel = |x: usize, y: usize| rgba[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4].to_vec();
        assert_eq!(texel(1, 1), [255, 255, 255, 255], "A, white with its alpha");
        assert_eq!(texel(5, 1), [255, 255, 255, 136], "1 beside it: alpha 8 of 15");
        assert_eq!(texel(4, 1), [255, 255, 255, 0], "the texel between them: white, clear");
        assert_eq!(pages.page(1).unwrap().2, 1, "B twice is decoded once");
        fill_glyphs(&mut pages, &overlay, &fonts, 1.0).unwrap();
        assert_eq!((pages.page(0).unwrap().2, pages.page(1).unwrap().2), (2, 1), "filled again: nothing added");
        let plan = OverlayPlan::new(&overlay, [640, 480], &pages);
        assert_eq!((plan.batches.len(), plan.stats.refused_glyph, plan.stats.glyphs), (2, 0, 5));
        assert_eq!(plan.vertices[1].uv, [3.0 / 16.0, 1.0 / 16.0], "A's top right");
        assert_eq!(plan.vertices[6].uv, [8.0 / 16.0, 2.0 / 16.0], "1's bottom right");
    }

    /// Filled at an atlas scale, a glyph lands resampled to that many
    /// times its size: the display's density (`hud_overlay::atlas_for`),
    /// so the run's UVs still name the whole glyph.
    #[test]
    fn the_filler_resamples_glyphs_to_the_atlas_scale() {
        let a = u16::from(b'A');
        let fonts = Fonts::served(b"one", [("one".to_owned(), invented_font(&[(a, 2, 2, 15)]))]);
        let mut overlay = Overlay::new([640, 480]);
        run(&mut overlay, &fonts, 0, "A");
        let mut pages = GlyphPages::new(32);
        fill_glyphs(&mut pages, &overlay, &fonts, 2.0).unwrap();
        let (side, rgba, _) = pages.page(0).unwrap();
        assert_eq!(side, 32);
        let texel = |x: usize, y: usize| rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4].to_vec();
        // A solid 2x2 glyph resampled to 4x4: solid in the middle and
        // along its sides (the edge sits `font::coverage::EDGE` of the
        // stroke's alpha, a tenth of a texel inside a flat boundary, which
        // a two-texel glyph's sides still cover), its corners rounded,
        // white throughout; one cleared texel of space around it.
        for (x, y) in [(2, 2), (3, 2), (2, 3), (3, 3), (2, 1), (4, 2), (1, 3), (3, 4)] {
            assert_eq!(texel(x, y), [255, 255, 255, 255], "solid at {x},{y}");
        }
        let alpha = |x: usize, y: usize| texel(x, y)[3];
        for corner in [(1, 1), (4, 1), (1, 4), (4, 4)] {
            let c = alpha(corner.0, corner.1);
            assert!(0 < c && c < 255, "the rounded corner at {corner:?}: {c}");
            assert_eq!(texel(corner.0, corner.1)[..3], [255, 255, 255], "white under its coverage");
        }
        assert_eq!(texel(0, 0), [255, 255, 255, 0], "the space around it: white, clear");
        let plan = OverlayPlan::new(&overlay, [640, 480], &pages);
        assert_eq!((plan.stats.refused_glyph, plan.stats.glyphs), (0, 1));
        // The glyph's UV rectangle still spans the glyph in the page.
        assert_eq!(plan.vertices[1].uv, [5.0 / 32.0, 1.0 / 32.0], "A's top right at scale 2");
    }

    /// A button glyph (U+E100) with colours of its own stays coloured in
    /// its page, and its run's UVs name it like any glyph.
    #[test]
    fn a_button_glyph_keeps_its_colours_in_the_page() {
        let button = 0xe100u16;
        let mut base = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
        base[font::HEADER_OFFSET..font::HEADER_OFFSET + 4].copy_from_slice(&font::MAGIC.to_le_bytes());
        base[font::HEADER_OFFSET + 4..font::HEADER_OFFSET + 6].copy_from_slice(&12u16.to_le_bytes());
        base[font::HEADER_OFFSET + 0xc..font::HEADER_OFFSET + 0x10].copy_from_slice(&1u32.to_le_bytes());
        let face = font::patch::Replacement {
            unit: button,
            width: 2,
            height: 1,
            advance: 3,
            x_offset: 0,
            y_offset: None,
            pixels: vec![0xff00, 0x8f00],
        };
        let bytes = font::patch::apply(&base, &[face]).unwrap();
        let index = Fonts::served(b"one", [("one".to_owned(), bytes.clone())]).font(0).unwrap().glyph_index(button);
        let fonts = Fonts::served(b"one", [("one".to_owned(), bytes)]);
        let mut overlay = Overlay::new([640, 480]);
        let glyphs = [frame_scene::OverlayGlyph { index, rect: [0.0, 0.0, 2.0, 1.0] }];
        let all = frame_scene::ClipRect::full([640, 480]);
        overlay.push_text_run(frame_scene::OverlayMaterial::text(0), all, [1.0; 4], &glyphs).unwrap();
        let mut pages = GlyphPages::new(16);
        fill_glyphs(&mut pages, &overlay, &fonts, 1.0).unwrap();
        let (_, rgba, _) = pages.page(0).unwrap();
        let texel = |x: usize| rgba[(16 + x) * 4..(16 + x) * 4 + 4].to_vec();
        assert_eq!(texel(1), [255, 0, 0, 255], "red, opaque");
        assert_eq!(texel(2), [255, 0, 0, 136], "red, alpha 8 of 15");
        let plan = OverlayPlan::new(&overlay, [640, 480], &pages);
        assert_eq!((plan.stats.refused_glyph, plan.stats.glyphs), (0, 1));
        assert_eq!(plan.vertices[1].uv, [3.0 / 16.0, 1.0 / 16.0], "the button's top right");
    }

    /// The pages' scale and side for a window: the guest canvas's uniform
    /// fit at its exact fraction, capped, and the side that keeps a
    /// screen's glyphs in a page.
    #[test]
    fn the_atlas_scales_with_the_window_and_caps() {
        assert_eq!(atlas_for((0, 0)), (1.0, GlyphPages::PAGE));
        assert_eq!(atlas_for((640, 480)), (1.0, GlyphPages::PAGE));
        assert_eq!(atlas_for((960, 720)), (1.5, GlyphPages::PAGE * 2));
        assert_eq!(atlas_for((1280, 720)), (1.5, GlyphPages::PAGE * 2));
        assert_eq!(atlas_for((1920, 1080)), (2.25, GlyphPages::PAGE * 2));
        assert_eq!(atlas_for((3840, 2160)), (4.5, GlyphPages::PAGE * 2));
        assert_eq!(atlas_for((5120, 2880)), (6.0, GlyphPages::PAGE * 2));
        assert_eq!(atlas_for((7680, 4320)), (MAX_ATLAS_SCALE as f32, GlyphPages::PAGE * 2));
    }

    /// A run drawn at the placed draw's UI fit: the guest canvas's 16:9
    /// fit maps its corners onto the centred safe area, and its clip with
    /// them; without a fit the run draws as the guest drew it.
    #[test]
    fn a_run_places_itself_in_the_placed_draws_fit() {
        let fit = [0.75, 1.0, 80.0, 0.0];
        let all = ClipRect::full([640, 480]);
        let mut overlay = Overlay::new([640, 480]);
        overlay
            .push_fill(all, [160.0, 240.0, 480.0, 480.0], [1.0; 4], OverlayBlend::Off)
            .unwrap();
        fit_overlay(&mut overlay, Some(fit));
        let xs: Vec<f32> = overlay.vertices.iter().map(|v| v.position[0]).collect();
        // A widget, not edge-to-edge background art (which keeps the full view).
        assert_eq!(xs, [200.0, 440.0, 440.0, 200.0], "the fit's x, in guest window units");
        let ys: Vec<f32> = overlay.vertices.iter().map(|v| v.position[1]).collect();
        assert_eq!(ys, [240.0, 240.0, 480.0, 480.0]);
        let clip = &overlay.items[0].clip;
        // A clip that is the whole canvas stays the whole display, so a
        // run clipped to the canvas spans a wide window
        // (`render_bridge::ui_layout::map_rect`).
        assert_eq!((clip.x, clip.y, clip.width, clip.height), (0, 0, 640, 480));
        // The plan then stretches the fitted units over the window: the
        // fill's x spans 720 of 1920, centred.
        let plan = OverlayPlan::new(&overlay, [1920, 1080], &NoGlyphs);
        let left = plan.vertices[0].position[0];
        let right = plan.vertices[1].position[0];
        let to_display = |clip_x: f32| (clip_x + 1.0) * 0.5 * 1920.0;
        assert!((to_display(left) - 600.0).abs() < 1e-2);
        assert!((to_display(right) - 1320.0).abs() < 1e-2);
        // A text run's glyph rectangles move with it.
        let fonts = Fonts::served(b"one", [("one".to_owned(), invented_font(&[(u16::from(b'A'), 2, 2, 15)]))]);
        let mut text = Overlay::new([640, 480]);
        run(&mut text, &fonts, 0, "A");
        let before = text.glyphs[0].rect;
        fit_overlay(&mut text, Some(fit));
        let after = text.glyphs[0].rect;
        assert_eq!((after[0], after[2]), (before[0] * 0.75 + 80.0, before[2] * 0.75 + 80.0));
        assert_eq!((after[1], after[3]), (before[1], before[3]));
        // No fit: nothing changes.
        let mut plain = Overlay::new([640, 480]);
        plain
            .push_fill(all, [0.0, 240.0, 640.0, 480.0], [1.0; 4], OverlayBlend::Off)
            .unwrap();
        fit_overlay(&mut plain, None);
        assert_eq!(plain.vertices[0].position, [0.0, 240.0]);
    }

    /// A glyph no font gives is named: a record out of range or a file
    /// that is not a font, a line the table lacks, and a page with no
    /// room. A list without a text run fills without the fonts.
    #[test]
    fn a_glyph_no_font_gives_is_named() {
        let fonts = Fonts::served(
            b"one\r\nunread",
            [
                ("one".to_owned(), invented_font(&[(u16::from(b'A'), 6, 1, 15)])),
                ("unread".to_owned(), b"not a font".to_vec()),
            ],
        );
        let list = |font: u16, index: u32| {
            let glyphs = [frame_scene::OverlayGlyph { index, rect: [0.0, 0.0, 6.0, 1.0] }];
            let mut overlay = Overlay::new([640, 480]);
            let all = frame_scene::ClipRect::full([640, 480]);
            overlay.push_text_run(frame_scene::OverlayMaterial::text(font), all, [1.0; 4], &glyphs).unwrap();
            overlay
        };
        let missing = |font: u16, index: u32, why| fill_glyphs(&mut GlyphPages::default(), &list(font, index), &fonts, 1.0)
            .unwrap_err() == MissingGlyph { font, index, why };
        assert!(missing(0, 9, GlyphMissing::Decode), "no such record");
        assert!(missing(1, 1, GlyphMissing::Font), "a file that is not a font");
        assert!(missing(3, 1, GlyphMissing::Font), "no such line");
        // Six wide does not fit a four texel page.
        assert_eq!(
            fill_glyphs(&mut GlyphPages::new(4), &list(0, 1), &fonts, 1.0),
            Err(MissingGlyph { font: 0, index: 1, why: GlyphMissing::Room })
        );
        let mut plain = Overlay::new([640, 480]);
        let all = frame_scene::ClipRect::full([640, 480]);
        plain.push_fill(all, [0.0, 0.0, 4.0, 4.0], [1.0; 4], frame_scene::OverlayBlend::Off).unwrap();
        assert_eq!(fill_glyphs(&mut GlyphPages::default(), &plain, &fonts, 1.0), Ok(()));
    }
}
