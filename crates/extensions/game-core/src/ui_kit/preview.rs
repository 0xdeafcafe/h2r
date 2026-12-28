//! A screen drawn offline as the game draws it (docs/extensions/game/ui-screens.md
//! "Preview"), from the disc's `mainmenu.map` and fonts:
//!
//! - the game shell's background screen (`game_shell_background`: the
//!   header and footer bands of `framing_center`, the scrolling track
//!   lines), then the Controls screen's own frame art, each bitmap block
//!   drawn at its image's size, lowest render depth first;
//! - the header text in the `wigl` header layout's rectangle, font and
//!   colour; the footer legend in the layout's second rectangle;
//! - the list from its anchor, one item per row down to the rows shown,
//!   each item the skin's bitmaps (the row bar, the frame) and texts
//!   (label, value) with their justification, focused bright;
//! - the description block; text with a drop shadow; button glyphs in
//!   their own colours from the font.
//!
//! A retail screen ([`Disc::render_retail`]) is drawn from its own tag in
//! a state its sample gives it ([`retail_sample`]), its texts broken and
//! cut to their rectangles as the game does ([`text_layout`]).
//!
//! What it leaves out: the scroll of the track
//! lines, the skulls page's picture, the dimming of unfocused rows (taken
//! as 55%, not traced) and model scenes. Nothing is kept: the PNG goes
//! where the caller says, never into the repository.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use map::TagId;
use tags::ui::{self as tui, MapSource, Rect, UiTag};

pub mod backdrop;
pub use ui_raster::{Canvas, Image, Typeface};
pub mod inspect;
pub mod level_preview;
pub mod motion;
mod retail_edit;
pub mod retail_sample;
pub mod scene;
pub mod text_layout;
mod wide;
pub mod words;
#[cfg(test)]
mod retail_tests;
pub use retail_edit::{
    PARKED, RetailBlocks, RetailEdits, parked, retail_block, retail_copy_id, retail_string_field,
};

use crate::ui_kit::dialog::{self, DialogGeometry, dialog_view};
use crate::ui_kit::spec::{self, Finding, ListPlace, Room, RowSpec, ScreenSpec};
use crate::ui_kit::view::{
    Arrows, Art, Backing, ItemArt, Justify, Kind, Layer, ListAt, Metrics, Opener, PaneArt,
    ROW_TEXT, Synthetic, UNFOCUSED_ALPHA, View, Widget, view_of,
};

/// The Controls screen whose tag our screens are built from.
pub const CONTROLS_TAG: &str =
    r"ui\screens\game_shell\settings_screen\player_profile\controller_settings";
/// The screen drawn under every game shell screen.
pub const BACKGROUND_TAG: &str = r"ui\screens\game_shell\main_menu_screen\game_shell_background";
/// The Controls screen of a map with no game shell: a level's, and
/// `shared.map`'s.
pub const IN_GAME_CONTROLS_TAG: &str =
    r"ui\screens\multiplayer\mp_menu\controller_settings\controller_settings";
/// The map the game shell's screens are in.
pub const MENU_MAP: &str = "mainmenu";

/// Rows a screen of ours shows before it scrolls. The layout
/// (`0x24bc12`) places up to the list block's visible count (the Controls
/// tag's 6) of the handler's item children, one item height apart; the
/// co-op screen in game (2026-11-16 screenshot: six rows, row 0 at the
/// top, focus on row 4, row 5 not drawn) shows five. The check takes the
/// smaller.
pub const SHOWN: usize = 5;

pub use crate::ui_kit::view::Geometry;

/// The disc's fonts by `font_table.txt` line: a text block's font index is
/// the engine font id (`0x2537d7` keeps the block's `+0xa`), and every
/// measure and draw maps an id through the 11-entry table at `0x4e28f4`
/// (`0x1407d8`, `0x122540`), which the font init (`0x121fc0`) fills line by
/// line from `font_table.txt`.
pub struct Fonts {
    pub table: Vec<String>,
    files: HashMap<String, Vec<u8>>,
}

/// What a map's file is read with.
pub trait Bytes: Read + Seek + Send {}

impl<T: Read + Seek + Send> Bytes for T {}

/// A map's file: `length` bytes at `base` of `reader`.
pub struct MapFile {
    pub reader: Box<dyn Bytes>,
    pub base: u64,
    pub length: u64,
}

/// The files of a disc its screens are read from: a disc image's
/// ([`Disc::open`]), or those a browser's page has of one, which have no
/// path to open.
pub trait Files {
    /// The bytes of `name` in the disc's `maps/fonts`.
    fn font(&mut self, name: &str) -> Result<Vec<u8>>;
    /// The file of map `name` (without `.map`).
    fn map(&mut self, name: &str) -> Result<MapFile>;
}

/// The files of a disc image.
struct IsoFiles<'a> {
    iso: &'a Path,
    disc: xiso::Xiso<BufReader<File>>,
    entries: Vec<xiso::Entry>,
}

impl<'a> IsoFiles<'a> {
    fn open(iso: &'a Path) -> Result<Self> {
        let mut disc = xiso::Xiso::open(BufReader::new(
            File::open(iso).with_context(|| iso.display().to_string())?,
        ))?;
        let entries = disc.entries()?;
        Ok(Self { iso, disc, entries })
    }

    fn find(&self, path: &str) -> Result<xiso::Entry> {
        let entry = self.entries.iter().find(|e| e.path.eq_ignore_ascii_case(path));
        entry.cloned().ok_or_else(|| anyhow!("{path} is not on the disc"))
    }
}

impl Files for IsoFiles<'_> {
    fn font(&mut self, name: &str) -> Result<Vec<u8>> {
        let entry = self.find(&format!("/maps/fonts/{name}"))?;
        Ok(self.disc.read(&entry)?)
    }

    fn map(&mut self, name: &str) -> Result<MapFile> {
        let entry = self.find(&format!("/maps/{name}.map"))?;
        Ok(MapFile {
            reader: Box::new(BufReader::new(File::open(self.iso)?)),
            base: self.disc.partition_offset() + u64::from(entry.sector) * xiso::SECTOR,
            length: entry.size.into(),
        })
    }
}

impl Fonts {
    /// Loads the installed fonts for diagnostics without decoding menu art.
    pub fn open(iso: &Path) -> Result<Self> {
        Self::read(&mut IsoFiles::open(iso)?)
    }

    /// The fonts of `disc`.
    pub fn read(disc: &mut dyn Files) -> Result<Self> {
        let table = String::from_utf8_lossy(&disc.font("font_table.txt")?).into_owned();
        let table: Vec<String> = table
            .split(['\r', '\n'])
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_string())
            .collect();
        let mut files = HashMap::new();
        for name in &table {
            if !files.contains_key(name) {
                // As the game opens it: with the bot mark, the Mods
                // list's marks and, in the message fonts, the superbounce
                // medals added (`bot_mark::patch`).
                let raw = disc.font(name)?;
                let font = crate::bot_mark::patch(name, &raw).unwrap_or(raw);
                files.insert(name.clone(), font);
            }
        }
        Ok(Self { table, files })
    }

    /// Every font file through `patch`, kept where it gives none (a page
    /// drawn with extra glyphs, such as `icons::Icons::patch_font`'s).
    pub fn patch(&mut self, patch: impl Fn(&[u8]) -> Option<Vec<u8>>) {
        for bytes in self.files.values_mut() {
            if let Some(new) = patch(bytes) {
                *bytes = new;
            }
        }
    }

    /// Every font file by its name, in the table's order.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.table.iter().filter_map(|name| Some((name.as_str(), self.files.get(name)?.as_slice())))
    }

    /// The file for engine font `index`.
    pub fn file(&self, index: i16) -> Option<(&str, &[u8])> {
        let name = self.table.get(usize::try_from(index).ok()?)?;
        self.files.get(name).map(|b| (name.as_str(), b.as_slice()))
    }
    fn font(&self, index: i16) -> Option<font::Font<'_>> {
        self.file(index)
            .and_then(|(_, b)| font::Font::parse(b).ok())
    }
    /// `text`'s width in font `index` (the pen's travel: kerning, x offset
    /// and advance per unit, `font::raster`'s layout), widest line.
    pub fn width(&self, index: i16, text: &str) -> i32 {
        let Some(font) = self.font(index) else {
            return spec::fallback::width(text);
        };
        text.split('\n')
            .map(|line| {
                let mut prev = None;
                let mut w = 0i32;
                for u in line.trim_end_matches('\r').encode_utf16() {
                    if u < 0x20 {
                        continue;
                    }
                    let k = prev.map_or(0, |p| i32::from(font.kerning(p, u)));
                    if let Ok(r) = font.record(font.glyph_index(u)) {
                        w += k + i32::from(r.x_offset) + i32::from(r.advance);
                    }
                    prev = Some(u);
                }
                w
            })
            .max()
            .unwrap_or(0)
    }
    pub fn line_height(&self, index: i16) -> i32 {
        self.font(index)
            .map_or(spec::fallback::LINE, |f| f.line_height())
    }
    /// `text`'s lines in a rectangle `room` wide in font `index`, as the
    /// game breaks a text widget's ([`text_layout::lines`]).
    pub fn wrap(&self, index: i16, text: &str, room: i32) -> Vec<text_layout::Line> {
        let font = self.font(index);
        text_layout::lines(text, room, &|prev, c| match &font {
            Some(f) => glyph_advance(f, prev, c),
            None => spec::fallback::width(c.encode_utf8(&mut [0; 4])),
        })
    }
    /// How many lines a rectangle `height` high draws in font `index`
    /// ([`text_layout::lines_drawn`]).
    pub fn lines_drawn(&self, index: i16, height: i32) -> usize {
        match self.font(index) {
            Some(f) => {
                text_layout::lines_drawn(height, i32::from(f.header.ascent), f.line_height())
            }
            None => text_layout::lines_drawn(height, spec::fallback::LINE, spec::fallback::LINE),
        }
    }
    /// With integer advances and ascent, x * scale < room is
    /// x < ceil(room / scale). Keep the strict edge and baseline tests.
    fn box_lines(&self, index: i16, text: &str, place: Rect, scale: f32) -> (Vec<text_layout::Line>, usize) {
        let room = |n: i32| (n as f32 / scale).ceil() as i32;
        (self.wrap(index, text, room(place.width())), self.lines_drawn(index, room(place.height())))
    }

    fn visible_lines(&self, index: i16, text: &str, place: Rect, scale: f32) -> String {
        let (lines, shown) = self.box_lines(index, text, place, scale);
        lines.into_iter().take(shown).map(|l| l.text).collect::<Vec<_>>().join("\n")
    }

    /// Whether font `index` has its own picture for `c` (not record 0,
    /// nor the filler every unused icon code point draws).
    pub fn has(&self, index: i16, c: char) -> bool {
        let Some(font) = self.font(index) else {
            return true;
        };
        let filler = font.glyph_index(0xe3ff);
        let mut buf = [0u16; 2];
        c.encode_utf16(&mut buf).iter().all(|&u| {
            let i = font.glyph_index(u);
            u == u16::from(b' ') || (i != 0 && !((0xe000..=0xe3ff).contains(&u) && i == filler))
        })
    }
}

impl Typeface for Fonts {
    fn font(&self, index: i16) -> Option<font::Font<'_>> {
        Fonts::font(self, index)
    }
    fn width(&self, index: i16, text: &str) -> i32 {
        Fonts::width(self, index, text)
    }
    fn wrap(&self, index: i16, text: &str, room: i32) -> Vec<(String, i32)> {
        Fonts::wrap(self, index, text, room)
            .into_iter()
            .map(|l| (l.text, l.width))
            .collect()
    }
    fn lines_drawn(&self, index: i16, height: i32) -> usize {
        Fonts::lines_drawn(self, index, height)
    }
}

/// The pen's travel for `c` after `prev` in `font`: kerning, x offset
/// and advance ([`Fonts::width`]'s sum, one glyph of it).
fn glyph_advance(font: &font::Font<'_>, prev: Option<char>, c: char) -> i32 {
    let unit = |c: char| u16::try_from(u32::from(c)).ok();
    let Some(u) = unit(c) else {
        return 0;
    };
    let k = prev
        .and_then(unit)
        .map_or(0, |p| i32::from(font.kerning(p, u)));
    font.record(font.glyph_index(u))
        .map_or(0, |r| k + i32::from(r.x_offset) + i32::from(r.advance))
}

/// The emblem bitmaps a lobby's cells draw through `ui_small_emblem`:
/// 32 by 32 images with the emblem in their top-left 19 by 19.
const EMBLEM_FOREGROUND: &str = r"ui\global_bitmaps\emblems\foreground_small";
const EMBLEM_BACKGROUND: &str = r"ui\global_bitmaps\emblems\background_small";

/// An emblem from its two layers in `colours` (the foreground's two,
/// then the background's two). Each layer is two masks, one in red and
/// one in blue (`emblem_rules` in `crates/apps/cmd-live/src/live_art.rs`,
/// docs/live/live-server/api/live-api.md): a
/// layer's colour is its first colour by red plus its second by blue,
/// and the foreground covers the background by the larger of its masks.
/// A pixel no mask covers is clear: the art fills only a corner of its
/// image. `None` when the layers differ in size.
fn emblem(bg: &Image, fg: &Image, colours: [[u8; 3]; 4]) -> Option<Image> {
    if (bg.width, bg.height) != (fg.width, fg.height) {
        return None;
    }
    let [fa, fb, ba, bb] = colours;
    let mut rgba = Vec::with_capacity(bg.rgba.len());
    for (b, f) in bg.rgba.chunks_exact(4).zip(fg.rgba.chunks_exact(4)) {
        let (br, bm) = (u32::from(b[0]), u32::from(b[2]));
        let (fr, fm) = (u32::from(f[0]), u32::from(f[2]));
        let keep = 255 - fr.max(fm);
        for c in 0..3 {
            let under = ((u32::from(ba[c]) * br + u32::from(bb[c]) * bm) / 255).min(255);
            let over = u32::from(fa[c]) * fr + u32::from(fb[c]) * fm;
            rgba.push(((over + under * keep) / 255).min(255) as u8);
        }
        rgba.push(br.max(bm).max(fr).max(fm) as u8);
    }
    Some(Image {
        width: bg.width,
        height: bg.height,
        rgba,
    })
}

/// `r` that many units further on.
fn moved(r: Rect, [x, y]: [i16; 2]) -> Rect {
    Rect {
        top: r.top.saturating_add(y),
        left: r.left.saturating_add(x),
        bottom: r.bottom.saturating_add(y),
        right: r.right.saturating_add(x),
    }
}

/// `img` with only so much of it showing.
fn faded(mut img: Image, alpha: u8) -> Image {
    if alpha < 255 {
        for p in img.rgba.chunks_exact_mut(4) {
            p[3] = (u16::from(p[3]) * u16::from(alpha) / 255) as u8;
        }
    }
    img
}

/// `img` in colour `tint`: each pixel's colour scaled by it, as the game
/// draws a white bar in a player's colour.
fn tinted(img: &Image, tint: [u8; 3]) -> Image {
    let mut out = img.clone();
    for p in out.rgba.chunks_exact_mut(4) {
        for (c, t) in p.iter_mut().zip(tint) {
            *c = (u16::from(*c) * u16::from(t) / 255) as u8;
        }
    }
    out
}

