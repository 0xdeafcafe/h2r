//! The fonts of the open disc in the browser (docs/apps/studio/fonts.md, "In
//! the browser"), under the native build's names (`app/font_edit.rs`). They
//! are read one at a time while the Fonts page shows, the one that is asked
//! for first. A font file of the visitor's own is handed over whole. Save
//! gives the visitor the edited file: a package holds no fonts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use h2_web::scenario::maps_path;

use super::App;
use super::art_reads::READING;
use super::font_edit::{FontEdit, Listed, NO_SOURCE, OpenFont, Origin, table_lines, with_slots};
use super::shell::LinkPage;
use crate::web::start::{Ask, Disc};

/// The place of a disc's fonts among its files (`Disc::fonts`).
const FONTS: &str = "fonts/";
/// The file that numbers them.
const TABLE: &str = "font_table.txt";
/// The endings of the fonts of other programs, which characters are made
/// from.
const FACES: [&str; 2] = [".ttf", ".otf"];

/// What the page has of the fonts.
#[derive(Default)]
pub(super) struct Here {
    /// The disc the rest is of (`Start::discs`), while a map of it is open.
    of: Option<u32>,
    /// Its fonts, and their sizes.
    files: Vec<(String, u64)>,
    /// The lines of [`TABLE`], once they are read.
    table: Option<Vec<String>>,
    read: BTreeMap<String, Result<Vec<u8>, String>>,
    /// The font to read before the others.
    next: Option<String>,
    /// The font to open once it is read.
    opens: Option<String>,
    /// The font that was asked for over changes that are not saved, and the
    /// edit they were at: asked for again, they go.
    drops: Option<(String, u64)>,
    /// The font file of the visitor's own.
    file: Option<(String, Vec<u8>)>,
    /// The TTF or OTF characters are made from.
    face: Option<(String, Vec<u8>)>,
}

impl Here {
    /// The font to read now.
    fn wants(&self) -> Option<&(String, u64)> {
        let left = |f: &&(String, u64)| !self.read.contains_key(&f.0);
        let asked = self.next.as_ref().and_then(|name| self.files.iter().filter(left).find(|f| f.0 == *name));
        asked.or_else(|| self.files.iter().find(left))
    }
}

