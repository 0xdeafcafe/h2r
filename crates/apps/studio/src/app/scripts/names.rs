//! What the scripts of every map call the game's functions
//! (docs/apps/studio/design/scripts.md, "The names of the functions"). A
//! map names only those it calls, so the maps of the disc and the Map Pack
//! are read together, in the background and once, and what they say is kept
//! in Studio's cache by the disc and the pack it is of. None of it is in the
//! repository, and none goes into a package.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use editor_core::{MapPack, MapSource};
use hs::{Catalog, Learnt};
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::app::palettes::maps_key;

/// Goes up when the same maps give other names.
const VERSION: u32 = 1;
/// Maps read at once: few, so that Studio stays smooth meanwhile.
const AT_ONCE: usize = 2;

/// The file in the cache.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct File {
    version: u32,
    learnt: Learnt,
}

/// Where the names are looked for: the disc's sources and the pack.
type Sources = (Vec<PathBuf>, Option<PathBuf>);

struct Reading {
    from: Sources,
    /// Maps read, of how many.
    at: Arc<Mutex<(usize, usize)>>,
    /// Ends with the names and what did not read.
    thread: JoinHandle<Result<(Learnt, Vec<String>), String>>,
}

/// The names the maps give, and the read of them.
#[derive(Default)]
pub struct Names {
    from: Option<Sources>,
    pub(super) learnt: Arc<Learnt>,
    reading: Option<Reading>,
    failed: Option<String>,
    /// Goes up with every change of the names.
    pub(crate) turn: u64,
}

impl Names {
    /// How far the maps are read, while they are.
    pub(crate) fn reading(&self) -> Option<String> {
        let (done, of) = *self.reading.as_ref()?.at.lock().unwrap_or_else(|e| e.into_inner());
        Some(if of == 0 { "Reading the other maps for names".into() } else { format!("Reading the other maps for names, {done} of {of}") })
    }

    /// Why there are none from other maps.
    pub(crate) fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Reads with `read` on a thread of its own.
    fn start<R>(&mut self, from: Sources, read: R) -> Result<(), String>
    where
        R: FnOnce(&(dyn Fn(usize, usize) + Sync)) -> Result<(Learnt, Vec<String>), String> + Send + 'static,
    {
        let at = Arc::new(Mutex::new((0, 0)));
        let told = at.clone();
        let step = move |done: usize, of: usize| {
            let mut at = told.lock().unwrap_or_else(|e| e.into_inner());
            *at = (at.0 + done, of);
        };
        let thread = std::thread::Builder::new()
            .name("script names".into())
            .spawn(move || read(&step))
            .map_err(|e| format!("the maps cannot be read in the background: {e}"))?;
        self.failed = None;
        self.reading = Some(Reading { from, at, thread });
        Ok(())
    }
}

/// The disc and the pack at hand.
struct Maps {
    disc: Option<MapSource>,
    pack: Option<MapPack>,
}

impl Maps {
    /// Every map once: the pack's own after the disc's.
    fn names(&self) -> Vec<(String, bool)> {
        let disc = self.disc.iter().flat_map(MapSource::map_names).map(|n| (n, false));
        let mut names: Vec<(String, bool)> = disc.collect();
        for name in self.pack.iter().flat_map(MapPack::map_names) {
            if !names.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                names.push((name, true));
            }
        }
        names
    }

    /// What tells these maps from others.
    fn key(&self) -> Result<String, String> {
        let disc = self.disc.as_ref().map(|d| maps_key(d.map_names(), |n| d.location(n)));
        let pack = self.pack.as_ref().map(|p| maps_key(p.map_names(), |n| p.location(n)));
        let parts: Vec<String> = disc.into_iter().chain(pack).collect::<Result<_, _>>()?;
        Ok(parts.join("-"))
    }

    fn learn(&self, name: &str, pack: bool, catalog: &Catalog) -> Result<Learnt, String> {
        let said = |e: &dyn std::fmt::Display| format!("{name}: {e}");
        let map = match (pack, &self.disc, &self.pack) {
            (false, Some(disc), _) => disc.open_map(name),
            (true, _, Some(pack)) => pack.open_map(name),
            _ => return Err(said(&"it is on no disc that is open")),
        };
        let mut map = map.map_err(|e| said(&format!("{e:#}")))?;
        let scripts = hs::Scenario::read(&mut map).map_err(|e| said(&e))?;
        Learnt::of(name, &scripts, catalog).map_err(|e| said(&e))
    }
}

