//! The palettes a level is filled from (docs/apps/studio/level-palettes.md,
//! "In the editor"). The catalogue is a file of the cache folder for each
//! disc, `studio/palettes/<disc>.json`: read off the owner's disc in the
//! background the first time it is asked for, kept, and read again from the
//! file whenever that changes. With it, one person's favourites and last
//! placed, for every level ([`level_palettes::Shelf`],
//! `<data>/studio/palette-shelf.json`).

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use content_hash::Hasher;
use editor_core::MapSource;
use level_palettes::{Catalogue, Shelf};
use level_read::palettes::Ask;

use super::App;
use super::kept::Kept;
use super::ready_work::Kind;

const SHELF: &str = "palette-shelf.json";
/// What a map starts with: its header, its build and checksum in it.
const HEADER: u64 = 0x800;
/// Maps read at once at most, each when the queue says so
/// (`app::ready_work`).
const AT_ONCE: usize = 8;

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
    /// Where the catalogue of the disc at hand is kept. None with no disc,
    /// and in tests that give no data root.
    file: Option<PathBuf>,
    /// The sources the disc was looked for in.
    sources: Vec<PathBuf>,
    read: Option<(Stamp, Arc<Catalogue>)>,
    reading: Option<Reading>,
    /// Why the last read of the disc came to nothing, until it is told.
    failed: Option<String>,
    /// It came to nothing, told or not.
    lost: bool,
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

/// What tells one disc from another, wherever it is and whether it is an
/// image or a folder: every map's name, size and header.
fn disc_key(source: &MapSource) -> Result<String, String> {
    maps_key(source.map_names(), |name| source.location(name))
}

/// [`disc_key`] of the maps `names`, each `at` a file or a part of one.
pub(crate) fn maps_key<E: std::fmt::Display>(
    mut names: Vec<String>,
    at: impl Fn(&str) -> Result<(PathBuf, Option<(u64, u64)>), E>,
) -> Result<String, String> {
    names.sort_unstable_by_key(|n| n.to_ascii_lowercase());
    let mut all = Hasher::default();
    for name in names {
        let (path, region) = at(&name).map_err(|e| format!("{e:#}"))?;
        let said = |e: io::Error| format!("{}: {e}", path.display());
        let mut file = File::open(&path).map_err(said)?;
        let (base, size) = match region {
            Some(region) => region,
            None => (0, file.metadata().map_err(said)?.len()),
        };
        file.seek(SeekFrom::Start(base)).map_err(said)?;
        let mut header = Vec::new();
        file.take(HEADER.min(size)).read_to_end(&mut header).map_err(said)?;
        all.update(name.to_ascii_lowercase().as_bytes());
        all.update(&size.to_le_bytes());
        all.update(&header);
    }
    let mut key = all.finish().to_string();
    key.truncate(16);
    Ok(key)
}

impl Palettes {
    /// Tests have one file under `root`, whatever disc they invent.
    pub(super) fn at(root: &Path) -> Self {
        let file = cfg!(test).then(|| root.join("studio").join("palettes.json"));
        Self::of(file, Kept::at(root, SHELF))
    }

    fn of(file: Option<PathBuf>, shelf: Kept<Shelf>) -> Self {
        Self { file, sources: Vec::new(), read: None, reading: None, failed: None, lost: false, shelf }
    }

    /// Whether the last read of the disc came to something.
    pub(super) fn read_well(&self) -> bool {
        !self.lost
    }

    /// The disc the catalogue is of, for what else is kept by disc.
    pub(super) fn disc(&self) -> Option<&str> {
        self.file.as_ref()?.file_stem()?.to_str()
    }

    /// The file the catalogue is kept in.
    pub(super) fn file(&self) -> Option<PathBuf> {
        self.file.clone()
    }

    /// The catalogue as its file stands. None with no file, or with one that
    /// does not read (another version's): the disc is read for a new one.
    pub(crate) fn catalogue(&mut self) -> Result<Option<Arc<Catalogue>>, String> {
        let Some(file) = self.file.as_ref() else { return Ok(None) };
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
        let file = self.file.clone().ok_or("no folder to keep the palettes in")?;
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
        (self.failed, self.lost) = (None, false);
        self.reading = Some(Reading { at, thread });
        Ok(())
    }
}

