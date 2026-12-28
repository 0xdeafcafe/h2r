//! A map made in place of another of its name (docs/apps/studio/editor-scenario.md,
//! "In place of another map"): what goes with the one that was there, and how
//! it comes back.
//!
//! ```text
//!  map.new {replace}, the dialog ─► clear_name ─► starter_map::write ─► finish_new_map
//!    the files that go by the name:  starter_map::replaced  ─┐
//!    its labels, and what packages
//!    have for it alone:              rest_aside            ─┴► studio/replaced-maps/
//!    what is held of it here:         forget_map
//!  map.bring_back, File > Bring back the replaced map ─► the same, the other way
//!  structure.import {map}: a copy goes to studio/replaced-maps/, and the rest stays
//! ```
//!
//! Each of them is an entry in History (`app::past::maps`).
//!
//! In the browser a build has no map to move: `app::made_maps` moves the one
//! that is there. The map itself, tens of megabytes, stays with the page, which
//! is told by the folder of each which ones to keep (`web::made::kept_layers`).

use std::path::{Path, PathBuf};

use hostfs as fs;
use starter_map::replaced::{self, Replaced};

#[cfg(feature = "native")]
use super::pending_edits::Scope;
#[cfg(feature = "native")]
use super::structure::read_report;
use super::structure::StructureError::{self, Failed, NoDocument, Refused};
use super::{App, package_doc};
#[cfg(feature = "native")]
use super::{Action, light_bake, map_text};

/// What was taken out of the packages, in a replaced map's folder.
const RECORD: &str = "packages.yaml";
/// The files of it, by package.
const FILES: &str = "packages";
/// There when its plants were not built in yet, in the browser.
#[cfg(not(feature = "native"))]
const PLANTS: &str = "plants-wait";

#[cfg(feature = "native")]
/// Moves the labels put on map `name`, whose package is under `from`, to where
/// they go in the other of the two folders: they are kept by the map's name
/// and its scenario's (`app::map_text`).
fn move_labels(name: &str, package: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let report = read_report(&content::store::maps_dir(package).join(name));
    let Some(scenario) = report["scenario"].as_str() else { return Ok(()) };
    let file = map_text::file_of_made(name, scenario);
    let (from, to) = (from.join(&file), to.join(&file));
    if !fs::exists(&from).unwrap_or(false) {
        return Ok(());
    }
    let made = to.parent().map_or(Ok(()), fs::create_dir_all);
    made.and_then(|()| fs::rename(&from, &to)).map_err(|e| format!("the labels on {name}: {}: {e}", from.display()))
}

/// A map that is back.
#[derive(Debug)]
pub struct Back {
    pub map: Replaced,
    /// The number of the one that made way for it, if there was one.
    pub replaced: Option<u32>,
    /// What of it could not be put back in its package, in words, and is
    /// still in `folder`.
    pub left: Vec<String>,
    pub folder: PathBuf,
}

