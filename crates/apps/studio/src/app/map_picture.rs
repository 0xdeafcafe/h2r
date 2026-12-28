//! The open level's picture, name and description as the game lists it
//! (docs/apps/studio/design/level-picture.md): taken from the World's view
//! or a file, put back, undone on the map's timeline, and kept where the
//! game reads them.
//!
//! | The level | Its picture and words are kept |
//! |---|---|
//! | of a map package | in the package's folder: the picture's file and `manifest.toml`, written at once and kept by a save of the level (`scenario_edit::package`) |
//! | of the disc | as patches of the main menu's map in the package edits go to: the pixels of the slot's bitmap, and its two texts in the globals |
//! | a converted one with no package | nowhere: it is asked for a package first |
//!
//! The picture in a package is up to 880 by 828, what the game's menus draw
//! it at on a big window. The game's own slot is 220 by 207 with no mips,
//! and the game brings the picture down to it (`content::map_list::picture`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
#[cfg(feature = "native")]
use std::time::Instant;
#[cfg(not(feature = "native"))]
use timeline::host_clock::Instant;

use ::workspace::{SetLine, hex_bytes, hex_text};
use ::workspace::patches::{self, Patch};
use ::workspace::stored_picture::Files;
#[cfg(any(feature = "native", feature = "web-screens"))]
use super::screen_kit::ui_kit::preview::level_preview::{Kind as Played, Level, Screen, Shape};
#[cfg(any(feature = "native", feature = "web-screens"))]
use super::screen_kit::ui_kit::preview::{Canvas, Image};
use content::map_list::{self, picture as size};
use content::package::Maps;
use live_proto::map_variants::MAX_PREVIEW;
use serde_yaml_ng::Value;
use tags::ui_levels;

use super::App;
#[cfg(feature = "native")]
use super::map_cards::{Card, Kind as CardKind};
use super::flat_picture::picture;
use super::map_pack::Picture;
use crate::viewport::framing::{Crop, SHAPE};

#[cfg(not(feature = "native"))]
mod browser;

/// The file a package's picture goes in, by its form.
const FILE: &str = "picture";
const MENU: &str = "mainmenu";
/// How long the previews wait between two while the view moves, and how
/// often they are made again when it does not.
#[cfg(feature = "native")]
const LIVELY: Duration = Duration::from_millis(200);
#[cfg(feature = "native")]
const SETTLED: Duration = Duration::from_secs(2);
/// How long after the frame went up the game's picture has none of the
/// marks it had.
#[cfg(feature = "native")]
const CLEAR: Duration = Duration::from_millis(400);
/// A still drawn for a call when no picture of the World is on show.
#[cfg(feature = "native")]
const STILL: [u32; 2] = [1920, 1080];
const NO_LEVEL: &str = "Open a level first";

/// Whether package image `image` was set here: it is then the level's
/// picture ahead of the one its import kept.
pub(super) fn set_here(image: &str) -> bool {
    Path::new(image).file_stem().is_some_and(|s| s == FILE)
}

/// Where a disc's level is in the main menu's lists.
#[derive(Clone, Debug, PartialEq)]
struct Slot {
    stem: String,
    at: ui_levels::Slot,
    /// Its picture, `bitm:<path>`.
    bitmap: Option<String>,
    /// The globals, `matg:<path>`.
    globals: String,
}

impl Slot {
    /// The slot's element in the globals.
    fn element(&self) -> String {
        let block = if self.at.campaign { "campaign_levels" } else { "multiplayer_levels" };
        format!("level_select[0].{block}[{}]", self.at.index)
    }

    /// The paths of its English name and description, and the units each
    /// holds.
    fn texts(&self) -> [(String, usize); 2] {
        let (name, description) = if self.at.campaign {
            (ui_levels::CAMPAIGN_NAME, ui_levels::CAMPAIGN_DESC)
        } else {
            (ui_levels::MP_NAME, ui_levels::MP_DESC)
        };
        let path = |at: usize| format!("{}.+{at:#x}", self.element());
        [(path(name), ui_levels::NAME_UNITS), (path(description), ui_levels::DESC_UNITS)]
    }

    fn has_picture(&self, p: &Patch) -> bool {
        p.raw.is_some() && p.maps == menu() && self.bitmap.as_deref().is_some_and(|b| p.tag.eq_ignore_ascii_case(b))
    }

    fn has_words(&self, p: &Patch) -> bool {
        let element = format!("{}.+0x", self.element());
        p.tag.eq_ignore_ascii_case(&self.globals) && !p.set.is_empty() && p.set.iter().all(|s| s.path.starts_with(&element))
    }
}

/// The main menu's map, the only one with the lists.
fn menu() -> Maps {
    Maps::Names(vec![MENU.to_owned()])
}

/// Where the open level's picture and words are kept.
#[derive(Clone, Debug, PartialEq)]
enum Home {
    /// A map package, by its folder.
    Package(String),
    /// The disc's lists, by patches in the package `into`.
    Disc { slot: Box<Slot>, into: String },
}

/// What is kept of a level. None is what the level had to begin with: the
/// disc's own, or no picture in a package.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    /// The picture's file, whole.
    picture: Option<Arc<Vec<u8>>>,
    name: Option<String>,
    description: Option<String>,
}

struct Step {
    serial: u64,
    label: String,
    home: Home,
    before: Kept,
    after: Kept,
}