/// The disc: one map's UI tags (`mainmenu.map`'s unless
/// [`Disc::open_map`] names another), its bitmaps and the fonts.
pub struct Disc {
    pub controls: tui::Screen,
    pub background: tui::Screen,
    pub shared: tui::SharedGlobals,
    skins: HashMap<i16, tui::Skin>,
    pub fonts: Fonts,
    map: RefCell<map::Map<Box<dyn Bytes>>>,
    files: RefCell<assets::ResourceFiles>,
    images: RefCell<HashMap<(TagId, i16), Option<Image>>>,
    /// Unsaved Studio edits survive a package refresh. Removing an edit
    /// exposes the package image or the decoded disc image again.
    edits: RefCell<HashMap<(TagId, i16), Image>>,
    level_pictures: OnceCell<BTreeMap<String, u32>>,
    /// Every screen of the map by screen id, decoded on first use.
    screens: RefCell<Option<HashMap<i16, tui::Screen>>>,
    /// The screens modals open over, made and drawn once, or why one
    /// could not be.
    openers: RefCell<HashMap<Opener, std::result::Result<Drawn, String>>>,
    /// Whether a read that runs came to bytes that are not here yet
    /// ([`Disc::with_lacks`]).
    lacks: Option<Box<dyn Fn() -> bool + Send>>,
    /// Which words are drawn, and what is kept of its tables of them.
    words: RefCell<words::Kept>,
}

/// Populate only this bitmap's appended slots. Evict a cached miss as
/// well as an old picture when a file is added, replaced or removed.
fn replace_bitmap_images(
    images: &mut HashMap<(TagId, i16), Option<Image>>,
    bitmap: TagId,
    art: &crate::ui_art::Art,
    dir: Option<&Path>,
) -> usize {
    let mut drawn = 0;
    for id in art.ids {
        let Some(index) = art.image(id) else { continue };
        let key = (bitmap, index);
        images.remove(&key);
        let Some(dir) = dir else { continue };
        let Ok((width, height, rgba)) =
            crate::campaign_cards::read_png(&dir.join(format!("{id}.png")))
        else {
            continue;
        };
        images.insert(key, Some(Image { width, height, rgba }));
        drawn += 1;
    }
    drawn
}

/// The screen ids of `shared.map`'s screen tags, sorted: what a game's UI
/// can build a screen on (a screen of ours on a retail base needs its base
/// here, `crate::forge_screens`).
pub fn shared_screen_ids(iso: &Path) -> Result<Vec<i16>> {
    let mut x = xiso::Xiso::open(BufReader::new(
        File::open(iso).with_context(|| iso.display().to_string())?,
    ))?;
    let part = x.partition_offset();
    let e = x
        .entries()?
        .into_iter()
        .find(|e| e.path.eq_ignore_ascii_case("/maps/shared.map"))
        .ok_or_else(|| anyhow!("/maps/shared.map is not on the disc"))?;
    let base = part + u64::from(e.sector) * xiso::SECTOR;
    let mut m = map::Map::from_region(BufReader::new(File::open(iso)?), base, e.size.into())?;
    let ids: Vec<TagId> = m
        .tags()
        .iter()
        .filter(|t| t.group == tui::SCREEN)
        .map(|t| t.id)
        .collect();
    let mut src = MapSource::new(&mut m);
    let mut v = Vec::new();
    for t in ids {
        if let UiTag::Screen(sc) = src.decode_tag(t)?.tag {
            v.push(sc.screen_id);
        }
    }
    v.sort_unstable();
    Ok(v)
}

/// A view and its picture, shared.
type Drawn = std::sync::Arc<(View, Canvas)>;

