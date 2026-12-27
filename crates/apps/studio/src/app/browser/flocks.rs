//! The level's flocks in the browser (docs/apps/studio/creatures.md, "In a
//! browser"). A patched copy has none of ours, so they are written as they
//! change, to the documents `h2studio` saves them in: the creatures document
//! in the package that has it already, else in the one saves go to, and
//! beside it a level document with the boxes they stay in and no other edit.
//! Both are over the level again when it opens.

use std::time::Duration;

use content::creatures_doc::{self, CreaturesDoc};
use content::level_doc::{self, LevelDoc};
use content::package::{Kind, Maps};
use timeline::host_clock::Instant;

use super::{App, package_doc};

/// How long the level is left alone before its flocks are written.
const STILL: Duration = Duration::from_millis(400);

/// What is kept of the open level's flocks.
#[derive(Default)]
pub(super) struct FlocksKept {
    /// The level that was looked at, by its number (`App::level`).
    of: Option<u64>,
    /// The package that has some for it.
    home: Option<String>,
    /// Why they are not the ones shown. Nothing is written over those.
    unread: Option<String>,
    /// The edits that are written, by `Session::placement_rev`.
    written: Option<u64>,
    /// The last seen, and since when.
    seen: Option<(u64, Instant)>,
}

/// Whether `doc` says nothing but the boxes. Another one is written by
/// `h2studio`, and a page would take the rest of it away.
fn boxes_alone(doc: &LevelDoc) -> bool {
    let boxes = |kind: &str| level_doc::shapes().iter().any(|s| s.kind.is_none() && s.name == kind);
    doc.names.is_none() && doc.named.is_empty() && doc.blocks.iter().all(|b| boxes(&b.kind))
}

/// `n` flocks, in words.
fn words(n: usize) -> String {
    format!("{n} flock{}", if n == 1 { "" } else { "s" })
}

impl App {
    /// Why the flocks kept for the open level are not shown.
    pub(super) fn flocks_unread(&self) -> Option<&str> {
        self.flocks_kept.unread.as_deref()
    }

    /// Whether this browser keeps flocks for the open level.
    pub(super) fn keeps_flocks(&self) -> bool {
        self.session.creatures_doc().is_ok_and(|doc| doc.is_some())
    }

    /// The package that keeps the open level's flocks, by its name.
    pub(super) fn flocks_home(&self) -> String {
        self.package_name(&self.flocks_kept.home.clone().unwrap_or_else(|| self.patch_package(None)))
    }

    /// Nothing of the level before is picked. What is in the hand stays.
    pub(super) fn forget_creatures(&mut self) {
        let on = self.creatures.on;
        self.creatures = Default::default();
        self.creatures.on = on;
        self.flocks_kept = Default::default();
    }

    /// Files of the last visit came back: they are looked at again, unless
    /// the level has flocks of ours already.
    pub(crate) fn flocks_came_back(&mut self) {
        if self.flocks_kept.home.is_none() && !self.keeps_flocks() {
            self.flocks_kept = Default::default();
        }
    }

    /// Each frame: puts what is kept over a level that opened, and writes
    /// what changed once it rests.
    pub(crate) fn keep_flocks(&mut self, now: Instant) {
        if !self.session.is_open() {
            return;
        }
        if self.flocks_kept.of != Some(self.level) {
            self.flocks_kept = FlocksKept { of: Some(self.level), ..Default::default() };
            if let Err(why) = self.lay_flocks() {
                self.error(format!("The creatures kept for this level are not shown ({why}). They are left as they are, for the level they were made in"));
                self.flocks_kept.unread = Some(why);
            }
            self.flocks_kept.written = Some(self.session.placement_rev());
        }
        let rev = self.session.placement_rev();
        if self.flocks_kept.written == Some(rev) {
            return;
        }
        match self.flocks_kept.seen {
            Some((at, since)) if at == rev && now.saturating_duration_since(since) >= STILL => self.flocks_let_go(),
            Some((at, _)) if at == rev => crate::perf::keep_drawing("the flocks to be written"),
            _ => {
                self.flocks_kept.seen = Some((rev, now));
                crate::perf::keep_drawing("the flocks to be written");
            }
        }
    }

