//! Scripts in VS Code and Zed (docs/apps/studio/external-editors.md): the scenario's HaloScript as a working copy on disk,
//! and the polling that keeps both kinds of script in step with their
//! files.
//!
//! The working copy is every global and script of the open map,
//! decompiled as the Scripts tab shows them, in one `.hsc` file under
//! `<data root>/scripts/<map>/`, with the context `h2 hs lsp` checks it
//! against beside it (`hs::ide::CONTEXT_FILE`: the executable's builtins
//! and types, and the scenario's names). Both are made from the user's own
//! map and executable and stay in the data root. A save there is read
//! back and checked here; which definitions differ from the map is
//! [`Changes`]. The map itself is not written: that needs the script
//! compiler (docs/apps/studio/rich-editors.md, "Scripts", slices H2 and H3).
//! When the map's scripts or names change in Studio, the context is
//! written again, and the working copy too while it holds no edits
//! ([`WorkingCopy::written`]); with edits it is left alone and marked
//! [`WorkingCopy::stale`].

use std::path::{Path, PathBuf};
use std::time::Instant;

use hs::ide::{self, Context};

use super::rules_edit::{self, DiskPoll, Launch, Launched, Watch, modified};
use super::scripts::Loaded;

mod text;
pub use text::{Changes, changes, context, edits, file_stem, working_text, written_of};

/// The file beside the working copy holding the text Studio last wrote,
/// so a working copy left from an earlier session is written over only
/// when it holds no edits.
pub const BASE_FILE: &str = ".h2hs-base.hsc";

/// The open map's working copy.
pub struct WorkingCopy {
    pub map: String,
    pub path: PathBuf,
    pub context: Context,
    /// What Studio last wrote to the file (also in [`BASE_FILE`]); empty
    /// when the file held edits from before.
    pub written: String,
    /// The file's text as last read.
    pub text: String,
    pub watch: Watch,
    pub problems: Vec<ide::Diagnostic>,
    pub changes: Changes,
    /// The map's scripts changed while the file held edits: Studio did
    /// not write over them, so the file is of an older map.
    pub stale: bool,
    /// The scripts' read it was made from (`ScriptsTool::for_rev`).
    pub(crate) for_rev: Option<Option<u64>>,
    /// The editor's start ([`super::rules_edit::launch`]).
    pub launched: Option<Launched>,
}

impl WorkingCopy {
    /// Problems and changes again, for the text as it is now.
    pub(crate) fn check(&mut self, l: &Loaded) {
        self.problems = ide::diagnostics(&self.text, &self.context);
        self.changes = changes(l, &self.text, &self.context);
    }

    /// The 1-based line `name` starts on in the file, else 1.
    pub fn line_of(&self, name: &str) -> u32 {
        ide::definitions(&self.text, &self.context)
            .into_iter()
            .find(|d| d.name == name)
            .map_or(1, |d| d.line + 1)
    }

    /// One line for the log and the Scripts page.
    pub fn summary(&self) -> String {
        let file = self
            .path
            .file_name()
            .map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let errors = self.problems.iter().filter(|p| p.severity == ide::severity::ERROR).count();
        let problems = match errors {
            0 => String::new(),
            1 => ", 1 error".to_owned(),
            n => format!(", {n} errors"),
        };
        if self.changes.is_empty() {
            format!("{file}: as the map has it{problems}")
        } else {
            format!("{file}: {}{problems}", self.changes.describe())
        }
    }
}

