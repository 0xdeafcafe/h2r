//! The picture being painted (docs/apps/studio/design/picture.md): one image
//! of a bitmap tag as a stack of layers (`workspace::pixels`), the ones
//! painted before it beside it. The Picture screen and `pixels.*` both edit
//! it here.
//!
//! An edit is one step of the bitmap's undo list ([`super::textures`]), and
//! what the layers show then is written into the open map's copy of the
//! bitmap. So the level, a paired game (`play::raw_sync`) and the map's save
//! have it as they have any bitmap edit. That needs the tag in the open map
//! at the document's size. What another tool paints on the map's copy goes
//! into the document ([`App::pixels_follow`]).
//!
//! Save writes the flattened PNG and the layers into the package and puts
//! one `raw` patch in the package's list, in the scope the edit strip names.
//!
//! A smaller copy of a picture is a document of its own, made from the full
//! size ([`super::picture_copies`]).

use ::workspace::patches::{self, Patch, RawOp};
use ::workspace::pixels::{self as px, Brush, Doc, Tool};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use ::workspace::stored_picture::{Files, SUFFIX};
use bitmap_edit::unwrap::Look;
use bitmap_edit::{Applied, BitmapOp, BlendMode, Canvas, Change, Document, Ink, LayerId, Mask, Node, NodeId, Paint, Place, Rect, Target, encode_png, resample_part};
use content::package::Maps;
use map::TagId;

use super::bitmap_preview::{NormalAxes, Role, role_of};
use super::picture_copies::{BesideSeen, Own, Whole};
use super::into_package::package_dir;
use super::picture_home::{KeptSeen, PictureHome};
use super::side_reads::Want;
use super::textures::BitmapAction;
use super::{Action, App};

#[cfg(feature = "native")]
mod saved;

/// What the bench is doing with its pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pen {
    Brush,
    Erase,
    Fill,
    Picker,
}

impl Pen {
    pub const ALL: [Pen; 4] = [Pen::Brush, Pen::Erase, Pen::Fill, Pen::Picker];

    pub fn label(self) -> &'static str {
        match self {
            Pen::Brush => "Brush",
            Pen::Erase => "Erase",
            Pen::Fill => "Fill",
            Pen::Picker => "Picker",
        }
    }
}

/// What a picture's alpha is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alpha {
    /// How clear each pixel is.
    #[default]
    Clear,
    /// How much each shines.
    Shine,
    /// Where the player's colour goes.
    Team,
}

impl Alpha {
    pub const ALL: [Alpha; 3] = [Alpha::Clear, Alpha::Shine, Alpha::Team];

    pub fn label(self) -> &'static str {
        match self {
            Alpha::Clear => "See-through",
            Alpha::Shine => "Shine",
            Alpha::Team => "Team colour",
        }
    }

    /// What the alpha of bitmap `path` is most likely for: a bitmap whose
    /// usage blends by it, a sprite, a decal and the interface are cut out
    /// by it, and an object's or a wall's holds its shine or where the
    /// player's colour goes.
    fn guess(path: &str, usage: Option<u16>, sprites: bool) -> Alpha {
        let path = path.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| path.contains(w));
        if has(&["_multi", "change_color", "_cc_", "color_change"]) || path.ends_with("_cc") {
            Alpha::Team
        } else if usage == Some(0) || sprites || has(&["ui\\", "effects\\", "decal", "hud", "font"]) {
            Alpha::Clear
        } else {
            Alpha::Shine
        }
    }
}

/// A document's bitmap, which of its pictures, and which copy of that: 0 is
/// the picture, and each after it is half as large.
pub(super) type Key = (String, LayerId, u32);

/// A picture as its layers show it, and as the open map's copy has it.
#[derive(Clone, Default)]
pub(super) struct OnMap {
    /// What the layers show.
    shown: Option<Canvas>,
    /// The map's copy as it was last written or read.
    seen: Option<Canvas>,
    /// The two are the same.
    same: bool,
    /// Where the layers changed since the map's copy was written.
    todo: Rect,
    /// The document's steps that are in the bitmap's undo list.
    steps: u64,
    /// The map's copy was made from it, so it is read from that no more.
    sent: bool,
}

impl OnMap {
    /// A document just opened over the map's copy `seen`.
    pub(super) fn new(doc: &Doc, seen: Option<Canvas>) -> OnMap {
        let shown = kept(doc);
        let same = matches!((&shown, &seen), (Some(a), Some(b)) if a.changed_rect(b).is_empty());
        // The tiles that are the same are then the same memory, and quick to
        // compare.
        let shown = if same { seen.clone() } else { shown };
        OnMap { shown, seen, same, todo: Rect::default(), steps: doc.picture().steps_made(), sent: false }
    }

    /// Draws again what changed in the layers.
    fn draw(&mut self, doc: &mut Doc) {
        let dirty = doc.picture_mut().take_dirty();
        let Some(shown) = self.shown.as_mut().filter(|c| same_size(doc, c)) else {
            self.shown = kept(doc);
            self.same = false;
            self.todo = doc.picture().bounds();
            return;
        };
        if !dirty.is_empty() {
            let (r, rgba) = doc.picture().kept_rect(dirty);
            self.todo = self.todo.union(shown.write_changed(r, &rgba).unwrap_or_default());
        }
    }

    /// The map's copy is `flat` now, whoever wrote it.
    fn has(&mut self, flat: Option<Canvas>) {
        self.same = matches!((&self.shown, &flat), (Some(a), Some(b)) if a.changed_rect(b).is_empty());
        if self.same {
            self.shown.clone_from(&flat);
        }
        self.seen = flat;
        self.todo = Rect::default();
    }
}

/// The picture `doc` shows, the colour under what is clear kept.
pub(super) fn kept(doc: &Doc) -> Option<Canvas> {
    Canvas::from_rgba(doc.width(), doc.height(), &doc.picture().composite_kept()).ok()
}

/// A document that is not in front.
pub(super) struct Draft {
    pub doc: Doc,
    pub active: usize,
    pub alpha: Alpha,
    pub map: OnMap,
}

/// What a new picture is to be made from.
#[derive(Clone, Debug, Default)]
pub struct MakeFrom {
    pub words: String,
    /// An art brief's sha256.
    pub brief: Option<String>,
    /// Which of the bitmap's pictures, when one was asked for.
    pub at: Option<LayerId>,
}

/// How the picture in front is worked on: the Picture page's views of it,
/// beside the tag's own fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Paint,
    /// With what wears it, and how it lies on that.
    Wrap,
    Make,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Paint, Self::Wrap, Self::Make];

    pub fn id(self) -> &'static str {
        match self {
            Self::Paint => "paint",
            Self::Wrap => "wrap",
            Self::Make => "make",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }
}

/// Which of the two sides of the work are in front in Paint and in Wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    /// The picture alone.
    Flat,
    /// The picture, and what wears it beside it.
    Both,
    /// What wears it alone.
    Model,
}

impl Sides {
    pub const ALL: [Self; 3] = [Self::Flat, Self::Both, Self::Model];

    pub fn id(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Both => "both",
            Self::Model => "model",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }

    /// The one after it, round.
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

/// What the Picture page shows. It is here for `pixels.view`, which picks it
/// as the page's own switches do.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub view: View,
    /// The sides in Paint, and the sides in Wrap.
    sides: [Sides; 2],
    /// What the faces that wear the picture show in Wrap.
    pub look: Look,
    /// Whether it draws in this frame, and did in the last.
    drawn: [bool; 2],
}

impl Default for Page {
    fn default() -> Self {
        Self { view: View::default(), sides: [Sides::Flat, Sides::Both], look: Look::default(), drawn: [false; 2] }
    }
}

impl Page {
    /// The sides that are in front. Make has the picture alone.
    pub fn sides(&self) -> Sides {
        match self.view {
            View::Paint => self.sides[0],
            View::Wrap => self.sides[1],
            View::Make => Sides::Flat,
        }
    }

    /// Has `sides` in front, in this view from here on.
    pub fn show(&mut self, sides: Sides) {
        match self.view {
            View::Paint => self.sides[0] = sides,
            View::Wrap => self.sides[1] = sides,
            View::Make => {}
        }
    }

    /// The page draws a picture in this frame.
    pub fn draws(&mut self) {
        self.drawn[0] = true;
    }

    /// Whether the page is in front, with a picture.
    pub fn is_in_front(&self) -> bool {
        self.drawn.contains(&true)
    }
}