impl Disc {
    /// The text widget constructor (0x253765) overrides the stored font
    /// for bit 3, clears the shadow and takes the scale from wigl +0x4c.
    /// The draw (0x22d04c) scales advances and leaves the box alone.
    fn block_face(&self, block: &tui::TextBlock) -> (i16, Option<f32>) {
        if block.flags & (1 << 3) == 0 {
            return (block.font, None);
        }
        let scale = self.shared.text_parameter;
        (1, Some(if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }))
    }

    fn draw_block_text(&self, c: &mut Canvas, block: &tui::TextBlock, text: &str, at: Rect, alpha: u8) {
        let (font, caption) = self.block_face(block);
        let colour = block.text_color.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
        let just = tui::justification(block.flags);
        if let Some(scale) = caption {
            let lines = self.fonts.visible_lines(font, text, at, scale);
            c.caption(&self.fonts, font, scale, &lines, at, just, colour, alpha);
        } else {
            c.text_boxed(&self.fonts, font, text, at, just, colour, alpha);
        }
    }

    pub fn open(iso: &Path) -> Result<Disc> {
        Self::open_map(iso, MENU_MAP)
    }

    /// The UI tags of map `map` of the disc. A map other than
    /// `mainmenu.map` has no game shell, so its screens are drawn over
    /// black.
    pub fn open_map(iso: &Path, map: &str) -> Result<Disc> {
        Self::open_from(&mut IsoFiles::open(iso)?, map)
    }

    /// [`Disc::open_map`] from `files`.
    pub fn open_from(files: &mut dyn Files, map: &str) -> Result<Disc> {
        let fonts = Fonts::read(files)?;
        let mut res = assets::ResourceFiles::new();
        let own = files.map(map)?;
        res.set_reader(map::ResourceFile::Local, own.reader, own.base, own.length);
        for (file, name) in [
            (map::ResourceFile::MainMenu, MENU_MAP),
            (map::ResourceFile::Shared, "shared"),
            (map::ResourceFile::SinglePlayerShared, "single_player_shared"),
        ] {
            if let Ok(r) = files.map(name) {
                res.set_reader(file, r.reader, r.base, r.length);
            }
        }
        let own = files.map(map)?;
        let mut m = map::Map::from_region(own.reader, own.base, own.length)?;
        let id_of = |m: &map::Map<Box<dyn Bytes>>, name: &str| -> Result<TagId> {
            Ok(m.tag(map::TagQuery::NameInGroup(name, tui::SCREEN))?.id)
        };
        let shell = map.eq_ignore_ascii_case(MENU_MAP);
        let controls_id = id_of(&m, if shell { CONTROLS_TAG } else { IN_GAME_CONTROLS_TAG })?;
        let background_id = shell.then(|| id_of(&m, BACKGROUND_TAG)).transpose()?;
        let wigl: Vec<_> = m
            .tags()
            .iter()
            .filter(|t| t.group == tui::SHARED_GLOBALS)
            .map(|t| t.id)
            .collect();
        let [wigl] = wigl.as_slice() else {
            bail!("{map}.map has {} wigl tags", wigl.len());
        };
        let mut src = MapSource::new(&mut m);
        let screen = |src: &mut MapSource<'_, _>, id| -> Result<tui::Screen> {
            match src.decode_tag(id)?.tag {
                UiTag::Screen(s) => Ok(s),
                _ => bail!("{id} is not a screen"),
            }
        };
        let controls = screen(&mut src, controls_id)?;
        let background = match background_id {
            Some(id) => screen(&mut src, id)?,
            None => tui::Screen { panes: Vec::new(), preload_bitmaps: Vec::new(), ..controls.clone() },
        };
        let UiTag::SharedGlobals(shared) = src.decode_tag(*wigl)?.tag else {
            bail!("the wigl tag is not shared globals");
        };
        let mut skins = HashMap::new();
        for i in 0..shared.skins.len() as i16 {
            if let Some(id) = shared.skin(i).and_then(|r| r.id)
                && let Ok((tree, _)) = tui::resolve_skin(&mut src, id)
            {
                skins.insert(i, tree.skin);
            }
        }
        Ok(Disc {
            controls,
            background,
            shared: *shared,
            skins,
            fonts,
            map: RefCell::new(m),
            files: RefCell::new(res),
            images: RefCell::new(HashMap::new()),
            edits: RefCell::new(HashMap::new()),
            level_pictures: OnceCell::new(),
            screens: RefCell::new(None),
            openers: RefCell::new(HashMap::new()),
            lacks: None,
            words: RefCell::default(),
        })
    }

    /// Asks `lacks` before it keeps what it read: a browser's page has a
    /// disc's bytes a part at a time, and a read that comes to one that is
    /// not here sees zeroes, which are not the disc's picture.
    pub fn with_lacks(mut self, lacks: impl Fn() -> bool + Send + 'static) -> Disc {
        self.lacks = Some(Box::new(lacks));
        self
    }

    /// Whether what was read may be kept.
    fn whole(&self) -> bool {
        self.lacks.as_ref().is_none_or(|lacks| !lacks())
    }

    /// Image `index` of the bitmap tag `r`, decoded once.
    pub fn image(&self, r: tui::TagRef, index: i16) -> Option<Image> {
        let id = r.id?;
        if let Some(i) = self.edits.borrow().get(&(id, index)) {
            return Some(i.clone());
        }
        if let Some(i) = self.images.borrow().get(&(id, index)) {
            return i.clone();
        }
        let img = (|| -> Option<Image> {
            let mut m = self.map.borrow_mut();
            let tags::TagData::Bitmap(b) = tags::DecodedTag::read(&mut m, id).ok()?.data else {
                return None;
            };
            let image = b.images.get(usize::try_from(index).ok()?)?;
            let d = assets::decode_image(image, &mut self.files.borrow_mut()).ok()?;
            let l = d.levels.into_iter().find(|l| l.level == 0 && l.face == 0)?;
            let n = (l.width * l.height * 4) as usize;
            Some(Image {
                width: l.width,
                height: l.height,
                rgba: l.rgba.get(..n)?.to_vec(),
            })
        })();
        if self.whole() {
            self.images.borrow_mut().insert((id, index), img.clone());
        }
        img
    }

    fn skin(&self, place: ListPlace) -> Result<(&tui::List, &tui::Skin, [i16; 2], i16)> {
        let list = self
            .controls
            .panes
            .first()
            .and_then(|p| p.lists.first())
            .context("the Controls tag has no list")?;
        let (index, anchor) = match place {
            ListPlace::Controls => (list.skin, [list.anchor.x, list.anchor.y]),
            ListPlace::Moved { skin, anchor, .. } => (skin, anchor),
        };
        let skin = self
            .skins
            .get(&index)
            .with_context(|| format!("no list skin {index}"))?;
        Ok((list, skin, anchor, index))
    }

    /// An item bitmap's extent above the item's origin: `y` to `y` plus
    /// its height (Y up). The engine's item height for the Controls skin
    /// is then its row bar's 26 (`0x2bafa4`), the spacing the game draws.
    fn item_bitmap_span(&self, b: &tui::BitmapBlock) -> Option<(i32, i32, Image)> {
        let img = self.image(b.bitmap, b.image)?;
        let y = i32::from(b.top_left.y);
        Some((y + img.height as i32, y, img))
    }

    /// The list of `place` (the Controls one, or moved and reskinned).
    pub fn geometry(&self, place: ListPlace) -> Result<Geometry> {
        let (list, skin, anchor, skin_index) = self.skin(place)?;
        let texts: Vec<(Rect, i16, u8, [f32; 3])> = skin
            .text_blocks
            .iter()
            .map(|t| (t.rect, t.font, tui::justification(t.flags), t.text_color))
            .collect();
        let &(label_rect, label_font, label_just, colour) =
            texts.first().context("the skin has no text")?;
        let mut top = i32::MIN;
        let mut bottom = i32::MAX;
        for (r, ..) in &texts {
            top = top.max(i32::from(r.top));
            bottom = bottom.min(i32::from(r.bottom));
        }
        for b in skin.bitmaps.iter().filter(|b| b.flags & 1 == 0) {
            if let Some((t, bt, _)) = self.item_bitmap_span(b) {
                top = top.max(t);
                bottom = bottom.min(bt);
            }
        }
        let layout = self.controls.header_layout();
        let hl = self.shared.header_layouts[layout];
        let cut = match place {
            ListPlace::Controls => i16::MAX,
            ListPlace::Moved {
                bitmaps_left_of, ..
            } => bitmaps_left_of,
        };
        Ok(Geometry {
            anchor,
            visible: match place {
                ListPlace::Moved { visible, .. } if visible > 0 => place.shown(),
                _ => usize::try_from(list.visible_items).unwrap_or(0).min(SHOWN),
            },
            item_height: top - bottom,
            label: (label_rect, label_font, label_just),
            value: texts.get(1).map(|t| (t.0, t.1, t.2)),
            item_colour: colour,
            header: hl.header,
            header_font: self.shared.header_fonts[layout],
            header_colour: [
                self.shared.header_color[1],
                self.shared.header_color[2],
                self.shared.header_color[3],
            ],
            footer: hl.secondary,
            skin: skin_index,
            item_art: skin
                .bitmaps
                .iter()
                .enumerate()
                .filter_map(|(k, b)| {
                    let img = self.image(b.bitmap, b.image)?;
                    Some(ItemArt {
                        index: k as u16,
                        image: b.image,
                        at: [b.top_left.x, b.top_left.y],
                        size: [img.width as u16, img.height as u16],
                        frame: b.flags & 1 != 0,
                        depth: b.render_depth_bias,
                    })
                })
                .collect(),
            frame_art: self.pane_art(&self.controls, 0, |b| b.top_left.x < cut),
            arrows: Arrows::of(skin_index, place.shown(), place == ListPlace::Controls),
        })
    }

    /// Pane `pane`'s bitmaps of `screen` that `keep` keeps, as art by
    /// reference, at their image sizes.
    fn pane_art(
        &self,
        screen: &tui::Screen,
        pane: usize,
        keep: impl Fn(&tui::BitmapBlock) -> bool,
    ) -> Vec<PaneArt> {
        let Some(p) = screen.panes.get(pane) else {
            return Vec::new();
        };
        p.bitmaps
            .iter()
            .enumerate()
            .filter(|(_, b)| keep(b))
            .filter_map(|(k, b)| {
                let img = self.image(b.bitmap, b.image)?;
                Some(PaneArt {
                    art: Art::Screen {
                        screen_id: screen.screen_id,
                        pane: pane as u16,
                        index: k as u16,
                        image: b.image,
                    },
                    at: [b.top_left.x, b.top_left.y],
                    size: [img.width as u16, img.height as u16],
                    depth: b.render_depth_bias,
                })
            })
            .collect()
    }

    /// The large dialog as the disc lays it out: `error_dialog_large`'s
    /// header layout, panel and text block, and `dialog_live_password`'s
    /// entry cell ([`DialogGeometry::fallback`] is this, read by `h2 ui`).
    pub fn dialog_geometry(&self) -> Result<DialogGeometry> {
        self.dialog_geometry_for(dialog::DialogBase::Large)
    }

    /// Dialog `base` as the disc lays it out: its tag's header layout,
    /// panel art (the null placeholders left out), first text block's
    /// font and colour, and list, and `dialog_live_password`'s entry cell
    /// ([`DialogGeometry::fallback_for`] is this).
    pub fn dialog_geometry_for(&self, base: dialog::DialogBase) -> Result<DialogGeometry> {
        let large = self
            .screen(base.screen_id())
            .with_context(|| format!("no dialog screen {}", base.screen_id()))?;
        let password = self
            .screen(dialog::PASSWORD_SCREEN_ID)
            .context("no dialog_live_password (screen 21)")?;
        let layout = large.header_layout();
        let hl = self.shared.header_layouts[layout];
        let body = large
            .panes
            .first()
            .and_then(|p| p.text_blocks.first())
            .context("the dialog has no text block")?;
        let l = large
            .panes
            .first()
            .and_then(|p| p.lists.first())
            .context("the dialog has no list")?;
        let list = ListAt {
            anchor: [l.anchor.x, l.anchor.y],
            skin: l.skin,
        };
        let items = usize::try_from(l.visible_items).unwrap_or(0);
        let cell = self
            .pane_art(&password, 0, |_| true)
            .into_iter()
            .find(|a| matches!(a.art, Art::Screen { index, .. } if index == dialog::PASSWORD_CELL))
            .context("dialog_live_password has no password cell")?;
        Ok(DialogGeometry {
            screen_id: large.screen_id,
            list,
            list_items: items,
            rows: self.geometry(DialogGeometry::list_place(list, items))?,
            header: hl.header,
            header_font: self.shared.header_fonts[layout],
            header_colour: [
                self.shared.header_color[1],
                self.shared.header_color[2],
                self.shared.header_color[3],
            ],
            footer: hl.secondary,
            panel: self
                .pane_art(&large, 0, |b| {
                    b.top_left.x.abs() < 1000 && b.top_left.y.abs() < 1000
                })
                .into_iter()
                .filter(|a| a.size[0] > 2 && a.size[1] > 2)
                .filter(|a| {
                    !matches!(a.art, Art::Screen { index, .. }
                    if base.content_bitmaps().contains(&index))
                })
                .collect(),
            body_font: body.font,
            body_colour: body.text_color,
            cell,
        })
    }

    /// Whether the map has a screen tag named `tag` (case blind).
    pub fn has_screen(&self, tag: &str) -> bool {
        let m = self.map.borrow();
        m.tags().iter().any(|t| {
            t.group == tui::SCREEN && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(tag))
        })
    }

    /// Every screen tag's name in the map, sorted: what
    /// [`Disc::render_retail`] draws.
    pub fn retail_screens(&self) -> Vec<String> {
        let m = self.map.borrow();
        let mut v: Vec<String> = m
            .tags()
            .iter()
            .filter(|t| t.group == tui::SCREEN)
            .filter_map(|t| t.name.clone())
            .collect();
        v.sort();
        v
    }

    /// The screen of the map with screen id `id`.
    pub fn screen(&self, id: i16) -> Option<tui::Screen> {
        if self.screens.borrow().is_none() {
            let mut all = HashMap::new();
            let mut m = self.map.borrow_mut();
            let ids: Vec<TagId> = m
                .tags()
                .iter()
                .filter(|t| t.group == tui::SCREEN)
                .map(|t| t.id)
                .collect();
            let mut src = MapSource::new(&mut m);
            for t in ids {
                if let Ok(d) = src.decode_tag(t)
                    && let UiTag::Screen(sc) = d.tag
                {
                    all.insert(sc.screen_id, sc);
                }
            }
            drop(m);
            if !self.whole() {
                return all.remove(&id);
            }
            *self.screens.borrow_mut() = Some(all);
        }
        self.screens.borrow().as_ref()?.get(&id).cloned()
    }

    /// The screen tag named `tag` in the map (case blind), decoded
    /// as the disc has it: its panes' blocks, model scenes and preloaded
    /// bitmaps. `None` when the map has no such screen or it does not
    /// decode. Studio's Main menu lens reads the parts the picture does
    /// not draw (model scenes) from it.
    pub fn retail_screen(&self, tag: &str) -> Option<tui::Screen> {
        let mut m = self.map.borrow_mut();
        let id = m
            .tags()
            .iter()
            .find(|t| {
                t.group == tui::SCREEN
                    && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(tag))
            })?
            .id;
        let mut src = MapSource::new(&mut m);
        match src.decode_tag(id).ok()?.tag {
            UiTag::Screen(s) => Some(s),
            _ => None,
        }
    }

    /// The path of the tag `r` names in the map, if it resolves.
    pub fn tag_name(&self, r: tui::TagRef) -> Option<String> {
        let id = r.id?;
        let m = self.map.borrow();
        m.tags().iter().find(|t| t.id == id)?.name.clone()
    }

    /// The image `a` names.
    pub fn art(&self, a: &Art) -> Option<Image> {
        let (r, image) = self.art_ref(a)?;
        self.image(r, image)
    }

    /// The picture of an icon of the catalogue (`crate::ui_kit::icons`);
    /// none for a glyph, or for a bitmap this map does not hold.
    pub fn icon(&self, a: &crate::ui_kit::icons::Art) -> Option<Image> {
        let crate::ui_kit::icons::Art::Picture { tag, image } = a else { return None };
        let r = tui::TagRef { group: tui::BITMAP, id: Some(self.bitmap_id(tag)?) };
        self.image(r, *image)
    }

    /// The bitmap tag and image `a` draws: the tag's path in
    /// `mainmenu.map` and the image's index. `None` for a solid colour
    /// or art the disc does not have.
    pub fn art_bitmap(&self, a: &Art) -> Option<(String, i16)> {
        let (r, image) = self.art_ref(a)?;
        let id = r.id?;
        let map = self.map.borrow();
        let name = map.tags().iter().find(|t| t.id == id)?.name.clone()?;
        Some((name, image))
    }

    /// Draws `img` for image `index` of the bitmap at `path` (a tag path
    /// of `mainmenu.map`, case blind) from now on: an edit made in
    /// Studio and not yet saved. `None` restores the source pixels.
    /// False when the disc has no such bitmap.
    pub fn set_image(&self, path: &str, index: i16, img: Option<Image>) -> bool {
        let id = {
            let map = self.map.borrow();
            let Some(id) = map
                .tags()
                .iter()
                .find(|t| {
                    t.group == tui::BITMAP
                        && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path))
                })
                .map(|t| t.id)
            else {
                return false;
            };
            id
        };
        match img {
            Some(img) => {
                self.edits.borrow_mut().insert((id, index), img);
            }
            None => {
                self.edits.borrow_mut().remove(&(id, index));
            }
        }
        // Openers are drawn once and kept: draw them again with the new
        // picture.
        self.openers.borrow_mut().clear();
        true
    }

    /// Draws the UI package's appended art (`<dir>/<id>.png`, the ids of
    /// [`crate::ui_art::ALL`]) at the image indices the package build
    /// gives them, so a preview of a retail disc shows our art where a
    /// screen points at it. An id without a PNG, or a bitmap the disc
    /// does not have, is left out. Returns how many images it drew.
    pub fn add_package_art(&self, dir: &Path) -> usize {
        self.replace_package_art(Some(dir))
    }

    /// Replace the appended image slots, leaving retail art and unsaved
    /// edits alone. A deleted or invalid PNG must not leave cached pixels.
    pub fn replace_package_art(&self, dir: Option<&Path>) -> usize {
        let mut images = self.images.borrow_mut();
        let mut drawn = 0;
        for art in crate::ui_art::ALL {
            let Some(bitmap) = self.bitmap_id(art.bitmap) else {
                continue;
            };
            drawn += replace_bitmap_images(&mut images, bitmap, art, dir);
        }
        self.openers.borrow_mut().clear();
        drawn
    }

    /// Resolve the package's full tag path or unique bare bitmap name once
    /// per bitmap, regardless of how many PNGs it appends.
    fn bitmap_id(&self, name: &str) -> Option<TagId> {
        let map = self.map.borrow();
        let mut found = map.tags().iter().filter_map(|t| {
            let n = t.name.as_deref()?;
            let tail = n.rsplit('\\').next().unwrap_or(n);
            (t.group == tui::BITMAP
                && (n.eq_ignore_ascii_case(name) || tail.eq_ignore_ascii_case(name)))
            .then_some(t.id)
        });
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// The bitmap reference and image index `a` names.
    fn art_ref(&self, a: &Art) -> Option<(tui::TagRef, i16)> {
        match *a {
            Art::Solid { .. } => None,
            Art::Level { ref stem } => {
                let read = || {
                    let template = crate::mods_screen::page_layout::PICTURE;
                    let unknown_map = self
                        .screen(template.screen_id as i16)
                        .and_then(|s| {
                            s.panes
                                .get(template.pane as usize)?
                                .bitmaps
                                .get(template.bitmap as usize)?
                                .bitmap
                                .id
                        })
                        .map(|id| id.0);
                    let mut map = self.map.borrow_mut();
                    super::level_art::pictures(
                        tags::ui_levels::read_mp(&mut *map).unwrap_or_default(),
                        tags::ui_levels::read_campaign(&mut *map).unwrap_or_default(),
                        unknown_map,
                    )
                };
                let picture = match self.level_pictures.get() {
                    Some(pictures) => *pictures.get(stem)?,
                    None => {
                        let pictures = read();
                        let picture = pictures.get(stem).copied();
                        if self.whole() {
                            let _ = self.level_pictures.set(pictures);
                        }
                        picture?
                    }
                };
                Some((tui::TagRef { group: tui::BITMAP, id: Some(TagId(picture)) }, 0))
            }
            Art::Skin { skin, index, image } => {
                let b = self.skins.get(&skin)?.bitmaps.get(usize::from(index))?;
                Some((b.bitmap, image))
            }
            Art::Arrow { skin, image } => {
                let bitmap = self.skins.get(&skin)?.bitmap;
                Some((bitmap, image))
            }
            Art::Screen {
                screen_id,
                pane,
                index,
                image,
            } => {
                let sc = self.screen(screen_id)?;
                let b = sc
                    .panes
                    .get(usize::from(pane))?
                    .bitmaps
                    .get(usize::from(index))?;
                Some((b.bitmap, image))
            }
        }
    }

    /// [`spec::check`] against this disc's geometry and fonts.
    pub fn check(&self, s: &ScreenSpec) -> Result<Vec<Finding>> {
        let g = self.geometry(s.list)?;
        let row_font = g.label.1;
        let desc_font = s.description.map_or(1, |d| d.font);
        let row_width = |t: &str| self.fonts.width(row_font, t);
        let description_width = |t: &str| self.fonts.width(desc_font, t);
        let footer_width = |t: &str| self.fonts.width(g.header_font, t);
        let has_glyph = |c: char| self.fonts.has(row_font, c);
        let room = Room {
            visible: g.visible,
            label: g.label.0.width(),
            value: g.value.map(|v| v.0.width()),
            row_width: &row_width,
            description_width: &description_width,
            description_line: self.fonts.line_height(desc_font),
            has_glyph: &has_glyph,
            footer: g.footer.width(),
            footer_width: &footer_width,
        };
        Ok(spec::check(s, &room))
    }

    /// What the game draws between a dialog and its opener, at rest: the
    /// whole screen filled with the shared globals' overlay colour
    /// (`Disc::dim`), then blurred as `0x235756` blurs it
    /// ([`backdrop::blur`]).
    pub fn backdrop(&self, c: &mut Canvas) {
        self.dim(c);
        backdrop::blur(c, backdrop::AT_REST);
    }

    /// The backdrop's fill: the whole screen in the shared globals'
    /// overlay colour ([`tui::SharedGlobals::overlay_color`], `wigl
    /// +0x6c`; on the disc 85% of (0, 20, 44)). The window stack's render
    /// (`0x234f8c`) draws it under a screen whose lower window holds one
    /// (`0x23029a`, fill `0x147cdb`), at its alpha times the screen's
    /// transition fraction: at rest, its own alpha.
    fn dim(&self, c: &mut Canvas) {
        let [a, r, g, b] = self.shared.overlay_color();
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let half = (c.width / 2) as i16;
        let whole = Rect { left: -half, right: half, ..WHOLE_SCREEN };
        c.fill(whole, [byte(r), byte(g), byte(b), byte(a)]);
    }

    /// A screen's bitmap blocks, lowest render depth first.
    fn draw_blocks<'a>(&self, c: &mut Canvas, blocks: impl Iterator<Item = &'a tui::BitmapBlock>) {
        let mut v: Vec<&tui::BitmapBlock> = blocks.collect();
        v.sort_by_key(|b| b.render_depth_bias);
        for b in v {
            if let Some(img) = self.image(b.bitmap, b.image) {
                wide::image(c, &img, i32::from(b.top_left.x), i32::from(b.top_left.y));
            }
        }
    }

    /// Screen `o` as it was when a modal opened over it, as a [`View`]:
    /// the game shell under it, its pane's bitmaps (lowest render depth
    /// first) and texts in its own strings, its header, and its list's
    /// rows ([`Opener::rows`]) on its skin with [`Opener::focus`] lit, as
    /// [`view_of`] draws a list. Blocks parked off screen are left out.
    pub fn opener_view(&self, o: &Opener) -> Result<View> {
        let parts = self.retail_parts(o.tag)?;
        let screen = &parts.screen;
        let pane = screen
            .panes
            .get(o.pane)
            .with_context(|| format!("{} has no pane {}", o.tag, o.pane))?;
        // The texts as the opener's sample state has them, as
        // `retail_view_edited` reads them: units substituted, hidden
        // blocks left out.
        let (table, name, named) = parts.strings(None);
        let state = retail_sample::State {
            sample: retail_sample::for_screen(o.tag).map_err(|e| anyhow!(e))?,
            pane: o.pane,
            strings: retail_sample::Strings {
                text: &table,
                name: &name,
                named: &named,
            },
        };
        let on_screen = |top: i16, left: i16| top.abs() < 1000 && left.abs() < 1000;
        let rgb = |v: [f32; 3]| v.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
        let mut w = Vec::new();
        let mut blocks: Vec<(usize, &tui::BitmapBlock)> = pane.bitmaps.iter().enumerate().collect();
        blocks.sort_by_key(|(_, b)| b.render_depth_bias);
        for (i, b) in blocks {
            let (x, y) = (b.top_left.x, b.top_left.y);
            let Some(img) = self.image(b.bitmap, b.image).filter(|_| on_screen(y, x)) else {
                continue;
            };
            let size = [img.width as u16, img.height as u16];
            w.push(Widget {
                id: format!("opener.art.{i}"),
                rect: [y, x, y - size[1] as i16, x + size[0] as i16],
                layer: Layer::Frame,
                alpha: 255,
                kind: Kind::Art {
                    art: Art::Screen {
                        screen_id: screen.screen_id,
                        pane: o.pane as u16,
                        index: i as u16,
                        image: b.image,
                    },
                    size,
                },
            });
        }
        let text = |id: String, r: Rect, (font, caption_scale), j: u8, text: String, colour| Widget {
            id,
            rect: [r.top, r.left, r.bottom, r.right],
            layer: Layer::Content,
            alpha: 255,
            kind: Kind::Text {
                text,
                font,
                caption_scale,
                justify: Justify::from_flag(j),
                colour,
            },
        };
        let layout = screen.header_layout();
        if screen.flags & tui::Screen::NO_HEADER == 0
            && let Some(h) = state.text("title", screen.header.0).filter(|s| !s.is_empty())
        {
            w.push(text(
                "opener.title".into(),
                self.shared.header_layouts[layout].header,
                (self.shared.header_fonts[layout], None),
                0,
                h,
                rgb([
                    self.shared.header_color[1],
                    self.shared.header_color[2],
                    self.shared.header_color[3],
                ]),
            ));
        }
        for (i, t) in pane.text_blocks.iter().enumerate() {
            if let Some(s) = state
                .text(&format!("text.{i}"), t.string.0)
                .filter(|s| !s.is_empty())
                && on_screen(t.rect.top, t.rect.left)
            {
                w.push(text(
                    format!("opener.text.{i}"),
                    t.rect,
                    self.block_face(t),
                    tui::justification(t.flags),
                    s,
                    rgb(t.text_color),
                ));
            }
        }
        if let Some(l) = pane.lists.first() {
            let place = ListPlace::Moved {
                skin: l.skin,
                anchor: [l.anchor.x, l.anchor.y],
                bitmaps_left_of: i16::MIN,
                visible: o.rows.len() as i16,
            };
            let mut s = ScreenSpec::new(o.name, "");
            s.list = place;
            s.rows = o.rows.iter().map(|r| RowSpec::action(r)).collect();
            s.focus = o.focus;
            let rows = view_of(&s, &self.geometry(place)?, &self.fonts, "");
            w.extend(
                rows.widgets
                    .into_iter()
                    .filter(|r| r.id.starts_with("row."))
                    .map(|r| Widget {
                        id: format!("opener.{}", r.id),
                        ..r
                    }),
            );
        }
        Ok(View {
            screen: o.name.into(),
            state: o.state(),
            backing: Backing::GameShell,
            underlay: None,
            widgets: w,
            focus: None,
            list: None,
        })
    }

    /// [`Disc::opener_view`] and its picture, made once per opener. The
    /// picture is the opener drawn as a retail screen
    /// ([`Disc::render_retail_layer`], in its sample state: units
    /// substituted, texts wrapped) with [`Opener::rows`] on its first
    /// list; the view is kept for the over-opener notes.
    fn opener_drawn(&self, o: &Opener) -> Result<Drawn> {
        if let Some(d) = self.openers.borrow().get(o) {
            return d.clone().map_err(|e| anyhow!(e));
        }
        let d = self.opener_view(o).and_then(|v| {
            let r = Retail {
                tag: o.tag,
                pane: o.pane,
                text: &|_| None,
                cells: &[],
                footer: None,
                rows: Some((o.rows, o.focus)),
                sample: None,
            };
            let c = self.render_retail_layer(&r, &RetailEdits::default(), false)?;
            Ok(std::sync::Arc::new((v, c)))
        });
        let d = d.map_err(|e| format!("the opener {}: {e:#}", o.name));
        if self.whole() {
            self.openers.borrow_mut().insert(*o, d.clone());
        }
        d.map_err(|e| anyhow!(e))
    }

    /// Screen tag `tag` of the map, decoded, with its string table
    /// and its tables' skins.
    fn retail_parts(&self, tag: &str) -> Result<RetailParts> {
        let mut m = self.map.borrow_mut();
        let id = m.tag(map::TagQuery::NameInGroup(tag, tui::SCREEN))?.id;
        let mut src = MapSource::new(&mut m);
        let UiTag::Screen(screen) = src.decode_tag(id)?.tag else {
            bail!("{tag} is not a screen");
        };
        let mut skins = HashMap::new();
        for t in screen.panes.iter().flat_map(|p| p.tables.iter()) {
            if let Some(id) = t.skin.id
                && let Ok((tree, _)) = tui::resolve_skin(&mut src, id)
            {
                skins.insert(id, tree.skin);
            }
        }
        drop(src);
        let loc = self.tables(&mut m)?;
        let unic = match screen.strings.id {
            Some(u) => Some((loc.unic(&mut m, u)?, loc)),
            None => None,
        };
        let mut names = HashMap::new();
        let mut ids = HashMap::new();
        if let Some((u, loc)) = &unic {
            let english = tags::localization::Language::English;
            for e in loc.entries_for(u, english)? {
                if let Ok(Some(n)) = e.id.resolve(m.strings()) {
                    names.insert(e.id.0, n.to_owned());
                    ids.entry(n.to_owned()).or_insert(e.id.0);
                }
            }
        }
        // The blocks' own strings have names whether or not the table
        // has text for them (a status line's default).
        let block_strings = screen
            .panes
            .iter()
            .flat_map(|p| {
                p.text_blocks
                    .iter()
                    .map(|t| t.string)
                    .chain(p.buttons.iter().map(|b| b.string))
            })
            .chain([screen.header]);
        for id in block_strings {
            if let Ok(Some(n)) = id.resolve(m.strings()) {
                names.entry(id.0).or_insert_with(|| n.to_owned());
            }
        }
        let bitmaps = screen
            .panes
            .iter()
            .flat_map(|p| p.bitmaps.iter())
            .chain(skins.values().flat_map(|s| s.bitmaps.iter()))
            .filter_map(|b| b.bitmap.id)
            .filter_map(|id| Some((id, m.tag(map::TagQuery::Id(id)).ok()?.name.clone()?)))
            .collect();
        Ok(RetailParts {
            screen,
            unic,
            skins,
            names,
            ids,
            bitmaps,
            say: self.say(),
        })
    }

    /// A retail screen in a state the game shows it in: pane `r.pane`'s
    /// bitmaps, buttons, lists, text blocks and tables' cells, over the
    /// game shell background, with the header and footer in the `wigl`
    /// header layout.
    ///
    /// The tag lays out every block the game might show, and the game's
    /// code picks among them, writes the empty ones and replaces the
    /// substitution units in the strings. The screen's sample
    /// ([`retail_sample`], `content/ui/retail-samples/`) stands in for
    /// that code: which blocks show, what they read, the rows of a list
    /// and the cells of a table. Without one, a string holding a
    /// substitution unit is not drawn. `r.text` answers a string id ahead
    /// of the sample (`Some("")` leaves a block blank), `r.cells` and
    /// `r.footer` ahead of the sample's cells and footer.
    ///
    /// Texts are in the screen's own string table (`unic`, English),
    /// broken into lines and cut to their rectangles as the game does
    /// ([`Canvas::text_boxed`]). A cell with no entry is not drawn (the
    /// game hides empty player slots).
    pub fn render_retail(&self, r: &Retail<'_>) -> Result<Canvas> {
        self.render_retail_with(r, &RetailPlaces::new())
    }

    /// [`Disc::render_retail`] with the widgets in `places` moved there
    /// (the editor's edits of the tag, read back from its document).
    pub fn render_retail_with(&self, r: &Retail<'_>, places: &RetailPlaces) -> Result<Canvas> {
        self.render_retail_edited(r, &RetailEdits::placed(places))
    }

    /// [`Disc::render_retail`] as the editor's edits of the tag leave it
    /// (`retail_edit`): the edited pane's blocks in place of the disc's,
    /// the moved widgets where they are, and the stand-in text for a
    /// string ID the screen's table has none for.
    pub fn render_retail_edited(&self, r: &Retail<'_>, edits: &RetailEdits) -> Result<Canvas> {
        self.render_retail_layer(r, edits, true)
    }

    /// [`Disc::render_retail_on`] over black, with no 3D part.
    fn render_retail_layer(
        &self,
        r: &Retail<'_>,
        edits: &RetailEdits,
        over: bool,
    ) -> Result<Canvas> {
        self.render_retail_on(r, edits, over, &Setting::default())
    }

    /// [`Disc::render_retail_edited`]; with `over`, a screen whose sample
    /// names the screen it opens over is drawn on that screen's picture
    /// in place of the game shell background, in the [`Setting`] `on`.
    fn render_retail_on(
        &self,
        r: &Retail<'_>,
        edits: &RetailEdits,
        over: bool,
        on: &Setting<'_>,
    ) -> Result<Canvas> {
        let ground = on.ground;
        let parts = self.retail_parts(r.tag)?;
        let mut pane = parts
            .screen
            .panes
            .get(r.pane)
            .with_context(|| format!("{} has no pane {}", r.tag, r.pane))?
            .clone();
        let header = edits.apply(&mut pane, parts.screen.header.0);
        let screen = &parts.screen;
        let skins = &parts.skins;
        let (table, name, named) = parts.strings(Some(edits));
        let state = retail_sample::State {
            sample: match on.level.and_then(|l| l.sample(r.tag)) {
                Some(own) => Some(own),
                None => sample_of(r)?,
            },
            pane: r.pane,
            strings: retail_sample::Strings {
                text: &table,
                name: &name,
                named: &named,
            },
        };
        let missing = state.missing();
        if !missing.is_empty() {
            bail!(
                "the sample for {} names strings its table lacks: {}",
                r.tag,
                missing.join(", ")
            );
        }
        let lookup = |widget: &str, id: u32| parts.said(r, edits, &state, widget, id);
        // The header and footer are in the screen's own header layout.
        let layout = screen.header_layout();
        let (hl, header_font) = (
            self.shared.header_layouts[layout],
            self.shared.header_fonts[layout],
        );
        let header_colour = [
            self.shared.header_color[1],
            self.shared.header_color[2],
            self.shared.header_color[3],
        ];
        let rgb = |v: [f32; 3]| v.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
        let under = state
            .sample
            .and_then(|s| s.over.as_deref())
            .filter(|_| over);
        let mut c = match under {
            // A dialog: the screen it opened over, in that screen's state,
            // under the window stack's backdrop ([`Disc::backdrop`]).
            Some(tag) => {
                let mut c = self.render_retail_on(
                    &Retail {
                        tag,
                        pane: on.level.map_or(0, |l| l.lobby_pane()),
                        text: &|_| None,
                        cells: &[],
                        footer: None,
                        rows: None,
                        sample: None,
                    },
                    &RetailEdits::default(),
                    false,
                    &Setting { models: &[], ..*on },
                )?;
                self.backdrop(&mut c);
                c
            }
            None => {
                let mut c = Canvas::new(on.width, 480, [0, 0, 0, 255]);
                if let Some(ground) = ground {
                    c.image(ground, -320, 240, 255);
                }
                for p in &self.background.panes {
                    self.draw_blocks(&mut c, p.bitmaps.iter());
                }
                c
            }
        };
        // The pane's bitmaps the state shows, lowest render depth first.
        let mut blocks: Vec<(usize, &tui::BitmapBlock, retail_sample::Shown<'_>)> = pane
            .bitmaps
            .iter()
            .enumerate()
            .filter(|(_, b)| on_screen_point(b.top_left))
            .filter_map(|(i, b)| {
                let tag = b.bitmap.id.and_then(|id| parts.bitmaps.get(&id));
                Some((i, b, state.bitmap(&format!("bitmap.{i}"), tag.map(String::as_str))?))
            })
            .collect();
        blocks.sort_by_key(|(_, b, _)| b.render_depth_bias);
        let mut models: Vec<&scene::ModelPicture> = on.models.iter().collect();
        models.sort_by_key(|m| m.bias);
        // Where a piece stands: at rest, or at a moment the edits give.
        let stands = |ids: &[&str]| {
            let within: Vec<&str> = std::iter::once(motion::WHOLE).chain(ids.iter().copied()).collect();
            motion::within(&edits.poses, &within)
        };
        for (i, b, shown) in blocks {
            scene::ScenePictures::draw_before(&mut c, &mut models, Some(b.render_depth_bias));
            let own = on.level.filter(|_| shown.level == Some(level_preview::OWN));
            let img = match own {
                Some(level) => level.picture().cloned(),
                None => self.shown_image(b, shown),
            };
            if let (Some(stem), None, None) = (shown.level, &img, own) {
                bail!(
                    "the sample for {} names a map with no picture in the disc's level list: {stem}",
                    r.tag
                );
            }
            if let Some(img) = img {
                let (alpha, [x, y]) = stands(&[&format!("bitmap.{i}")]);
                wide::image(&mut c, &faded(img, alpha), i32::from(b.top_left.x) + i32::from(x), i32::from(b.top_left.y) + i32::from(y));
            }
        }
        scene::ScenePictures::draw_before(&mut c, &mut models, None);
        if screen.flags & tui::Screen::NO_HEADER == 0
            && let Some(h) = lookup("title", header)
        {
            let (alpha, by) = stands(&["title"]);
            c.text_boxed(
                &self.fonts,
                header_font,
                &h,
                moved(hl.header, by),
                0,
                rgb(header_colour),
                alpha,
            );
        }
        if let Some(f) = r.footer.clone().or_else(|| state.footer()) {
            let (alpha, by) = stands(&[]);
            c.text_alpha(
                &self.fonts,
                header_font,
                &f,
                moved(hl.secondary, by),
                1,
                rgb(header_colour),
                alpha,
            );
        }
        for (i, b) in pane.buttons.iter().enumerate() {
            let id = format!("button.{i}");
            if state.hidden(&id, b.string.0) {
                continue;
            }
            let (alpha, by) = stands(&[&id]);
            // The button draw (`0x253ea8`) adds the offset's x to the
            // rect's left and subtracts its y from the rect's top
            // (`0x253fb0`, `subss`): the lobby's (-12, -5) puts the art's
            // top 5 units above the label's.
            if let Some(img) = self.image(b.bitmap, 0) {
                c.image(
                    &img,
                    i32::from(b.rect.left) + i32::from(b.bitmap_offset.x) + i32::from(by[0]),
                    i32::from(b.rect.top) - i32::from(b.bitmap_offset.y) + i32::from(by[1]),
                    alpha,
                );
            }
            if let Some(t) = lookup(&id, b.string.0) {
                c.text_boxed(
                    &self.fonts,
                    b.font,
                    &t,
                    moved(b.rect, by),
                    tui::justification(b.flags),
                    rgb(b.text_color),
                    alpha,
                );
            }
        }
        // A list's rows are the game's code's: the caller's for the
        // first list ([`Retail::rows`]), else the sample's, on the list's
        // skin from its anchor, as a screen of ours lays its rows.
        for (i, l) in pane.lists.iter().enumerate() {
            let Some(mut v) = self.rows_view(r, edits, &state, i, l)? else { continue };
            motion::pose_rows(&mut v, &format!("list.{i}"), &edits.poses);
            paint(
                &mut c,
                v.widgets.iter().filter(|w| w.id.starts_with("row.")),
                self,
                false,
                None,
            );
        }
        for (i, t) in pane.text_blocks.iter().enumerate() {
            if !on_screen_rect(&t.rect) {
                continue;
            }
            let id = format!("text.{i}");
            if let Some(text) = lookup(&id, t.string.0).filter(|s| !s.is_empty()) {
                let (alpha, by) = stands(&[&id]);
                self.draw_block_text(&mut c, t, &text, moved(t.rect, by), alpha);
            }
        }
        // The caller's cells are names alone, on the cell's lowest
        // bitmap; the sample's say what each of the skin's bitmaps shows.
        let named_cells: Vec<retail_sample::Cell> = r
            .cells
            .iter()
            .map(|text| retail_sample::Cell {
                text: text.clone(),
                ..Default::default()
            })
            .collect();
        let (cells, plain) = if named_cells.is_empty() {
            (state.cells(), false)
        } else {
            (named_cells.as_slice(), true)
        };
        // The cells have no track of their own.
        let (cell_alpha, cell_by) = stands(&[]);
        for table in &pane.tables {
            let Some(skin) = table.skin.id.and_then(|id| skins.get(&id)) else {
                continue;
            };
            for (i, cell) in cells.iter().enumerate() {
                let Some(o) = table.cell_origin(i as i32) else {
                    continue;
                };
                let (ox, oy) = (i32::from(o.x) + i32::from(cell_by[0]), i32::from(o.y) + i32::from(cell_by[1]));
                let mut bitmaps: Vec<(usize, &tui::BitmapBlock)> =
                    skin.bitmaps.iter().enumerate().collect();
                bitmaps.sort_by_key(|(_, b)| b.render_depth_bias);
                if plain {
                    bitmaps.truncate(1);
                }
                for (k, b) in bitmaps {
                    let tag = b.bitmap.id.and_then(|id| parts.bitmaps.get(&id));
                    let shown = retail_sample::cell_bitmap(
                        cell,
                        &format!("bitmap.{k}"),
                        tag.map(String::as_str),
                    );
                    // An item's bitmap covers its point's y up to y plus
                    // its height (docs/formats/tags/ui.md).
                    if let Some(img) = shown.and_then(|s| self.shown_image(b, s)) {
                        c.image(
                            &img,
                            ox + i32::from(b.top_left.x),
                            oy + i32::from(b.top_left.y) + img.height as i32,
                            cell_alpha,
                        );
                    }
                }
                // The player's emblem, in each of the skin's shader
                // bitmaps. The game places one as it does an item's
                // bitmap: its rectangle moved up by its own height.
                if let Some(e) = cell.emblem.as_ref().filter(|_| !plain) {
                    let img = self
                        .emblem_image(e)
                        .with_context(|| format!("the sample for {}", r.tag))?;
                    for b in &skin.shader_bitmaps {
                        let h = (i32::from(b.rect.top) - i32::from(b.rect.bottom)).abs();
                        c.image(
                            &img,
                            ox + i32::from(b.rect.left),
                            oy + i32::from(b.rect.top) + h,
                            cell_alpha,
                        );
                    }
                }
                if let Some(t) = skin.text_blocks.first() {
                    let at = Rect {
                        top: (i32::from(t.rect.top) + oy) as i16,
                        bottom: (i32::from(t.rect.bottom) + oy) as i16,
                        left: (i32::from(t.rect.left) + ox) as i16,
                        right: (i32::from(t.rect.right) + ox) as i16,
                    };
                    self.draw_block_text(&mut c, t, &cell.text, at, cell_alpha);
                }
            }
        }
        Ok(c)
    }

    /// The rows of list `i` of the screen `r` draws, `l` of its tag, laid out
    /// as a screen of ours lays its own: the caller's for the first list
    /// ([`Retail::rows`]), those our hooks add ([`hook_list`]), else the
    /// sample's. Nothing when it has none.
    fn rows_view(&self, r: &Retail<'_>, edits: &RetailEdits, state: &retail_sample::State<'_>, i: usize, l: &tui::List) -> Result<Option<View>> {
        let given = r
            .rows
            .filter(|(rows, _)| i == 0 && !rows.is_empty())
            .map(|(rows, focus)| (rows.iter().map(|t| (*t).to_owned()).collect::<Vec<String>>(), focus));
        let hooked = given.is_none().then(|| hook_list(r.tag, i, edits)).flatten();
        let rows = given
            .or_else(|| hooked.as_ref().map(|h| (h.rows.clone(), 0)))
            .or_else(|| state.rows(i));
        let Some((rows, focus)) = rows else { return Ok(None) };
        let focus = edits.lit.filter(|(list, _)| *list == i).map_or(focus, |(_, row)| row.min(rows.len().saturating_sub(1)));
        let place = ListPlace::Moved {
            skin: l.skin,
            anchor: [l.anchor.x, l.anchor.y],
            bitmaps_left_of: i16::MIN,
            visible: hooked.as_ref().map_or(l.visible_items, |h| h.visible).max(1),
        };
        let mut s = ScreenSpec::new(r.tag, "");
        s.list = place;
        s.rows = rows.iter().map(|t| RowSpec::action(t)).collect();
        s.focus = focus;
        let mut g = self.geometry(place)?;
        if let Some(h) = &hooked {
            g.item_height = i32::from(h.pitch);
        }
        Ok(Some(view_of(&s, &g, &self.fonts, "")))
    }

    /// Emblem `e` in the disc's small emblem art, coloured ([`emblem`]).
    fn emblem_image(&self, e: &retail_sample::Emblem) -> Result<Image> {
        let layer = |tag: &str, index: i16| -> Result<Image> {
            let id = self
                .map
                .borrow_mut()
                .tag(map::TagQuery::NameInGroup(tag, tui::BITMAP))?
                .id;
            let r = tui::TagRef {
                group: tui::BITMAP,
                id: Some(id),
            };
            self.image(r, index)
                .with_context(|| format!("{tag} has no image {index}"))
        };
        let bg = layer(EMBLEM_BACKGROUND, e.background)?;
        let fg = layer(EMBLEM_FOREGROUND, e.foreground)?;
        emblem(&bg, &fg, e.colours).context("the emblem's two layers differ in size")
    }

    /// Bitmap block `b`'s picture as a state shows it: the map picture
    /// or the image the state picks (else the block's own), in the
    /// state's colour.
    fn shown_image(&self, b: &tui::BitmapBlock, shown: retail_sample::Shown<'_>) -> Option<Image> {
        let img = match shown.level {
            Some(stem) => self.art(&Art::Level {
                stem: stem.to_owned(),
            })?,
            None => self.image(b.bitmap, shown.image.unwrap_or(b.image))?,
        };
        Some(match shown.tint {
            Some(t) => tinted(&img, t),
            None => img,
        })
    }

    /// A retail screen's widgets as a [`View`], for the editor to select
    /// and move (docs/extensions/game/ui-builder.md "Editing in the editor"), with
    /// `places` applied: `title` (the header), then pane `r.pane`'s
    /// `bitmap.N`, `button.N`, `text.N`, `list.N` and `table.N` by their
    /// index in the tag's block, on screen only. A list's box is its
    /// anchor and its visible rows at the Controls skin's item height, a
    /// table's its cells at their spacing: a handle to move, not a
    /// measured extent.
    pub fn retail_view(&self, r: &Retail<'_>, places: &RetailPlaces) -> Result<View> {
        self.retail_view_edited(r, &RetailEdits::placed(places))
    }

    /// [`Disc::retail_view`] as the editor's edits of the tag leave it
    /// ([`Disc::render_retail_edited`]): a block the tag gained is a
    /// widget by its index like any other, and a parked one is absent.
    pub fn retail_view_edited(&self, r: &Retail<'_>, edits: &RetailEdits) -> Result<View> {
        let parts = self.retail_parts(r.tag)?;
        let mut pane = parts
            .screen
            .panes
            .get(r.pane)
            .with_context(|| format!("{} has no pane {}", r.tag, r.pane))?
            .clone();
        let header = edits.apply(&mut pane, parts.screen.header.0);
        let (table, name, named) = parts.strings(Some(edits));
        let state = retail_sample::State {
            sample: sample_of(r)?,
            pane: r.pane,
            strings: retail_sample::Strings {
                text: &table,
                name: &name,
                named: &named,
            },
        };
        let lookup = |widget: &str, id: u32| parts.said(r, edits, &state, widget, id);
        let screen = &parts.screen;
        let g = self.geometry(ListPlace::Controls)?;
        let rgb = |v: [f32; 3]| v.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
        let edges = |r: Rect| [r.top, r.left, r.bottom, r.right];
        let flag = |flags: u32| Justify::from_flag(tui::justification(flags));
        let text = |id: String, rect: [i16; 4], (font, caption_scale), justify, s: String, colour| Widget {
            id,
            rect,
            layer: Layer::Content,
            alpha: 255,
            kind: Kind::Text {
                text: s,
                font,
                caption_scale,
                justify,
                colour,
            },
        };
        let mut w = Vec::new();
        for (i, b) in pane.bitmaps.iter().enumerate() {
            if !on_screen_point(b.top_left) {
                continue;
            }
            let size = self
                .image(b.bitmap, b.image)
                .map_or([16, 16], |img| [img.width as u16, img.height as u16]);
            let (x, y) = (b.top_left.x, b.top_left.y);
            w.push(Widget {
                id: format!("bitmap.{i}"),
                rect: [y, x, y - size[1] as i16, x + size[0] as i16],
                layer: Layer::Frame,
                alpha: 255,
                kind: Kind::Art {
                    art: Art::Screen {
                        screen_id: screen.screen_id,
                        pane: r.pane as u16,
                        index: i as u16,
                        image: b.image,
                    },
                    size,
                },
            });
        }
        if screen.flags & tui::Screen::NO_HEADER == 0
            && let Some(h) = lookup("title", header)
        {
            let layout = screen.header_layout();
            w.push(text(
                "title".into(),
                edges(self.shared.header_layouts[layout].header),
                (self.shared.header_fonts[layout], None),
                Justify::Left,
                h,
                rgb(g.header_colour),
            ));
        }
        for (i, b) in pane.buttons.iter().enumerate() {
            let s = lookup(&format!("button.{i}"), b.string.0).unwrap_or_default();
            w.push(text(
                format!("button.{i}"),
                edges(b.rect),
                (b.font, None),
                flag(b.flags),
                s,
                rgb(b.text_color),
            ));
        }
        for (i, t) in pane.text_blocks.iter().enumerate() {
            if !on_screen_rect(&t.rect) {
                continue;
            }
            let s = lookup(&format!("text.{i}"), t.string.0).unwrap_or_default();
            w.push(text(
                format!("text.{i}"),
                edges(t.rect),
                self.block_face(t),
                flag(t.flags),
                s,
                rgb(t.text_color),
            ));
        }
        let handle = |id: String, at: tui::Point, size: [i32; 2]| Widget {
            id,
            rect: [
                at.y,
                at.x,
                (i32::from(at.y) - size[1].max(8)) as i16,
                (i32::from(at.x) + size[0].max(8)) as i16,
            ],
            layer: Layer::Under,
            alpha: 255,
            kind: Kind::Art {
                art: Art::Solid { rgba: [0, 0, 0, 0] },
                size: [size[0].max(8) as u16, size[1].max(8) as u16],
            },
        };
        for (i, l) in pane.lists.iter().enumerate() {
            let rows = i32::from(l.visible_items.max(1));
            w.push(handle(
                format!("list.{i}"),
                l.anchor,
                [i32::from(g.label.0.right - g.label.0.left), rows * g.item_height],
            ));
        }
        for (i, t) in pane.tables.iter().enumerate() {
            let size = [
                i32::from(t.columns.max(1)) * i32::from(t.column_spacing).abs(),
                i32::from(t.rows.max(1)) * i32::from(t.row_spacing).abs(),
            ];
            w.push(handle(format!("table.{i}"), t.anchor, size));
        }
        // The words of a list's rows, which the game's code puts there: to be
        // picked and read, over the list they are of.
        for (i, l) in pane.lists.iter().enumerate() {
            let Some(rows) = self.rows_view(r, edits, &state, i, l)? else { continue };
            let labels = rows.widgets.into_iter().filter(|w| w.id.starts_with("row.") && w.text().is_some_and(|t| !t.is_empty()));
            w.extend(labels.enumerate().map(|(n, row)| Widget { id: words::row_id(i, n), layer: Layer::Content, ..row }));
        }
        Ok(View {
            screen: r.tag.to_owned(),
            state: format!("pane-{}", r.pane),
            backing: Backing::GameShell,
            underlay: None,
            widgets: w,
            focus: None,
            list: None,
        })
    }

    /// `s` as the builder sees it ([`view_of`]) on this disc's geometry
    /// and fonts.
    pub fn view(&self, s: &ScreenSpec, state: &str) -> Result<View> {
        From::Disc(self).view(s, state)
    }

    /// `s` drawn at 640 by 480; texts that overflow outlined in red.
    pub fn render(&self, s: &ScreenSpec) -> Result<Canvas> {
        Ok(render_view(&self.view(s, "sample")?, self))
    }
}

