//! The open level for the original Xbox, in the browser
//! (docs/apps/studio/xbox-export.md, "In the browser"): what is saved of the
//! level goes to a worker of the page's own, which lays the whole level out
//! (`h2_web::xbox`) while the page goes on. The file stays with the page until
//! the visitor saves it. Nothing is begun before the window has said what it
//! takes.

use ::workspace::xbox::{self, Check, Fate};
use serde_json::json;
use timeline::host_clock::Instant;

use super::App;
use super::environment::level_docs;
use super::package_doc;
use crate::web::kept;
use crate::web::made;
use crate::web::start::Ask;

#[path = "../xbox/made.rs"]
mod result;
#[path = "xbox_watch.rs"]
mod watch;
use result::{record, save_name};
pub(crate) use result::{Made, State};
use watch::{Now, Watch};

/// The path of the level's geometry among the files the worker gets
/// (`h2_web::xbox::GEOMETRY`).
const GEOMETRY: &str = "/data/xbox/geometry";

/// Why a level with edits is not exported.
pub(crate) const SAVE_FIRST: &str = "Save the level first: the file is made from what is saved";

#[derive(Default)]
enum Stage {
    #[default]
    Offered,
    Working {
        started: Instant,
        doing: String,
        at: (usize, usize),
        /// The disc it is read from (`Start::discs`).
        disc: u32,
        /// The file's name.
        map: String,
    },
    Over {
        made: Result<Made, String>,
        map: String,
    },
}

#[derive(Default)]
pub(crate) struct Xbox {
    /// The export's window is up.
    pub(crate) asks: bool,
    pub(crate) this_game: bool,
    pub(crate) package: String,
    stage: Stage,
    /// How the last one ended, unless it was stopped.
    went: Option<bool>,
    /// The check after each save, and since when it is on.
    watch: Option<(Instant, Watch)>,
    /// The one at work, or the last one, began by itself.
    by_itself: bool,
}

impl Xbox {
    pub(crate) fn elapsed(&self) -> f32 {
        match &self.stage {
            Stage::Working { started, .. } => started.elapsed().as_secs_f32(),
            _ => 0.0,
        }
    }

    /// The download can outlive the level that was open when work began.
    pub(crate) fn level(&self) -> Option<&str> {
        match &self.stage {
            Stage::Working { map, .. } | Stage::Over { map, .. } if !map.is_empty() => Some(map),
            _ => None,
        }
    }

    /// How much is behind the one that is being made, while one is.
    pub(crate) fn share(&self) -> Option<f32> {
        match &self.stage {
            Stage::Working { at: (done, of), .. } => Some(*done as f32 / (*of).max(1) as f32),
            _ => None,
        }
    }

    pub(crate) fn went(&self) -> Option<bool> {
        self.went
    }
}

