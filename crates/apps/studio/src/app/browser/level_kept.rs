//! The open level in the page's packages (docs/apps/studio-web/web-editor.md,
//! "What is kept"). What is placed on it, its paths and its flocks are
//! written as they change, to the documents `h2studio` saves them in
//! (`app/level_file.rs`, `app/creatures/file.rs`), and they are over the
//! level again when it opens.

use std::time::Duration;

use timeline::host_clock::Instant;

use super::App;

/// How long the level is left alone before it is written.
const STILL: Duration = Duration::from_millis(400);

/// What is kept of the open level.
#[derive(Default)]
pub(super) struct LevelKept {
    /// The level that was looked at, by its number (`App::level`).
    of: Option<u64>,
    /// The edits that were given to the package, by `Session::placement_rev`.
    written: Option<u64>,
    /// Why those are not in it.
    failed: Option<String>,
    /// The last seen, and since when.
    seen: Option<(u64, Instant)>,
}

impl App {
    /// Whether this browser keeps flocks for the open level.
    pub(super) fn keeps_flocks(&self) -> bool {
        self.session.creatures_doc().is_ok_and(|doc| doc.is_some())
    }

    /// The package that keeps the open level's flocks, by its name.
    pub(super) fn flocks_home(&self) -> String {
        self.package_name(&self.level_file.creatures.package.clone().unwrap_or_else(|| self.patch_package(None)))
    }

    /// Nothing of the level before is picked. What is in the hand stays.
    pub(super) fn forget_creatures(&mut self) {
        let on = self.creatures.on;
        self.creatures = Default::default();
        self.creatures.on = on;
    }

    /// Nothing of the level before is kept for the next.
    pub(super) fn forget_level_file(&mut self) {
        self.level_file = Default::default();
        self.level_kept = LevelKept::default();
    }

    /// Files of the last visit came back: the level is looked for in them,
    /// unless it was changed or found already.
    pub(crate) fn level_came_back(&mut self) {
        let file = &self.level_file;
        if file.package.is_none() && file.creatures.package.is_none() && !self.map_edited() {
            self.level_kept = LevelKept::default();
        }
    }

    /// Whether the package has the level as it is, but for what only a copy
    /// of the whole map holds.
    fn level_is_kept(&self) -> bool {
        let kept = &self.level_kept;
        kept.of == Some(self.level) && kept.failed.is_none() && kept.written == Some(self.session.placement_rev()) && !self.paths_unsaved()
    }

    /// Whether the open level has edits that no package and no copy has.
    pub(crate) fn map_edited(&self) -> bool {
        self.session.is_open() && self.session.is_dirty() && !(self.level_is_kept() && self.edits_beyond_lines().is_empty())
    }

    /// Whether a copy of the level would differ from the disc's.
    pub(crate) fn level_changed(&self) -> bool {
        // These lie beside a map and never in it.
        let beside = ["plants", "creatures", "fog"];
        self.session.is_open() && self.session.edits_beyond_lines().iter().any(|kind| !beside.contains(kind))
    }

    /// Each frame: puts what is kept over a level that opened, and writes
    /// what changed once it rests.
    pub(crate) fn keep_level(&mut self, now: Instant) {
        if !self.session.is_open() {
            return;
        }
        if self.level_kept.of != Some(self.level) {
            self.open_saved_level();
            // The paths are in the level that was laid.
            self.path_tool.read_again();
            // What was read from patches is an edit: Save, or the next one,
            // writes it.
            self.level_kept = LevelKept { of: Some(self.level), written: Some(self.session.placement_rev()), ..LevelKept::default() };
        }
        let rev = self.session.placement_rev();
        if self.level_kept.written == Some(rev) && !self.paths_unsaved() {
            return;
        }
        match self.level_kept.seen {
            Some((at, since)) if at == rev && now.saturating_duration_since(since) >= STILL => self.level_let_go(),
            Some((at, _)) if at == rev => crate::perf::keep_drawing("the level to be written"),
            _ => {
                self.level_kept.seen = Some((rev, now));
                crate::perf::keep_drawing("the level to be written");
            }
        }
    }

    /// Write what is not written yet: also before another level opens.
    pub(crate) fn level_let_go(&mut self) {
        if !self.session.is_open() || self.level_kept.of != Some(self.level) || self.level_is_kept() {
            return;
        }
        // One that went wrong is tried again at the next edit.
        let rev = self.session.placement_rev();
        if self.level_kept.failed.is_some() && self.level_kept.written == Some(rev) {
            return;
        }
        self.level_kept.written = Some(rev);
        let failed = self.write_level().err();
        if let Some(why) = failed.as_ref().filter(|why| self.level_kept.failed.as_ref() != Some(*why)) {
            self.error(format!("What is placed on the level is not kept: {why}"));
        }
        self.level_kept.failed = failed;
    }

    fn write_level(&mut self) -> Result<(), String> {
        let package = self.save_package(None)?;
        let placed = self.save_level(&package);
        let flocks = self.save_creatures(&package);
        match (placed, flocks) {
            (Ok(_), Ok(_)) => Ok(()),
            (Err(why), Ok(_)) | (Ok(_), Err(why)) => Err(why),
            (Err(one), Err(other)) => Err(format!("{one}. {other}")),
        }
    }
}