/// The pictures being painted.
pub struct Pixels {
    /// The tag being painted as `bitm:<path>`.
    pub tag: Option<String>,
    /// Which of its images, sides or slices.
    pub at: LayerId,
    /// Which copy of it: 0 is the picture.
    pub copy: u32,
    pub doc: Option<Doc>,
    /// With a smaller copy in front, the picture it is made from.
    pub(super) whole: Option<Whole>,
    /// With a picture that a package adds in front, how it is kept.
    pub(super) own: Option<Own>,
    /// What its alpha is for, when that is kept apart from how clear it is.
    pub(super) alpha: Alpha,
    /// Other documents with edits or steps to undo, with the layer that was
    /// active. Live map handles are resolved again when the tag comes back
    /// into view.
    pub(super) drafts: BTreeMap<Key, Draft>,
    /// Where each picture that was opened is kept: what of it is not open is
    /// read from there.
    pub(super) homes: BTreeMap<(String, LayerId), PictureHome>,
    pub(super) kept_seen: RefCell<Option<KeptSeen>>,
    pub(super) beside_seen: RefCell<Option<BesideSeen>>,
    pub(super) map: OnMap,
    /// The map's copy of the picture at the last look for another tool's
    /// paint: its bitmap's revision.
    looked: Option<u64>,
    /// The open map the document was found in.
    world: Option<u64>,
    /// The drag whose edits are one step, once its step was made.
    run: Option<u64>,
    /// The bitmap that did not read, in which map, and why.
    failed: Option<(u64, TagId, String)>,
    /// The open map's bitmap the strokes are sent to, with its size.
    pub live: Option<(TagId, (u32, u32))>,
    pub pen: Pen,
    pub brush: Brush,
    pub tolerance: u8,
    /// The layer strokes go to.
    pub active: usize,
    /// What the last action said.
    pub status: String,
    /// Files dropped on the picture in front, for its page to put on.
    pub dropped: Vec<PathBuf>,
    /// The picture in front is to be made: its page shows Make, and takes
    /// this.
    pub make_from: Option<MakeFrom>,
    pub page: Page,
    /// Whether a picture is in front in this frame, and was in the last.
    takes: [bool; 2],
    /// The system pasteboard's count after the last copy made here.
    pub(super) pasteboard: Option<isize>,
    /// Whether each picture that was said it of changes every level
    /// ([`super::picture_levels`]).
    pub(super) levels: BTreeMap<String, bool>,
    pub(super) levels_seen: Option<super::picture_levels::Seen>,
    /// A stroke of paint sinks into the bumps of the material it is on too
    /// ([`super::picture_press`]).
    pub press: bool,
    /// A stroke stays inside the piece of the wrap it began in.
    pub one_piece: bool,
}

impl Default for Pixels {
    fn default() -> Self {
        Self {
            tag: None,
            at: LayerId::default(),
            copy: 0,
            doc: None,
            whole: None,
            own: None,
            alpha: Alpha::default(),
            drafts: BTreeMap::new(),
            homes: BTreeMap::new(),
            kept_seen: RefCell::default(),
            beside_seen: RefCell::default(),
            map: OnMap::default(),
            looked: None,
            world: None,
            run: None,
            failed: None,
            live: None,
            pen: Pen::Brush,
            brush: Brush::default(),
            tolerance: 0,
            active: 0,
            status: String::new(),
            dropped: Vec::new(),
            make_from: None,
            page: Page::default(),
            takes: [false; 2],
            pasteboard: None,
            levels: BTreeMap::new(),
            levels_seen: None,
            press: false,
            one_piece: false,
        }
    }
}

impl Pixels {
    /// A frame begins: the page that drew a picture in the last one is what a
    /// dropped file goes to.
    pub fn begin_frame(&mut self) {
        self.takes = [false, self.takes[0]];
        self.page.drawn = [false, self.page.drawn[0]];
    }

    /// The page in front has a picture that files can go on.
    pub fn take_files(&mut self) {
        self.takes[0] = true;
    }

    pub fn takes_files(&self) -> bool {
        self.takes[1]
    }

    /// The bitmaps with edits no package has, each once, the one in front
    /// first.
    pub(crate) fn unsaved(&self) -> impl Iterator<Item = &str> {
        let front = self.tag.as_deref().filter(|_| self.doc.as_ref().is_some_and(Doc::is_edited));
        let mut last = None;
        let behind = self.drafts.iter().filter(|(_, d)| d.doc.is_edited()).map(|((tag, ..), _)| tag.as_str());
        let others = behind.filter(move |tag| Some(*tag) != front && last.replace(*tag) != Some(*tag));
        front.into_iter().chain(others)
    }

    /// The document of copy `copy` of `tag`'s picture `at`, in front or not.
    pub(super) fn find(&mut self, tag: &str, at: LayerId, copy: u32) -> Option<(&mut Doc, &mut OnMap)> {
        if self.tag.as_deref() == Some(tag) && (self.at, self.copy) == (at, copy) {
            return self.doc.as_mut().map(|d| (d, &mut self.map));
        }
        self.drafts.get_mut(&(tag.to_owned(), at, copy)).map(|d| (&mut d.doc, &mut d.map))
    }

    /// Whether the document in front was found in map `world`.
    pub(super) fn world_is(&self, world: u64) -> bool {
        self.world == Some(world)
    }

    /// The picture in front and which copy of it, when there is one.
    pub(super) fn front(&self) -> Option<Key> {
        let tag = self.tag.clone().filter(|_| self.doc.is_some())?;
        Some((tag, self.at, self.copy))
    }

    /// Puts the document in front away: it is kept when it has something to
    /// lose.
    pub(super) fn park(&mut self) {
        let front = (self.tag.take(), self.doc.take());
        if let (Some(tag), Some(doc)) = front
            && (doc.is_edited() || doc.undo_len() + doc.redo_len() > 0 || self.map.sent)
        {
            let draft = Draft { doc, active: self.active, alpha: self.alpha, map: std::mem::take(&mut self.map) };
            self.drafts.insert((tag, self.at, self.copy), draft);
        }
        (self.copy, self.whole, self.live) = (0, None, None);
        (self.active, self.looked, self.run) = (0, None, None);
        self.map = OnMap::default();
    }