/// What a retail screen is drawn on and with, beside its own tag.
#[derive(Clone, Copy)]
struct Setting<'a> {
    /// Drawn under the shell in place of black ([`scene`]).
    ground: Option<&'a Image>,
    /// Drawn among the pane's bitmaps ([`scene`]).
    models: &'a [scene::ModelPicture],
    /// The level the screen is about, ahead of its sample
    /// ([`level_preview`]).
    level: Option<&'a level_preview::Own>,
    /// The canvas's width in UI units: 640, or a wide window's ([`wide`]).
    width: u32,
}

impl Default for Setting<'_> {
    fn default() -> Self {
        Setting { ground: None, models: &[], level: None, width: W as u32 }
    }
}

/// A retail screen to draw ([`Disc::render_retail`]).
pub struct Retail<'a> {
    /// The screen tag's name in `mainmenu.map`.
    pub tag: &'a str,
    pub pane: usize,
    /// The text for a string id, ahead of the screen's sample
    /// ([`retail_sample`]); None takes the sample's, else the tag's own.
    pub text: &'a dyn Fn(u32) -> Option<String>,
    /// The table cells' texts (player names), one per filled slot, each
    /// on the cell skin's lowest bitmap; empty takes the sample's cells.
    pub cells: &'a [String],
    /// The footer's legend; None takes the sample's.
    pub footer: Option<String>,
    /// The first list's rows and its focused row, ahead of the sample's
    /// (an [`Opener`]'s); None, or no rows, takes the sample's.
    pub rows: Option<(&'a [&'a str], usize)>,
    /// The sample's variant by name (`variant:` in its file,
    /// [`retail_sample::for_screen_variant`]); None takes the screen's
    /// plain sample. A name the screen has no sample for fails the draw.
    pub sample: Option<&'a str>,
}

