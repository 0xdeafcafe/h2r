//! A person's own sets of colours, and the gradients they keep, in the
//! package edits go to:
//! `sources/colours.json`, so whoever has the package has its colours.
//!
//! A colour is its three numbers as the screen shows them, so it comes back
//! to the bit. The game's sets are never in this file.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use key_curves::Ease;
use serde::{Deserialize, Serialize};

use crate::app::{App, package_doc, sound_replace};
use crate::ui::kit::colour::swatches::{KeptGradient, Set, Source, Swatch};
use crate::ui::kit::colour::{Clip, ClipStop, Colour, Kept as Numbers};

/// Colours in one set, at most, and gradients.
const MOST: usize = 256;
/// Stops a gradient can have.
const STOPS: usize = 64;
/// The first set of one's own.
const YOURS: &str = "Yours";

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

/// A swatch as a file has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    /// Red, green and blue as the screen shows them, 0 to 1.
    pub colour: [f32; 3],
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub strength: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub alpha: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl From<&Swatch> for Kept {
    fn from(s: &Swatch) -> Self {
        Kept { colour: s.colour.shown, strength: s.colour.strength, alpha: s.colour.alpha, name: s.name.clone() }
    }
}

impl Kept {
    /// A file can be written by hand: every number is brought to its range.
    pub(super) fn swatch(&self) -> Swatch {
        let share = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let strength = if self.strength.is_finite() { self.strength.max(1.0) } else { 1.0 };
        Swatch { colour: Colour { shown: self.colour.map(share), strength, alpha: share(self.alpha) }, name: self.name.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OwnSet {
    id: String,
    name: String,
    #[serde(default)]
    colours: Vec<Kept>,
}

/// A gradient as a file has it: its stops along 0 to 1, in the numbers they
/// were kept in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OwnGradient {
    id: String,
    name: String,
    /// The numbers are linear light, not what the screen shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    linear: bool,
    stops: Vec<OwnStop>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OwnStop {
    at: f64,
    colour: [f32; 4],
    #[serde(default)]
    ease: Ease,
    /// Where half way to the next stop is, when it was pulled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    half: Option<f64>,
}

impl OwnGradient {
    /// `None` for one with no stops. A file can be written by hand: every
    /// number is brought to its range.
    fn kept(&self) -> Option<KeptGradient> {
        let share = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let number = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let stop = |s: &OwnStop| ClipStop { at: share(s.at), colour: s.colour.map(number), ease: s.ease, half: s.half.map(share) };
        let mut stops: Vec<ClipStop> = self.stops.iter().take(STOPS).map(stop).collect();
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        stops.dedup_by(|b, a| b.at == a.at);
        let kept = if self.linear { Numbers::Light } else { Numbers::Screen };
        (!stops.is_empty()).then(|| KeptGradient { key: self.id.clone(), name: self.name.clone(), clip: Clip { kept, stops } })
    }
}

/// `base`, or with a number after it when it is taken.
fn free(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if taken(base) { (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap_or_default() } else { base.to_owned() }
}

/// The file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Book {
    #[serde(default)]
    sets: Vec<OwnSet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gradients: Vec<OwnGradient>,
}

impl Book {
    pub fn read(file: &Path) -> Result<Book, String> {
        match std::fs::read(file) {
            Ok(text) => serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        }
    }

    pub fn sets(&self) -> Vec<Set> {
        self.sets
            .iter()
            .map(|s| Set { key: s.id.clone(), name: s.name.clone(), source: Source::Own, swatches: s.colours.iter().map(Kept::swatch).collect() })
            .collect()
    }

    fn set(&mut self, id: &str) -> Result<&mut OwnSet, String> {
        self.sets.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("there is no set of colours {id:?}"))
    }

    /// A new set. Answers its id. A name that is taken gets a number.
    pub fn make(&mut self, name: &str, swatches: &[Swatch]) -> String {
        let name = free(if name.trim().is_empty() { "Colours" } else { name.trim() }, |n| self.sets.iter().any(|s| s.name == n));
        let id = (1..).map(|n| format!("set-{n}")).find(|id| self.sets.iter().all(|s| s.id != *id)).unwrap_or_default();
        self.sets.push(OwnSet { id: id.clone(), name, colours: swatches.iter().take(MOST).map(Kept::from).collect() });
        id
    }

    /// Puts a colour in the first set, which is made if there is none.
    pub fn keep(&mut self, swatch: &Swatch) -> Result<(), String> {
        match self.sets.first().map(|s| s.id.clone()) {
            Some(id) => self.put(&id, swatch),
            None => {
                self.make(YOURS, std::slice::from_ref(swatch));
                Ok(())
            }
        }
    }

    pub fn gradients(&self) -> Vec<KeptGradient> {
        self.gradients.iter().filter_map(OwnGradient::kept).collect()
    }

    /// Keeps a gradient and answers its id.
    pub fn keep_gradient(&mut self, name: &str, clip: &Clip) -> Result<String, String> {
        if self.gradients.len() >= MOST {
            return Err(format!("there are {MOST} gradients: delete one first"));
        }
        if clip.stops.len() > STOPS {
            return Err(format!("it has {} stops, and one that is kept has {STOPS} at most", clip.stops.len()));
        }
        let name = free(if name.trim().is_empty() { "Gradient" } else { name.trim() }, |n| self.gradients.iter().any(|g| g.name == n));
        let id = (1..).map(|n| format!("gradient-{n}")).find(|id| self.gradients.iter().all(|g| g.id != *id)).unwrap_or_default();
        let stops = clip.stops.iter().map(|s| OwnStop { at: s.at, colour: s.colour, ease: s.ease, half: s.half }).collect();
        self.gradients.push(OwnGradient { id: id.clone(), name, linear: clip.kept == Numbers::Light, stops });
        Ok(id)
    }

    pub fn rename_gradient(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a gradient has to have a name".into());
        }
        if self.gradients.iter().any(|g| g.id != id && g.name == name) {
            return Err(format!("another gradient is called {name}"));
        }
        let to = self.gradients.iter_mut().find(|g| g.id == id).ok_or_else(|| format!("there is no gradient {id:?}"))?;
        name.clone_into(&mut to.name);
        Ok(())
    }

    pub fn drop_gradient(&mut self, id: &str) -> Result<(), String> {
        let before = self.gradients.len();
        self.gradients.retain(|g| g.id != id);
        if self.gradients.len() == before { Err(format!("there is no gradient {id:?}")) } else { Ok(()) }
    }

    /// Puts a colour at the end of a set, once.
    pub fn put(&mut self, id: &str, swatch: &Swatch) -> Result<(), String> {
        let set = self.set(id)?;
        if set.colours.iter().any(|k| k.swatch().colour == swatch.colour) {
            return Ok(());
        }
        if set.colours.len() >= MOST {
            return Err(format!("{} has {MOST} colours: make another set", set.name));
        }
        set.colours.push(swatch.into());
        Ok(())
    }

    pub fn take(&mut self, id: &str, n: usize) -> Result<(), String> {
        let set = self.set(id)?;
        if n >= set.colours.len() {
            return Err(format!("{} has no colour {}", set.name, n + 1));
        }
        set.colours.remove(n);
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a set has to have a name".into());
        }
        if self.sets.iter().any(|s| s.id != id && s.name == name) {
            return Err(format!("another set is called {name}"));
        }
        name.clone_into(&mut self.set(id)?.name);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.set(id)?;
        self.sets.retain(|s| s.id != id);
        Ok(())
    }
}