/// The name of a font in the list of a disc's.
fn short(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn has_fonts(disc: &Disc) -> bool {
    fonts_of(disc).next().is_some()
}

fn fonts_of(disc: &Disc) -> impl Iterator<Item = (String, u64)> {
    disc.fonts.iter().map(|(name, size)| (short(name).to_owned(), *size)).filter(|(name, _)| !name.to_ascii_lowercase().ends_with(".txt"))
}

impl FontEdit {
    /// List the fonts of `origin` (none: no list).
    pub fn set_origin(&mut self, origin: Option<Origin>) {
        self.list = match &origin {
            Some(Origin::File(_)) => Ok(self.here.file.iter().map(|(name, b)| Listed { name: name.clone(), bytes: b.len() as u64, slots: Vec::new() }).collect()),
            Some(_) => Ok(with_slots(self.here.table.as_deref().unwrap_or_default(), self.here.files.clone())),
            None => Err(NO_SOURCE.into()),
        };
        self.origin = origin;
    }

    /// The bytes of font `name` of the origin, once they are read.
    pub fn bytes(&self, name: &str) -> Result<Vec<u8>, String> {
        if let Some(Origin::File(_)) = &self.origin {
            return self.here.file.as_ref().filter(|(n, _)| n == name).map(|(_, b)| b.clone()).ok_or_else(|| format!("no font {name:?} here"));
        }
        self.here.read.get(name).cloned().unwrap_or_else(|| Err(READING.to_owned()))
    }

    /// Whether [`Self::bytes`] has them, or why they do not come. The game's
    /// table is read first: it says which font the page starts on.
    pub fn has(&self, name: &str) -> bool {
        matches!(self.origin, Some(Origin::File(_))) || self.here.table.is_some() && self.here.read.contains_key(name)
    }

    /// Font `name` is the next to be read.
    pub fn want(&mut self, name: &str) {
        self.here.next = Some(name.to_owned());
    }

    /// The name of the TTF or OTF that was picked.
    pub fn face(&self) -> Option<&str> {
        self.here.face.as_ref().map(|(name, _)| name.as_str())
    }

    /// What it holds.
    pub fn face_bytes(&self) -> Option<Vec<u8>> {
        self.here.face.as_ref().map(|(_, bytes)| bytes.clone())
    }
}

impl App {
    /// The disc's fonts, while there is a map open to read them beside.
    fn disc_of_fonts(&self) -> Option<&Disc> {
        self.start.disc.as_ref().filter(|disc| self.start.bytes.is_some() && has_fonts(disc))
    }

    /// Follow the open disc, unless a file of the visitor's own is shown, and
    /// read what is not here yet of its fonts, one a frame. The Fonts page
    /// calls it while it shows.
    pub fn sync_fonts(&mut self) {
        let of = self.disc_of_fonts().map(|_| self.start.discs);
        if self.font_edit.here.of != of {
            let files = self.disc_of_fonts().map(|d| fonts_of(d).collect()).unwrap_or_default();
            let here = &mut self.font_edit.here;
            (here.of, here.files, here.table, here.opens) = (of, files, None, None);
            here.read.clear();
            if !self.font_edit.pinned {
                self.font_edit.set_origin(None);
            }
        }
        if self.font_edit.pinned {
            return;
        }
        let want = self.disc_of_fonts().map(|d| Origin::Disc(PathBuf::from(&d.name)));
        if want != self.font_edit.origin {
            self.font_edit.set_origin(want);
        }
        if let Some(disc) = of {
            self.read_a_font(disc);
        }
        let here = &mut self.font_edit.here;
        if let Some(name) = here.opens.take_if(|name| here.read.contains_key(name)) {
            self.font_opened(&name);
        }
    }

    /// The table, or the next font that is not here.
    fn read_a_font(&mut self, disc: u32) {
        let here = &self.font_edit.here;
        let name = match (&here.table, here.wants()) {
            (None, _) => TABLE.to_owned(),
            (_, Some((name, _))) => name.clone(),
            (_, None) => return,
        };
        crate::perf::keep_drawing("a disc's fonts");
        let full = format!("{FONTS}{name}");
        let found = self.start.bytes.as_ref().and_then(|b| b.named(&full)).map(str::to_owned);
        let at = self.start.disc.as_ref().and_then(|d| d.fonts.iter().position(|(n, _)| short(n) == name)).unwrap_or_default();
        let got = match found {
            None => Err(format!("{full} is not on the disc")),
            Some(found) => {
                let path = maps_path(&found);
                self.disc().read(("a font", u64::from(disc) << 32 | at as u64), || hostfs::read(&path).map_err(|e| format!("{full}: {e}")))
            }
        };
        if matches!(&got, Err(why) if why == READING) {
            return;
        }
        if name == TABLE {
            self.font_edit.here.table = Some(got.map(|b| table_lines(&b)).unwrap_or_default());
            let origin = self.font_edit.origin.clone();
            return self.font_edit.set_origin(origin);
        }
        let got = got.and_then(|bytes| match font::Font::parse(&bytes) {
            Ok(_) => Ok(bytes),
            Err(why) => Err(format!("{name}: {why}")),
        });
        self.font_edit.here.read.insert(name, got);
    }

    /// [`super::Action::OpenFont`]: at once, or as soon as it is read. Changes
    /// that are not saved are dropped the second time it is asked for.
    pub(super) fn font_open(&mut self, name: &str) {
        if self.font_switch_drops(name) {
            let at = (name.to_owned(), self.font_edit.open.as_ref().map_or(0, |o| o.rev));
            if self.font_edit.here.drops.as_ref() != Some(&at) {
                self.font_edit.here.drops = Some(at);
                let open = self.font_edit.open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                self.font_edit.status = Some(Err(format!("{open} has changes that are not saved. Press {name} again to drop them, or save it first")));
                return;
            }
        }
        if self.font_edit.has(name) {
            return self.font_opened(name);
        }
        self.font_edit.want(name);
        self.font_edit.here.opens = Some(name.to_owned());
        self.font_edit.status = Some(Ok(format!("Reading {name}")));
    }

    fn font_opened(&mut self, name: &str) {
        let here = &mut self.font_edit.here;
        (here.drops, here.opens) = (None, None);
        let done = self.font_edit.open_font(name, true).map(|()| format!("{name} open"));
        self.font_edit.status = Some(done);
    }

    /// The Fonts page is in front.
    pub(crate) fn fonts_in_front(&self) -> bool {
        self.front_page() == super::shell::Page::Link(LinkPage::Fonts)
    }

    /// Why Save on the Fonts page is off, if it is.
    pub fn font_save_off(&self) -> Option<&'static str> {
        self.font_edit.open.is_none().then_some("No font is open")
    }

    /// Give the visitor the open font as it is, under its own name.
    pub fn save_font_draft(&mut self) -> Result<(), String> {
        let font = self.font_edit.open.as_mut().ok_or("no font is open")?;
        let (name, bytes) = (font.name.clone(), font.bytes.clone());
        font.wrote(Path::new(&name));
        self.info(format!("Your browser downloads {name}"));
        self.start.ask(Ask::Download { name, bytes });
        Ok(())
    }

    /// The picker of one of the game's font files, whose names have no
    /// ending.
    pub(crate) fn pick_font(&mut self) {
        self.start.ask(Ask::Text(""));
    }

    /// The picker of a TTF or OTF.
    pub(crate) fn pick_face(&mut self) {
        self.start.ask(Ask::Text(".ttf,.otf"));
    }

    /// Whether the file `name` that holds `bytes` is a font: the game's, or
    /// one that characters are made from.
    pub(crate) fn takes_font(name: &str, bytes: &[u8]) -> bool {
        is_face(name) || font::Font::parse(bytes).is_ok()
    }

    /// Such a file was picked or dropped.
    pub(crate) fn font_came(&mut self, name: &str, bytes: Vec<u8>) {
        self.open_tool_page(LinkPage::Fonts);
        let fe = &mut self.font_edit;
        if is_face(name) {
            fe.status = Some(Ok(format!("{name} is picked: Import makes characters from it")));
            fe.here.face = Some((name.to_owned(), bytes));
            return;
        }
        let origin = Origin::File(PathBuf::from(name));
        // Picked again, the file can hold something else.
        fe.open.take_if(|o: &mut OpenFont| o.origin == origin && !o.unsaved());
        fe.here.file = Some((name.to_owned(), bytes));
        fe.set_origin(Some(origin));
        fe.pinned = true;
        self.font_open(name);
    }
}