/// What the previews were last made of.
#[cfg(feature = "native")]
#[derive(Clone, Debug, PartialEq)]
struct Made {
    shape: Shape,
    words: [String; 2],
    /// The frame and the camera, with the frame up.
    view: Option<(Crop, scenario_edit::geometry::Camera)>,
    /// `MapPicture::rev`.
    rev: u64,
}

/// The game's screens with the level on them: Select Map, or Select Level,
/// and the lobby.
#[cfg(any(feature = "native", feature = "web-screens"))]
type Previews = Vec<(Screen, Arc<Picture>)>;

/// The state of the page.
#[derive(Default)]
pub(crate) struct MapPicture {
    /// The pane is in front.
    open: bool,
    /// The frame is up over the World, since then.
    up: Option<Instant>,
    pub crop: Crop,
    /// Composition aids are editor-only and never change the captured image.
    pub hide_thirds: bool,
    /// The shape the previews are drawn in.
    #[cfg(any(feature = "native", feature = "web-screens"))]
    pub shape: Shape,
    /// The name and the description as they are typed, before they are kept.
    pub typed: Option<[String; 2]>,
    /// The level the rest is of: its map and its package.
    of: Option<(String, Option<String>)>,
    /// Its slot in the disc's lists, read once.
    slot: Option<Result<Slot, String>>,
    /// Its picture before the first change of it here.
    first: Option<(Home, Option<Arc<Vec<u8>>>)>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    /// The disc's card of a level this put another over.
    #[cfg(feature = "native")]
    disc_card: Option<(String, Card)>,
    /// Bumped on every change of what is kept.
    rev: u64,
    #[cfg(feature = "native")]
    border: Option<Vec<u8>>,
    #[cfg(not(feature = "native"))]
    browser: browser::Capture,
    facts: Option<((u64, u64), Instant, Result<Facts, String>)>,
    #[cfg(feature = "native")]
    made: Option<(Made, Instant)>,
    #[cfg(all(not(feature = "native"), feature = "web-screens"))]
    made: Option<(Shape, u64, Option<[String; 2]>)>,
    #[cfg(any(feature = "native", feature = "web-screens"))]
    pub previews: Option<Result<Previews, String>>,
}

impl MapPicture {
    /// Whether the frame is up: the World then shows the level alone.
    pub(crate) fn framing(&self) -> bool {
        self.up.is_some()
    }

    /// Whether its pane is in front.
    pub(crate) fn open(&self) -> bool {
        self.open
    }
}

/// What a page and `level.picture.get` say of the open level's picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Facts {
    pub name: String,
    pub description: String,
    /// Whether the picture is one that was set: a package's, or an edit of
    /// the disc's.
    pub own: bool,
    /// Whether the disc has one of its own to go back to.
    pub disc: bool,
    pub size: Option<[u32; 2]>,
    /// The package the changes go in.
    pub package: String,
    /// The level's own package, which the changes are written in at once.
    pub at_once: bool,
    /// There is an older one to put back.
    pub older: bool,
    /// Why the picture alone cannot be changed.
    pub fixed: Option<String>,
    /// The disc's own name and description, each where yours is over it.
    pub was: [Option<String>; 2],
}

/// UTF-16 units, what the game's lists count.
pub(crate) fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Why `name` and `description` do not fit the game's lists.
pub(crate) fn words_off(name: &str, description: &str) -> Option<String> {
    let over = |what: &str, text: &str, most: usize| {
        let n = units(text);
        (n > most).then(|| format!("The {what} is {n} characters. The game's list holds {most}"))
    };
    if name.trim().is_empty() {
        return Some("The level needs a name".to_owned());
    }
    over("name", name, size::NAME_MAX).or_else(|| over("description", description, size::DESCRIPTION_MAX))
}

/// `text` as a slot's field of `units` holds it, in hex.
fn field(text: &str, units: usize) -> String {
    let mut bytes: Vec<u8> = text.encode_utf16().take(units - 1).flat_map(u16::to_le_bytes).collect();
    bytes.resize(units * 2, 0);
    hex_text(&bytes)
}