impl App {
    /// Why the open level can't go to the original Xbox, if it can't.
    pub(crate) fn xbox_export_off(&self) -> Option<&'static str> {
        if self.start.disc.is_none() || !self.session.is_open() {
            return Some("Open a level first");
        }
        None
    }

    /// Why the file is not made of the level as it is now, if it is not.
    pub(crate) fn xbox_waits(&self) -> Option<&'static str> {
        let edited = self.structures_unsaved() || self.cinematics_unsaved() || !self.modes_unsaved().is_empty();
        self.xbox_export_off().or(edited.then_some(SAVE_FIRST))
    }

    /// File > Export map for the original Xbox: what it takes, before anything
    /// is begun.
    pub(crate) fn ask_xbox_export(&mut self) {
        if let Some(why) = self.xbox_export_off() {
            return self.error(why);
        }
        self.xbox.this_game = false;
        self.xbox.asks = true;
        if matches!(self.xbox.stage, Stage::Over { made: Err(_), .. }) {
            self.xbox.stage = Stage::Offered;
        }
    }

    pub(crate) fn ask_game_export(&mut self) {
        if self.xbox.asks && !self.xbox.this_game {
            self.leave_xbox_export();
        }
        self.xbox.this_game = true;
        self.xbox.asks = true;
    }

    pub(crate) fn xbox_save_name(&self) -> String {
        save_name(self.xbox.level().or_else(|| self.session.map_name()).unwrap_or("level"))
    }

    pub(crate) fn game_copy_off(&self) -> Option<&'static str> {
        if !self.session.is_open() {
            return Some("Open a level first");
        }
        if self.session.scenario().is_some_and(|s| s.geometry_changes().from_disc) {
            return Some("This level uses geometry from your disc. Keep it on your own Xbox.");
        }
        if !self.tags.copies().is_empty() {
            return Some("A patched copy cannot include a package's own tag. Turn the package off or build it in desktop Studio.");
        }
        (!self.level_changed() && !self.tags_changed() && self.opened_package().is_none())
            .then_some("The level has no edits for a patched copy")
    }

    /// The size of the open level's own file on the disc. A map made here has
    /// none there.
    fn xbox_level_bytes(&self) -> Option<u64> {
        let file = self.start.file.as_deref().filter(|_| self.start.made.is_none())?;
        let maps = &self.start.disc.as_ref()?.maps;
        maps.iter().find(|m| m.file().eq_ignore_ascii_case(file)).map(|m| m.bytes)
    }

    /// Whether the level is checked after each save.
    pub(crate) fn xbox_watched(&self) -> bool {
        self.xbox.watch.is_some()
    }

    /// Has the level checked after each save, and now if it is saved, or not
    /// any more.
    pub(crate) fn watch_xbox(&mut self, on: bool) {
        let checked = matches!(self.xbox.stage, Stage::Over { made: Ok(_), .. });
        self.xbox.watch = on.then(|| {
            let mut watch = Watch::default();
            if !checked {
                watch.soon(0.0);
            }
            (Instant::now(), watch)
        });
    }

    /// Lets go of what a check that began by itself found, or stops it.
    fn drop_xbox_check(&mut self) {
        if self.xbox.by_itself && !matches!(self.xbox.stage, Stage::Offered) {
            self.xbox.stage = Stage::Offered;
            self.xbox.went = None;
            self.start.ask(Ask::StopXbox);
        }
    }

    /// Checks the level a moment after a save. Nothing begins while the
    /// export's window is up: what it shows stays.
    fn poll_xbox_watch(&mut self) {
        if self.xbox.asks || !self.session.is_open() {
            return;
        }
        let Some(file) = self.start.file.clone() else { return };
        let Some((since, watch)) = &mut self.xbox.watch else { return };
        let at = since.elapsed().as_secs_f32();
        if !watch.looks(at) {
            return;
        }
        // A file that was asked for is not made again under whoever waits
        // for it.
        let asked = !self.xbox.by_itself && !matches!(self.xbox.stage, Stage::Offered);
        let (edited, busy) = (self.xbox_waits().is_some(), asked || self.new_map_running().is_some());
        let opened = self.level;
        let Some((_, watch)) = &mut self.xbox.watch else { return };
        match watch.step(at, &file, opened, edited, busy) {
            Now::Nothing => {}
            Now::Drop => self.drop_xbox_check(),
            Now::Begin => {
                self.xbox.by_itself = true;
                if let Err(why) = self.start_xbox() {
                    self.xbox_failed(why);
                }
            }
        }
    }

    /// Has the page make the file of the level as it is saved.
    pub(crate) fn begin_xbox(&mut self) {
        self.xbox.by_itself = false;
        if let Err(why) = self.start_xbox() {
            self.xbox_failed(why);
        }
    }

    fn start_xbox(&mut self) -> Result<(), String> {
        if let Some(why) = self.xbox_waits() {
            return Err(why.into());
        }
        level_docs::flush(self);
        let file = self.start.file.clone().ok_or("no level is open")?.to_ascii_lowercase();
        let map = file.strip_suffix(".map").unwrap_or(&file).to_owned();
        let own = self.start.made.clone().map(|name| made::own(&name, false)).transpose()?;
        // What was saved of its geometry is a patch, which no build of a
        // package lays: only the one that the level is shown with.
        let shown = self.start.laid || self.geometry_in.as_ref().is_some_and(|(level, _)| *level == self.level);
        let geometry = if shown { self.kept_geometry(&map) } else { None };
        let data = self.data_root();
        let package = self.patch_package(None);
        self.xbox.package = self.package_name(&package);
        let folders = match package_doc::read(&data, &package) {
            Ok(_) => package_doc::build_folders(&data, &package).map_err(|e| e.to_string())?,
            // Nothing was saved yet.
            Err(_) => Vec::new(),
        };
        let mut files = Vec::new();
        for folder in &folders {
            kept::walk(folder, &mut files).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let bumps = self.bump_table().map_or_else(Vec::new, |t| t.to_vec());
        let ask = json!({
            "map": file,
            "own": own.as_ref().map(|own| &own.name),
            "geometry": geometry.as_ref().map(|g| g.sum.to_string()),
            "packages": folders,
            "bumps": bumps,
        });
        files.extend(geometry.map(|g| (GEOMETRY.to_owned(), g.patch)));
        self.start.ask(Ask::Xbox { ask: ask.to_string(), own, files });
        self.xbox.went = None;
        self.xbox.stage = Stage::Working {
            started: Instant::now(), doing: "Opening the disc".into(), at: (0, 1), disc: self.start.discs, map,
        };
        Ok(())
    }

    /// The step the worker is at.
    pub(crate) fn xbox_making(&mut self, says: String, done: usize, of: usize) {
        if let Stage::Working { doing, at, .. } = &mut self.xbox.stage {
            (*doing, *at) = (says, (done, of));
        }
    }

    /// What came of it: the check and whether the disc is in the file, which
    /// the page has when nothing stops it.
    pub(crate) fn xbox_made(&mut self, got: Result<(Check, bool), String>) {
        let Stage::Working { map, .. } = &self.xbox.stage else { return };
        let map = map.clone();
        let made = match got {
            Ok((check, of_disc)) => Made { check, of_disc },
            Err(why) => return self.xbox_failed(why),
        };
        self.xbox.went = Some(made.check.fits());
        self.info(match (made.check.fits(), self.xbox.by_itself) {
            (true, false) => format!("{map} is made for the original Xbox: save the file"),
            (false, false) => format!("{map} is not made for the original Xbox yet: the window lists what has to change"),
            (true, true) => format!("{map} as saved fits on the original Xbox"),
            (false, true) => {
                let count = made.check.of(Fate::Stops).count();
                let things = if count == 1 { "1 thing has".to_owned() } else { format!("{count} things have") };
                format!("{things} to change in {map} for the original Xbox: File > Export map for the original Xbox lists them")
            }
        });
        self.xbox.stage = Stage::Over { made: Ok(made), map };
    }

    fn xbox_failed(&mut self, why: String) {
        // It would fail after every save.
        let off = if self.xbox.by_itself && self.xbox.watch.take().is_some() { ". The check after each save is off" } else { "" };
        self.error(format!("The level was not made for the original Xbox: {why}{off}"));
        self.xbox.went = Some(false);
        self.xbox.stage = Stage::Over { made: Err(why), map: String::new() };
    }

    pub(crate) fn xbox_state(&self) -> State<'_> {
        match &self.xbox.stage {
            Stage::Offered => State::Offered(offer(self.xbox_level_bytes())),
            Stage::Working { doing, .. } => State::Step(doing, self.xbox.share().unwrap_or_default()),
            Stage::Over { made: Ok(made), .. } => State::Done(made),
            Stage::Over { made: Err(why), .. } => State::Failed(why),
        }
    }

    /// The export's window goes: the work ends, and the page lets go of the
    /// file.
    pub(crate) fn leave_xbox_export(&mut self) {
        self.xbox.asks = false;
        if std::mem::take(&mut self.xbox.this_game) {
            return;
        }
        if self.xbox.share().is_some() {
            self.info("Stopped making the level for the original Xbox");
        }
        self.xbox.stage = Stage::Offered;
        self.start.ask(Ask::StopXbox);
    }

    /// Gives the visitor the file that was made, after the words that go with
    /// it: a file with the disc in it never lies without them.
    pub(crate) fn save_xbox(&mut self) {
        let Stage::Over { made: Ok(made), map } = &self.xbox.stage else { return };
        if !made.check.fits() {
            return;
        }
        let (name, of_disc) = (save_name(map), made.of_disc);
        let words = record(map, made).into_bytes();
        self.start.ask(Ask::Download { name: format!("{name}.txt"), bytes: words });
        let says = format!("{map} for the original Xbox goes to your downloads as {name}");
        self.start.ask(Ask::SaveXbox(name));
        self.info(says);
        if of_disc {
            self.info("It holds geometry of your own disc, so it goes to your own Xbox and to nobody else");
        }
    }

    /// Once a frame: the work on a disc that was closed is over.
    pub(crate) fn poll_xbox(&mut self) {
        if matches!(self.xbox.stage, Stage::Working { disc, .. } if disc != self.start.discs) {
            self.xbox_failed("another disc was opened".into());
        }
        self.poll_xbox_watch();
    }
}

/// What the window says before anything is begun, of a level of so many bytes.
fn offer(level: Option<u64>) -> String {
    let takes = match level {
        Some(bytes) => format!("about {} MB of memory", xbox::memory(bytes) >> 20),
        None => "some four times the level's size in memory".to_owned(),
    };
    format!(
        "The whole level is laid out again for the original Xbox, out of what is saved of it. That takes {takes} while it runs. You can carry on working or stop it. The file is made on this computer and is sent nowhere"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_takes_is_said_before_it_begins() {
        assert!(offer(Some(250 << 20)).contains("about 1064 MB of memory"));
        assert!(offer(None).contains("four times the level's size"));
    }

    #[test]
    fn a_file_has_its_words_beside_it() {
        let made = Made { check: Check::default(), of_disc: true };
        let words = record("lockout", &made);
        assert!(words.starts_with("lockout, for Halo 2 on the original Xbox."));
        assert!(words.contains(::content::disc_mark::WORDS));
        assert_eq!(save_name("lockout"), "lockout_xbox.map");
    }
}
