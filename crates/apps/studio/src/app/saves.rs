//! Writing the open map on a worker thread: Save to the map's file or its
//! map package, Save as and Export map (docs/apps/studio/loading.md,
//! "Saves"). What is written is the map as it was when asked
//! ([`scenario_edit::SaveJob`]), so editing goes on meanwhile and what is
//! edited meanwhile stays unsaved. The write lands between frames
//! ([`App::poll_saves`]).
//!
//! One write runs at a time. A save asked for during it follows it, and an
//! action that would drop unsaved edits (another level, quitting) waits
//! for it, then asks about whatever is still unsaved.
//!
//! As with the reads ([`super::side_reads`]) only the window writes aside:
//! elsewhere, and for a caller that needs the file at once
//! ([`App::inline`]), the save is written before the action returns.
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use content::disc_mark::Way;
use scenario_edit::{SaveJob, Saved};

use super::modeling::made::Keeps;
use super::side_reads::SHOWS;
use super::{Action, App, SaveTarget, path_tool};

/// What a write is, for what follows it.
enum Kind {
    /// The map's own file from then on.
    As(PathBuf),
    /// The open map package.
    Package,
    /// A copy ([`App::export_map`]).
    Export(PathBuf),
}

struct Running {
    kind: Kind,
    /// `Saving lockout`.
    label: String,
    started: Instant,
    /// The paths' recipes as the map was.
    paths: path_tool::Recipes,
    /// The faces made by hand in it.
    made: Option<Keeps>,
    rx: mpsc::Receiver<(SaveJob, Result<Saved, String>)>,
}

/// The write in flight and what waits for it.
#[derive(Default)]
pub struct Saves {
    running: Option<Running>,
    /// The save asked for during it.
    again: Option<Action>,
    /// The action held until everything asked for is written.
    then: Option<Action>,
    /// It is the map's own Save: a big level's lighting bakes after it.
    bake: bool,
}

impl Saves {
    /// Whether a write is in flight.
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// The footer's line for the write, once it is worth one.
    pub(crate) fn running(&self) -> Option<&str> {
        self.running.as_ref().filter(|r| r.started.elapsed() >= SHOWS).map(|r| r.label.as_str())
    }
}

impl App {
    /// Whether `action` waits for the write in flight: it would drop edits
    /// the write may be saving, or end the process.
    pub(super) fn waits_for_save(&self, action: &Action) -> bool {
        self.saves.busy()
            && (matches!(action, Action::Quit | Action::RestartStudio)
                || self.pending_list_for(action).is_some()
                || action.discards(self).is_some())
    }

    /// Hold `action` until the write in flight has landed.
    pub(super) fn hold_for_save(&mut self, action: Action) {
        if let Some(r) = &self.saves.running {
            let label = r.label.clone();
            self.info(format!("{label} first"));
        }
        self.saves.then = Some(action);
    }

    /// Whether `save` was left for the write in flight to finish. A caller
    /// that needs it at once waits here instead.
    fn save_follows(&mut self, save: Action) -> bool {
        if !self.saves.busy() {
            return false;
        }
        if self.aside() {
            self.saves.again = Some(save);
            return true;
        }
        self.wait_saves();
        false
    }

    /// **Save as...**: the whole map to `path`, its own file from then on.
    pub(super) fn save_map_as(&mut self, path: PathBuf) {
        if self.save_follows(Action::SaveMapAs(path.clone())) {
            return;
        }
        if let Some(why) = self.save_refusal(&path) {
            return self.error(why);
        }
        self.mouths_into_map();
        let job = self.session.file_save(&path);
        self.start_save(job, Kind::As(path));
    }

    /// Save to the open map package.
    pub(super) fn save_map_package_open(&mut self) {
        if self.save_follows(Action::Save) {
            return;
        }
        let job = self.session.package_save();
        self.start_save(job, Kind::Package);
    }

    /// The map's own Save ([`App::save_map`]) is under way or done: its
    /// lighting bakes once it is written.
    pub(super) fn bake_after_save(&mut self) {
        if self.saves.busy() {
            self.saves.bake = true;
        } else {
            self.light_bake_saved();
        }
    }

    /// **Export map...**: the whole map to `path`, a copy; Save keeps its
    /// destination. A map whose Save goes to an edit target has no other
    /// home for its placements, so there the copy counts as saved; a map
    /// with a file or map package of its own stays unsaved until Save
    /// writes there.
    pub(super) fn export_map(&mut self, path: &Path) {
        if self.save_follows(Action::ExportMap(path.to_owned())) {
            return;
        }
        self.push_bitmap_changes();
        if let Some(why) = self.save_refusal(path).or_else(|| self.open_map_stays(Way::Export)) {
            return self.error(why);
        }
        let job = self.session.file_save(path).map(|job| job.with_mouths(self.mouths_exported()));
        self.start_save(job, Kind::Export(path.to_owned()));
    }

    /// [`Self::export_map`] for a caller that needs the file (`map.export`):
    /// it is written on return, and its bytes are counted.
    pub(crate) fn export_map_now(&mut self, path: &Path) -> Result<u64, String> {
        self.wait_saves();
        self.push_bitmap_changes();
        if let Some(why) = self.save_refusal(path).or_else(|| self.open_map_stays(Way::Export)) {
            return Err(why);
        }
        let job = self.session.file_save(path).map_err(|e| e.to_string())?.with_mouths(self.mouths_exported());
        let paths = self.paths_now();
        let saved = job.write().map_err(|e| e.to_string())?;
        let bytes = saved.bytes();
        self.land_save(&job, Kind::Export(path.to_owned()), &paths, None, Ok(saved));
        Ok(bytes)
    }

