//! The palettes a level is filled from (docs/apps/studio/level-palettes.md,
//! "In the editor"). The catalogue is `<data>/studio/palettes.json`: read off
//! the owner's disc in the background the first time it is asked for, kept,
//! and read again from the file whenever that changes. With it, one person's
//! favourites and last placed, for every level ([`level_palettes::Shelf`],
//! `<data>/studio/palette-shelf.json`).

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use editor_core::MapSource;
use level_palettes::{Catalogue, Shelf};
use level_read::palettes::Ask;

use super::App;
use super::kept::Kept;

const CATALOGUE: &str = "palettes.json";
const SHELF: &str = "palette-shelf.json";
/// Maps read at once: few, so that the editor stays smooth meanwhile.
const AT_ONCE: usize = 3;

/// When a file was written, and its size.
type Stamp = (SystemTime, u64);
/// Told how many reads are done of how many, and the last map read.
type Step<'a> = &'a (dyn Fn(usize, usize, &str) + Sync);
/// What the disc holds, and what of it did not decode.
type Read = Result<(Catalogue, Vec<String>), String>;

/// How far a read of the disc is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Progress {
    pub(crate) done: usize,
    /// 0 until the disc's maps are counted.
    pub(crate) of: usize,
    /// The last map read.
    pub(crate) map: String,
}

impl Progress {
    /// Why there is nothing to look in yet.
    pub(crate) fn said(&self) -> String {
        match self.of {
            0 => "the disc is being read for the palettes: ask again in a little".into(),
            of => format!("the disc is being read for the palettes, {} of {of} done: ask again in a little", self.done),
        }
    }
}

struct Reading {
    at: Arc<Mutex<Progress>>,
    /// Ends with what did not decode, once the file is written.
    thread: JoinHandle<Result<Vec<String>, String>>,
}

pub(crate) struct Palettes {
    /// None in tests that give no data root.
    file: Option<PathBuf>,
    read: Option<(Stamp, Arc<Catalogue>)>,
    reading: Option<Reading>,
    /// Why the last read of the disc came to nothing, until it is told.
    failed: Option<String>,
    shelf: Kept<Shelf>,
}

impl Default for Palettes {
    fn default() -> Self {
        if cfg!(test) {
            return Self::of(None, Kept::named(SHELF));
        }
        Self::at(&content::store::default_data_root())
    }
}

impl Palettes {
    pub(super) fn at(root: &Path) -> Self {
        Self::of(Some(root.join("studio").join(CATALOGUE)), Kept::at(root, SHELF))
    }

    fn of(file: Option<PathBuf>, shelf: Kept<Shelf>) -> Self {
        Self { file, read: None, reading: None, failed: None, shelf }
    }