/// A list whose rows our hooks add: the screen's tag has the retail four,
/// the game shows [`crate::custom_games::Menu::layout`]'s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookList {
    pub rows: Vec<String>,
    /// Rows shown at once, and the pitch between them: the game's
    /// ([`crate::custom_games::Menu::shape`]).
    pub visible: i16,
    pub pitch: i16,
}

/// The hooked rows of list `list` of screen `tag`, if the hooks fill it:
/// the whole Live menu (every row on) for the Xbox Live screen's first
/// list. The rows shown at once are the menu's ([`Menu::visible`]: the
/// game makes the tag's list hold them), or `edits.list_rows`.
pub fn hook_list(
    tag: &str,
    list: usize,
    edits: &RetailEdits,
) -> Option<HookList> {
    use crate::custom_games::{Menu, SCREEN_TAG};
    if list != 0 || !tag.eq_ignore_ascii_case(SCREEN_TAG) {
        return None;
    }
    let menu = Menu::ALL;
    let shown = edits.list_rows.map_or(menu.visible(), |n| n.max(1) as u32);
    let (visible, pitch) = menu.shape(shown);
    Some(HookList {
        rows: menu.labels(),
        visible: visible as i16,
        pitch,
    })
}

/// The sample `r` is drawn in: its variant, or the screen's plain one.
fn sample_of(r: &Retail<'_>) -> Result<Option<&'static retail_sample::RetailSample>> {
    let Some(name) = r.sample else {
        return retail_sample::for_screen(r.tag).map_err(|e| anyhow!(e));
    };
    match retail_sample::for_screen_variant(r.tag, name).map_err(|e| anyhow!(e))? {
        Some(s) => Ok(Some(s)),
        None => {
            let names = retail_sample::variants(r.tag).map_err(|e| anyhow!(e))?;
            bail!(
                "{} has no sample named {name:?} (its samples: {})",
                r.tag,
                if names.is_empty() { "none".to_owned() } else { names.join(", ") }
            )
        }
    }
}

/// A decoded retail screen: its tag, its string table and its tables'
/// skins ([`Disc::render_retail`], [`Disc::retail_view`]).
struct RetailParts {
    screen: tui::Screen,
    unic: Option<(tags::localization::Unic, std::sync::Arc<tags::localization::Localization>)>,
    skins: HashMap<TagId, tui::Skin>,
    /// The string table's names: id to name, and name to id.
    names: HashMap<u32, String>,
    ids: HashMap<String, u32>,
    /// The tag paths of the bitmaps the panes and the skins draw.
    bitmaps: HashMap<TagId, String>,
    /// Which words it is drawn with.
    say: tags::say::Say,
}

impl RetailParts {
    /// The words of piece `widget`, whose string is `id`: the edits', the
    /// caller's, else those of the state it is drawn in. As string IDs, its
    /// name for all that the state shows.
    fn said(&self, r: &Retail<'_>, edits: &RetailEdits, state: &retail_sample::State<'_>, widget: &str, id: u32) -> Option<String> {
        if self.say == tags::say::Say::Ids {
            return self.names.get(&id).filter(|_| !state.hidden(widget, id)).cloned();
        }
        edits.text(id).or_else(|| (r.text)(id)).or_else(|| state.text(widget, id))
    }

    /// The screen's string table as a state reads it
    /// ([`retail_sample::Strings`]): a string id's text, its name, and
    /// the text of the string named so.
    #[allow(clippy::type_complexity)]
    fn strings<'a>(
        &'a self,
        edits: Option<&'a RetailEdits>,
    ) -> (
        impl Fn(u32) -> Option<String> + 'a,
        impl Fn(u32) -> Option<String> + 'a,
        impl Fn(&str) -> Option<String> + 'a,
    ) {
        (
            move |id: u32| self.text(id),
            move |id: u32| self.names.get(&id).cloned(),
            move |name: &str| {
                let id = *self.ids.get(name)?;
                if self.say != tags::say::Say::Ids && let Some(s) = edits.and_then(|e| e.text(id)) {
                    return Some(s);
                }
                self.text(id)
            },
        )
    }

    /// String id `id`'s text in the screen's own table, in the words it is
    /// drawn with.
    fn text(&self, id: u32) -> Option<String> {
        self.say.words(&|language| self.words(id, language), &|| self.names.get(&id).cloned())
    }

    /// The same in `language`, if the table has it.
    fn words(&self, id: u32, language: tags::localization::Language) -> Option<String> {
        let (unic, loc) = self.unic.as_ref()?;
        loc.text_in(unic, tags::localization::StringId(id), language).ok().flatten()
    }
}