    /// Writes the open level as it is now, unsaved edits and all, to a file
    /// of its own at `path`. Nothing counts as saved by it.
    pub(crate) fn write_level_copy(&mut self, path: &Path) -> Result<(), String> {
        self.wait_saves();
        self.push_bitmap_changes();
        let mouths = self.mouths_exported();
        let job = self.session.file_save(path).map_err(|e| e.to_string())?;
        job.with_mouths(mouths).write().map(drop).map_err(|e| e.to_string())
    }

    fn start_save(&mut self, job: scenario_edit::Result<SaveJob>, kind: Kind) {
        let job = job.map_err(|e| e.to_string()).and_then(|job| self.with_copies(job));
        let job = match job {
            Ok(job) => job,
            Err(e) => return self.error(e),
        };
        let paths = self.paths_now();
        let made = match &kind {
            Kind::Package => self.made_faces(),
            Kind::As(_) | Kind::Export(_) => Ok(None),
        };
        let made = match made {
            Ok(made) => made,
            Err(e) => return self.error(e),
        };
        if !self.aside() {
            let r = job.write().map_err(|e| e.to_string());
            return self.land_save(&job, kind, &paths, made, r);
        }
        let map = self.session.map_name().unwrap_or("the map");
        let label = match &kind {
            Kind::As(_) | Kind::Package => format!("Saving {map}"),
            Kind::Export(_) => format!("Exporting {map}"),
        };
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("studio-save".into()).spawn(move || {
            let r = job.write().map_err(|e| e.to_string());
            let _ = tx.send((job, r));
            // The window takes it on its next turn.
            super::new_map::wake();
        });
        if let Err(e) = spawned {
            return self.error(format!("the save did not start: {e}"));
        }
        self.saves.running = Some(Running { kind, label, started: Instant::now(), paths, made, rx });
    }

    /// Take the write in flight once it is done. [`App::poll_loads`] calls
    /// this between frames.
    pub(super) fn poll_saves(&mut self) -> bool {
        let Some(running) = self.saves.running.as_ref() else {
            return false;
        };
        let done = match running.rx.try_recv() {
            Ok(done) => Some(done),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let running = self.saves.running.take().expect("checked above");
        match done {
            Some((job, r)) => self.land_save(&job, running.kind, &running.paths, running.made, r),
            None => {
                #[cfg(feature = "native")]
                self.spark_fault(spark_guide::lines::FAULT_SAVE, "it stopped halfway");
                self.error("the save stopped");
            }
        }
        if std::mem::take(&mut self.saves.bake) {
            self.light_bake_saved();
        }
        // As a dispatched action leaves them (`App::run`).
        self.packages_changed();
        self.sync_tool_tabs(true);
        if let Some(save) = self.saves.again.take() {
            self.run(save);
        }
        if !self.saves.busy()
            && let Some(action) = self.saves.then.take()
        {
            self.dispatch(action);
        }
        true
    }

    /// Wait for the write in flight, and any asked for during it.
    pub fn wait_saves(&mut self) {
        while self.saves.busy() {
            if !self.poll_saves() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    /// What follows a write: `paths`, the recipes of the paths in it, go
    /// beside it. One that lands on another map (its own was closed
    /// meanwhile) says what it wrote and leaves that map alone.
    fn land_save(&mut self, job: &SaveJob, kind: Kind, paths: &path_tool::Recipes, made: Option<Keeps>, r: Result<Saved, String>) {
        let saved = match r {
            Ok(saved) => saved,
            Err(e) => {
                #[cfg(feature = "native")]
                self.spark_fault(spark_guide::lines::FAULT_SAVE, &e);
                return self.error(e);
            }
        };
        let n = saved.bytes();
        let open = self.session.is_of_open_map(job);
        let beside = match &kind {
            Kind::As(path) | Kind::Export(path) => Some(path_tool::paths_file_beside(path)),
            Kind::Package => None,
        };
        // The write is the open map's own save, not a copy of it.
        let mut own = false;
        match kind {
            Kind::As(path) if open => {
                own = self.session.landed(job, &saved);
                self.info(self.session.status().to_owned());
                self.saved_path = Some(path);
                self.push_sound_changes();
            }
            Kind::As(path) => self.info(format!("saved {} ({n} bytes)", path.display())),
            Kind::Package => {
                self.game_maps_stale = true;
                if let Some(made) = made {
                    self.keep_made_faces(&made);
                }
                if self.session.landed(job, &saved) {
                    self.info(self.session.status().to_owned());
                    #[cfg(feature = "native")]
                    self.plants_built_in(job.level());
                    self.package_saved(paths);
                } else {
                    self.refresh_packages();
                    self.info(format!("saved the map package ({n} bytes)"));
                }
            }
            Kind::Export(path) => {
                let home = match self.save_target() {
                    SaveTarget::File(file) => Some(file.display().to_string()),
                    SaveTarget::Package(dir) => Some(dir.display().to_string()),
                    SaveTarget::EditTarget(_) | SaveTarget::Nothing => None,
                };
                match home.filter(|_| open) {
                    Some(home) => {
                        self.info(format!("exported {} ({n} bytes); Save still writes {home}", path.display()));
                    }
                    None => {
                        own = self.session.landed(job, &saved);
                        self.info(format!("exported {} ({n} bytes)", path.display()));
                    }
                }
            }
        }
        if let Some(file) = beside
            && self.paths_saved(&file, paths)
            && own
        {
            self.paths_landed(paths);
        }
    }
}

#[cfg(test)]
#[path = "saves_tests.rs"]
mod tests;