    /// The catalogue as its file stands. None with no file, or with one that
    /// does not read (another version's): the disc is read for a new one.
    pub(crate) fn catalogue(&mut self) -> Result<Option<Arc<Catalogue>>, String> {
        let file = self.file.as_ref().ok_or("no data folder to keep the palettes in")?;
        let stamp = match std::fs::metadata(file) {
            Ok(m) => (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.read = None;
                return Ok(None);
            }
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        if let Some((was, catalogue)) = &self.read
            && *was == stamp
        {
            return Ok(Some(catalogue.clone()));
        }
        let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        self.read = serde_json::from_slice(&text).ok().map(|c| (stamp, Arc::new(c)));
        Ok(self.read.as_ref().map(|(_, c)| c.clone()))
    }

    /// The catalogue as last read, without looking at the file.
    pub(crate) fn known(&self) -> Option<&Catalogue> {
        self.read.as_ref().map(|(_, catalogue)| &**catalogue)
    }

    /// [`Self::known`], to keep while the app is changed.
    pub(crate) fn held(&self) -> Option<Arc<Catalogue>> {
        self.read.as_ref().map(|(_, catalogue)| catalogue.clone())
    }

    pub(crate) fn shelf(&self) -> &Shelf {
        self.shelf.now()
    }

    /// How far the disc is read, while it is.
    pub(crate) fn progress(&self) -> Option<Progress> {
        let reading = self.reading.as_ref()?;
        Some(reading.at.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Reads with `read` on a thread of its own, and keeps what it gives.
    fn start(&mut self, again: bool, read: impl FnOnce(Step<'_>) -> Read + Send + 'static) -> Result<(), String> {
        let file = self.file.clone().ok_or("no data folder to keep the palettes in")?;
        let at = Arc::new(Mutex::new(Progress::default()));
        let told = at.clone();
        let step = move |done: usize, of: usize, map: &str| {
            let mut at = told.lock().unwrap_or_else(|e| e.into_inner());
            // Two threads finish together and tell in either order.
            if done >= at.done {
                *at = Progress { done, of, map: map.to_owned() };
            }
        };
        let thread = std::thread::Builder::new()
            .name("palettes".into())
            .spawn(move || keep(&file, again, || read(&step)))
            .map_err(|e| format!("the disc cannot be read in the background: {e}"))?;
        self.failed = None;
        self.reading = Some(Reading { at, thread });
        Ok(())
    }
}

/// Writes what `read` gives to `file`. Two windows that both want it read the
/// disc once: the second waits, and finds the first one's.
fn keep(file: &Path, again: bool, read: impl FnOnce() -> Read) -> Result<Vec<String>, String> {
    let said = |e: io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(said)?;
    }
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(file.with_extension("lock"))
        .map_err(said)?;
    lock.lock().map_err(said)?;
    let sound = |text: Vec<u8>| serde_json::from_slice::<Catalogue>(&text).is_ok();
    if !again && std::fs::read(file).is_ok_and(sound) {
        return Ok(Vec::new());
    }
    let (catalogue, problems) = read()?;
    let text = serde_json::to_vec(&catalogue).map_err(|e| e.to_string())?;
    content::store::write_atomic(file, &text).map_err(said)?;
    Ok(problems)
}

impl App {
    /// The catalogue, and how far the disc is read while it is being read.
    /// With no catalogue the first call starts the read; a read that came to
    /// nothing is told once, and the next call tries again.
    pub(crate) fn palettes_stand(&mut self) -> Result<(Option<Arc<Catalogue>>, Option<Progress>), String> {
        self.poll_palettes();
        let catalogue = self.palettes.catalogue()?;
        if catalogue.is_none() && self.palettes.reading.is_none() {
            if let Some(why) = self.palettes.failed.take() {
                return Err(why);
            }
            self.palettes_read(false)?;
        }
        Ok((catalogue, self.palettes.progress()))
    }

    /// Reads the disc for the palettes in the background, unless it is being
    /// read already. `again`: though there is a catalogue.
    pub fn palettes_read(&mut self, again: bool) -> Result<(), String> {
        self.poll_palettes();
        if self.palettes.reading.is_some() {
            return Ok(());
        }
        let source = self.whole_disc().ok_or("the palettes are read off a Halo 2 disc: open one, or its maps folder")?;
        self.palettes.start(again, move |step| {
            let ask = Ask { maps: &[], geometry: true, at_once: AT_ONCE };
            let found = level_read::palettes::read(&source, &ask, &forge::palette::names, step)
                .map_err(|e| format!("{e:#}"))?;
            Ok((found.catalogue, found.problems))
        })
    }

    /// The first source at hand with every map on it: a map on its own, or a
    /// folder of someone's maps, is not the disc.
    pub(super) fn whole_disc(&self) -> Option<MapSource> {
        let mut at = self.halo2_sources();
        // A test never reads the owner's disc.
        if !cfg!(test) {
            at.extend(editor_core::default_disc(None));
        }
        at.iter()
            .filter_map(|disc| super::halo2_disc::shared(disc))
            .filter_map(|disc| MapSource::open(&disc).ok())
            .find(|source| source.map_names().iter().any(|m| m.eq_ignore_ascii_case("shared")))
    }

    /// Takes a finished read of the disc in.
    pub(super) fn poll_palettes(&mut self) {
        let Some(reading) = self.palettes.reading.take_if(|r| r.thread.is_finished()) else { return };
        let ended = reading.thread.join().unwrap_or_else(|_| Err("the read stopped short".into()));
        match ended {
            Ok(problems) => {
                self.info("the palettes are read off the disc");
                for problem in problems {
                    self.info(format!("not in the palettes: {problem}"));
                }
            }
            Err(why) => {
                let why = format!("the disc was not read for the palettes: {why}");
                self.error(why.clone());
                self.palettes.failed = Some(why);
            }
        }
    }

    /// Reads with `read` in place of the disc.
    #[cfg(test)]
    pub(crate) fn palettes_read_for_test(&mut self, again: bool, read: impl FnOnce(Step<'_>) -> Read + Send + 'static) {
        self.palettes.start(again, read).unwrap();
    }

    /// Waits for the read that is on.
    #[cfg(test)]
    pub(crate) fn palettes_wait_for_test(&mut self) {
        while self.palettes.reading.as_ref().is_some_and(|r| !r.thread.is_finished()) {
            std::thread::yield_now();
        }
        self.poll_palettes();
    }

    /// Keep `id` as a favourite, or take it away. `id` is the catalogue's for
    /// one to keep; any can be taken away.
    pub fn palette_favour(&mut self, id: &str, on: bool) -> Result<String, String> {
        let id = if on {
            let (catalogue, reading) = self.palettes_stand()?;
            let catalogue = catalogue.ok_or_else(|| reading.unwrap_or_default().said())?;
            catalogue.get(id).ok_or_else(|| format!("no {id} in the palettes"))?.id()
        } else {
            id.to_owned()
        };
        self.palettes
            .shelf
            .change(|shelf| shelf.favour(&id, on))
            .map_err(|e| format!("the favourites were not written: {e}"))?;
        Ok(id)
    }

    /// `tags` (`<group>:<path>`) were placed. A list that cannot be written is
    /// an error in the log: what was placed stands.
    pub(super) fn palette_placed(&mut self, tags: &[String]) {
        if tags.is_empty() {
            return;
        }
        let ids: Vec<String> = tags.iter().map(|tag| format!("tag:{tag}")).collect();
        if let Err(e) = self.palettes.shelf.change(|shelf| shelf.placed(ids.iter().map(String::as_str))) {
            self.error(format!("the last placed things were not written: {e}"));
        }
    }
}