    /// Write what is not written yet: also before another level opens.
    pub(super) fn flocks_let_go(&mut self) {
        let rev = self.session.placement_rev();
        let kept = &self.flocks_kept;
        if !self.session.is_open() || kept.of != Some(self.level) || kept.written == Some(rev) || kept.unread.is_some() {
            return;
        }
        // One that went wrong is tried again at the next edit.
        self.flocks_kept.written = Some(rev);
        if let Err(why) = self.write_flocks() {
            self.error(format!("The flocks are not kept: {why}"));
        }
    }

    fn lay_flocks(&mut self) -> Result<(), String> {
        let Some(map) = self.session.map_name().map(str::to_owned) else { return Ok(()) };
        let data = self.data_root();
        // The package a save goes to before the others that are on.
        let first = self.patch_package(None);
        let mut from = self.stack_packages();
        from.reverse();
        from.sort_by_key(|p| *p != first);
        let text = |package: &str, kind, file: String| package_doc::item_file(&data, package, kind, &file).map_err(|e| e.to_string());
        let mut found = None;
        for package in from {
            let Some(flocks) = text(&package, Kind::Creatures, creatures_doc::file(&map))? else { continue };
            if let Some((shown, _)) = &found {
                self.notice(format!("{map}: {} has creatures for it too, and only {}'s are shown", self.package_name(&package), self.package_name(shown)));
                continue;
            }
            found = Some((package, flocks));
        }
        let Some((package, flocks)) = found else { return Ok(()) };
        self.flocks_kept.home = Some(package.clone());
        let flocks = CreaturesDoc::parse(&flocks)?;
        if let Some(boxes) = text(&package, Kind::Level, level_doc::file(&map))? {
            self.session.open_level(&LevelDoc::parse(&boxes)?).map_err(|e| e.to_string())?;
        }
        self.session.open_creatures(&flocks).map_err(|e| e.to_string())?;
        self.info(format!("{map}: with the {} this browser keeps for it", words(flocks.flocks.len())));
        Ok(())
    }

    fn write_flocks(&mut self) -> Result<(), String> {
        let flocks = self.session.creatures_doc().map_err(|e| e.to_string())?;
        let home = self.flocks_kept.home.clone();
        if flocks.is_none() && home.is_none() {
            return Ok(());
        }
        let map = self.session.map_name().ok_or("no level is open")?.to_owned();
        let boxes = match &flocks {
            Some(_) => self.session.volumes_doc().map_err(|e| e.to_string())?,
            None => None,
        };
        let (data, package) = (self.data_root(), home.unwrap_or_else(|| self.patch_package(None)));
        package_doc::package_dir(&data, &package)?;
        let there = package_doc::item_file(&data, &package, Kind::Level, &level_doc::file(&map)).map_err(|e| e.to_string())?;
        if let Some(there) = there
            && !boxes_alone(&LevelDoc::parse(&there)?)
        {
            return Err(format!("{} also places things in {map}, which a page cannot write again. h2studio can", self.package_name(&package)));
        }
        let put = |kind, file: String, text: Option<String>| {
            let maps = Maps::Names(vec![map.clone()]);
            package_doc::put_item_file(&data, &package, kind, &file, maps, &text.unwrap_or_default()).map(drop).map_err(|e| e.to_string())
        };
        put(Kind::Level, level_doc::file(&map), boxes.map(|d| d.to_toml()).transpose()?)?;
        put(Kind::Creatures, creatures_doc::file(&map), flocks.as_ref().map(|d| d.to_toml()).transpose()?)?;
        self.flocks_kept.home = flocks.is_some().then_some(package);
        self.session.mark_flocks_saved();
        self.packages_changed();
        Ok(())
    }
}