/// When a file was written, and its size.
type Stamp = Option<(SystemTime, u64)>;

/// The file that is read, read again when it is another or was written.
#[derive(Default)]
pub(super) struct Open {
    file: PathBuf,
    stamp: Stamp,
    book: Book,
    /// Why it does not read. Nothing is written over such a file.
    unread: Option<String>,
    /// What was said of it last.
    said: String,
}

fn stamp(file: &Path) -> Stamp {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Where the open package's sets are; `None` while it is not there.
fn file(app: &App) -> Option<PathBuf> {
    let data = app.data_root();
    let dir = match app.opened_package() {
        Some(name) => content::store::maps_dir(&data).join(name),
        None => package_doc::local_dir(&data, &app.write_target_name()).ok()?,
    };
    Some(dir.join("sources").join("colours.json"))
}

impl Open {
    /// Whether `why` was not the last thing said.
    pub fn is_news(&mut self, why: &str) -> bool {
        let news = self.said != why;
        why.clone_into(&mut self.said);
        news
    }

    fn look(&mut self, file: PathBuf) {
        let now = stamp(&file);
        if self.file == file && self.stamp == now {
            return;
        }
        (self.book, self.unread) = match Book::read(&file) {
            Ok(book) => (book, None),
            Err(why) => (Book::default(), Some(why)),
        };
        if self.unread.is_none() {
            self.said.clear();
        }
        (self.file, self.stamp) = (file, now);
    }

    fn change<R>(&mut self, change: impl FnOnce(&mut Book) -> Result<R, String>) -> Result<R, String> {
        if let Some(why) = &self.unread {
            return Err(format!("{why}. Mend the file or take it away"));
        }
        let mut book = self.book.clone();
        let out = change(&mut book)?;
        if book != self.book {
            let text = serde_json::to_vec_pretty(&book).map_err(|e| e.to_string())?;
            if let Some(dir) = self.file.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            content::store::write_atomic(&self.file, &text).map_err(|e| format!("{}: {e}", self.file.display()))?;
            (self.book, self.stamp) = (book, stamp(&self.file));
        }
        Ok(out)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The open package's own sets of colours, or why its file does not read.
    pub(crate) fn own_colours(&mut self) -> Result<Vec<Set>, String> {
        let Some(file) = file(self) else { return Ok(Vec::new()) };
        let own = &mut self.colours.own;
        own.look(file);
        match &own.unread {
            Some(why) => Err(why.clone()),
            None => Ok(own.book.sets()),
        }
    }

    /// The gradients the open package keeps. A file that does not read has
    /// been told of with its sets.
    pub(crate) fn own_gradients(&mut self) -> Vec<KeptGradient> {
        let Some(file) = file(self) else { return Vec::new() };
        self.colours.own.look(file);
        self.colours.own.book.gradients()
    }

    /// Changes them. The first change makes the package that edits go to,
    /// as any first edit does.
    fn own_colours_change<R>(&mut self, change: impl FnOnce(&mut Book) -> Result<R, String>) -> Result<R, String> {
        if self.opened_package().is_none() {
            sound_replace::package_dir_in(&self.data_root(), &self.write_target_name())?;
        }
        let file = file(self).ok_or("there is no package to keep the colours in")?;
        self.colours.own.look(file);
        self.colours.own.change(change)
    }

    /// Makes a set and answers its id.
    pub(crate) fn colours_make(&mut self, name: &str, swatches: &[Swatch]) -> Result<String, String> {
        self.own_colours_change(|book| Ok(book.make(name, swatches)))
    }

    /// Puts a colour with one's own, in the first set there is.
    pub(crate) fn colours_keep(&mut self, colour: Colour) -> Result<(), String> {
        self.own_colours_change(|book| book.keep(&Swatch { colour, name: String::new() }))
    }

    /// Keeps a gradient and answers its id.
    pub(crate) fn gradient_keep(&mut self, name: &str, clip: &Clip) -> Result<String, String> {
        self.own_colours_change(|book| book.keep_gradient(name, clip))
    }

    pub(crate) fn gradient_rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        self.own_colours_change(|book| book.rename_gradient(id, name))
    }

    pub(crate) fn gradient_drop(&mut self, id: &str) -> Result<(), String> {
        self.own_colours_change(|book| book.drop_gradient(id))
    }

    pub(crate) fn colours_put(&mut self, set: &str, swatch: &Swatch) -> Result<(), String> {
        self.own_colours_change(|book| book.put(set, swatch))
    }

    pub(crate) fn colours_take(&mut self, set: &str, n: usize) -> Result<(), String> {
        self.own_colours_change(|book| book.take(set, n))
    }

    pub(crate) fn colours_rename(&mut self, set: &str, name: &str) -> Result<(), String> {
        self.own_colours_change(|book| book.rename(set, name))
    }

    pub(crate) fn colours_remove(&mut self, set: &str) -> Result<(), String> {
        self.own_colours_change(|book| book.remove(set))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swatch(shown: [f32; 3], strength: f32, name: &str) -> Swatch {
        Swatch { colour: Colour { shown, strength, alpha: 1.0 }, name: name.into() }
    }

    #[test]
    fn a_set_comes_back_from_its_file_to_the_bit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sources/colours.json");
        let mut own = Open::default();
        own.look(file.clone());
        let warm = swatch([0.123_456_79, 0.7, 1.0 / 3.0], 6.5, "Lamp");
        let id = own.change(|b| Ok(b.make("Dusk", &[warm.clone()]))).unwrap();
        let mut again = Open::default();
        again.look(file);
        let sets = again.book.sets();
        assert_eq!((sets[0].key.as_str(), sets[0].name.as_str(), sets[0].source), (id.as_str(), "Dusk", Source::Own));
        assert_eq!(sets[0].swatches, [warm]);
    }

    #[test]
    fn names_are_told_apart_and_a_colour_is_in_a_set_once() {
        let mut book = Book::default();
        let a = book.make("Dusk", &[]);
        let b = book.make(" Dusk ", &[]);
        assert_eq!(book.sets().iter().map(|s| s.name.clone()).collect::<Vec<_>>(), ["Dusk", "Dusk 2"]);
        assert!(book.rename(&b, "Dusk").unwrap_err().contains("Dusk"));
        book.put(&a, &swatch([1.0, 0.0, 0.0], 1.0, "")).unwrap();
        book.put(&a, &swatch([1.0, 0.0, 0.0], 1.0, "again")).unwrap();
        assert_eq!(book.sets()[0].swatches.len(), 1);
        assert!(book.take(&a, 1).is_err());
        book.take(&a, 0).unwrap();
        book.remove(&a).unwrap();
        assert!(book.put(&a, &swatch([0.0; 3], 1.0, "")).is_err());
        assert_eq!(book.make("New", &[]), "set-1", "an id is used again once it is free");
    }

    #[test]
    fn a_colour_kept_goes_in_the_first_set_or_makes_it() {
        let mut book = Book::default();
        book.keep(&swatch([1.0, 0.0, 0.0], 1.0, "")).unwrap();
        book.make("Dusk", &[]);
        book.keep(&swatch([0.0, 1.0, 0.0], 1.0, "")).unwrap();
        let sets: Vec<_> = book.sets().iter().map(|s| (s.name.clone(), s.swatches.len())).collect();
        assert_eq!(sets, [("Yours".to_owned(), 2), ("Dusk".to_owned(), 0)]);
    }

    #[test]
    fn a_gradient_comes_back_to_the_bit_and_one_by_hand_is_mended() {
        let stop = |at, v: f32, half| ClipStop { at, colour: [v, v * 0.5, 7.5, 0.25], ease: Ease::EaseIn, half };
        let clip = Clip { kept: Numbers::Light, stops: vec![stop(0.0, 0.123_456_79, Some(0.31)), stop(1.0 / 3.0, 1.5, None)] };
        let mut book = Book::default();
        let id = book.keep_gradient("Dawn", &clip).unwrap();
        assert_eq!(book.keep_gradient("Dawn", &clip).unwrap(), "gradient-2");
        let again: Book = serde_json::from_slice(&serde_json::to_vec(&book).unwrap()).unwrap();
        assert_eq!(again, book);
        assert_eq!(again.gradients()[0], KeptGradient { key: id.clone(), name: "Dawn".into(), clip });
        assert_eq!(again.gradients()[1].name, "Dawn 2");
        assert!(book.rename_gradient(&id, "Dawn 2").is_err());
        book.drop_gradient(&id).unwrap();
        assert!(book.drop_gradient(&id).is_err());

        let by_hand = r#"{"gradients":[{"id":"a","name":"A","stops":[{"at":4,"colour":[1,1,1,1]},{"at":0,"colour":[-1,0,0,1]}]},{"id":"b","name":"B","stops":[]}]}"#;
        let book: Book = serde_json::from_str(by_hand).unwrap();
        let all = book.gradients();
        assert_eq!((all.len(), all[0].clip.stops[0].colour, all[0].clip.stops[1].at), (1, [0.0, 0.0, 0.0, 1.0], 1.0));
        assert_eq!(all[0].clip.kept, Numbers::Screen);
    }

    #[test]
    fn a_file_that_does_not_read_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("colours.json");
        std::fs::write(&file, "not json").unwrap();
        let mut own = Open::default();
        own.look(file.clone());
        assert!(own.change(|b| Ok(b.make("Dusk", &[]))).unwrap_err().contains("colours.json"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    }

    #[test]
    fn numbers_written_by_hand_are_brought_to_their_range() {
        let kept = Kept { colour: [2.0, -1.0, f32::NAN], strength: 0.0, alpha: 9.0, name: String::new() };
        assert_eq!(kept.swatch().colour, Colour { shown: [1.0, 0.0, 0.0], strength: 1.0, alpha: 1.0 });
    }
}