/// The 640 by 480 screen in UI units.
const WHOLE_SCREEN: Rect = Rect {
    top: 240,
    left: -320,
    bottom: -240,
    right: 320,
};

/// The backdrop's fill under a dialog without a disc: the disc's overlay
/// colour (`Disc::dim`), 85% of (0, 20, 44).
pub const SYNTHETIC_DIM: [u8; 4] = [0, 20, 44, 217];

/// Blocks parked off screen (9999) are the game's spares.
fn on_screen_rect(r: &Rect) -> bool {
    r.top.abs() < 1000 && r.left.abs() < 1000
}

fn on_screen_point(p: tui::Point) -> bool {
    p.x.abs() < 1000 && p.y.abs() < 1000
}

/// Retail widgets moved by the editor: widget id ([`Disc::retail_view`]'s)
/// to its rect, `top, left, bottom, right` in UI units. A bitmap, list
/// or table takes the rect's top-left as its point.
pub type RetailPlaces = BTreeMap<String, [i16; 4]>;

/// Where a retail widget's place is in its screen tag: a field path of
/// the `wgit` definition (`crates/formats/tag-defs-data/defs/wgit.txt`) and
/// whether it is a rectangle or a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetailField {
    /// `i16[4]`: top, left, bottom, right.
    Rect(String),
    /// `i16[2]`: x, y (the top-left).
    Point(String),
}

impl RetailField {
    pub fn path(&self) -> &str {
        match self {
            RetailField::Rect(p) | RetailField::Point(p) => p,
        }
    }
    /// The field's value for rect `r`, as the tag editor's JSON takes it.
    pub fn value(&self, r: [i16; 4]) -> serde_json::Value {
        match self {
            RetailField::Rect(_) => serde_json::json!(r),
            RetailField::Point(_) => serde_json::json!([r[1], r[0]]),
        }
    }
}

/// Widget `id` of pane `pane`'s field, or why it has none: the header
/// is the shared `wigl` layout's, and anything else is not a block.
pub fn retail_field(pane: usize, id: &str) -> Result<RetailField, String> {
    let (kind, index) = id
        .split_once('.')
        .and_then(|(k, i)| Some((k, i.parse::<usize>().ok()?)))
        .ok_or_else(|| match id {
            "title" => "refused: a retail screen's title sits in the header layout of the \
                        shared wigl tag, which every screen on that layout uses"
                .to_owned(),
            _ => format!("refused: {id} is not a block of the screen tag"),
        })?;
    let at = |block: &str, field: &str| format!("panes[{pane}].{block}[{index}].{field}");
    match kind {
        "text" => Ok(RetailField::Rect(at("text_blocks", "rect"))),
        "button" => Ok(RetailField::Rect(at("buttons", "rect"))),
        "bitmap" => Ok(RetailField::Point(at("bitmaps", "top_left"))),
        "list" => Ok(RetailField::Point(at("lists", "anchor"))),
        "table" => Ok(RetailField::Point(at("tables", "anchor"))),
        _ => Err(format!("refused: {id} is not a block of the screen tag")),
    }
}

/// `pane` with the widgets of `places` moved there.
fn place_retail(pane: &mut tui::Pane, places: &RetailPlaces) {
    let point = |r: &[i16; 4]| tui::Point { x: r[1], y: r[0] };
    let rect = |r: &[i16; 4]| Rect {
        top: r[0],
        left: r[1],
        bottom: r[2],
        right: r[3],
    };
    for (id, r) in places {
        let Some((kind, index)) = id
            .split_once('.')
            .and_then(|(k, i)| Some((k, i.parse::<usize>().ok()?)))
        else {
            continue;
        };
        match kind {
            "text" => {
                if let Some(t) = pane.text_blocks.get_mut(index) {
                    t.rect = rect(r);
                }
            }
            "button" => {
                if let Some(b) = pane.buttons.get_mut(index) {
                    b.rect = rect(r);
                }
            }
            "bitmap" => {
                if let Some(b) = pane.bitmaps.get_mut(index) {
                    b.top_left = point(r);
                }
            }
            "list" => {
                if let Some(l) = pane.lists.get_mut(index) {
                    l.anchor = point(r);
                }
            }
            "table" => {
                if let Some(t) = pane.tables.get_mut(index) {
                    t.anchor = point(r);
                }
            }
            _ => {}
        }
    }
}

/// A filmstrip: each frame at half size side by side, its label (a time)
/// above it in [`Canvas::label`]'s font. Returns the strip and each
/// frame's left edge and width in its pixels.
pub fn filmstrip(frames: &[(String, Canvas)]) -> (Canvas, Vec<[u32; 2]>) {
    const GAP: u32 = 8;
    const LABEL: u32 = 22;
    let (tw, th) = (320, 240);
    let n = frames.len() as u32;
    let mut out = Canvas::new(
        n * (tw + GAP) + GAP,
        th + LABEL + 2 * GAP,
        [40, 40, 40, 255],
    );
    let mut at = Vec::new();
    for (i, (label, c)) in frames.iter().enumerate() {
        let x = GAP + i as u32 * (tw + GAP);
        out.label(label, x + 2, GAP + 6, [230, 230, 230]);
        out.blit(&c.half(), x, GAP + LABEL);
        at.push([x, tw]);
    }
    (out, at)
}

impl Metrics for Fonts {
    fn width(&self, font: i16, text: &str) -> i32 {
        Fonts::width(self, font, text)
    }
    fn line_height(&self, font: i16) -> i32 {
        Fonts::line_height(self, font)
    }
    fn has_glyph(&self, font: i16, ch: char) -> bool {
        self.has(font, ch)
    }
}

impl Metrics for Disc {
    fn width(&self, font: i16, text: &str) -> i32 {
        self.fonts.width(font, text)
    }
    fn line_height(&self, font: i16) -> i32 {
        self.fonts.line_height(font)
    }
    fn has_glyph(&self, font: i16, ch: char) -> bool {
        self.fonts.has(font, ch)
    }
}

/// What a [`View`] is drawn from: the disc ([`Disc`]) or nothing
/// ([`SyntheticSource`]).
pub trait Source: Metrics {
    /// Disc fonts for the shadowless captions of retail screens.
    fn caption_fonts(&self) -> Option<&Fonts> {
        None
    }
    /// The image art names; `None` draws a placeholder box.
    fn art(&self, a: &Art) -> Option<Image>;
    /// Whether the source can resolve an image, or None when it has no art.
    fn art_available(&self, _art: &Art) -> Option<bool> {
        None
    }
    fn backing(&self, c: &mut Canvas, b: Backing);
    /// What the game draws over the screen under a dialog, before the
    /// dialog: the overlay colour's fill, then the blur
    /// ([`Disc::backdrop`]). [`Backing::Over`] draws it over the opener,
    /// and a view drawn over a screen of ours (its `underlay`) over that.
    fn backdrop(&self, c: &mut Canvas);
    fn text(
        &self,
        c: &mut Canvas,
        font: i16,
        text: &str,
        r: Rect,
        j: Justify,
        rgb: [u8; 3],
        alpha: u8,
    );
    /// The list of retail screen `screen_id`'s pane `pane`: `Some(None)`
    /// when it has none, `None` when the source doesn't know the screen.
    fn list_of(&self, screen_id: i16, pane: u16) -> Option<Option<ListAt>>;
    /// The screen a modal opened over, as drawn under it; `None` when the
    /// source can't make it.
    fn opener(&self, _o: &Opener) -> Option<View> {
        None
    }
}

fn justify_flag(j: Justify) -> u8 {
    match j {
        Justify::Left => 0,
        Justify::Right => 1,
        Justify::Centre => 2,
    }
}

impl Source for Disc {
    fn caption_fonts(&self) -> Option<&Fonts> {
        Some(&self.fonts)
    }
    fn art(&self, a: &Art) -> Option<Image> {
        Disc::art(self, a)
    }
    fn art_available(&self, art: &Art) -> Option<bool> {
        Some(self.art(art).is_some())
    }
    fn list_of(&self, screen_id: i16, pane: u16) -> Option<Option<ListAt>> {
        let s = self.screen(screen_id)?;
        let p = s.panes.get(usize::from(pane))?;
        Some(p.lists.first().map(|l| ListAt {
            anchor: [l.anchor.x, l.anchor.y],
            skin: l.skin,
        }))
    }
    fn opener(&self, o: &Opener) -> Option<View> {
        self.opener_drawn(o).ok().map(|d| d.0.clone())
    }
    fn backdrop(&self, c: &mut Canvas) {
        Disc::backdrop(self, c);
    }
    fn backing(&self, c: &mut Canvas, b: Backing) {
        match b {
            Backing::None => {}
            Backing::GameShell => {
                for p in &self.background.panes {
                    self.draw_blocks(c, p.bitmaps.iter());
                }
            }
            Backing::Over(o) => {
                if let Ok(d) = self.opener_drawn(&o) {
                    c.blit(&d.1, 0, 0);
                }
                Source::backdrop(self, c);
            }
        }
    }
    fn text(
        &self,
        c: &mut Canvas,
        font: i16,
        text: &str,
        r: Rect,
        j: Justify,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        c.text_alpha(&self.fonts, font, text, r, justify_flag(j), rgb, alpha);
    }
}

/// A source without a disc: art as outlined boxes of its declared size,
/// text as blocks on [`Synthetic`]'s 6 by 16 grid, button glyphs as green
/// squares. Layout only: what CI can draw.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyntheticSource;

impl Metrics for SyntheticSource {
    fn width(&self, font: i16, text: &str) -> i32 {
        Synthetic.width(font, text)
    }
    fn line_height(&self, font: i16) -> i32 {
        Synthetic.line_height(font)
    }
}

impl Source for SyntheticSource {
    fn art(&self, _a: &Art) -> Option<Image> {
        None
    }
    /// The lists of the retail screens whose art our screens borrow, as
    /// `h2 ui` reads them (the disc test holds these to the disc): the
    /// Controls screen (39) and the level select (11).
    fn list_of(&self, screen_id: i16, pane: u16) -> Option<Option<ListAt>> {
        match (screen_id, pane) {
            (crate::ui_kit::view::CONTROLS_SCREEN_ID, 0) => Some(Some(ListAt {
                anchor: [-254, 130],
                skin: 2,
            })),
            (crate::skulls_menu::LEVEL_SELECT_SCREEN_ID, 0) => Some(Some(ListAt {
                anchor: [-215, 130],
                skin: 0,
            })),
            _ => None,
        }
    }
    /// The disc's backdrop with the overlay colour fixed
    /// ([`SYNTHETIC_DIM`]).
    fn backdrop(&self, c: &mut Canvas) {
        c.fill(WHOLE_SCREEN, SYNTHETIC_DIM);
        backdrop::blur(c, backdrop::AT_REST);
    }
    /// The opener's rows as a list on the left, its focused row lit.
    fn opener(&self, o: &Opener) -> Option<View> {
        let widgets = o
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let top = 120 - i as i16 * 30;
                Widget {
                    id: format!("opener.row.{i}.label"),
                    rect: [top - 3, -240, top - 19, -50],
                    layer: Layer::Content,
                    alpha: if i == o.focus { 255 } else { UNFOCUSED_ALPHA },
                    kind: Kind::Text {
                        text: (*row).into(),
                        font: 1,
                        caption_scale: None,
                        justify: Justify::Left,
                        colour: ROW_TEXT,
                    },
                }
            })
            .collect();
        Some(View {
            screen: o.name.into(),
            state: o.state(),
            backing: Backing::GameShell,
            underlay: None,
            widgets,
            focus: None,
            list: None,
        })
    }
    fn backing(&self, c: &mut Canvas, b: Backing) {
        if let Backing::Over(o) = b {
            // The game shell, and the opener's list as boxes on its left.
            self.backing(c, Backing::GameShell);
            for i in 0..o.rows.len() {
                let top = 120 - i as i32 * 30;
                let lit = if i == o.focus { 255 } else { 140 };
                c.fill(Rect::from_xywh(-250, top, 200, 22), [40, 60, 96, lit]);
            }
            if let Some(v) = self.opener(&o) {
                for w in &v.widgets {
                    if let Kind::Text {
                        text,
                        font,
                        justify,
                        colour,
                        ..
                    } = &w.kind
                    {
                        self.text(c, *font, text, w.rect(), *justify, *colour, w.alpha);
                    }
                }
            }
            self.backdrop(c);
            return;
        }
        if b == Backing::GameShell {
            let band = [24, 44, 72, 255];
            c.fill(
                Rect {
                    top: 240,
                    left: -320,
                    bottom: 172,
                    right: 320,
                },
                band,
            );
            c.fill(
                Rect {
                    top: -172,
                    left: -320,
                    bottom: -240,
                    right: 320,
                },
                band,
            );
            c.fill(
                Rect {
                    top: 172,
                    left: -320,
                    bottom: -172,
                    right: 320,
                },
                [14, 24, 40, 255],
            );
        }
    }
    fn text(
        &self,
        c: &mut Canvas,
        font: i16,
        text: &str,
        r: Rect,
        j: Justify,
        rgb: [u8; 3],
        alpha: u8,
    ) {
        for (n, line) in text.split('\n').enumerate() {
            let w = Synthetic.width(font, line);
            let mut x = i32::from(r.left)
                + match j {
                    Justify::Left => 0,
                    Justify::Right => r.width() - w,
                    Justify::Centre => (r.width() - w) / 2,
                };
            let top = i32::from(r.top) - n as i32 * Synthetic::LINE;
            for ch in line.chars() {
                if ('\u{e000}'..='\u{e3ff}').contains(&ch) {
                    c.fill(
                        Rect::from_xywh(x + 1, top - 1, 14, 14),
                        [60, 170, 70, alpha],
                    );
                    x += Synthetic::GLYPH;
                } else {
                    if !ch.is_whitespace() {
                        c.fill(
                            Rect::from_xywh(x + 1, top - 4, 6, 10),
                            [rgb[0], rgb[1], rgb[2], alpha],
                        );
                    }
                    x += Synthetic::ADVANCE;
                }
            }
        }
    }
}