fn is_face(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    FACES.iter().any(|end| name.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(read: &[&str], next: Option<&str>) -> Here {
        Here {
            files: ["a-8", "b-9", "c-10"].map(|n| (n.to_owned(), 1)).to_vec(),
            read: read.iter().map(|n| ((*n).to_owned(), Ok(Vec::new()))).collect(),
            next: next.map(str::to_owned),
            ..Here::default()
        }
    }

    #[test]
    fn the_font_that_is_asked_for_is_read_before_the_others() {
        let name = |h: Here| h.wants().map(|f| f.0.clone());
        assert_eq!(name(here(&[], None)).as_deref(), Some("a-8"));
        assert_eq!(name(here(&[], Some("c-10"))).as_deref(), Some("c-10"));
        assert_eq!(name(here(&["a-8", "c-10"], Some("c-10"))).as_deref(), Some("b-9"), "it is here");
        assert_eq!(name(here(&["a-8", "b-9", "c-10"], None)), None);
    }

    #[test]
    fn a_disc_lists_its_fonts_without_the_table() {
        let disc = Disc { fonts: vec![("fonts/font_table.txt".into(), 90), ("fonts/conduit-13".into(), 7)], ..Disc::default() };
        assert_eq!(fonts_of(&disc).collect::<Vec<_>>(), [("conduit-13".to_owned(), 7)]);
        assert!(!has_fonts(&Disc::default()));
    }

    #[test]
    fn a_ttf_is_a_font_and_a_picture_is_none() {
        assert!(App::takes_font("Mine.TTF", &[]));
        assert!(!App::takes_font("mine.png", b"\x89PNG"));
    }

    #[test]
    fn a_font_file_opens_from_its_bytes() {
        let mut fe = FontEdit::default();
        fe.here.file = Some(("mine".into(), vec![1, 2]));
        fe.set_origin(Some(Origin::File("mine".into())));
        assert!(fe.has("mine"));
        assert_eq!(fe.bytes("mine"), Ok(vec![1, 2]));
        assert_eq!(fe.list.as_ref().map(|l| l[0].bytes), Ok(2));
        assert!(fe.bytes("other").is_err());
        assert!(!FontEdit::default().has("conduit-13"), "no table yet");
    }
}