fn recorded(folder: &Path) -> Result<Vec<package_doc::Share>, String> {
    let file = folder.join(RECORD);
    match fs::read_to_string(&file) {
        Ok(text) => serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

fn record(folder: &Path, shares: &[package_doc::Share]) -> Result<(), String> {
    let text = serde_yaml_ng::to_string(shares).map_err(|e| e.to_string())?;
    let file = folder.join(RECORD);
    fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
}

impl App {
    /// Why map `name` is not to be moved out of the way: it is kept as it is
    /// saved, so its unsaved edits would be lost.
    pub(crate) fn replace_refusal(&self, name: &str) -> Option<String> {
        if self.opened_package() != Some(name) {
            return None;
        }
        #[cfg(feature = "native")]
        let what: Vec<String> = self.pending_edits(Scope::Map).iter().map(|e| e.label(self)).collect();
        #[cfg(not(feature = "native"))]
        let what: Vec<String> = self.unsaved_rows().into_iter().filter(|(e, _)| e.goes_with_the_map()).map(|(_, words)| words).collect();
        (!what.is_empty()).then(|| {
            format!("{name} has unsaved edits ({}): save them or let them go first. A map that is replaced is kept as it was saved", what.join(", "))
        })
    }

    /// [`Self::ready_name`] for a map that another takes the place of, and a
    /// save point before that.
    pub(super) fn clear_name(&mut self, name: &str) -> Result<(), String> {
        self.ready_name(name)?;
        self.past_before(&format!("Before {} was replaced", replaced::title(&self.data_root(), name)));
        Ok(())
    }

    /// Has all that is known of map `name` in its files, which are about to be
    /// moved, and nothing at work on them.
    fn ready_name(&mut self, name: &str) -> Result<(), String> {
        if let Some(why) = self.replace_refusal(name) {
            return Err(why);
        }
        #[cfg(feature = "native")]
        if let Some((map, _)) = self.light_bake_active()
            && light_bake::same_map(&map, name)
            && let Some(job) = self.light_bake.running_job()
        {
            self.light_bake_stop(job)?;
        }
        super::environment::level_docs::flush(self);
        Ok(())
    }

    /// Nothing that is held here of the map that was called `name` is the new
    /// one's.
    pub(super) fn forget_map(&mut self, name: &str) {
        super::environment::level_docs::read_again(self);
        if self.pairing.environment.map.as_deref() == Some(name) {
            self.pairing.environment.map = None;
        }
        if self.opened_package() == Some(name) {
            self.desk_mut().terrain_forget();
        }
        #[cfg(feature = "native")]
        self.forget_map_text();
        self.standing.forget(name);
        self.building.forget(name);
        self.blockout.forget(name);
        self.plan.forget(name);
    }

    /// Puts with replaced map `id` of `name` what is of it elsewhere: the
    /// labels on it, and what the packages have for it and no other.
    pub(super) fn rest_aside(&mut self, name: &str, id: u32) {
        let data = self.data_root();
        let folder = replaced::folder(&data, name, id);
        #[cfg(feature = "native")]
        if let Err(why) = move_labels(name, &folder, &data, &folder) {
            self.error(why);
        }
        #[cfg(not(feature = "native"))]
        self.plants_aside(name, &folder);
        // A level of the disc has the name too, and edits of its own.
        #[cfg(not(feature = "native"))]
        if self.disc_has(name) {
            return;
        }
        #[cfg(feature = "native")]
        if self.maps().iter().any(|m| m.eq_ignore_ascii_case(name)) {
            return;
        }
        let mut shares = Vec::new();
        for (package, _, _) in self.known_packages().into_iter().filter(|(_, _, local)| *local) {
            match package_doc::share_of(&data, &package, name) {
                Ok(share) => shares.extend(share),
                Err(why) => self.error(format!("{package}: what it has for the {name} that was replaced is still in it: {why}")),
            }
        }
        if shares.is_empty() {
            return;
        }
        // Known before any of it goes.
        if let Err(why) = record(&folder, &shares) {
            return self.error(format!("What packages have for the {name} that was replaced is still in them: {why}"));
        }
        let all = shares.len();
        let mut stay = Vec::new();
        shares.retain(|share| {
            let taken = package_doc::take_share(&data, share, name, &folder.join(FILES).join(&share.package));
            stay.extend(taken.as_ref().err().map(|why| format!("{}: what it has for the {name} that was replaced is still in it: {why}", share.package)));
            taken.is_ok()
        });
        if shares.len() != all {
            stay.extend(record(&folder, &shares).err());
        }
        for why in stay {
            self.error(why);
        }
        self.packages_changed();
        self.refresh_package_document();
    }

    /// Puts back what [`Self::rest_aside`] moved, once the map itself is back,
    /// and answers what could not be.
    fn rest_back(&mut self, name: &str, folder: &Path, shares: &[package_doc::Share]) -> Vec<String> {
        let data = self.data_root();
        #[cfg(feature = "native")]
        let mut left: Vec<String> = move_labels(name, &data, folder, &data).err().into_iter().collect();
        #[cfg(not(feature = "native"))]
        let mut left: Vec<String> = self.plants_back(name, folder).err().into_iter().collect();
        for share in shares {
            match package_doc::give_share(&data, share, name, &folder.join(FILES).join(&share.package)) {
                Ok(not) => left.extend(not),
                Err(why) => left.push(format!("{}: {why}", share.package)),
            }
        }
        if !shares.is_empty() {
            self.packages_changed();
            self.refresh_package_document();
        }
        left
    }

    /// Puts replaced map `id` of `name` (the last one, when `None`) back and
    /// opens it (`map.bring_back`). The one that is there takes its place
    /// among the replaced, so it can be brought back in turn.
    pub fn bring_back_map(&mut self, name: &str, id: Option<u32>) -> Result<Back, StructureError> {
        self.structure_package_dir(name)?;
        self.swaps_now().map_err(Refused)?;
        let map = replaced::list(&self.data_root(), name).into_iter().find(|r| id.is_none_or(|id| r.id == id));
        let map = map.ok_or_else(|| {
            NoDocument(match id {
                Some(id) => format!("there is no replaced map {id} called {name}: map.replaced lists them"),
                None => format!("no map called {name} was replaced"),
            })
        })?;
        let title = map.title.clone();
        let back = self.swap_map(name, map, true)?;
        self.open_made_map(name);
        self.info(match back.replaced {
            Some(_) => format!("{title} is back as it was. How it was until now can be brought back the same way"),
            None => format!("{title} is back"),
        });
        Ok(back)
    }

    /// Opens map `name`, which was made here.
    pub(super) fn open_made_map(&mut self, name: &str) {
        #[cfg(feature = "native")]
        self.dispatch(Action::OpenPackageEntry(name.to_owned()));
        #[cfg(not(feature = "native"))]
        self.start.ask(crate::web::start::Ask::Map(crate::web::made::path_of(name)));
    }

    /// Notes with the map `name` that goes to `folder` that its plants wait to
    /// be built in, and that the next one's do not.
    #[cfg(not(feature = "native"))]
    fn plants_aside(&mut self, name: &str, folder: &Path) {
        if !self.plants_wait.has(name) {
            return;
        }
        let noted = fs::write(folder.join(PLANTS), "").and_then(|()| self.plants_wait.set(name, false));
        if let Err(why) = noted {
            self.error(format!("that {name} has plants to build in was not kept: {why}"));
        }
    }

    /// The other way.
    #[cfg(not(feature = "native"))]
    fn plants_back(&mut self, name: &str, folder: &Path) -> Result<(), String> {
        let waits = fs::exists(folder.join(PLANTS)).unwrap_or(false);
        self.plants_wait.set(name, waits).map_err(|why| format!("that its plants wait to be built in: {why}"))
    }

    /// Whether maps can be moved now, or why not.
    pub(super) fn swaps_now(&self) -> Result<(), String> {
        if self.new_map_running().is_some() {
            return Err("a map is being built: ask again when it is done".into());
        }
        #[cfg(feature = "native")]
        let opening = self.loads.busy();
        #[cfg(not(feature = "native"))]
        let opening = self.start.reading.is_some();
        if opening {
            return Err("a level is opening: ask again when it is there".into());
        }
        #[cfg(feature = "native")]
        self.held_by_sharing()?;
        Ok(())
    }

    /// Puts replaced map `map` of `name` where the one of that name is, which
    /// takes its place among the replaced, and opens nothing. `point` has a
    /// save point made first.
    pub(super) fn swap_map(&mut self, name: &str, map: Replaced, point: bool) -> Result<Back, StructureError> {
        let data = self.data_root();
        // The same level keeps its labels and what the packages have for it.
        // For another they are with the one of that level that was moved.
        let same = replaced::same_level(&data, name, map.id);
        let with = replaced::moved_with(&data, name, map.id).unwrap_or(map.id);
        let folder = replaced::folder(&data, name, with);
        let shares = if same { Vec::new() } else { recorded(&folder).map_err(Failed)? };
        self.ready_name(name).map_err(Refused)?;
        if point {
            self.past_before(&format!("Before an earlier {} came back", map.title));
        }
        let now = replaced::bring_back(&data, name, map.id).map_err(|e| Failed(e.to_string()))?;
        let mut left = Vec::new();
        if !same {
            if let Some(now) = now {
                self.rest_aside(name, now);
            }
            left = self.rest_back(name, &folder, &shares);
        }
        if left.is_empty() && !same && with != map.id {
            // It is put back once.
            let _ = fs::remove_file(folder.join(RECORD));
            let _ = fs::remove_dir_all(folder.join(FILES));
        }
        if left.is_empty() || with != map.id {
            replaced::forget(&data, name, map.id);
        }
        if !left.is_empty() {
            self.error(format!("{name} is back, but for {}. That is still in {}", left.join("; "), folder.display()));
        }
        #[cfg(feature = "native")]
        self.refresh_packages();
        #[cfg(not(feature = "native"))]
        self.made_maps.look();
        self.forget_map(name);
        #[cfg(feature = "native")]
        {
            self.game_maps_stale = true;
        }
        self.past_map_changed(super::past::MapChange {
            map: name.to_owned(),
            title: map.title.clone(),
            gone: now,
            back: Some(map.id),
            structure: same,
            by: super::package_journal::by(),
        });
        Ok(Back { map, replaced: now, left, folder })
    }

    /// Why File > Bring back the replaced map can't run, if it can't.
    pub(crate) fn bring_back_off(&self) -> Option<&'static str> {
        if self.new_map_running().is_some() {
            return Some("A new map is building");
        }
        #[cfg(feature = "native")]
        if self.sharing().is_some() {
            return Some("A map is being shared");
        }
        let Some(name) = self.opened_package() else {
            return Some("Open the map that took its place first");
        };
        if replaced::last(&self.data_root(), name).is_none() {
            return Some("The open map took no other's place");
        }
        self.structures_unsaved().then_some("Save the map first")
    }

    /// File > Bring back the replaced map: the one the open map took the
    /// place of.
    pub(crate) fn run_bring_back(&mut self) {
        let Some(name) = self.opened_package().map(str::to_owned) else { return };
        if let Err(why) = self.bring_back_map(&name, None) {
            self.error(why.to_string());
        }
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "replaced_map_tests.rs"]
mod tests;