trait FromXywh {
    fn from_xywh(x: i32, top: i32, w: i32, h: i32) -> Rect;
}
impl FromXywh for Rect {
    /// `x`, `top` the top-left (Y up), `w` by `h`.
    fn from_xywh(x: i32, top: i32, w: i32, h: i32) -> Rect {
        Rect {
            top: top as i16,
            left: x as i16,
            bottom: (top - h) as i16,
            right: (x + w) as i16,
        }
    }
}

/// Whether text widget `w`'s text overflows its rect in `m`: a line wider
/// than it, or more lines than its height holds.
pub fn overflows(w: &crate::ui_kit::view::Widget, m: &dyn Metrics) -> bool {
    let Kind::Text { text, font, caption_scale, .. } = &w.kind else {
        return false;
    };
    let r = w.rect();
    let lines = text.split('\n').count() as i32;
    let scale = caption_scale.unwrap_or(1.0);
    !text.is_empty() && (m.width(*font, text) as f32 * scale > r.width() as f32
        || (lines * m.line_height(*font)) as f32 * scale > r.height() as f32)
}

/// `v` drawn at 640 by 480 from `src`: the backing, then its widgets by
/// layer (frame art, row and cell art, texts), each with its alpha. Texts
/// that overflow are outlined in red; art the source lacks is an outlined
/// box.
pub fn render_view(v: &View, src: &dyn Source) -> Canvas {
    render_view_where(v, src, &|_| true, true)
}

/// [`render_view`] of the widgets `keep` keeps, with the overflow outlines
/// when `marks` (the contrast check draws what is under the texts).
pub fn render_view_where(
    v: &View,
    src: &dyn Source,
    keep: &dyn Fn(&crate::ui_kit::view::Widget) -> bool,
    marks: bool,
) -> Canvas {
    render_composite(v, src, keep, marks, [0, 0, 0, 255], None)
}

/// Draw a live kit page into a straight-alpha surface for the shell.
pub fn render_overlay(v: &View, src: &dyn Source) -> Canvas {
    render_composite(v, src, &|_| true, false, [0; 4], None)
}

/// A view drawn, with what each of its widgets really drew.
pub struct Traced {
    pub canvas: Canvas,
    /// One per widget drawn (alpha above zero), in draw order. The
    /// underlay's widgets are not here: trace the underlay for them.
    pub footprints: Vec<Footprint>,
}

impl Traced {
    pub fn footprint(&self, id: &str) -> Option<&Footprint> {
        self.footprints.iter().find(|f| f.id == id)
    }
}

/// [`render_view`] without the overflow marks, recording each widget's
/// [`Footprint`] as it draws (docs/extensions/game/ui-builder.md "The checks").
pub fn render_traced(v: &View, src: &dyn Source) -> Traced {
    let mut footprints = Vec::new();
    let canvas = render_composite(v, src, &|_| true, false, [0, 0, 0, 255], Some(&mut footprints));
    Traced { canvas, footprints }
}

/// The canvas every view is drawn on, in pixels.
const W: i32 = 640;
const H: i32 = 480;

/// What a widget really drew: the pixels it touched with alpha above
/// zero, as the preview drew them. Art's footprint is its image's own
/// pixels where the image put them, past its declared rectangle and the
/// canvas edge included; a text's is its glyphs as the source's font drew
/// them; a solid fill's, and the box drawn for art the source lacks, the
/// rectangle.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Footprint {
    pub id: String,
    /// The touched pixels' bounding box in UI units, `top, left, bottom,
    /// right`; `None` when the widget drew nothing.
    pub bbox: Option<[i16; 4]>,
    /// Touched pixels on the canvas.
    pub pixels: usize,
    /// Which canvas pixels were touched, inside `window` (`x, y, width,
    /// height` in canvas pixels).
    #[serde(skip)]
    window: [i32; 4],
    #[serde(skip)]
    bits: Vec<bool>,
}

impl Footprint {
    /// The bounding box as a rectangle.
    pub fn rect(&self) -> Option<Rect> {
        self.bbox.map(|[top, left, bottom, right]| Rect {
            top,
            left,
            bottom,
            right,
        })
    }

    /// Whether canvas pixel `(x, y)` was touched.
    pub fn hits(&self, x: i32, y: i32) -> bool {
        let [wx, wy, ww, wh] = self.window;
        (wx..wx + ww).contains(&x)
            && (wy..wy + wh).contains(&y)
            && self.bits[((y - wy) * ww + (x - wx)) as usize]
    }

    /// The touched canvas pixels.
    pub fn touched(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        let [wx, wy, ww, _] = self.window;
        self.bits
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(move |(i, _)| (wx + i as i32 % ww, wy + i as i32 / ww))
    }

    /// Pixels both touched.
    pub fn overlap(&self, other: &Footprint) -> usize {
        let [ax, ay, aw, ah] = self.window;
        let [bx, by, bw, bh] = other.window;
        let (x0, x1) = (ax.max(bx), (ax + aw).min(bx + bw));
        let (y0, y1) = (ay.max(by), (ay + ah).min(by + bh));
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| self.hits(x, y) && other.hits(x, y))
            .count()
    }

    /// Touched pixels inside `r` (UI units).
    pub fn pixels_in(&self, r: Rect) -> usize {
        let (x0, x1) = (320 + i32::from(r.left), 320 + i32::from(r.right));
        let (y0, y1) = (240 - i32::from(r.top), 240 - i32::from(r.bottom));
        self.touched()
            .filter(|&(x, y)| (x0..x1).contains(&x) && (y0..y1).contains(&y))
            .count()
    }

    /// How far, in UI units, the bounding box runs past `r` on its worst
    /// side; 0 inside it.
    pub fn past(&self, r: Rect) -> i32 {
        let Some(b) = self.rect() else {
            return 0;
        };
        [
            i32::from(b.top) - i32::from(r.top),
            i32::from(r.left) - i32::from(b.left),
            i32::from(r.bottom) - i32::from(b.bottom),
            i32::from(b.right) - i32::from(r.right),
        ]
        .into_iter()
        .max()
        .unwrap_or(0)
        .max(0)
    }

    /// Nothing drawn.
    fn none(id: &str) -> Footprint {
        Footprint {
            id: id.into(),
            ..Footprint::default()
        }
    }

    /// Canvas pixels `x0..x1` by `y0..y1` (unclipped) with `on` saying
    /// which were touched; the box is of the touched ones, off the canvas
    /// included.
    fn of_pixels(id: &str, [x0, y0, x1, y1]: [i32; 4], on: &dyn Fn(i32, i32) -> bool) -> Footprint {
        let (mut min, mut max) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        let window = [x0.max(0), y0.max(0), (x1.min(W) - x0.max(0)).max(0), (y1.min(H) - y0.max(0)).max(0)];
        let mut bits = vec![false; (window[2] * window[3]) as usize];
        let mut pixels = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                if !on(x, y) {
                    continue;
                }
                min = (min.0.min(x), min.1.min(y));
                max = (max.0.max(x), max.1.max(y));
                if (0..W).contains(&x) && (0..H).contains(&y) {
                    bits[((y - window[1]) * window[2] + (x - window[0])) as usize] = true;
                    pixels += 1;
                }
            }
        }
        if min.0 == i32::MAX {
            return Footprint::none(id);
        }
        let clamp = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        Footprint {
            id: id.into(),
            bbox: Some([
                clamp(240 - min.1),
                clamp(min.0 - 320),
                clamp(240 - (max.1 + 1)),
                clamp(max.0 + 1 - 320),
            ]),
            pixels,
            window,
            bits,
        }
    }

    /// A fill of `r`: all of it, when drawn at all.
    fn of_rect(id: &str, r: Rect, drawn: bool) -> Footprint {
        if !drawn || r.right <= r.left || r.top <= r.bottom {
            return Footprint::none(id);
        }
        let x0 = 320 + i32::from(r.left);
        let y0 = 240 - i32::from(r.top);
        Footprint::of_pixels(
            id,
            [x0, y0, 320 + i32::from(r.right), 240 - i32::from(r.bottom)],
            &|_, _| true,
        )
    }

    /// `img` drawn with its top-left at UI point `(x, y)` at `alpha`, as
    /// [`Canvas::image`] draws it.
    fn of_image(id: &str, img: &Image, x: i32, y: i32, alpha: u8) -> Footprint {
        let (x0, y0) = (320 + x, 240 - y);
        let (w, h) = (img.width as i32, img.height as i32);
        Footprint::of_pixels(id, [x0, y0, x0 + w, y0 + h], &|px, py| {
            let i = (((py - y0) * w + (px - x0)) * 4 + 3) as usize;
            u32::from(img.rgba[i]) * u32::from(alpha) / 255 != 0
        })
    }

    /// What was drawn on `scratch` (clear but for it) in canvas rows
    /// `y0..y1`; those rows are cleared after.
    fn of_scratch(id: &str, scratch: &mut Canvas, y0: i32, y1: i32) -> Footprint {
        let (y0, y1) = (y0.clamp(0, H), y1.clamp(0, H));
        let width = scratch.width as i32;
        let f = {
            let rgba = &scratch.rgba;
            Footprint::of_pixels(id, [0, y0, width, y1], &|x, y| {
                rgba[((y * width + x) * 4 + 3) as usize] != 0
            })
        };
        let (a, b) = ((y0 * width * 4) as usize, (y1 * width * 4) as usize);
        scratch.rgba[a..b].iter_mut().for_each(|v| *v = 0);
        f
    }
}

fn render_composite(
    v: &View,
    src: &dyn Source,
    keep: &dyn Fn(&crate::ui_kit::view::Widget) -> bool,
    marks: bool,
    clear: [u8; 4],
    trace: Option<&mut Vec<Footprint>>,
) -> Canvas {
    let mut c = if let Some(parent) = &v.underlay {
        // Widget filters apply to this screen. The parent stays painted
        // when an audit samples the pixels underneath the dialog's text,
        // under the backdrop a dialog draws over what it opened on.
        let mut c = render_composite(parent, src, &|_| true, false, clear, None);
        src.backdrop(&mut c);
        c
    } else {
        let mut c = Canvas::new(W as u32, H as u32, clear);
        src.backing(&mut c, v.backing);
        c
    };
    paint(&mut c, v.widgets.iter().filter(|w| keep(w)), src, marks, trace);
    c
}

/// `widgets` drawn on `c` from `src` by layer (frame art, row and cell
/// art, texts), each with its alpha; with `marks`, texts that overflow
/// are outlined in red; with `trace`, each drawn widget's
/// [`Footprint`] is pushed to it.
fn paint<'a>(
    c: &mut Canvas,
    widgets: impl Iterator<Item = &'a crate::ui_kit::view::Widget>,
    src: &dyn Source,
    marks: bool,
    mut trace: Option<&mut Vec<Footprint>>,
) {
    // Texts are drawn a second time on this, clear, to see their glyphs.
    let mut scratch: Option<Canvas> = None;
    let mut order: Vec<&crate::ui_kit::view::Widget> = widgets.collect();
    order.sort_by_key(|w| w.layer);
    for w in order.into_iter().filter(|w| w.alpha > 0) {
        let r = w.rect();
        let footprint = match &w.kind {
            Kind::Art { art: Art::Solid { rgba }, .. } => {
                let [red, green, blue, alpha] = *rgba;
                let a = (u16::from(alpha) * u16::from(w.alpha) / 255) as u8;
                c.fill(r, [red, green, blue, a]);
                trace.is_some().then(|| Footprint::of_rect(&w.id, r, a > 0))
            }
            Kind::Art { art, .. } => match src.art(art) {
                Some(img) => {
                    let (x, y) = (i32::from(r.left), i32::from(r.top));
                    c.image(&img, x, y, w.alpha);
                    trace
                        .is_some()
                        .then(|| Footprint::of_image(&w.id, &img, x, y, w.alpha))
                }
                None => {
                    // Over the synthetic backing this is about the
                    // Controls row bar's mean colour in game (27, 37, 56).
                    c.fill(r, [50, 70, 110, w.alpha / 4]);
                    c.outline(r, [120, 160, 220, w.alpha]);
                    trace.is_some().then(|| Footprint::of_rect(&w.id, r, true))
                }
            },
            Kind::Text {
                text,
                font,
                caption_scale,
                justify,
                colour,
            } => {
                let draw = |c: &mut Canvas| {
                    if let (Some(scale), Some(fonts)) = (caption_scale, src.caption_fonts()) {
                        c.caption(fonts, *font, *scale, text, r, justify_flag(*justify), *colour, w.alpha);
                    } else {
                        src.text(c, *font, text, r, *justify, *colour, w.alpha);
                    }
                };
                draw(c);
                if marks && overflows(w, src) {
                    c.outline(r, [230, 40, 40, 255]);
                }
                trace.is_some().then(|| {
                    let s = scratch.get_or_insert_with(|| Canvas::new(W as u32, H as u32, [0; 4]));
                    draw(s);
                    // Every row the text can reach: its lines from the
                    // top, a line's slack either side.
                    let lh = (src.line_height(*font) as f32 * caption_scale.unwrap_or(1.0)).ceil().max(1.0) as i32;
                    let lines = text.split('\n').count() as i32;
                    let top = 240 - i32::from(r.top) - lh;
                    Footprint::of_scratch(&w.id, s, top, top + (lines + 2) * lh)
                })
            }
            Kind::Scene3d { name } => {
                // The offline preview has no GPU scene: the rect and the
                // model's name stand in for it.
                c.fill(r, [16, 24, 36, w.alpha]);
                c.outline(r, [90, 120, 160, w.alpha]);
                src.text(c, 1, name, r, Justify::Centre, [200, 214, 226], w.alpha);
                trace.is_some().then(|| Footprint::of_rect(&w.id, r, true))
            }
        };
        if let (Some(t), Some(f)) = (trace.as_deref_mut(), footprint) {
            t.push(f);
        }
    }
}

/// A contact sheet: each tile at half size under its label (in
/// [`Canvas::label`]'s pixel font, whatever the source), `columns` across.
pub fn sheet(tiles: &[(String, Canvas)], columns: usize) -> Canvas {
    const GAP: u32 = 8;
    const LABEL: u32 = 22;
    let (tw, th) = (320, 240);
    let columns = columns.max(1);
    let rows = tiles.len().div_ceil(columns) as u32;
    let mut out = Canvas::new(
        columns as u32 * (tw + GAP) + GAP,
        rows * (th + LABEL + GAP) + GAP,
        [40, 40, 40, 255],
    );
    for (i, (label, c)) in tiles.iter().enumerate() {
        let (x, y) = (
            GAP + (i % columns) as u32 * (tw + GAP),
            GAP + (i / columns) as u32 * (th + LABEL + GAP),
        );
        out.label(label, x + 2, y + 6, [230, 230, 230]);
        out.blit(&c.half(), x, y + LABEL);
    }
    out
}

/// What a preview is drawn from: the disc, or the synthetic source and
/// [`Geometry::fallback`].
pub enum From<'a> {
    Disc(&'a Disc),
    Synthetic,
}