/// The names of all `maps`, in their order, and what is wrong with any.
fn together(maps: Vec<Result<Learnt, String>>) -> (Learnt, Vec<String>, bool) {
    let (mut all, mut problems, mut whole) = (Learnt::default(), Vec::new(), true);
    for map in maps {
        match map {
            Ok(learnt) => problems.extend(all.take(learnt)),
            Err(why) => {
                whole = false;
                problems.push(why);
            }
        }
    }
    (all, problems, whole)
}

fn read_file(file: &Path) -> Option<Learnt> {
    let read: File = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (read.version == VERSION).then_some(read.learnt)
}

fn write_file(file: &Path, learnt: &Learnt) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(said)?;
    }
    let text = serde_json::to_vec(&File { version: VERSION, learnt: learnt.clone() }).map_err(|e| e.to_string())?;
    content::store::write_atomic(file, &text).map_err(said)
}

/// The names kept for these maps in `dir`, else read off them and kept. A
/// read that missed a map is used and not kept, so the next one tries again.
fn read(maps: &Maps, dir: &Path, catalog: &Catalog, step: &(dyn Fn(usize, usize) + Sync)) -> Result<(Learnt, Vec<String>), String> {
    let file = dir.join(format!("{}.json", maps.key()?));
    if let Some(learnt) = read_file(&file) {
        return Ok((learnt, Vec::new()));
    }
    let names = maps.names();
    step(0, names.len());
    let read = level_read::side_by_side(AT_ONCE, names.len(), |i| {
        let (name, pack) = &names[i];
        let learnt = maps.learn(name, *pack, catalog);
        step(1, names.len());
        learnt
    });
    let (learnt, mut problems, whole) = together(read);
    if learnt.is_empty() {
        return Err(problems.into_iter().next().unwrap_or_else(|| "no map on it calls any".into()));
    }
    if whole && let Err(why) = write_file(&file, &learnt) {
        problems.push(format!("they were not kept: {why}"));
    }
    Ok((learnt, problems))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Learns the names once a level's scripts are read, and again when
    /// another disc or pack is at hand.
    pub(crate) fn poll_script_names(&mut self) {
        self.take_script_names();
        // A test never reads the owner's disc.
        if cfg!(test) || self.scripts.names.reading.is_some() {
            return;
        }
        let Some(Ok(l)) = &self.scripts.state else { return };
        let from = (self.halo2_sources(), self.mappack().map(|p| p.path().to_owned()));
        if self.scripts.names.from.as_ref() == Some(&from) {
            return;
        }
        let catalog = l.catalog.clone();
        let maps = Maps { disc: self.whole_disc(), pack: self.mappack().cloned() };
        self.scripts.names.from = Some(from.clone());
        if maps.disc.is_none() && maps.pack.is_none() {
            self.scripts.names.failed = Some("Other maps name more of them: open a Halo 2 disc, or its maps folder".into());
            return;
        }
        let dir = agent_proto::cache_dir().join("studio").join("script-names");
        if let Err(why) = self.scripts.names.start(from, move |step| read(&maps, &dir, &catalog, step)) {
            self.scripts.names.failed = Some(why);
        }
    }

    /// Looks for the disc and the pack again, unless they are being read.
    pub(super) fn learn_script_names_again(&mut self) {
        if self.scripts.names.reading.is_none() {
            (self.scripts.names.from, self.scripts.names.failed) = (None, None);
        }
    }

    /// Takes a finished read in and names the open level's functions again.
    fn take_script_names(&mut self) {
        let Some(reading) = self.scripts.names.reading.take_if(|r| r.thread.is_finished()) else { return };
        let ended = reading.thread.join().unwrap_or_else(|_| Err("the read stopped short".into()));
        self.scripts.names.from = Some(reading.from);
        match ended {
            Ok((learnt, problems)) => {
                for problem in problems {
                    self.info(format!("the names of script functions: {problem}"));
                }
                self.scripts.names.learnt = Arc::new(learnt);
                self.scripts.names.turn += 1;
                if let Some(Ok(l)) = &mut self.scripts.state {
                    l.learn(self.scripts.names.learnt.clone());
                }
                // The working copy's checks go by the names too.
                if let Some(copy) = &mut self.scripts.external {
                    copy.for_rev = None;
                }
            }
            Err(why) => {
                let why = format!("The other maps were not read for names: {why}");
                self.error(why.clone());
                self.scripts.names.failed = Some(why);
            }
        }
    }

    /// Learns from `maps` in place of the disc, and waits for it.
    #[cfg(test)]
    pub(crate) fn learn_script_names_for_test(&mut self, maps: Vec<(String, hs::Scenario)>) {
        let Some(Ok(l)) = &self.scripts.state else { panic!("no scripts are read") };
        let catalog = l.catalog.clone();
        let read = move |step: &(dyn Fn(usize, usize) + Sync)| {
            step(maps.len(), maps.len());
            let of = |(name, scripts): &(String, hs::Scenario)| Learnt::of(name, scripts, &catalog).map_err(|e| format!("{name}: {e}"));
            let (learnt, problems, _) = together(maps.iter().map(of).collect());
            Ok((learnt, problems))
        };
        self.scripts.names.start((Vec::new(), None), read).unwrap();
        while self.scripts.names.reading.as_ref().is_some_and(|r| !r.thread.is_finished()) {
            std::thread::yield_now();
        }
        self.take_script_names();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::scripts::tests::{exe, scripted_source};

    #[test]
    fn a_folder_of_maps_is_read_once_and_kept() {
        let at = tempfile::tempdir().unwrap();
        let (maps, kept) = (at.path().join("maps"), at.path().join("kept"));
        std::fs::create_dir(&maps).unwrap();
        scripted_source(&maps, false);
        let all = Maps { disc: Some(MapSource::open(&maps).unwrap()), pack: None };
        let catalog = exe().catalog();
        let told = Mutex::new(Vec::new());
        let step = |done, of| told.lock().unwrap().push((done, of));
        let (learnt, problems) = read(&all, &kept, &catalog, &step).unwrap();
        assert_eq!(problems, [""; 0]);
        assert_eq!((learnt.name(2), learnt.map(2)), (Some("invented_watch"), Some("example")));
        assert_eq!(*told.lock().unwrap(), [(0, 1), (1, 1)]);

        let again = read(&all, &kept, &catalog, &step).unwrap();
        assert_eq!(again.0, learnt);
        assert_eq!(told.lock().unwrap().len(), 2, "the second time no map is read");
    }

    #[test]
    fn a_read_that_missed_a_map_is_used_and_not_kept() {
        let at = tempfile::tempdir().unwrap();
        let (maps, kept) = (at.path().join("maps"), at.path().join("kept"));
        std::fs::create_dir(&maps).unwrap();
        scripted_source(&maps, false);
        std::fs::write(maps.join("torn.map"), b"not a map").unwrap();
        let all = Maps { disc: Some(MapSource::open(&maps).unwrap()), pack: None };
        let (learnt, problems) = read(&all, &kept, &exe().catalog(), &|_, _| {}).unwrap();
        assert_eq!(learnt.name(1), Some("invented_select"));
        assert!(problems.len() == 1 && problems[0].starts_with("torn: "), "{problems:?}");
        assert!(!kept.exists());
    }

    #[test]
    fn a_file_of_another_version_is_read_again() {
        let at = tempfile::tempdir().unwrap();
        let file = at.path().join("a.json");
        write_file(&file, &Learnt::default()).unwrap();
        assert_eq!(read_file(&file), Some(Learnt::default()));
        let other = File { version: VERSION + 1, learnt: Learnt::default() };
        std::fs::write(&file, serde_json::to_vec(&other).unwrap()).unwrap();
        assert_eq!(read_file(&file), None);
    }
}