/// Lets go of the folder `parts` a read was kept in, map by map.
fn gone(parts: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(parts) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", parts.display())),
        _ => Ok(()),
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

/// The first of `places` with every map on it.
pub(super) fn whole_of(places: &[PathBuf]) -> Option<MapSource> {
    places
        .iter()
        .filter_map(|disc| super::halo2_disc::shared(disc))
        .filter_map(|disc| MapSource::open(&disc).ok())
        .find(|source| source.map_names().iter().any(|m| m.eq_ignore_ascii_case("shared")))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The catalogue, and how far the disc is read while it is being read.
    /// With no catalogue the first call starts the read; a read that came to
    /// nothing is told once, and the next call tries again.
    pub(crate) fn palettes_stand(&mut self) -> Result<(Option<Arc<Catalogue>>, Option<Progress>), String> {
        self.poll_palettes();
        let catalogue = self.palettes_now()?;
        if catalogue.is_none() {
            self.ready_work.wants(Kind::Palettes);
        }
        if catalogue.is_none() && self.palettes.reading.is_none() {
            if let Some(why) = self.palettes.failed.take() {
                return Err(why);
            }
            self.palettes_read(false)?;
        }
        Ok((catalogue, self.palettes.progress()))
    }

    /// The catalogue of the disc at hand, if there is one. Nothing is read
    /// off the disc for it.
    pub(crate) fn palettes_now(&mut self) -> Result<Option<Arc<Catalogue>>, String> {
        self.palettes_turn();
        self.palettes.catalogue()
    }

    /// Turns the palettes to the disc at hand, when that is another.
    pub(super) fn palettes_turn(&mut self) {
        let sources = self.halo2_sources();
        if cfg!(test) || (self.palettes.file.is_some() && self.palettes.sources == sources) {
            return;
        }
        let key = self.whole_disc().and_then(|disc| {
            let key = disc_key(&disc);
            key.map_err(|why| self.info(format!("the disc was not told apart from others: {why}"))).ok()
        });
        let file = key.map(|key| agent_proto::cache_dir().join("studio").join("palettes").join(key + ".json"));
        if self.palettes.file != file {
            self.palettes.read = None;
            self.palettes.failed = None;
        }
        (self.palettes.file, self.palettes.sources) = (file, sources);
    }

    /// Reads the disc for the palettes in the background, unless it is being
    /// read already. `again`: though there is a catalogue.
    pub fn palettes_read(&mut self, again: bool) -> Result<(), String> {
        self.poll_palettes();
        if self.palettes.reading.is_some() {
            return Ok(());
        }
        let source = self.whole_disc().ok_or("the palettes are read off a Halo 2 disc: open one, or its maps folder")?;
        self.palettes_turn();
        let turns = self.ready_work.begin(Kind::Palettes);
        // A read that was cut short goes on with the maps it had: they are
        // the disc's own, and go once the catalogue is whole.
        let parts = self.palettes.file.as_ref().map(|file| file.with_extension("parts"));
        let own = turns.clone();
        let begun = self.palettes.start(again, move |step| {
            if again && let Some(parts) = &parts {
                gone(parts)?;
            }
            let told = |done: usize, of: usize, map: &str| {
                step(done, of, map);
                own.told(done, of, map);
            };
            let turn = |go: &mut dyn FnMut()| {
                let _unit = own.take(&|| false);
                go();
            };
            let ask = Ask { maps: &[], geometry: true, at_once: AT_ONCE, turn: Some(&turn), parts: parts.as_deref() };
            let found = level_read::palettes::read(&source, &ask, &forge::palette::names, &told)
                .map_err(|e| format!("{e:#}"))?;
            Ok((found.catalogue, found.problems))
        });
        if begun.is_err() {
            turns.gone();
        }
        begun
    }

    /// The first source at hand with every map on it: a map on its own, or a
    /// folder of someone's maps, is not the disc.
    pub(super) fn whole_disc(&self) -> Option<MapSource> {
        whole_of(&self.disc_places())
    }

    /// Where a whole disc may be, for a worker to open ([`whole_of`]).
    pub(super) fn disc_places(&self) -> Vec<PathBuf> {
        let mut at = self.halo2_sources();
        // A test never reads the owner's disc.
        if !cfg!(test) {
            at.extend(editor_core::default_disc(None));
        }
        at
    }

    /// Takes a finished read of the disc in, and another disc's catalogue
    /// once a level of that is open.
    pub(super) fn poll_palettes(&mut self) {
        if self.palettes.read.is_some() && self.palettes.sources != self.halo2_sources() {
            let _ = self.palettes_now();
        }
        let Some(reading) = self.palettes.reading.take_if(|r| r.thread.is_finished()) else { return };
        let ended = reading.thread.join().unwrap_or_else(|_| Err("the read stopped short".into()));
        self.ready_work.over(Kind::Palettes, ended.as_ref().map(drop).map_err(Clone::clone));
        if ended.is_ok()
            && let Some(file) = &self.palettes.file
            && let Err(why) = gone(&file.with_extension("parts"))
        {
            self.info(why);
        }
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
                (self.palettes.failed, self.palettes.lost) = (Some(why), true);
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

    /// `tags` (`<group>:<path>`, or a level's rock by its id) were placed. A
    /// list that cannot be written is an error in the log: what was placed
    /// stands.
    pub(super) fn palette_placed(&mut self, tags: &[String]) {
        if tags.is_empty() {
            return;
        }
        let id = |tag: &String| if tag.starts_with("level:") { tag.clone() } else { format!("tag:{tag}") };
        let ids: Vec<String> = tags.iter().map(id).collect();
        if let Err(e) = self.palettes.shelf.change(|shelf| shelf.placed(ids.iter().map(String::as_str))) {
            self.error(format!("the last placed things were not written: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_is_known_by_its_maps_wherever_it_is() {
        let at = tempfile::tempdir().unwrap();
        let folder = |name: &str, maps: &[(&str, &[u8])]| {
            let dir = at.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            for (map, bytes) in maps {
                std::fs::write(dir.join(format!("{map}.map")), bytes).unwrap();
            }
            disc_key(&MapSource::open(&dir).unwrap()).unwrap()
        };
        let one = folder("one", &[("shared", b"build 1"), ("tower", b"a tower")]);
        assert_eq!(one.len(), 16);
        assert_eq!(folder("moved", &[("tower", b"a tower"), ("shared", b"build 1")]), one);
        assert_ne!(folder("other build", &[("shared", b"build 2"), ("tower", b"a tower")]), one);
        assert_ne!(folder("fewer", &[("shared", b"build 1")]), one);
    }
}