impl From<'_> {
    pub fn source(&self) -> &dyn Source {
        match self {
            From::Disc(d) => *d,
            From::Synthetic => &SyntheticSource,
        }
    }
    pub fn geometry(&self, place: ListPlace) -> Result<Geometry> {
        match self {
            From::Disc(d) => d.geometry(place),
            From::Synthetic => Ok(Geometry::fallback(place)),
        }
    }
    /// `s` in state `state` as a view: a dialog's
    /// ([`crate::ui_kit::dialog::dialog_view`]) or a list's ([`view_of`]).
    pub fn view(&self, s: &ScreenSpec, state: &str) -> Result<View> {
        self.view_with_metrics(s, state, self.source())
    }

    pub fn view_with_metrics(
        &self,
        s: &ScreenSpec,
        state: &str,
        metrics: &dyn Metrics,
    ) -> Result<View> {
        let mut view = if let Some(d) = &s.dialog {
            let mut geometry = match self {
                From::Disc(disc) => disc.dialog_geometry_for(d.base)?,
                From::Synthetic => DialogGeometry::fallback_for(d.base),
            };
            if matches!(s.list, ListPlace::Moved { .. }) {
                geometry.rows = self.geometry(s.list)?;
                geometry.list = ListAt {
                    anchor: geometry.rows.anchor,
                    skin: geometry.rows.skin,
                };
            }
            dialog_view(s, d, &geometry, metrics, state)
        } else {
            view_of(s, &self.geometry(s.list)?, metrics, state)
        };
        if let Some(parent) = &s.underlay {
            view.backing = Backing::None;
            view.underlay = Some(Box::new(self.view_with_metrics(parent, state, metrics)?));
        }
        Ok(view)
    }
    /// The builder's reusable pose sampler for a page in a named state.
    pub fn animated_view(
        &self,
        s: &ScreenSpec,
        state: &str,
    ) -> Result<crate::ui_kit::animation::AnimatedView> {
        use crate::ui_kit::animation::AnimatedView;
        Ok(AnimatedView::new(
            self.view(s, state)?,
            s.animation,
            s.dialog.is_some(),
        ))
    }

    /// `s` in state `state`: its view and its picture.
    pub fn draw(&self, s: &ScreenSpec, state: &str) -> Result<(View, Canvas)> {
        let v = self.view(s, state)?;
        let c = render_view(&v, self.source());
        Ok((v, c))
    }

    /// `s` in state `state`: its view, its picture and what each widget
    /// drew ([`render_traced`]).
    pub fn draw_traced(&self, s: &ScreenSpec, state: &str) -> Result<(View, Traced)> {
        let v = self.view(s, state)?;
        let t = render_traced(&v, self.source());
        Ok((v, t))
    }
}

/// Writes `<screen>-<state>.png` and `<screen>-<state>.json` (the view,
/// every widget's rect) into `dir` for each of `states`, and returns the
/// pictures by `screen/state`. `screen` is the preview's name for it
/// ([`crate::ui_kit::screens::NAMES`]), not the spec's: the campaign and
/// Halo 1 Game Options pages are both `skulls` specs, and named by the
/// spec the second overwrote the first's files.
pub fn write_states(
    from: &From<'_>,
    dir: &Path,
    screen: &str,
    states: &[(String, ScreenSpec)],
) -> Result<Vec<(String, Canvas)>> {
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let mut out = Vec::new();
    for (state, s) in states {
        let (v, c) = from.draw(s, state)?;
        let stem = format!("{screen}-{state}");
        write_frame(dir, &stem, &c, &v, None)?;
        out.push((format!("{screen}/{state}"), c));
    }
    Ok(out)
}

/// Writes PNG and JSON samples of named states at the requested points
/// of their transitions. The page geometry is prepared once per state.
pub fn write_animation_states(
    from: &From<'_>,
    dir: &Path,
    screen: &str,
    states: &[(String, ScreenSpec)],
    phases: &[crate::ui_kit::animation::Phase],
) -> Result<Vec<String>> {
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let mut out = Vec::new();
    for (state, spec) in states {
        let mut animated = from.animated_view(spec, state)?;
        for &phase in phases {
            let v = animated.seek(phase);
            let c = render_view(v, from.source());
            let stem = format!("{screen}-{state}-{phase}");
            write_frame(dir, &stem, &c, v, Some(phase))?;
            out.push(format!("{screen}/{state}-{phase}"));
        }
    }
    Ok(out)
}

fn write_frame(
    dir: &Path,
    stem: &str,
    canvas: &Canvas,
    view: &View,
    phase: Option<crate::ui_kit::animation::Phase>,
) -> Result<()> {
    canvas.write_png(&dir.join(format!("{stem}.png")))?;
    let mut json = view.json();
    if let Some(phase) = phase {
        json["animation"] = serde_json::to_value(phase)?;
    }
    std::fs::write(
        dir.join(format!("{stem}.json")),
        serde_json::to_string_pretty(&json)?,
    )?;
    Ok(())
}

/// Every screen of [`crate::ui_kit::screens::NAMES`] in every state of
/// [`crate::ui_kit::screens::states`] into `dir`, and `sheet.png`, all of
/// them on one page. Returns the sheet's path.
pub fn write_sheet(from: &From<'_>, dir: &Path) -> Result<std::path::PathBuf> {
    write_sheet_of(from, dir, &crate::ui_kit::screens::NAMES)
}

/// [`write_sheet`] for the screens `names` alone.
pub fn write_sheet_of(from: &From<'_>, dir: &Path, names: &[&str]) -> Result<std::path::PathBuf> {
    use crate::ui_kit::screens;
    let mut tiles = Vec::new();
    for name in names {
        let states = screens::states(name).with_context(|| format!("no states for {name}"))?;
        tiles.extend(write_states(from, dir, name, &states)?);
    }
    let path = dir.join("sheet.png");
    sheet(&tiles, 4).write_png(&path)?;
    Ok(path)
}
#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn package_icons_replace_cached_misses_and_leave_when_missing() {
        let art = &crate::ui_art::MP_GAMES2;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui/art");
        let bitmap = TagId(7);
        let key = (bitmap, art.image("icon-filters").unwrap());
        let retail = (bitmap, 0);
        let mut images = HashMap::from([(key, None), (retail, None)]);
        assert_eq!(replace_bitmap_images(&mut images, bitmap, art, Some(&dir)), art.ids.len());
        let icon = images[&key].as_ref().unwrap();
        assert_eq!((icon.width, icon.height), (40, 40));
        assert_eq!(replace_bitmap_images(&mut images, bitmap, art, Some(&dir.join("missing"))), 0);
        assert!(!images.contains_key(&key));
        assert!(images.contains_key(&retail));
    }

    #[test]
    fn retail_widgets_name_their_tag_fields() {
        assert_eq!(
            retail_field(0, "text.3"),
            Ok(RetailField::Rect("panes[0].text_blocks[3].rect".into()))
        );
        assert_eq!(
            retail_field(1, "button.0").unwrap().path(),
            "panes[1].buttons[0].rect"
        );
        assert_eq!(
            retail_field(0, "bitmap.2"),
            Ok(RetailField::Point("panes[0].bitmaps[2].top_left".into()))
        );
        assert_eq!(
            retail_field(0, "list.0").unwrap().path(),
            "panes[0].lists[0].anchor"
        );
        assert_eq!(
            retail_field(0, "table.1").unwrap().path(),
            "panes[0].tables[1].anchor"
        );
        let title = retail_field(0, "title").unwrap_err();
        assert!(title.starts_with("refused") && title.contains("wigl"), "{title}");
        assert!(retail_field(0, "row.0.label").is_err());
        assert!(retail_field(0, "text.x").is_err());
        // A point takes the rect's top-left as x, y.
        let r = [100, -50, 80, 20];
        assert_eq!(RetailField::Point(String::new()).value(r), serde_json::json!([-50, 100]));
        assert_eq!(RetailField::Rect(String::new()).value(r), serde_json::json!(r));
    }

    #[test]
    fn places_move_the_blocks_they_name() {
        let mut pane = tui::Pane {
            flags: 0,
            animation: tui::AnimationRef(0),
            buttons: Vec::new(),
            lists: vec![tui::List {
                flags: 0,
                skin: 2,
                visible_items: 5,
                anchor: tui::Point { x: -254, y: 130 },
                animation: tui::AnimationRef(0),
                item_value: 0,
            }],
            text_blocks: Vec::new(),
            bitmaps: Vec::new(),
            model_scenes: Vec::new(),
            shader_bitmaps: Vec::new(),
            tables: Vec::new(),
        };
        let mut places = RetailPlaces::new();
        places.insert("list.0".into(), [140, -244, 0, 0]);
        // Blocks the pane has not got, and ids that are not blocks, are skipped.
        places.insert("text.4".into(), [1, 2, 3, 4]);
        places.insert("title".into(), [1, 2, 3, 4]);
        place_retail(&mut pane, &places);
        assert_eq!(pane.lists[0].anchor, tui::Point { x: -244, y: 140 });
    }

    #[test]
    fn a_filmstrip_lays_its_frames_side_by_side() {
        let frames: Vec<(String, Canvas)> = (0..3)
            .map(|i| (format!("t{i}.00s"), Canvas::new(640, 480, [i * 80, 0, 0, 255])))
            .collect();
        let (strip, at) = filmstrip(&frames);
        assert_eq!(at, vec![[8, 320], [336, 320], [664, 320]]);
        assert_eq!(strip.width, 3 * (320 + 8) + 8);
        assert_eq!(strip.height, 240 + 22 + 16);
        // The second frame's pixels are its own, at half size.
        let px = |x: u32, y: u32| {
            let i = ((y * strip.width + x) * 4) as usize;
            strip.rgba[i]
        };
        assert_eq!(px(336 + 10, 8 + 22 + 10), 80);
        assert_eq!(px(664 + 10, 8 + 22 + 10), 160);
    }
}

#[cfg(test)]
mod emblem_tests {
    use super::{Image, emblem};

    fn px(pixels: &[[u8; 4]]) -> Image {
        Image {
            width: pixels.len() as u32,
            height: 1,
            rgba: pixels.concat(),
        }
    }

    /// Red picks a layer's first colour and blue its second; the
    /// foreground covers the background by its masks; a pixel no mask
    /// covers is clear.
    #[test]
    fn an_emblem_is_its_two_layers_in_four_colours() {
        let (fa, fb, ba, bb) = ([240, 240, 240], [20, 20, 20], [176, 44, 40], [44, 84, 176]);
        // Background: first colour, second colour, first, none.
        let bg = px(&[[255, 255, 0, 0], [0, 0, 255, 255], [255, 255, 0, 0], [0, 0, 0, 0]]);
        // Foreground: none, none, all of its first colour, none.
        let fg = px(&[[0, 0, 0, 0], [0, 0, 0, 0], [255, 255, 0, 0], [0, 0, 0, 0]]);
        let e = emblem(&bg, &fg, [fa, fb, ba, bb]).unwrap();
        let at = |i: usize| &e.rgba[i * 4..i * 4 + 4];
        assert_eq!(at(0), [176, 44, 40, 255]);
        assert_eq!(at(1), [44, 84, 176, 255]);
        assert_eq!(at(2), [240, 240, 240, 255], "the foreground covers it");
        assert_eq!(at(3)[3], 0, "outside the art nothing is drawn");
        // Half a foreground mask lets half the background through.
        let half = emblem(&px(&[[255, 255, 0, 0]]), &px(&[[0, 0, 128, 128]]), [fa, fb, ba, bb]);
        let half = half.unwrap();
        assert!(half.rgba[0] > 20 && half.rgba[0] < 176, "{:?}", half.rgba);
        assert_eq!(half.rgba[3], 255);
        // Layers of different sizes are not an emblem.
        assert!(emblem(&bg, &px(&[[0, 0, 0, 0]]), [fa, fb, ba, bb]).is_none());
    }
}

#[cfg(test)]
mod footprint_tests {
    use super::*;

    fn widget(id: &str, rect: [i16; 4], layer: Layer, kind: Kind) -> Widget {
        Widget {
            id: id.into(),
            rect,
            layer,
            alpha: 255,
            kind,
        }
    }

    /// A fill's footprint is its rectangle, a placeholder box's too; a
    /// text's is its glyphs, inside its ink; nothing hidden is traced.
    #[test]
    fn footprints_are_what_each_widget_drew() {
        let mut hidden = widget(
            "hidden",
            [0, 0, -10, 10],
            Layer::Content,
            Kind::Text {
                text: "x".into(),
                font: 1,
                caption_scale: None,
                justify: Justify::Left,
                colour: [255; 3],
            },
        );
        hidden.alpha = 0;
        let v = View {
            screen: "t".into(),
            state: "s".into(),
            backing: Backing::None,
            underlay: None,
            widgets: vec![
                widget(
                    "fill",
                    [10, -20, -10, 20],
                    Layer::Frame,
                    Kind::Art {
                        art: Art::Solid {
                            rgba: [1, 2, 3, 255],
                        },
                        size: [40, 20],
                    },
                ),
                widget(
                    "box",
                    [100, -300, 60, -200],
                    Layer::Under,
                    Kind::Art {
                        art: Art::Skin {
                            skin: 0,
                            index: 0,
                            image: 0,
                        },
                        size: [100, 40],
                    },
                ),
                widget(
                    "text",
                    [50, 0, 30, 100],
                    Layer::Content,
                    Kind::Text {
                        text: "ab".into(),
                        font: 1,
                        caption_scale: None,
                        justify: Justify::Left,
                        colour: [255; 3],
                    },
                ),
                hidden,
            ],
            focus: None,
            list: None,
        };
        let t = render_traced(&v, &SyntheticSource);
        assert_eq!(t.footprints.len(), 3, "the hidden text is not drawn");
        let fill = t.footprint("fill").unwrap();
        assert_eq!(fill.bbox, Some([10, -20, -10, 20]));
        assert_eq!(fill.pixels, 800);
        assert_eq!(t.footprint("box").unwrap().bbox, Some([100, -300, 60, -200]));
        // Two synthetic glyph blocks, 6 by 10 from one unit in and four
        // down.
        let text = t.footprint("text").unwrap();
        assert_eq!(text.bbox, Some([46, 1, 36, 13]));
        assert_eq!(text.pixels, 120);
        assert_eq!(text.overlap(fill), 0);
        assert_eq!(text.pixels_in(Rect { top: 50, left: 0, bottom: 30, right: 7 }), 60);
        assert_eq!(text.past(Rect { top: 50, left: 0, bottom: 30, right: 100 }), 0);
        assert_eq!(text.past(Rect { top: 50, left: 0, bottom: 30, right: 10 }), 3);
    }

    /// Art drawn from an image larger than its declared rectangle: the
    /// footprint is the image's opaque pixels where it put them, off the
    /// canvas included in the box.
    #[test]
    fn an_images_footprint_is_its_opaque_pixels() {
        let mut rgba = [0u8; 4].repeat(8 * 4);
        // Opaque in columns 2 to 5 of rows 1 and 2.
        for row in 1..3 {
            for col in 2..6 {
                rgba[(row * 8 + col) * 4 + 3] = 255;
            }
        }
        let img = Image {
            width: 8,
            height: 4,
            rgba,
        };
        let f = Footprint::of_image("a", &img, 316, 0, 255);
        // Columns 318 to 321 in UI units: two on the canvas, two past it.
        assert_eq!(f.bbox, Some([-1, 318, -3, 322]));
        assert_eq!(f.pixels, 4);
        assert_eq!(f.past(Rect { top: 0, left: 316, bottom: -4, right: 320 }), 2);
        assert!(f.hits(638, 241));
        assert!(!f.hits(637, 241));
        assert!(Footprint::of_image("b", &img, 0, 0, 0).bbox.is_none());
    }
}