/// The text of a slot's field in hex.
fn text_of(value: &Value) -> Option<String> {
    let bytes = hex_bytes(value).ok()?;
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

/// The picture's file: a PNG when that is small enough, else the best JPEG
/// that is.
fn encoded(w: usize, h: usize, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let (wide, high) = (w as u32, h as u32);
    let png = bitmap_edit::encode_png(wide, high, rgba).map_err(|e| e.to_string())?;
    if png.len() <= MAX_PREVIEW {
        return Ok(png);
    }
    let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    for quality in [95, 90, 82, 70, 50] {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
            .encode(&rgb, wide, high, image::ExtendedColorType::Rgb8)
            .map_err(|e| e.to_string())?;
        if out.len() <= MAX_PREVIEW {
            return Ok(out);
        }
    }
    Err(format!("The picture is over {} KB however it is written", MAX_PREVIEW / 1024))
}

/// `crop` of the `shown` part (`[x, y, width, height]`) of a picture, in
/// its pixels.
fn part(crop: Crop, [x, y, w, h]: [f64; 4]) -> [f64; 4] {
    let aspect = (w / h.max(1.0)) as f32;
    let [x0, y0, x1, y1] = crop.within(aspect).rect(aspect).map(f64::from);
    [x + x0 * w, y + y0 * h, (x1 - x0) * w, (y1 - y0) * h]
}

/// The smallest GPU copy that includes the crop and its sampling neighbours.
#[cfg(any(test, not(feature = "native")))]
struct CopyRegion {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    stride: u32,
    rect: [f64; 4],
}

#[cfg(any(test, not(feature = "native")))]
impl CopyRegion {
    fn new(crop: Crop, width: u32, height: u32) -> Self {
        let [x, y, w, h] = part(crop, [0.0, 0.0, width.into(), height.into()]);
        let bounds = |at: f64, len: f64, side: u32| {
            let first = (at.floor() as u32).saturating_sub(1).min(side - 1);
            let end = ((at + len).ceil() as u32).saturating_add(1).clamp(first + 1, side);
            (first, end - first)
        };
        let (left, width) = bounds(x, w, width);
        let (top, height) = bounds(y, h, height);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let stride = (width * 4).div_ceil(align) * align;
        Self { x: left, y: top, width, height, stride, rect: [x - f64::from(left), y - f64::from(top), w, h] }
    }

    fn unpad_rows(&self, rows: &[u8]) -> Vec<u8> {
        rows.chunks_exact(self.stride as usize).flat_map(|row| row[..self.width as usize * 4].iter().copied()).collect()
    }
}

/// Reads the slot and the tags its patches must name.
fn read_slot<R: std::io::Read + std::io::Seek>(menu: &mut map::Map<R>, stem: &str) -> Result<Slot, String> {
    let at = ui_levels::read_slot(menu, stem).map_err(|e| format!("The main menu's level lists do not read: {e}"))?;
    let at = at.ok_or_else(|| format!("The game's lists do not have {stem}. Save it in a package of its own and that has a picture"))?;
    let bitmap = at.picture.and_then(|id| menu.tag(map::TagId(id)).ok()?.name.clone()).map(|n| format!("bitm:{n}"));
    let globals = menu.globals().and_then(|t| t.name.clone()).ok_or("The main menu's globals have no name")?;
    Ok(Slot { stem: stem.to_owned(), at, bitmap, globals: format!("matg:{globals}") })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Reads the open level again when it is another than the last.
    fn follow_picture(&mut self) {
        if self.picture_followed() {
            return;
        }
        let of = self.loaded_map().map(|m| (m.to_owned(), self.level_picture_package().map(str::to_owned)));
        let was = std::mem::take(&mut self.map_picture);
        self.map_picture = MapPicture {
            open: was.open && of.is_some(),
            of,
            #[cfg(any(feature = "native", feature = "web-screens"))]
            shape: was.shape,
            crop: was.crop,
            #[cfg(feature = "native")]
            border: was.border,
            #[cfg(feature = "native")]
            disc_card: was.disc_card,
            rev: was.rev + 1,
            ..Default::default()
        };
    }

    /// The slot of the open level in the open disc's lists.
    fn picture_slot(&mut self) -> Result<Slot, String> {
        if let Some(slot) = &self.map_picture.slot {
            return slot.clone();
        }
        let stem = self.loaded_map().ok_or(NO_LEVEL)?.to_owned();
        let slot = self.read_slot(&stem);
        #[cfg(not(feature = "native"))]
        if slot.as_ref().is_err_and(|why| super::art_reads::is_reading(why)) {
            crate::perf::keep_drawing("the level's place in the game's lists");
            return slot;
        }
        self.map_picture.slot = Some(slot.clone());
        slot
    }

    #[cfg(feature = "native")]
    fn read_slot(&self, stem: &str) -> Result<Slot, String> {
        let source = self.source.as_ref().ok_or(NO_LEVEL)?;
        let mut menu = source.open_map(MENU).map_err(|_| "The open files have no main menu, whose lists have the level's picture".to_owned())?;
        read_slot(&mut menu, stem)
    }

    /// Where the open level's picture is kept, or why it has none.
    fn map_picture_home(&mut self) -> Result<Home, String> {
        self.follow_picture();
        if let Some(why) = self.picture_off() {
            return Err(why.to_owned());
        }
        if let Some(dir) = self.level_picture_package() {
            return Ok(Home::Package(dir.to_owned()));
        }
        Ok(Home::Disc { slot: Box::new(self.picture_slot()?), into: self.patch_package(None) })
    }

    /// Why the open level has no picture to set, as a menu's row says it.
    #[cfg(feature = "native")]
    pub(crate) fn picture_off(&self) -> Option<&'static str> {
        let Some(name) = self.loaded_map() else { return Some(NO_LEVEL) };
        let converted = self.store_loaded.as_deref() == Some(name) || self.loaded_halo1().is_some();
        (converted && self.session.package_dir().is_none())
            .then_some("Save the level first: its picture goes in its package")
    }

    fn level_picture_package(&self) -> Option<&str> {
        #[cfg(feature = "native")]
        let package = self.session.package_dir();
        #[cfg(not(feature = "native"))]
        let package = self.opened_package();
        package
    }

    fn picture_dir(&self, dir: &str) -> PathBuf {
        #[cfg(feature = "native")]
        let maps = self.session.maps_dir();
        #[cfg(not(feature = "native"))]
        let maps = content::store::maps_dir(&self.data_root());
        maps.join(dir)
    }

    fn picture_manifest(&self, dir: &str) -> Result<content::Manifest, String> {
        let path = self.picture_dir(dir).join(content::manifest::MANIFEST_FILE);
        let text = hostfs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        content::Manifest::from_toml(&text).map_err(|e| e.to_string())
    }

    /// What is kept now.
    fn picture_kept(&self, home: &Home) -> Result<Kept, String> {
        match home {
            Home::Package(dir) => {
                let m = self.picture_manifest(dir)?;
                let list = m.list.as_ref();
                let picture = map_list::image_bytes(&m, &self.picture_dir(dir)).map(Arc::new);
                Ok(Kept {
                    picture,
                    name: Some(list.and_then(|l| l.name.get("en")).unwrap_or(&m.package.name).clone()),
                    description: list.and_then(|l| l.description.get("en")).or(m.package.description.as_ref()).cloned(),
                })
            }
            Home::Disc { slot, into } => {
                // A package that is not there yet has no edits.
                let list = self.patches_read(into).unwrap_or_default();
                let source = list.iter().find(|p| slot.has_picture(p)).and_then(|p| p.raw.as_ref()).map(|r| &r.source);
                #[cfg(feature = "native")]
                let dir = super::sound_replace::package_dir_in(&self.data_root(), into);
                #[cfg(not(feature = "native"))]
                let dir = super::into_package::package_dir_in(&self.data_root(), into);
                let picture = source.zip(dir.ok()).and_then(|(rel, dir)| hostfs::read(dir.join(rel)).ok()).map(Arc::new);
                let words = list.iter().find(|p| slot.has_words(p));
                let [name, description] = slot.texts().map(|(path, _)| {
                    let line = words?.set.iter().find(|s| s.path == path)?;
                    text_of(&line.value)
                });
                Ok(Kept { picture, name, description })
            }
        }
    }

    /// Writes `now` over `before`.
    fn picture_write(&mut self, home: &Home, before: &Kept, now: &Kept) -> Result<(), String> {
        match home {
            Home::Package(dir) => self.write_package_picture(dir, before, now)?,
            Home::Disc { slot, into } => self.write_disc_picture(slot, into, before, now)?,
        }
        self.map_picture.rev += 1;
        self.map_picture.typed = None;
        crate::perf::keep_drawing("a level's picture");
        Ok(())
    }

    fn write_package_picture(&mut self, dir: &str, before: &Kept, now: &Kept) -> Result<(), String> {
        let at = self.picture_dir(dir);
        let mut m = self.picture_manifest(dir)?;
        let was = m.package.image.clone();
        if now.name != before.name
            && let Some(name) = &now.name
        {
            m.package.name.clone_from(name);
            if let Some(en) = m.list.as_mut().and_then(|l| l.name.get_mut("en")) {
                en.clone_from(name);
            }
        }
        if now.description != before.description {
            m.package.description = now.description.clone().filter(|d| !d.is_empty());
            if let Some(l) = m.list.as_mut().filter(|l| l.description.contains_key("en")) {
                match &m.package.description {
                    Some(d) => l.description.insert("en".to_owned(), d.clone()),
                    None => l.description.remove("en"),
                };
            }
        }
        if now.picture != before.picture {
            m.package.image = match &now.picture {
                Some(bytes) => {
                    let kind = content::store::image_kind(bytes).map_err(|e| e.to_string())?;
                    let rel = format!("{FILE}.{kind}");
                    if m.layer_files().any(|f| *f == rel) {
                        return Err(format!("{rel} is a part of the level in that package: rename it first"));
                    }
                    content::store::write_atomic(&at.join(&rel), bytes).map_err(|e| format!("{rel}: {e}"))?;
                    Some(rel)
                }
                None => None,
            };
        }
        m.validate_in(&at).map_err(|e| e.to_string())?;
        let path = at.join(content::manifest::MANIFEST_FILE);
        // The game's watcher goes by the manifest, so it is written for a
        // picture of the same name too.
        content::store::write_atomic(&path, m.to_toml().as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(old) = was.filter(|old| Some(old) != m.package.image.as_ref() && !m.layer_files().any(|f| f == old))
            && let Ok(rel) = content::manifest::relative(&old)
        {
            // Its bytes are in the step that undoes this.
            let _ = hostfs::remove_file(at.join(rel));
        }
        #[cfg(feature = "native")]
        self.refresh_packages();
        #[cfg(not(feature = "native"))]
        self.package_files_changed();
        Ok(())
    }

    fn write_disc_picture(&mut self, slot: &Slot, into: &str, before: &Kept, now: &Kept) -> Result<(), String> {
        if now.picture != before.picture {
            let bitmap = slot.bitmap.clone().ok_or("The disc's list has no picture for this level")?;
            match &now.picture {
                Some(png) => {
                    let file = (format!("sources/level-pictures/{}.png", slot.stem), png.to_vec());
                    self.put_picture(into, &bitmap, 0, &menu(), &[file], Files::default())?;
                }
                None => {
                    self.patches_edit(into, |list| {
                        list.retain(|p| !slot.has_picture(p));
                        Ok(())
                    })?;
                }
            }
        }
        if (&now.name, &now.description) != (&before.name, &before.description) {
            let texts = slot.texts();
            let lines: Vec<SetLine> = [&now.name, &now.description]
                .into_iter()
                .zip(texts)
                .filter_map(|(text, (path, units))| {
                    Some(SetLine { path, from: None, value: Value::from(field(text.as_deref()?, units)) })
                })
                .collect();
            let label = format!("{} in the game's list", slot.at.name);
            self.patches_edit(into, |list| {
                let at = list.iter().position(|p| slot.has_words(p));
                match (at, lines.is_empty()) {
                    (Some(at), true) => {
                        list.remove(at);
                    }
                    (Some(at), false) => list[at].set = lines,
                    (None, true) => {}
                    (None, false) => {
                        let id = patches::next_id(list);
                        list.push(Patch {
                            id,
                            label: Some(label),
                            tag: slot.globals.clone(),
                            maps: menu(),
                            on: true,
                            block: Vec::new(),
                            set: lines,
                            raw: None,
                            new: None,
                            take: None,
                        });
                    }
                }
                Ok(())
            })?;
        }
        #[cfg(feature = "native")]
        self.show_disc_card(slot, now);
        Ok(())
    }

    /// Studio's own card of a disc's level says what the edits make of it.
    #[cfg(feature = "native")]
    fn show_disc_card(&mut self, slot: &Slot, kept: &Kept) {
        let held = self.map_picture.disc_card.take().filter(|(stem, _)| *stem == slot.stem).map(|(_, card)| card);
        let own = held.or_else(|| self.halo2_card(&slot.stem).cloned()).unwrap_or_else(|| Card {
            name: slot.at.name.clone(),
            description: slot.at.description.clone(),
            picture: None,
            kind: if slot.at.campaign { CardKind::Campaign } else { CardKind::Multiplayer },
        });
        let picture = kept.picture.as_ref().and_then(|bytes| {
            let (w, h, rgba) = map_list::decode_image(bytes).ok()?;
            picture(w as u32, h as u32, rgba)
        });
        let shown = Card {
            name: kept.name.clone().unwrap_or_else(|| own.name.clone()),
            description: kept.description.clone().unwrap_or_else(|| own.description.clone()),
            picture: picture.or_else(|| own.picture.clone()),
            kind: own.kind,
        };
        self.set_halo2_card(&slot.stem, shown);
        self.map_picture.disc_card = Some((slot.stem.clone(), own));
    }

    /// Makes one change of what is kept: one step of the map's Undo.
    fn change_picture(&mut self, label: &str, edit: impl FnOnce(&mut App, &Home, &mut Kept) -> Result<(), String>) -> Result<(), String> {
        let home = self.map_picture_home()?;
        let before = self.picture_kept(&home)?;
        let mut after = before.clone();
        edit(self, &home, &mut after)?;
        if after == before {
            self.map_picture.typed = None;
            return Ok(());
        }
        self.picture_write(&home, &before, &after)?;
        let serial = self.tags.next_step();
        let p = &mut self.map_picture;
        if after.picture != before.picture && p.first.as_ref().is_none_or(|(at, _)| *at != home) {
            p.first = Some((home.clone(), before.picture.clone()));
        }
        p.steps.push(Step { serial, label: label.to_owned(), home, before, after });
        p.undone.clear();
        self.info(label.to_owned());
        Ok(())
    }

    /// Whether the steps are of the level that is open now.
    fn picture_followed(&self) -> bool {
        let now = self.loaded_map().map(|m| (m, self.level_picture_package()));
        now == self.map_picture.of.as_ref().map(|(m, dir)| (m.as_str(), dir.as_deref()))
    }

    /// The number of the step Undo would take of them.
    pub(super) fn picture_newest(&self) -> Option<u64> {
        self.map_picture.steps.last().filter(|_| self.picture_followed()).map(|s| s.serial)
    }

    /// And Redo, when no step after `floor` came between.
    pub(super) fn picture_undone(&self, floor: u64) -> Option<u64> {
        self.map_picture.undone.last().filter(|_| self.picture_followed()).map(|s| s.serial).filter(|serial| *serial > floor)
    }

    /// The number and the label of each of those steps, the next one first.
    pub(super) fn picture_steps(&self, undo: bool) -> impl Iterator<Item = (u64, &str)> {
        let stack = if undo { &self.map_picture.steps } else { &self.map_picture.undone };
        let held = self.picture_followed();
        stack.iter().rev().filter(move |_| held).map(|s| (s.serial, s.label.as_str()))
    }

    /// Takes that step, and gives its label.
    pub(super) fn level_picture_step(&mut self, undo: bool) -> Result<String, String> {
        let p = &mut self.map_picture;
        let step = if undo { p.steps.pop() } else { p.undone.pop() }.ok_or("There is no step to take")?;
        let (from, to) = if undo { (&step.after, &step.before) } else { (&step.before, &step.after) };
        let done = self.picture_write(&step.home, from, to);
        let label = step.label.clone();
        let p = &mut self.map_picture;
        // One that could not be written is still to be taken.
        if undo == done.is_ok() { p.undone.push(step) } else { p.steps.push(step) }
        done.map(|()| label)
    }

    /// Brings the pane in front with the frame up, or puts both away.
    #[cfg(feature = "native")]
    pub(crate) fn show_picture(&mut self, on: bool) -> Result<(), String> {
        self.follow_picture();
        if on {
            let home = self.map_picture_home()?;
            // A picture that is not to be changed still shows what it is.
            if self.picture_fixed(&home).is_none() {
                self.frame_picture(true)?;
            }
            if let Home::Disc { slot, .. } = &home {
                let kept = self.picture_kept(&home)?;
                self.show_disc_card(slot, &kept);
            }
        } else {
            self.map_picture.up = None;
            self.map_picture.typed = None;
        }
        self.map_picture.open = on;
        crate::perf::keep_drawing("a level's picture");
        Ok(())
    }

    /// Puts the frame up over the World, or takes it down.
    pub(crate) fn frame_picture(&mut self, on: bool) -> Result<(), String> {
        let home = self.map_picture_home()?;
        if on && let Some(why) = self.picture_fixed(&home) {
            return Err(why);
        }
        #[cfg(feature = "native")]
        if on && self.pairing.play_state == crate::play::warm::PlayState::Playing {
            return Err("Stop playing first: the picture is of the level at rest".to_owned());
        }
        let p = &mut self.map_picture;
        match (on, p.up) {
            (true, None) => p.up = Some(Instant::now()),
            (false, _) => {
                p.up = None;
                #[cfg(not(feature = "native"))]
                p.browser.cancel();
            }
            _ => {}
        }
        crate::perf::keep_drawing("a level's picture");
        Ok(())
    }

    /// Why the picture of a level kept at `home` is not to be changed.
    fn picture_fixed(&self, home: &Home) -> Option<String> {
        let Home::Disc { slot, .. } = home else { return None };
        if slot.bitmap.is_none() {
            return Some("The disc's list has no picture for this level".to_owned());
        }
        let others = slot.at.pictured.saturating_sub(1);
        (others > 0).then(|| format!("The disc has one picture for this level and {others} more. Save the level in a package of its own"))
    }

    /// Gives `take` the newest still of the level as the World shows it:
    /// its width, height and RGBA, and the part of it on show. The game's
    /// picture or the renderer's own, whichever is there, else one drawn
    /// for this.
    #[cfg(feature = "native")]
    fn with_still<T>(&mut self, take: impl FnOnce(usize, usize, &[u8], [f64; 4]) -> T) -> Result<T, String> {
        let now = Instant::now();
        let game = self.picture_of_game();
        let drawn = self.frame.world.drawn;
        let picture = if game { self.pairing.picture.as_mut() } else { self.pairing.level_view.picture_mut() };
        if let Some(frame) = picture.and_then(|p| p.snapshot(now)).filter(|f| !f.rgba.is_empty()) {
            let (w, h) = (frame.width as usize, frame.height as usize);
            let shown = drawn.filter(|d| d.frame == [frame.width, frame.height]).map_or([w as f64, h as f64], |d| d.shown.map(f64::from));
            let at = [(w as f64 - shown[0]) / 2.0, (h as f64 - shown[1]) / 2.0];
            return Ok(take(w, h, &frame.rgba, [at[0], at[1], shown[0], shown[1]]));
        }
        let (w, h, rgba) = crate::api::still(self, STILL)?;
        Ok(take(w as usize, h as usize, &rgba, [0.0, 0.0, f64::from(w), f64::from(h)]))
    }

    /// Whether the World's picture is the game's.
    #[cfg(feature = "native")]
    fn picture_of_game(&self) -> bool {
        !self.pairing.level_view.has_world() && self.world_shown().source == super::world::Source::Game && self.pairing.picture.as_ref().is_some_and(|p| p.frame().is_some())
    }

    /// Why the still is not to be taken this moment. The game's picture has
    /// its marks until the frame has been up a while.
    #[cfg(feature = "native")]
    pub(crate) fn picture_wait(&self) -> Option<&'static str> {
        let Some(up) = self.map_picture.up else { return Some("Put the frame over the level first") };
        (self.picture_of_game() && up.elapsed() < CLEAR).then_some("The marks are still leaving the picture")
    }

    /// The border every slot of the disc's lists has.
    #[cfg(feature = "native")]
    fn picture_border(&mut self) -> Option<Vec<u8>> {
        if self.map_picture.border.is_none() {
            self.sync_ui_disc();
            self.map_picture.border = self.ui_screens.level_slot().map(|i| i.rgba);
        }
        self.map_picture.border.clone()
    }

    /// The file for `rgba` as `home` keeps it.
    fn picture_file(&mut self, home: &Home, (w, h, rgba): (usize, usize, Vec<u8>)) -> Result<Arc<Vec<u8>>, String> {
        let file = match home {
            Home::Package(_) => encoded(w, h, &rgba)?,
            Home::Disc { .. } => {
                let border = self.picture_border();
                let slot = size::slot(w, h, &rgba, border.as_deref());
                bitmap_edit::encode_png(map_list::PREVIEW_W as u32, map_list::PREVIEW_H as u32, &slot).map_err(|e| e.to_string())?
            }
        };
        Ok(Arc::new(file))
    }

    fn put_level_picture(&mut self, label: &str, still: impl FnOnce(&mut App) -> Result<(usize, usize, Vec<u8>), String>) -> Result<(), String> {
        self.change_picture(label, |app, home, kept| {
            if let Some(why) = app.picture_fixed(home) {
                return Err(why);
            }
            let rgba = still(app)?;
            kept.picture = Some(app.picture_file(home, rgba)?);
            Ok(())
        })
    }

    /// What the frame has in it becomes the level's picture.
    #[cfg(feature = "native")]
    pub(crate) fn picture_from_view(&mut self) -> Result<(), String> {
        self.follow_picture();
        if let Some(why) = self.picture_wait() {
            return Err(why.to_owned());
        }
        let crop = self.map_picture.crop;
        self.put_level_picture("set the level's picture from the view", |app| {
            app.with_still(|w, h, rgba, shown| size::kept(w, h, rgba, part(crop, shown)))
        })?;
        self.map_picture.up = None;
        Ok(())
    }

    /// The middle of the PNG or JPEG at `path` becomes the level's picture.
    pub(crate) fn picture_from_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes = hostfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (w, h, rgba) = map_list::decode_image(&bytes).map_err(|e| format!("{} is not a PNG or JPEG Studio can read: {e}", path.display()))?;
        self.put_level_picture("set the level's picture from a file", |_| {
            Ok(size::kept(w, h, &rgba, size::cover(w, h, map_list::PREVIEW_W, map_list::PREVIEW_H)))
        })?;
        self.map_picture.up = None;
        #[cfg(not(feature = "native"))]
        self.map_picture.browser.cancel();
        Ok(())
    }

    /// The picture the level had before the first change here.
    pub(crate) fn picture_put_back(&mut self) -> Result<(), String> {
        let home = self.map_picture_home()?;
        let older = self.map_picture.first.as_ref().filter(|(at, _)| *at == home).map(|(_, p)| p.clone());
        let older = older.ok_or("The level has the picture it was opened with")?;
        self.change_picture("put the level's old picture back", |_, _, kept| {
            kept.picture = older;
            Ok(())
        })
    }

    /// Takes the picture off: the disc's own again, or none in a package.
    pub(crate) fn picture_clear(&mut self) -> Result<(), String> {
        self.change_picture("take the level's picture off", |_, _, kept| {
            kept.picture = None;
            Ok(())
        })
    }

    /// The level's name and description in the game's lists.
    pub(crate) fn picture_words(&mut self, name: Option<&str>, description: Option<&str>) -> Result<(), String> {
        let facts = self.picture_facts()?;
        let name = name.map_or(facts.name.as_str(), str::trim).to_owned();
        let description = description.map_or(facts.description.as_str(), str::trim).to_owned();
        if let Some(why) = words_off(&name, &description) {
            return Err(why);
        }
        self.change_picture("change the level's name and description", |_, home, kept| {
            // The disc's own words are no edit.
            let own = match home {
                Home::Disc { slot, .. } => Some([&slot.at.name, &slot.at.description]),
                Home::Package(_) => None,
            };
            let kept_as = |text: &str, n: usize| own.is_none_or(|own| own[n] != text).then(|| text.to_owned());
            kept.name = kept_as(&name, 0);
            kept.description = kept_as(&description, 1).filter(|d| own.is_some() || !d.is_empty());
            Ok(())
        })
    }

    /// [`Self::picture_facts`] for a page's every frame: read again after a
    /// change here or to a package, and once a second for a map package's,
    /// whose folder is not among those, and while there are none.
    pub(crate) fn picture_facts_held(&mut self) -> Result<Facts, String> {
        self.follow_picture();
        let rev = (self.map_picture.rev, self.packages_written());
        if let Some((at, read, facts)) = &self.map_picture.facts
            && *at == rev
            && (facts.as_ref().is_ok_and(|f| !f.at_once) || read.elapsed() < Duration::from_secs(1))
        {
            return facts.clone();
        }
        let facts = self.picture_facts();
        #[cfg(not(feature = "native"))]
        if facts.as_ref().is_err_and(|why| super::art_reads::is_reading(why)) {
            return facts;
        }
        self.map_picture.facts = Some((rev, Instant::now(), facts.clone()));
        facts
    }

    /// What there is to say of the open level's picture.
    pub(crate) fn picture_facts(&mut self) -> Result<Facts, String> {
        let home = self.map_picture_home()?;
        let kept = self.picture_kept(&home)?;
        let older = self.map_picture.first.as_ref().is_some_and(|(at, p)| *at == home && *p != kept.picture);
        let fixed = self.picture_fixed(&home);
        let sized = |bytes: &Arc<Vec<u8>>| map_list::decode_image(bytes).ok().map(|(w, h, _)| [w as u32, h as u32]);
        let size = kept.picture.as_ref().and_then(sized);
        let own = kept.picture.is_some();
        Ok(match home {
            Home::Package(dir) => Facts {
                name: kept.name.unwrap_or_else(|| dir.clone()),
                description: kept.description.unwrap_or_default(),
                own,
                disc: false,
                size,
                package: dir,
                at_once: true,
                older,
                fixed,
                was: [None, None],
            },
            Home::Disc { slot, into } => Facts {
                was: [kept.name.as_ref().map(|_| slot.at.name.clone()), kept.description.as_ref().map(|_| slot.at.description.clone())],
                name: kept.name.unwrap_or(slot.at.name),
                description: kept.description.unwrap_or(slot.at.description),
                own,
                disc: slot.bitmap.is_some(),
                size: size.or(slot.bitmap.map(|_| [map_list::PREVIEW_W as u32, map_list::PREVIEW_H as u32])),
                package: into,
                at_once: false,
                older,
                fixed,
            },
        })
    }

    /// The level's picture as it is kept: the disc's own under no edit.
    pub(crate) fn picture_now(&mut self) -> Option<Arc<Picture>> {
        let home = self.map_picture_home().ok()?;
        if let Some(bytes) = self.picture_kept(&home).ok()?.picture {
            let (w, h, rgba) = map_list::decode_image(&bytes).ok()?;
            return picture(w as u32, h as u32, rgba);
        }
        let Home::Disc { slot, .. } = home else { return None };
        self.picture_original(&slot)
    }

    #[cfg(feature = "native")]
    fn picture_original(&self, slot: &Slot) -> Option<Arc<Picture>> {
        let held = self.map_picture.disc_card.as_ref().filter(|(stem, _)| *stem == slot.stem).map(|(_, card)| card);
        held.or_else(|| self.halo2_card(&slot.stem))?.picture.clone()
    }

    /// The level as the game's screens show it: with the frame up, with
    /// what is in it.
    #[cfg(feature = "native")]
    fn picture_level(&mut self, facts: &Facts) -> Result<Level, String> {
        let home = self.map_picture_home()?;
        let border = self.picture_border();
        let (w, h) = (map_list::PREVIEW_W, map_list::PREVIEW_H);
        let rgba = if self.map_picture.framing() {
            let crop = self.map_picture.crop;
            let taken = self.with_still(|sw, sh, rgba, shown| size::window(sw, sh, rgba, part(crop, shown), w, h))?;
            Some(size::slot(w, h, &taken, border.as_deref()))
        } else {
            self.picture_now().map(|p| size::slot(p.width as usize, p.height as usize, &p.rgba, border.as_deref()))
        };
        let [name, description] = self.map_picture.typed.clone().unwrap_or_else(|| [facts.name.clone(), facts.description.clone()]);
        let mut level = Level {
            name: name.clone(),
            description,
            picture: rgba.map(|rgba| Image { width: w as u32, height: h as u32, rgba }),
            ..Level::default()
        };
        match home {
            Home::Disc { slot, .. } => {
                let kind = if slot.at.campaign { Played::Campaign } else { Played::Multiplayer };
                let names = self.ui_screens.level_names(kind);
                level.kind = kind;
                level.title = (kind == Played::Multiplayer).then(|| "Halo 2".to_owned());
                level.row = names.iter().position(|(stem, _)| *stem == slot.stem.to_ascii_lowercase()).unwrap_or(0);
                level.rows = names.into_iter().map(|(_, name)| name).collect();
                if let Some(row) = level.rows.get_mut(level.row) {
                    *row = name;
                }
            }
            Home::Package(dir) => {
                let entry = self.packages.iter().find(|p| p.dir == dir);
                // An edit of a campaign level is in the campaign's list.
                if let Some(map) = entry.filter(|p| !p.derived).map(|p| p.map.to_ascii_lowercase()) {
                    let names = self.ui_screens.level_names(Played::Campaign);
                    if let Some(row) = names.iter().position(|(stem, _)| *stem == map) {
                        level.kind = Played::Campaign;
                        level.rows = names.into_iter().map(|(_, name)| name).collect();
                        level.row = row;
                        level.rows[row] = name;
                        return Ok(level);
                    }
                }
                // The game lists what Studio made in a category of its own.
                let made = entry.is_none_or(|p| p.studio_made);
                level.title = Some(if made { "Custom Maps" } else { "Mods" }.to_owned());
                let others = self.packages.iter().filter(|p| p.dir != dir && p.studio_made == made);
                let mut rows: Vec<(String, bool)> = others.map(|p| (p.name.clone(), false)).collect();
                rows.push((name, true));
                rows.sort_by_cached_key(|(name, _)| name.to_lowercase());
                level.row = rows.iter().position(|(_, own)| *own).unwrap_or(0);
                level.rows = rows.into_iter().map(|(name, _)| name).collect();
            }
        }
        Ok(level)
    }

    /// The game's screens with the level on them, in `shape`.
    #[cfg(feature = "native")]
    pub(crate) fn picture_screens(&mut self, shape: Shape) -> Result<Vec<(Screen, Canvas)>, String> {
        let facts = self.picture_facts()?;
        self.sync_ui_disc();
        let level = self.picture_level(&facts)?;
        Screen::ALL.into_iter().map(|screen| Ok((screen, self.ui_screens.level_screen(&level, screen, shape)?))).collect()
    }

    /// Makes the previews again when what they show changed: with the frame
    /// up, a few times a second while the view moves.
    #[cfg(feature = "native")]
    pub(crate) fn sync_picture_previews(&mut self) {
        self.follow_picture();
        let now = Instant::now();
        let p = &self.map_picture;
        let typed = p.typed.clone().unwrap_or_default();
        let view = p.framing().then(|| (p.crop, *self.session.camera()));
        let made = Made { shape: p.shape, words: typed, view, rev: p.rev };
        if let Some((last, at)) = &p.made {
            let since = now.saturating_duration_since(*at);
            let wait = match (made == *last, made.view.is_some()) {
                (true, false) => return,
                (true, true) => SETTLED,
                (false, _) if last.view.is_some() && made.view.is_some() => LIVELY,
                (false, _) => Duration::ZERO,
            };
            if since < wait {
                if wait == LIVELY {
                    crate::perf::keep_drawing("the game's screens follow the frame");
                }
                return;
            }
        }
        let shape = made.shape;
        let screens = self.picture_screens(shape);
        let p = &mut self.map_picture;
        p.previews = Some(screens.map(|s| s.into_iter().filter_map(|(at, c)| Some((at, picture(c.width, c.height, c.rgba)?))).collect()));
        p.made = Some((made, Instant::now()));
    }
}

/// The picture's shape in words, for a pane.
pub(crate) fn shape_words() -> String {
    format!("{} by {}, {SHAPE:.2} to 1", map_list::PREVIEW_W, map_list::PREVIEW_H)
}

#[cfg(test)]
#[path = "map_picture_tests.rs"]
mod tests;