/// Where a map's working copy goes: `<data root>/scripts/<map>/<map>.hsc`.
pub fn working_path(data_root: &Path, map: &str) -> PathBuf {
    let stem = file_stem(map);
    data_root
        .join("scripts")
        .join(&stem)
        .join(format!("{stem}.{}", ide::EXTENSION))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

impl super::App {
    /// Writes the open map's working copy and its context, or (for the map
    /// it already has) refreshes the context and keeps the file; watches
    /// the file. Returns the file and the 1-based line of `name` (the
    /// shown definition when `None`).
    pub fn script_working_copy(&mut self, name: Option<&str>) -> Result<(PathBuf, u32), String> {
        self.sync_scripts();
        let root = self.data_root();
        let for_rev = self.scripts.for_rev;
        let l = self.scripts_loaded()?;
        let ctx = self.script_context(l);
        let fresh = working_text(l);
        let path = working_path(&root, &l.map);
        let dir = path.parent().expect("a folder").to_path_buf();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        write(&dir.join(ide::CONTEXT_FILE), &ctx.to_json())?;
        let base_path = dir.join(BASE_FILE);
        let disk = std::fs::read_to_string(&path).ok();
        let base = std::fs::read_to_string(&base_path).ok();
        let (written, text, stale) = match disk {
            // No file, or one with no edits: the map's scripts as they are.
            None => (fresh.clone(), fresh.clone(), false),
            Some(d) if Some(&d) == base.as_ref() || d == fresh => (fresh.clone(), fresh.clone(), false),
            // Edits from before: kept.
            Some(d) => {
                let stale = base.as_ref().is_some_and(|b| *b != fresh);
                (String::new(), d, stale)
            }
        };
        if !written.is_empty() {
            write(&path, &written)?;
            write(&base_path, &written)?;
        }
        let map = l.map.clone();
        let mut wc = WorkingCopy {
            map,
            watch: Watch::new(path.clone(), modified(&path)),
            path: path.clone(),
            context: ctx,
            written,
            text,
            problems: Vec::new(),
            changes: Changes::default(),
            stale,
            for_rev,
            launched: None,
        };
        wc.check(l);
        let shown = name.map(str::to_owned).or_else(|| {
            self.scripts
                .selected
                .and_then(|i| l.entry(i))
                .map(|e| e.source.name.clone())
        });
        let line = shown.map_or(1, |n| wc.line_of(&n));
        if !wc.changes.is_empty() {
            self.info(format!("kept your edits: {}", wc.summary()));
        }
        self.scripts.external = Some(wc);
        Ok((path, line))
    }

    /// The working copy ([`Self::script_working_copy`]) and the ways to
    /// open it in `only` (`code`, `zed`) or any editor at the definition
    /// `name` (the shown one when `None`); started when `launch`.
    pub fn open_scripts_in_editor(
        &mut self,
        name: Option<&str>,
        only: Option<&str>,
        launch: bool,
    ) -> Result<(PathBuf, u32, Vec<Launch>), String> {
        let (path, line) = self.script_working_copy(name)?;
        let launches = rules_edit::editor_launches_here_at(&path, Some((line, 1)), only);
        if launch {
            if launches.is_empty() {
                return Err(rules_edit::no_editor(only));
            }
            if let Some(w) = &mut self.scripts.external {
                w.launched = Some(rules_edit::launch(launches.clone()));
            }
            self.info(format!("Opening {} at line {line}", path.display()));
        }
        Ok((path, line, launches))
    }

    /// Once a frame, window or not (`ui::frame`, `Api::serve_once`): the
    /// outside editors' starts, the game type script's file both ways
    /// (`RulesEditor::poll_disk`, `RulesEditor::sync_out`), and the
    /// working copy ([`Self::check_working_copy`]).
    pub fn poll_external(&mut self, now: Instant) {
        if let Some(done) = self.rules.take_launched() {
            match done {
                Ok(how) => self.info(format!("Opened the script with {how}")),
                Err(why) => self.error(why),
            }
        }
        match self.rules.poll_disk(now) {
            DiskPoll::Nothing => {}
            DiskPoll::Took => self.rules_took_from_disk(),
            DiskPoll::Asked => self.info(
                "The script's file changed on disk and here: pick which to keep in the Game type script window.",
            ),
        }
        self.rules.sync_out(now);
        let launched = self
            .scripts
            .external
            .as_mut()
            .and_then(|w| w.launched.as_ref()?.lock().ok()?.take());
        if let Some(done) = launched {
            if let Some(w) = &mut self.scripts.external {
                w.launched = None;
            }
            match done {
                Ok(how) => self.info(format!("Opened the scripts with {how}")),
                Err(why) => self.error(why),
            }
        }
        self.check_working_copy(now, false);
    }

    /// The game type script took the file's text: say so, and reload it
    /// into the paired game while reload on save is on.
    pub fn rules_took_from_disk(&mut self) {
        let name = self.rules.title.clone();
        self.info(format!("{name}: took the changes saved on disk"));
        let paired = self.pairing.link.as_ref().is_some_and(|l| l.paired);
        if paired
            && self.rules.reload_on_save
            && let Err(why) = self.rules.queue_reload()
        {
            self.error(format!("Script not reloaded: {why}"));
        }
    }

    /// At most once a `WATCH_EVERY` (every time with `force`): the map's
    /// scripts read again when the scenario changed, the context and an
    /// unedited working copy written again, and a save of the working copy
    /// read and checked. Returns whether anything changed.
    pub fn check_working_copy(&mut self, now: Instant, force: bool) -> bool {
        let Some(mut wc) = self.scripts.external.take() else {
            return false;
        };
        if !force && !wc.watch.due(now) {
            self.scripts.external = Some(wc);
            return false;
        }
        self.sync_scripts();
        if !self.scripts_loaded().is_ok_and(|l| l.map == wc.map) {
            self.info(format!(
                "{}: no longer followed: its map is not open",
                wc.path.display()
            ));
            return true;
        }
        let l = self.scripts_loaded().expect("checked above");
        let mut changed = false;
        let names = self.level_name_index();
        if self.scripts.for_rev != wc.for_rev
            || wc.context.name_index.as_ref().is_none_or(|old| !old.same_snapshot(&names))
        {
            wc.for_rev = self.scripts.for_rev;
            wc.context = self.script_context(l);
            let dir = wc.path.parent().map(Path::to_path_buf).unwrap_or_default();
            let mut notes = Vec::new();
            if let Err(e) = write(&dir.join(ide::CONTEXT_FILE), &wc.context.to_json()) {
                notes.push(e);
            }
            let fresh = working_text(l);
            if fresh != wc.written {
                if !wc.written.is_empty() && wc.text == wc.written {
                    match write(&wc.path, &fresh).and_then(|()| write(&dir.join(BASE_FILE), &fresh)) {
                        Ok(()) => {
                            wc.written = fresh.clone();
                            wc.text = fresh;
                            wc.watch.seen = modified(&wc.path);
                        }
                        Err(e) => notes.push(e),
                    }
                } else if !wc.stale {
                    wc.stale = true;
                    notes.push(format!(
                        "the map's scripts changed while {} has edits: ick did not write over them",
                        wc.path.display()
                    ));
                }
            }
            wc.check(l);
            changed = true;
            for n in notes {
                self.info(n);
            }
        }
        if wc.watch.changed(modified(&wc.path))
            && let Ok(disk) = std::fs::read_to_string(&wc.path)
            && disk != wc.text
        {
            wc.text = disk;
            wc.check(self.scripts_loaded().expect("checked above"));
            self.info(wc.summary());
            changed = true;
        }
        self.scripts.external = Some(wc);
        changed
    }
}

#[cfg(test)]
#[path = "external_tests.rs"]
mod tests;