    /// The pictures of `tag` with edits no package has, in them or in a
    /// smaller copy.
    fn edited_of(&self, tag: &str) -> Vec<LayerId> {
        let front = self.tag.as_deref() == Some(tag) && self.doc.as_ref().is_some_and(Doc::is_edited);
        let others = self.drafts.iter().filter(|((t, ..), d)| t == tag && d.doc.is_edited());
        let mut all: Vec<LayerId> = front.then_some(self.at).into_iter().chain(others.map(|((_, at, _), _)| *at)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Whether any picture of `tag` has edits no package has.
    pub(crate) fn is_edited(&self, tag: &str) -> bool {
        self.unsaved().any(|t| t == tag)
    }

    /// Drops the documents of `tag`: its bitmap was read again.
    pub(super) fn forget(&mut self, tag: &str) {
        self.drafts.retain(|(t, ..), _| t != tag);
        if self.tag.as_deref() == Some(tag) {
            self.doc = None;
            self.park();
            self.own = None;
        }
    }

    /// The documents of `tag` are `to`'s: its bitmap has another name.
    pub(super) fn called(&mut self, tag: &str, to: &str) {
        if self.tag.as_deref() == Some(tag) {
            self.tag = Some(to.to_owned());
        }
        let drafts = std::mem::take(&mut self.drafts).into_iter();
        self.drafts = drafts.map(|((t, at, copy), d)| ((if t == tag { to.to_owned() } else { t }, at, copy), d)).collect();
        // Its files have another name too.
        self.homes.retain(|(t, _), _| t != tag);
    }

    /// What the picture in front shows, the stroke in progress with it.
    pub fn canvas(&self) -> Option<&Canvas> {
        self.map.shown.as_ref().filter(|_| self.doc.is_some())
    }

    /// What the alpha of the picture in front is for.
    pub fn alpha(&self) -> Alpha {
        let apart = self.doc.as_ref().is_some_and(|d| d.picture().is_apart());
        match self.alpha {
            _ if !apart => Alpha::Clear,
            Alpha::Clear => Alpha::Shine,
            kept => kept,
        }
    }

    /// Why the picture asked for last did not open.
    pub fn refusal(&self, tag: TagId) -> Option<&str> {
        let (world, id, why) = self.failed.as_ref()?;
        (self.world == Some(*world) && *id == tag).then_some(why.as_str())
    }
}


/// `tag` as `bitm:<path>`, a bare path taken as a bitmap.
pub fn tag_text(tag: &str) -> String {
    match tag.split_once(':') {
        Some(_) => tag.replace('/', "\\"),
        None => format!("bitm:{}", tag.replace('/', "\\")),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The document, or why there is none.
    pub fn pixels_doc(&mut self) -> Result<&mut Doc, String> {
        self.pixels
            .doc
            .as_mut()
            .ok_or_else(|| "no bitmap is open in Pixels: import a PNG (pixels.import) or open a bitmap".to_owned())
    }

    /// Make the first image of `tag` the one being painted
    /// ([`App::picture_open`]).
    pub fn pixels_open(&mut self, tag: &str, package: Option<&str>) -> Result<(), String> {
        self.picture_open(tag, LayerId::default(), package)
    }

    /// Make picture `at` of `tag` the one being painted. The document is the
    /// open map's copy of it when there is one (its pixels as the disc has
    /// them, and what was done to them since); the package's saved layers,
    /// when `package` has them; the PNG of the package that adds the tag;
    /// otherwise there is none until a PNG is imported. It is the full size:
    /// [`App::picture_open_copy`] opens a smaller one.
    pub fn picture_open(&mut self, tag: &str, at: LayerId, package: Option<&str>) -> Result<(), String> {
        let mut tag = tag_text(tag);
        self.pixels_world();
        let open = |app: &App, tag: &str| {
            app.pixels.tag.as_deref() == Some(tag) && (app.pixels.at, app.pixels.copy) == (at, 0) && app.pixels.doc.is_some()
        };
        if open(self, &tag) {
            return Ok(());
        }
        // The map may be asked for the end of a path alone.
        if let Some((_, name)) = self.map_bitmap(&tag) {
            tag = tag_text(&name);
        }
        if open(self, &tag) {
            return Ok(());
        }
        if self.pixels.doc.as_ref().is_some_and(|d| d.picture().stroke_active()) {
            return Err("a stroke is being painted: finish it first".into());
        }
        // Prepare the next document before moving anything out of the old
        // one. A malformed package cannot strand the user's active work.
        let (live, flat, edits) = match self.live_picture(&tag, at) {
            Some((id, canvas, edits)) => (Some((id, (canvas.width(), canvas.height()))), Some(canvas), edits),
            None => (None, None, Rect::default()),
        };
        let key = (tag.clone(), at, 0);
        let mut next = None;
        let mut alpha = self.alpha_guess(&tag, live.map(|(id, _)| id));
        let own = if at == LayerId::default() && live.is_none() { self.own_picture_of(&tag) } else { None };
        let mut home = self.pixels.homes.get(&(tag.clone(), at)).cloned();
        if !self.pixels.drafts.contains_key(&key) {
            if let Some(c) = &flat {
                let rgba = c.to_rgba();
                let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
                let mut doc = Doc::new(c.width(), c.height(), rgba)?;
                doc.picture_mut().open_apart(!opaque && alpha != Alpha::Clear);
                next = Some(doc);
            }
            home = self.picture_home(&tag, at, package, own.as_ref());
            if let Some(home) = &home {
                let saved = match (home.layers()?, home.item) {
                    (None, false) => match home.flat() {
                        // Another tool put it there: it has no layers.
                        Some((w, h, rgba)) => {
                            let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
                            let mut doc = Doc::new(w, h, rgba)?;
                            doc.picture_mut().open_apart(!opaque && alpha != Alpha::Clear);
                            Some(doc)
                        }
                        None => None,
                    },
                    (saved, _) => saved,
                };
                if let Some(mut saved) = saved {
                    // What is saved wins over the disc's pixels: it is what
                    // the package patches the tag to. What was painted on
                    // the map's copy since goes over it.
                    if let Some(c) = flat.as_ref().filter(|c| same_size(&saved, c) && !edits.is_empty()) {
                        let (r, rgba) = c.read_rect(edits);
                        saved.picture_mut().take_in(ELSEWHERE, r, &rgba).map_err(|e| e.to_string())?;
                    }
                    next = Some(saved);
                }
            }
            if next.is_none()
                && at == LayerId::default()
                && let Some((w, h, rgba)) = self.own_pixels(&tag)?
            {
                next = Some(Doc::new(w, h, rgba)?);
                alpha = Alpha::Clear;
            }
        }
        let mut map = next.as_ref().map(|d| OnMap::new(d, flat.clone())).unwrap_or_default();
        let px = &mut self.pixels;
        px.park();
        if let Some(draft) = px.drafts.remove(&key) {
            next = Some(draft.doc);
            px.active = draft.active;
            alpha = draft.alpha;
            map = draft.map;
        }
        match home {
            Some(home) => px.homes.insert((tag.clone(), at), home),
            None => px.homes.remove(&(tag.clone(), at)),
        };
        px.tag = Some(tag);
        px.at = at;
        px.doc = next;
        px.alpha = alpha;
        px.map = map;
        px.live = live;
        px.status.clear();
        self.picture_reliefs();
        self.pixels.own = own.map(|own| Own::new(self.own_said(&own)));
        self.pixels_follow();
        self.picture_sized();
        Ok(())
    }

    /// Has paint on the picture in front stand out and sink in when its
    /// pixels are directions.
    fn picture_reliefs(&mut self) {
        let Some(tag) = self.pixels.tag.as_deref() else { return };
        if self.are_bumps(tag, self.pixels.live.map(|(id, _)| id), self.pixels.at.image as usize) {
            self.picture_has_reliefs();
        }
    }

    /// Whether image `image` of `tag`, the open map's bitmap `id` where it has
    /// it, is one of the game's bumps, each pixel a direction: by what its tag
    /// says it is for, how it is kept, or its name.
    pub(super) fn are_bumps(&self, tag: &str, id: Option<TagId>, image: usize) -> bool {
        let open = id.and_then(|id| self.textures.open.get(&id));
        let source = open.and_then(|o| o.images.get(image)?.source.as_ref());
        let numbers = source.is_some_and(|s| s.format == ::tags::PixelFormat::P8Bump);
        let path = tag.split_once(':').map_or(tag, |(_, p)| p);
        numbers || role_of(open.and_then(|o| o.usage), path) == Role::Bump(NormalAxes::Rg)
    }

    /// As [`App::picture_reliefs`], for who knows it is one of bumps.
    pub(super) fn picture_has_reliefs(&mut self) {
        if let Some(d) = self.pixels.doc.as_mut() {
            d.picture_mut().set_reliefs(true);
        }
    }

    /// Makes the picture in front `size` large, as one step: each layer is
    /// made that large, and what is painted from then on is as fine. Refused
    /// when the game takes no picture of that size.
    pub fn picture_resize(&mut self, [w, h]: [u32; 2]) -> Result<(), String> {
        if self.pixels.copy > 0 {
            return Err("a smaller copy is as large as the full size makes it: give that one a size".into());
        }
        let image = self.pixels.at.image as usize;
        if let Some((tag, was)) = self.pixels.live {
            let info = self.textures.open.get(&tag).and_then(|o| o.images.get(image)).ok_or("the bitmap closed")?;
            if let Some(kind) = kind_words(&info.kind) {
                return Err(format!("this is {kind}, which has one size with the others"));
            }
            let src = info.source.as_ref().ok_or("the image has no record")?;
            let asked = self.textures.reshape.get(&(tag, image)).copied();
            let format = asked.map_or(src.format, |r| r.format);
            let format = assets::write::made_as(format, [w, h], self.bump_table().is_some());
            assets::write::reshaped(src, assets::write::Reshape { width: w, height: h, format }).map_err(|e| e.to_string())?;
            // A size asked for the save alone would be made of this one.
            if asked.is_some_and(|r| (r.width, r.height) != was) {
                let back = BitmapAction::Reshape { tag, image, width: Some(was.0), height: Some(was.1), format: None };
                self.inline(|app| app.perform(Action::Bitmap(back), false)).map_err(|e| e.to_string())?;
            }
        }
        self.picture_edit(None, |d| d.resize(w, h))
    }

    /// How large the picture in front is when it is saved.
    pub fn picture_saved_size(&self) -> Option<[u32; 2]> {
        let (w, h) = self.picture_whole()?;
        let asked = self.pixels.live.and_then(|(id, _)| self.textures.wanted(id, self.pixels.at.image as usize));
        Some(asked.map_or([w, h], |r| [r.width, r.height]))
    }

    /// Tells the Textures tool what the picture in front is like when it is
    /// another size than the map's copy: the map's save writes that.
    fn picture_sized(&mut self) {
        let px = &self.pixels;
        let (Some((id, live)), Some(doc)) = (px.live, px.doc.as_ref()) else { return };
        if (px.at.face, px.at.slice) != (0, 0) {
            return;
        }
        let own = if (doc.width(), doc.height()) == live { None } else { px.map.shown.clone() };
        let made = doc.is_edited() || doc.undo_len() > 0;
        self.textures.size_is(id, px.at.image as usize, own, made);
    }

    /// As [`App::picture_open`] for bitmap `id` of the open map, for a page
    /// that shows it each frame: a refusal is kept ([`Pixels::refusal`]) and
    /// not asked for again, and a smaller copy of it stays. Whether its
    /// picture is the one in front.
    pub fn picture_show(&mut self, id: TagId, tag: &str, at: LayerId) -> bool {
        self.pixels_world();
        if self.pixels.refusal(id).is_some() {
            return false;
        }
        let world = self.picture_world();
        let opened = if self.copy_in_front(tag, at) { Ok(()) } else { self.picture_open(tag, at, None) };
        let opened = opened.and_then(|()| match self.pixels.doc {
            Some(_) => Ok(()),
            None => match self.ensure_bitmap(id) {
                Err(why) => Err(why),
                Ok(()) => Err("this picture did not read".to_owned()),
            },
        });
        if let Err(why) = opened {
            // Bytes that are on their way are no refusal.
            if !super::art_reads::is_reading(&why) {
                self.pixels.failed = Some((world, id, why));
            }
            return false;
        }
        self.pixels_follow();
        true
    }

    /// Whether bitmap `id` of the open map is still being read, which begins
    /// here: a page asks again when it is in.
    pub fn picture_waits(&mut self, id: TagId) -> bool {
        self.sync_textures();
        self.sync_tags();
        let want = Want::Bitmap { rev: self.picture_world(), tag: id };
        !self.textures.open.contains_key(&id) && self.pixels.refusal(id).is_none() && self.read_waits(&want, None)
    }

    /// Whether bitmap `id` of the open map has edits no package was given.
    pub fn picture_dirty(&self, id: TagId) -> bool {
        let Some(open) = self.textures.open.get(&id) else {
            return false;
        };
        self.textures.not_kept().contains(&id) || self.pixels.is_edited(&tag_text(&open.name))
    }

    /// The open map's copy of picture `at` of `tag`: its bitmap, its pixels,
    /// and where they differ from the disc's.
    fn live_picture(&mut self, tag: &str, at: LayerId) -> Option<(TagId, Canvas, Rect)> {
        let (id, _) = self.map_bitmap(tag)?;
        let select = BitmapAction::Select { tag: id, image: at.image as usize };
        self.inline(|app| app.perform(Action::Bitmap(select), false)).ok()?;
        let l = self.textures.open.get(&id)?.bitmap.layer(at)?;
        Some((id, l.canvas.clone(), l.canvas.changed_rect(&l.source)))
    }

    /// The open map's bitmap whose path is `tag`'s, or ends with it.
    fn map_bitmap(&mut self, tag: &str) -> Option<(TagId, String)> {
        let path = tag.split_once(':').map_or(tag, |(_, p)| p);
        let id = self.resolve_bitmap(path).ok()?;
        let name = self.tags.tag(id)?.name.clone();
        (name == path || name.ends_with(&format!("\\{path}"))).then_some((id, name))
    }

    fn alpha_guess(&self, tag: &str, id: Option<TagId>) -> Alpha {
        let open = id.and_then(|id| self.textures.open.get(&id));
        let sprites = open.is_some_and(|o| o.sequences().iter().any(|s| s.sprites > 0));
        Alpha::guess(tag, open.and_then(|o| o.usage), sprites)
    }

    /// Whether the alpha of image `image` of the open map's bitmap `id`,
    /// called `name`, is a channel of its own: what its document says, or
    /// what it is most likely for. A pixel's alpha then says nothing of how
    /// much of its colour there is.
    pub(super) fn alpha_apart(&self, name: &str, id: TagId, image: usize) -> bool {
        let (tag, at) = (tag_text(name), LayerId::new(image as u32, 0, 0));
        let px = &self.pixels;
        let front = px.front().is_some_and(|key| key == (tag.clone(), at, 0));
        let doc = if front { px.doc.as_ref() } else { px.drafts.get(&(tag.clone(), at, 0)).map(|d| &d.doc) };
        match doc {
            Some(doc) => doc.picture().is_apart(),
            None => self.alpha_guess(&tag, Some(id)) != Alpha::Clear,
        }
    }

    /// Another map is open, or the same one was read again: the documents are
    /// looked for in it. One with nothing to lose is read again when it is
    /// next shown.
    fn pixels_world(&mut self) {
        self.sync_textures();
        let world = self.picture_world();
        if self.pixels.world == Some(world) {
            return;
        }
        let first = self.pixels.world.replace(world).is_none();
        // A copy is made from its picture, which is another now. In the
        // browser that picture is read over some frames, so any is put away:
        // its page opens it again.
        let of_copy = self.pixels.front().filter(|(.., copy)| *copy > 0 || cfg!(not(feature = "native")));
        if of_copy.is_some() {
            if let Some(d) = self.pixels.doc.as_mut() {
                d.picture_mut().cancel_stroke();
            }
            self.pixels.park();
        }
        self.pixels.failed = None;
        self.pixels.looked = None;
        self.pixels.run = None;
        self.pixels.drafts.retain(|_, d| d.doc.is_edited());
        for d in self.pixels.drafts.values_mut() {
            d.map = OnMap::new(&d.doc, None);
        }
        if let Some((tag, at, copy)) = of_copy {
            // One that is gone from here has nothing in front.
            if cfg!(feature = "native") {
                let from = self.picture_package(&tag, at);
                let _ = self.picture_copy_put_back((&tag, at, copy), from.as_deref());
            }
            return;
        }
        let Some(tag) = self.pixels.tag.clone().filter(|_| !first || self.has_bitmaps()) else {
            return;
        };
        if let Some(d) = self.pixels.doc.as_mut() {
            d.picture_mut().cancel_stroke();
        }
        let found = self.live_picture(&tag, self.pixels.at);
        self.pixels.live = found.as_ref().map(|(id, c, _)| (*id, (c.width(), c.height())));
        let Some(doc) = self.pixels.doc.as_ref() else {
            return;
        };
        let map = OnMap::new(doc, found.map(|(_, c, _)| c));
        let nothing_kept = !doc.is_edited() && doc.undo_len() + doc.redo_len() == 0;
        if self.pixels.live.is_some() && nothing_kept && !map.same {
            self.pixels.forget(&tag);
        } else {
            self.pixels.map = map;
        }
        self.picture_sized();
    }

    /// Take in what another tool wrote on the open map's copy of the picture
    /// since the last look: into the image while the document has no edits,
    /// else as a layer over the others.
    pub fn pixels_follow(&mut self) {
        let Some((id, _)) = self.pixels.live else {
            return;
        };
        if self.textures.stroke.is_some() {
            return;
        }
        let Some(open) = self.textures.open.get(&id) else {
            return;
        };
        let rev = open.bitmap.rev();
        if self.pixels.looked.replace(rev) == Some(rev) {
            return;
        }
        let Some(flat) = open.bitmap.layer(self.pixels.at).map(|l| l.canvas.clone()) else {
            return;
        };
        let px = &mut self.pixels;
        let Some(doc) = px.doc.as_mut() else {
            return;
        };
        let Some(seen) = px.map.seen.replace(flat.clone()) else {
            px.map = OnMap::new(doc, Some(flat));
            return;
        };
        let r = flat.changed_rect(&seen);
        if r.is_empty() {
            return;
        }
        let (r, rgba) = match px.map.shown.as_ref().filter(|_| !same_size(doc, &flat)) {
            Some(shown) => painted_larger(shown, &flat, &seen, r),
            None => flat.read_rect(r),
        };
        if doc.picture_mut().take_in(ELSEWHERE, r, &rgba).is_err() {
            return;
        }
        px.map.draw(doc);
        px.map.has(Some(flat));
        px.active = px.active.min(doc.layers().len() - 1);
    }

    /// Start a document from a PNG (the image), or add it as a layer.
    /// Answers the layer it went to.
    pub fn pixels_import(
        &mut self,
        tag: &str,
        png: &[u8],
        as_layer: Option<&str>,
    ) -> Result<usize, String> {
        let tag = tag_text(tag);
        // A smaller copy is made from the picture, so that takes the PNG.
        if self.pixels.tag.as_deref() != Some(&tag) || (self.pixels.copy > 0 && as_layer.is_none()) {
            self.pixels_open(&tag, None)?;
        }
        if let Some(why) = self.picture_copy_why(self.pixels.copy) {
            return Err(why.to_owned());
        }
        let layer = match (self.pixels.doc.as_mut(), as_layer) {
            (None, _) => {
                let doc = Doc::from_png(png)?;
                self.pixels.map = OnMap::new(&doc, None);
                self.pixels.doc = Some(doc);
                self.picture_reliefs();
                0
            }
            (Some(d), Some(name)) => d.import_layer(name, png)?,
            (Some(d), None) => {
                d.import_base(png)?;
                0
            }
        };
        self.pixels.active = layer;
        Ok(layer)
    }

    /// Whether the open map's copy can show the document, with why not in the
    /// status.
    fn pixels_live(&mut self) -> Option<TagId> {
        let doc = self.pixels.doc.as_ref()?;
        let why = match self.pixels.live {
            None if self.pixels.copy > 0 => "a smaller copy: the game that runs beside Studio has it, the level here shows the full size",
            None => "not in the open scenario: saved edits reload",
            Some((id, size)) if self.textures.open.contains_key(&id) => {
                let same = (doc.width(), doc.height()) == size;
                let said = if same { "" } else { "resized: the open map shows it at the size it had until it is built" };
                self.pixels.status = said.into();
                return Some(id);
            }
            Some(_) => "the open scenario no longer has this bitmap",
        };
        self.pixels.status = why.into();
        None
    }

    /// Have the open map's copy show what the document does: the level, the
    /// paired game and the map's save then have it. What was done to the
    /// document since the last call goes into the bitmap's undo list.
    /// Answers `Ok(true)` when it went, `Ok(false)` with the reason in the
    /// status when it cannot.
    pub fn pixels_send(&mut self) -> Result<bool, String> {
        let Some(id) = self.pixels_live() else {
            let px = &mut self.pixels;
            if let Some(d) = px.doc.as_mut() {
                px.map.draw(d);
                px.map.steps = d.picture().steps_made();
            }
            return Ok(false);
        };
        let px = &mut self.pixels;
        if let Some(d) = px.doc.as_mut() {
            px.map.draw(d);
            if px.map.todo.is_empty() && px.map.steps == d.picture().steps_made() {
                self.picture_sized();
                return Ok(true);
            }
        }
        let at = px.at;
        let bitmap = &mut self.textures.open.get_mut(&id).ok_or("the bitmap closed")?.bitmap;
        bitmap.begin_show(at).map_err(|e| e.to_string())?;
        let sent = self.picture_go_on(id);
        let applied = self.textures.open.get_mut(&id).and_then(|o| o.bitmap.end_stroke());
        self.picture_noted(id, applied);
        self.picture_sized();
        sent.map(|()| true)
    }

    /// Writes what the layers show into bitmap `id`, which was begun.
    fn picture_go_on(&mut self, id: TagId) -> Result<(), String> {
        let px = &mut self.pixels;
        let doc = px.doc.as_mut().ok_or("no picture is open")?;
        px.map.draw(doc);
        let mut r = std::mem::take(&mut px.map.todo);
        let shown = px.map.shown.as_ref().ok_or("the picture could not be drawn")?;
        if let Some(seen) = px.map.seen.as_ref().filter(|_| !px.map.same) {
            r = r.union(shown.changed_rect(seen));
        }
        if r.is_empty() {
            return Ok(());
        }
        let open = self.textures.open.get_mut(&id).ok_or("the bitmap closed")?;
        let live = open.bitmap.layer(px.at).ok_or("the bitmap closed")?;
        let size = (live.canvas.width(), live.canvas.height());
        let (r, rgba) = resample_part(shown, r, size, doc.picture().is_apart()).map_err(|e| e.to_string())?;
        open.bitmap.show(r, &rgba).map_err(|e| e.to_string())?;
        let flat = open.bitmap.layer(px.at).map(|l| l.canvas.clone());
        px.map.seen = flat;
        (px.map.same, px.map.sent) = (true, true);
        px.looked = Some(open.bitmap.rev());
        Ok(())
    }

    /// Puts the steps the document made since the last call into the undo
    /// list of bitmap `id`, the pixels they changed there with the last.
    fn picture_noted(&mut self, id: TagId, applied: Option<Applied>) {
        let px = &mut self.pixels;
        let made = px.doc.as_ref().map_or(0, |d| d.picture().steps_made());
        let steps = made.saturating_sub(std::mem::replace(&mut px.map.steps, made));
        let at = px.at;
        self.note_picture(id, at, steps, applied);
    }

    /// The step just made is one with what was made for it: the layer that a
    /// first stroke needed.
    pub fn picture_join(&mut self) {
        let (live, at) = (self.pixels.live, self.pixels.at);
        let can = self.pixels.doc.as_mut().is_some_and(|d| d.picture_mut().can_join());
        if !can || live.is_some_and(|(id, _)| !self.join_pictures(id, at)) {
            return;
        }
        if let Some(doc) = &mut self.pixels.doc {
            doc.picture_mut().join();
        }
    }

    /// One edit of the picture in front: `f` on its document, shown on the
    /// open map's copy, and one step of the bitmap's undo list. With `run`,
    /// a drag's number, the edits of the same drag are one step: each is made
    /// in place of the one before it.
    pub fn picture_edit<T>(
        &mut self,
        run: Option<u64>,
        f: impl FnOnce(&mut Document) -> Result<T, bitmap_edit::Error>,
    ) -> Result<T, String> {
        self.pixels_doc()?;
        if let Some(why) = self.picture_copy_why(self.pixels.copy) {
            return Err(why.to_owned());
        }
        if self.textures.stroke.is_some() {
            return Err("a stroke is being painted: finish it first".into());
        }
        // Its last step can be made again only while nothing came after it.
        let rev = self.pixels.live.and_then(|(id, _)| Some(self.textures.open.get(&id)?.bitmap.rev()));
        let last = rev.is_none() || rev == self.pixels.looked;
        let again = run.is_some() && self.pixels.run == run && last;
        if !again {
            self.pixels_follow();
            self.pixels_send()?;
        }
        self.pixels.run = None;
        if again {
            self.pixels_undo(false)?;
        }
        let of_copy = self.pixels.copy > 0;
        let whole = self.pixels_doc()?;
        let was = of_copy.then(|| whole.clone());
        let doc = whole.picture_mut();
        let before = doc.steps_made();
        let mut done = f(doc).map_err(|e| e.to_string());
        if let Some(was) = was
            && !super::picture_copies::follows(&was, whole)
        {
            *whole = was;
            done = Err(super::picture_copies::STAYS.to_owned());
        }
        let doc = whole.picture_mut();
        let made = doc.steps_made() != before;
        if again && done.is_err() {
            self.pixels_undo(true)?;
        }
        if made || (again && done.is_err()) {
            self.pixels.run = run;
        }
        let layers = self.pixels_doc()?.layers().len();
        self.pixels.active = self.pixels.active.min(layers - 1);
        self.pixels_send()?;
        done
    }

    /// Starts a stroke of `paint` in the picture in front. It is one step
    /// when it ends ([`App::picture_end`]).
    pub fn picture_begin(&mut self, paint: &Paint) -> Result<(), String> {
        self.picture_begin_in(paint, None)
    }

    /// [`App::picture_begin`] for a stroke that stays inside `within`.
    pub fn picture_begin_in(&mut self, paint: &Paint, within: Option<Mask>) -> Result<(), String> {
        let base = self.pixels_doc()?.layers().first().map(|n| n.id);
        if self.textures.stroke.is_some() {
            return Err("a stroke is being painted: finish it first".into());
        }
        if self.pixels.copy > 0 && paint.target == Target::Pixels && Some(paint.layer) == base {
            return Err(super::picture_copies::STAYS.to_owned());
        }
        self.pixels_follow();
        self.pixels_send()?;
        self.pixels.run = None;
        let live = self.pixels_live();
        let at = self.pixels.at;
        let sinks = paint.target == Target::Pixels && paint.ink == Ink::Colour && self.picture_sinks();
        let doc = self.pixels_doc()?.picture_mut();
        doc.hold_stroke(within);
        doc.begin_stroke(paint).map_err(|e| e.to_string())?;
        if sinks {
            doc.keep_cover();
        }
        if let Some(id) = live {
            let begun = self.textures.open.get_mut(&id).map(|o| o.bitmap.begin_show(at));
            if let Some(Err(e)) = begun {
                self.pixels_doc()?.picture_mut().cancel_stroke();
                return Err(e.to_string());
            }
            self.textures.stroke = Some(id);
        }
        Ok(())
    }

    /// Takes the stroke on: `f` moves it. The open map's copy shows it as it
    /// goes.
    pub fn picture_go(&mut self, f: impl FnOnce(&mut Document) -> Result<Rect, bitmap_edit::Error>) -> Result<(), String> {
        let px = &mut self.pixels;
        let doc = px.doc.as_mut().ok_or("no picture is open")?;
        f(doc.picture_mut()).map_err(|e| e.to_string())?;
        match self.textures.stroke {
            Some(id) => self.picture_go_on(id),
            None => {
                px.map.draw(doc);
                Ok(())
            }
        }
    }

    /// Ends the stroke: one step when it changed anything. The pixels it
    /// changed.
    pub fn picture_end(&mut self) -> Result<usize, String> {
        let doc = self.pixels_doc()?.picture_mut();
        let n = doc.end_stroke().map_err(|e| e.to_string());
        let cover = doc.take_cover();
        let Some(id) = self.textures.stroke.take() else {
            self.pixels_send()?;
            self.picture_join();
            return n;
        };
        let went = self.picture_go_on(id);
        let applied = self.textures.open.get_mut(&id).and_then(|o| o.bitmap.end_stroke());
        self.picture_noted(id, applied);
        self.picture_join();
        self.picture_sized();
        went?;
        self.sink_or_say(cover.as_ref());
        n
    }

    /// Has a stroke that covered `cover` sink into the bumps too. The stroke
    /// is there whether that goes or not.
    fn sink_or_say(&mut self, cover: Option<&Mask>) {
        if let Some(cover) = cover
            && let Err(why) = self.picture_sink(cover)
        {
            self.info(format!("The stroke did not sink into the bumps: {why}"));
        }
    }

    /// Drops the stroke and what it painted.
    pub fn picture_cancel(&mut self) {
        let px = &mut self.pixels;
        let Some(doc) = px.doc.as_mut() else {
            return;
        };
        doc.picture_mut().cancel_stroke();
        px.map.draw(doc);
        if let Some(id) = self.textures.stroke.take()
            && let Some(open) = self.textures.open.get_mut(&id)
        {
            open.bitmap.cancel_stroke();
            px.map.has(open.bitmap.layer(px.at).map(|l| l.canvas.clone()));
            px.looked = Some(open.bitmap.rev());
        }
    }

    /// Whether a stroke of the picture in front is being painted.
    pub fn picture_painting(&self) -> bool {
        self.pixels.doc.as_ref().is_some_and(|d| d.picture().stroke_active())
    }

    /// Say what the alpha of the picture in front is for, as one step when
    /// that changes how its layers are drawn.
    pub fn picture_alpha(&mut self, alpha: Alpha) -> Result<(), String> {
        if self.pixels.copy > 0 {
            return Err("what the alpha is for is said on the full size".into());
        }
        self.picture_edit(None, |d| {
            if d.is_apart() != (alpha != Alpha::Clear) {
                d.set_apart(alpha != Alpha::Clear);
            }
            Ok(())
        })?;
        self.pixels.alpha = alpha;
        Ok(())
    }

    /// Does `f` with the full size of picture `at` of `tag` in front, and has
    /// what was in front there again.
    fn with_picture<T>(&mut self, tag: &str, at: LayerId, f: impl FnOnce(&mut App) -> Result<T, String>) -> Result<T, String> {
        let (front, active) = (self.pixels.front(), self.pixels.active);
        let there = front.as_ref().is_some_and(|(t, a, copy)| (t.as_str(), *a, *copy) == (tag, at, 0));
        if !there {
            let from = self.picture_package(tag, at);
            self.picture_open(tag, at, from.as_deref())?;
        }
        let done = f(self);
        if let Some((tag, at, copy)) = front.filter(|_| !there) {
            let from = self.picture_package(&tag, at);
            self.picture_copy_put_back((&tag, at, copy), from.as_deref())?;
            self.pixels.active = active;
        }
        done
    }

    /// Whether picture `at` of `tag` is a document: one that is open, or that
    /// a package has.
    pub(super) fn picture_has_layers(&mut self, tag: &str, at: LayerId) -> bool {
        self.pixels.find(tag, at, 0).is_some() || self.picture_home_of(tag, at).is_some()
    }

    /// The document of picture `at` of `tag` as `f` makes it, and what `f`
    /// answers. The picture itself is as it was: [`App::picture_become`] has
    /// it be that.
    pub(super) fn picture_as_if<T>(&mut self, tag: &str, at: LayerId, f: impl FnOnce(&mut Document) -> Result<T, bitmap_edit::Error>) -> Result<(Document, T), String> {
        self.with_picture(tag, at, |app| {
            if app.textures.stroke.is_some() {
                return Err("a stroke is being painted: finish it first".into());
            }
            // What there is to take in or to show first is no part of it.
            app.pixels_follow();
            app.pixels_send()?;
            let mut made = app.pixels_doc()?.picture().clone();
            let said = f(&mut made).map_err(|e| e.to_string())?;
            Ok((made, said))
        })
    }

    /// Has picture `at` of `tag` be what [`App::picture_as_if`] made of it, as
    /// one step.
    pub(super) fn picture_become(&mut self, tag: &str, at: LayerId, made: Document) -> Result<(), String> {
        self.with_picture(tag, at, |app| app.picture_edit(None, |d| d.become_as(made)))
    }

    /// Has picture `at` of the open map's bitmap `id` be `rgba`, `size` large,
    /// as one step. Its document has that as a layer `name` with the others
    /// hidden, or in its only layer; without one it goes into the map's copy.
    pub(super) fn picture_replace(&mut self, id: TagId, at: LayerId, name: &str, size: (u32, u32), rgba: Vec<u8>) -> Result<(), String> {
        let tag = tag_text(&self.textures.open.get(&id).ok_or("the bitmap closed")?.name);
        let (width, height) = size;
        if self.pixels.find(&tag, at, 0).is_none() {
            let op = BitmapOp::Import { layer: at, rect: None, width, height, rgba };
            return self.bitmap_action(BitmapAction::Apply { tag: id, op });
        }
        let made = Canvas::from_rgba(width, height, &rgba).map_err(|e| e.to_string())?;
        self.with_picture(&tag, at, |app| {
            app.picture_edit(None, |d| {
                let (r, rgba) = resample_part(&made, made.bounds(), (d.width(), d.height()), d.is_apart())?;
                let whole = |n: &Node| n.visible && n.opacity == 1.0 && n.blend == BlendMode::Normal && !n.relief && n.mask.is_none() && n.canvas().is_some();
                let own = d.nodes().first().filter(|n| d.nodes().len() == 1 && whole(n)).map(|n| n.id);
                if let Some(own) = own {
                    return d.write_pixels(own, r, &rgba).map(drop);
                }
                let shown: Vec<NodeId> = d.nodes().iter().filter(|n| n.visible).map(|n| n.id).collect();
                d.as_one(|d| {
                    for id in shown {
                        d.set(id, Change::Visible(false))?;
                    }
                    // The lowest: what its alpha is for is said of that one.
                    let id = d.add_layer(name, Place::Bottom)?;
                    d.set(id, Change::Relief(false))?;
                    d.write_pixels(id, r, &rgba).map(drop)
                })
            })
        })
    }

    /// One pointer action of the pen over `points` of the active
    /// layer. Answers the pixels changed (the picker answers 0 and sets the
    /// brush colour).
    pub fn pixels_pen(&mut self, pen: Pen, points: &[[f32; 2]]) -> Result<usize, String> {
        self.pixels_pen_in(pen, points, None)
    }

    /// [`App::pixels_pen`], a stroke of which stays inside `within`.
    pub fn pixels_pen_in(&mut self, pen: Pen, points: &[[f32; 2]], within: Option<Mask>) -> Result<usize, String> {
        self.pixels_follow();
        if pen != Pen::Picker
            && let Some(why) = self.picture_copy_why(self.pixels.copy)
        {
            return Err(why.to_owned());
        }
        let (active, brush, tol) = (self.pixels.active, self.pixels.brush, self.pixels.tolerance);
        let of_copy = self.pixels.copy > 0;
        let sinks = pen == Pen::Brush && self.picture_sinks();
        let d = self.pixels_doc()?;
        let first = *points.first().ok_or("a stroke needs a point")?;
        let active = match pen {
            Pen::Brush | Pen::Fill if of_copy && active == 0 => d.add_layer(PAINTED),
            Pen::Erase if of_copy && active == 0 => return Err(super::picture_copies::STAYS.to_owned()),
            _ => active,
        };
        let texel = |p: [f32; 2]| [p[0].max(0.0) as u32, p[1].max(0.0) as u32];
        d.picture_mut().hold_stroke(within);
        let done = match pen {
            Pen::Brush => {
                if sinks {
                    d.picture_mut().keep_cover();
                }
                d.stroke(active, Tool::Brush, &brush, points)
            }
            Pen::Erase => d.stroke(active, Tool::Erase, &brush, points),
            Pen::Fill => d.fill(active, texel(first), brush.color, tol),
            Pen::Picker => d.pick(texel(first)).map(|c| {
                self.pixels.brush.color = c;
                0
            }),
        };
        // One that never began leaves nothing for the next to stay inside.
        self.pixels_doc()?.picture_mut().hold_stroke(None);
        let n = done?;
        if pen != Pen::Picker {
            self.pixels.active = active;
        }
        let cover = self.pixels_doc()?.picture_mut().take_cover();
        if n > 0 || of_copy {
            self.pixels_send()?;
        }
        self.sink_or_say(cover.as_ref());
        Ok(n)
    }

    /// Undo or redo the last step of the picture's bitmap, whichever tool
    /// made it. A document that no open map has steps by itself.
    pub fn pixels_undo(&mut self, redo: bool) -> Result<bool, String> {
        self.pixels_doc()?;
        self.pixels_send()?;
        if let Some((id, _)) = self.pixels.live
            && self.textures_undo_in(id, !redo)
        {
            return Ok(true);
        }
        let d = self.pixels_doc()?;
        let done = if redo { d.redo() } else { d.undo() }.is_some();
        if done {
            self.picture_stepped();
            self.pixels_send()?;
        }
        Ok(done)
    }

    /// What follows a step of the document in front that was undone or made
    /// again.
    fn picture_stepped(&mut self) {
        let n = self.pixels.doc.as_ref().map_or(1, |d| d.layers().len());
        self.pixels.active = self.pixels.active.min(n - 1);
        self.pixels.run = None;
    }

    /// Take a step back (or again) in the document of picture `at` of bitmap
    /// `id`, whose pixels the open map's copy has already.
    pub(super) fn picture_step(&mut self, id: TagId, at: LayerId, undo: bool) {
        let Some(open) = self.textures.open.get(&id) else {
            return;
        };
        let tag = tag_text(&open.name);
        let flat = open.bitmap.layer(at).map(|l| l.canvas.clone());
        let flat_size = flat.as_ref().map(|c| (c.width(), c.height()));
        let rev = open.bitmap.rev();
        let front = self.pixels.tag.as_deref() == Some(&tag) && (self.pixels.at, self.pixels.copy) == (at, 0);
        let Some((doc, map)) = self.pixels.find(&tag, at, 0) else {
            return;
        };
        if undo { doc.undo() } else { doc.redo() };
        map.draw(doc);
        map.has(flat);
        map.steps = doc.picture().steps_made();
        if front {
            self.pixels.looked = Some(rev);
            self.picture_stepped();
            self.picture_sized();
        } else if (at.face, at.slice) == (0, 0) {
            let same = flat_size.is_none_or(|size| (doc.width(), doc.height()) == size);
            let own = if same { None } else { map.shown.clone() };
            let made = doc.is_edited() || doc.undo_len() > 0;
            self.textures.size_is(id, at.image as usize, own, made);
        }
    }

    /// Save every edited picture of `tag` (a tag of [`Pixels::unsaved`]) into
    /// the write target: the unsaved-edits list's Save.
    pub fn pixels_save_draft(&mut self, tag: &str) -> Result<(), String> {
        let tag = tag_text(tag);
        for at in self.pixels.edited_of(&tag) {
            self.save_picture(&tag, at, None, None)?;
        }
        Ok(())
    }

    /// Save the picture in front into `package` (the write target by
    /// default), with one `raw` patch for the tag in `maps` (the edit
    /// strip's scope by default). Answers the package and the patch's id. A
    /// picture that a package adds is written to its item, whose id is
    /// answered in place of the patch's.
    pub fn pixels_save(&mut self, package: Option<&str>, maps: Option<Maps>) -> Result<(String, String), String> {
        let tag = self.pixels.tag.clone().ok_or("no bitmap is open in Pixels")?;
        self.save_picture(&tag, self.pixels.at, package, maps)
    }

    /// Save picture `at` of `tag`, its smaller copies with it: the PNGs and
    /// the layers under `sources/`, and one `raw` patch.
    pub(super) fn save_picture(&mut self, tag: &str, at: LayerId, package: Option<&str>, maps: Option<Maps>) -> Result<(String, String), String> {
        if (at.face, at.slice) != (0, 0) {
            return Err(format!("a side of {tag}: a package holds flat pictures only, so save the whole map instead"));
        }
        if let Some(kind) = self.not_flat(tag, at.image) {
            return Err(format!("{tag} is {kind}: a package holds flat pictures only, so save the whole map instead"));
        }
        // The copies are made from the full size, which is let go of when
        // nothing was done to it.
        let front = self.pixels.front();
        if self.pixels.find(tag, at, 0).is_none() {
            // Where it was, which need not be where it goes.
            let from = self.picture_package(tag, at);
            self.picture_open(tag, at, from.as_deref().or(package))?;
        }
        let saved = self.save_whole(tag, at, package, maps);
        let back = match front {
            Some(f) if self.pixels.front().as_ref() != Some(&f) => {
                let from = self.picture_package(&f.0, f.1);
                self.picture_copy_put_back((&f.0, f.1, f.2), from.as_deref())
            }
            _ => Ok(()),
        };
        let saved = saved?;
        back.map(|()| saved)
    }

    /// [`App::save_picture`] once the full size is open, in front or not.
    fn save_whole(&mut self, tag: &str, at: LayerId, package: Option<&str>, maps: Option<Maps>) -> Result<(String, String), String> {
        // A package's own picture is its item, not a patch on another's.
        if at == LayerId::default()
            && let Some(own) = self.own_picture_of(tag).filter(|own| package.is_none_or(|p| p == own.package))
        {
            self.write_own_picture(&own)?;
            return Ok((own.package, own.item));
        }
        let pkg = self.picture_target(package)?;
        let maps = maps.unwrap_or_else(|| self.picture_maps(tag, &pkg));
        let (to, there) = self.picture_goes(tag, at.image, &pkg, &maps)?;
        let size = self.asked_size(tag, at.image);
        let (doc, _) = self.pixels.find(tag, at, 0).ok_or("no picture is open")?;
        let mut files = doc.files_of(&to.home.name, tag)?;
        let mut flat = kept(doc).ok_or("the picture could not be drawn")?;
        let (_, bytes) = files.first_mut().ok_or("no picture to save")?;
        if let Some((w, h)) = size.filter(|s| *s != (flat.width(), flat.height())) {
            let apart = doc.picture().is_apart();
            let (_, rgba) = resample_part(&flat, flat.bounds(), (w, h), apart).map_err(|e| e.to_string())?;
            *bytes = encode_png(w, h, &rgba).map_err(|e| e.to_string())?;
            flat = Canvas::from_rgba(w, h, &rgba).map_err(|e| e.to_string())?;
        }
        // What was read before what is there: it is the one that is open.
        let from: Vec<PictureHome> = self.picture_home_of(tag, at).into_iter().chain(there).collect();
        let beside = self.patch_files(tag, at, &from, &to, &flat)?;
        let id = self.put_picture(&pkg, tag, at.image, &maps, &files, beside)?;
        self.copies_saved(tag, at);
        self.picture_now_kept(tag, at.image);
        self.pixels.homes.insert((tag.to_owned(), at), to);
        Ok((pkg, id))
    }

    /// Image `image` of `tag` is in a package as it is: with no other of its
    /// images changed, the whole bitmap is, and nothing of it is unsaved.
    fn picture_now_kept(&mut self, tag: &str, image: u32) {
        let Some(open) = self.textures.open.values().find(|o| tag_text(&o.name) == tag) else { return };
        let changed = |info: &super::textures::ImageInfo| {
            info.added.is_some()
                || self.textures.wanted(open.tag, info.index).is_some_and(|_| self.textures.reshaped(open.tag))
                || info.layers.iter().any(|l| open.bitmap.layer(*l).is_some_and(bitmap_edit::Layer::is_edited))
        };
        if open.grown() || open.images.iter().any(|info| info.index != image as usize && changed(info)) {
            return;
        }
        let (id, stamp) = (open.tag, self.textures.stamp(open));
        self.textures.kept.insert(id, stamp);
    }

    /// The package that a picture is saved in, there to be written:
    /// `package`, or the write target.
    pub(super) fn picture_target(&self, package: Option<&str>) -> Result<String, String> {
        let pkg = self.patch_package(package);
        if pkg == super::patch_store::SCRATCH {
            super::package_doc::ensure_unsorted(&self.data_root()).map_err(|e| e.to_string())?;
        }
        Ok(pkg)
    }

    /// What image `image` of `tag` is, when it is not one flat picture.
    fn not_flat(&self, tag: &str, image: u32) -> Option<&'static str> {
        let open = self.textures.open.values().find(|o| tag_text(&o.name) == tag)?;
        kind_words(&open.images.get(image as usize)?.kind)
    }

    /// The size asked for image `image` of `tag`, which its save writes.
    fn asked_size(&self, tag: &str, image: u32) -> Option<(u32, u32)> {
        let open = self.textures.open.values().find(|o| tag_text(&o.name) == tag)?;
        let r = self.textures.wanted(open.tag, image as usize)?;
        Some((r.width, r.height))
    }

    /// Write `files` (the flattened PNG first) into `package` and have one
    /// `raw` patch put it in image `image` of `tag`, in `maps`, with what
    /// goes `beside` it. The patch updates the one of the same tag, image and
    /// maps. Answers the patch's id.
    pub(super) fn put_picture(
        &mut self,
        package: &str,
        tag: &str,
        image: u32,
        maps: &Maps,
        files: &[(String, Vec<u8>)],
        beside: Files,
    ) -> Result<String, String> {
        let source = files.first().ok_or("no picture to save")?.0.clone();
        let dir = package_dir(&self.data_root(), package).map_err(|e| format!("{e:?}"))?;
        write_files(&dir, files)?;
        write_files(&dir, &beside.write)?;
        let inputs = beside.inputs;
        let name = px::name_of(tag);
        let label = if image == 0 { format!("{name} painted") } else { format!("{name} image {image} painted") };
        let mut id = String::new();
        self.patches_edit(package, |list| {
            let same = list.iter_mut().find(|p| {
                p.tag == tag && p.maps == *maps && p.raw.as_ref().is_some_and(|r| r.image.unwrap_or(0) == image)
            });
            match same {
                Some(p) => {
                    id = p.id.clone();
                    if let Some(r) = p.raw.as_mut() {
                        // What it is kept as stays until something else is
                        // asked for.
                        let stays = r.source == source;
                        r.source = source.clone();
                        let said = r.inputs.iter().find(|f| stays && f.ends_with(SUFFIX) && !beside.gone.contains(f)).cloned();
                        let said = said.filter(|_| !inputs.iter().any(|f| f.ends_with(SUFFIX)));
                        r.inputs = said.into_iter().chain(inputs.iter().cloned()).collect();
                    }
                }
                None => {
                    id = patches::next_id(list);
                    list.push(Patch {
                        id: id.clone(),
                        label: Some(label.clone()),
                        tag: tag.to_owned(),
                        maps: maps.clone(),
                        on: true,
                        block: Vec::new(),
                        set: Vec::new(),
                        raw: Some(RawOp {
                            image: Some(image),
                            source: source.clone(),
                            inputs: inputs.clone(),
                            was: None,
                        }),
                        new: None,
                        take: None,
                    });
                }
            }
            Ok(())
        })?;
        // Once the patch names them no more: a package that names a file it
        // does not have cannot be read.
        for file in &beside.gone {
            match hostfs::remove_file(dir.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{file}: {e}")),
                _ => {}
            }
        }
        Ok(id)
    }

    /// Save every edited picture into package `id`: the documents with their
    /// layers, and the bitmaps another tool painted as they are. What a
    /// package cannot hold is in the second list, by name.
    pub(crate) fn save_pictures(&mut self, id: &str) -> (Vec<String>, Vec<String>) {
        let (mut held, mut missed) = (Vec::new(), Vec::new());
        let mut done = Vec::new();
        let tags: Vec<String> = self.pixels.unsaved().map(str::to_owned).collect();
        // One that another package adds is saved on its own page.
        let theirs = |tag: &String| self.own_picture_of(tag).is_some_and(|own| own.package != id);
        let tags: Vec<String> = tags.into_iter().filter(|tag| !theirs(tag)).collect();
        for tag in tags {
            for at in self.pixels.edited_of(&tag) {
                if self.not_flat(&tag, at.image).is_some() {
                    // Said below, with the map's copy of it.
                    continue;
                }
                match self.save_picture(&tag, at, Some(id), None) {
                    Ok(_) => held.push(px::name_of(&tag)),
                    Err(e) => missed.push(e),
                }
                done.push((tag.clone(), at));
            }
        }
        for tag in self.textures.not_kept() {
            let Some(open) = self.textures.open.get(&tag) else { continue };
            let (key, name) = (tag_text(&open.name), px::name_of(&open.name));
            let stamp = self.textures.stamp(open);
            let mut whole = true;
            if open.grown() {
                missed.push(format!("the pictures added to {name}: a package holds the ones it had"));
                whole = false;
            }
            let mut to_save = Vec::new();
            for info in &open.images {
                let asked = self.textures.wanted(tag, info.index).filter(|_| self.textures.reshaped(tag));
                let painted = info.layers.iter().any(|l| open.bitmap.layer(*l).is_some_and(bitmap_edit::Layer::is_edited));
                if info.added.is_some() || !painted && asked.is_none() {
                    continue;
                }
                if let Some(kind) = kind_words(&info.kind) {
                    missed.push(format!("{name}, which is {kind}: a package holds flat pictures only"));
                    whole = false;
                    continue;
                }
                to_save.push(info.index);
            }
            for image in to_save {
                let at = LayerId::new(image as u32, 0, 0);
                if done.contains(&(key.clone(), at)) {
                    continue;
                }
                let layers = self.pixels.find(&key, at, 0).is_some();
                let saved = if layers {
                    self.save_picture(&key, at, Some(id), None).map(drop)
                } else {
                    self.save_bitmap_to_package(tag, image, Some(id)).map(drop)
                };
                match saved {
                    Ok(()) => held.push(name.clone()),
                    Err(e) => {
                        missed.push(e);
                        whole = false;
                    }
                }
            }
            if whole {
                self.textures.kept.insert(tag, stamp);
            }
        }
        held.sort_unstable();
        held.dedup();
        (held, missed)
    }
}

/// Writes `files`, each at its path under `dir`.
pub(super) fn write_files(dir: &std::path::Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    for (rel, bytes) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            hostfs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        content::store::write_atomic(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// The layer that a stroke on a smaller copy goes into when none is picked.
const PAINTED: &str = "Painted";
/// The layer another tool's paint goes into when there are layers already.
pub(super) const ELSEWHERE: &str = "From another tool";

/// What an image of kind `kind` is, when it is not one flat picture.
pub(super) fn kind_words(kind: &str) -> Option<&'static str> {
    match kind {
        "D2" => None,
        "Cube" => Some("a cube of six sides"),
        _ => Some("a stack of slices"),
    }
}

/// What another tool painted in `r` of the map's copy, `seen` before and
/// `flat` now, on the larger or smaller picture `shown`: the pixels of it
/// that are over one that changed, and the others as they are.
fn painted_larger(shown: &Canvas, flat: &Canvas, seen: &Canvas, r: Rect) -> (Rect, Vec<u8>) {
    let along = |at: u32, from: u32, to: u32| (u64::from(at) * u64::from(to) / u64::from(from)) as u32;
    let (w, h) = (shown.width(), shown.height());
    let (x, y) = (along(r.x, flat.width(), w), along(r.y, flat.height(), h));
    let until = |at: u32, from: u32, to: u32| (u64::from(at) * u64::from(to)).div_ceil(u64::from(from)) as u32;
    let to = Rect::new(x, y, until(r.right(), flat.width(), w) - x, until(r.bottom(), flat.height(), h) - y);
    let (to, mut rgba) = shown.read_rect(to);
    for (n, texel) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (to.x + n as u32 % to.w, to.y + n as u32 / to.w);
        let (x, y) = (along(x, w, flat.width()), along(y, h, flat.height()));
        let now = flat.pixel(x, y);
        if now != seen.pixel(x, y) {
            texel.copy_from_slice(&now);
        }
    }
    (to, rgba)
}

fn same_size(doc: &Doc, c: &Canvas) -> bool {
    (doc.width(), doc.height()) == (c.width(), c.height())
}
