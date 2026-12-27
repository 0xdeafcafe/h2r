//! The Scripts page in the browser (docs/apps/studio/design/scripts.md, "In
//! the browser"): what the page does where the native build starts an editor
//! on the computer or asks for a path. The scripts themselves are read,
//! compiled and drawn by the native build's files (`app/scripts.rs`,
//! `app/script_edit.rs`).

use std::path::Path;

use super::external;
use super::scripts::Target;
use super::shell::Doc;
use super::{Action, App};
use crate::web::shell::EXECUTABLE;
use crate::web::start::Ask;

/// The files of scripts and of a listing, as the page's picker takes them.
pub(crate) const SCRIPTS: &str = ".hsc";
pub(crate) const LISTING: &str = ".txt";

/// Where a listing is while the page is open. It is not kept for the next
/// visit.
const LISTINGS: &str = "/listing";

/// Said by what needs a level in front.
const OPEN_ONE: &str = "Open the level the scripts are of first";

/// Whether the file `name` is of scripts, or a listing.
pub fn takes_text(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(SCRIPTS) || name.ends_with(LISTING)
}

impl App {
    /// Whether the game's own file, which names functions and types, is
    /// beside the open map.
    pub(super) fn has_executable(&self) -> bool {
        self.start.bytes.as_ref().is_some_and(|disc| disc.has(EXECUTABLE))
    }

    /// The game's own file, beside the open map: where it is, and its bytes.
    /// Read inside [`super::art_reads::Disc::read`], which has them come.
    pub(super) fn game_file(&self) -> Result<(String, Vec<u8>), String> {
        if !self.has_executable() {
            return Err("the open disc or folder has no default.xbe".to_owned());
        }
        let path = Path::new(h2_web::scenario::MAPS).join(EXECUTABLE);
        let bytes = hostfs::portable::read(&path).map_err(|e| e.to_string())?;
        Ok((EXECUTABLE.to_owned(), bytes))
    }

    /// Nothing runs that a script could be put in.
    pub fn can_apply_script_to_test(&self) -> Result<(), &'static str> {
        Err(super::packages::NO_PLAY)
    }

    /// Show where a link of a script goes.
    pub(super) fn follow(&mut self, target: Target) {
        match target {
            Target::Item(item) => self.scripts.selected = Some(item),
            Target::Placement(kind, index) => {
                self.show_on_level(Action::Select(Some((kind, index))));
                self.dispatch(Action::FocusSelected);
            }
            Target::Volume(index) => self.show_on_level(Action::SelectVolume(Some(index))),
            Target::Tag(id) => self.open_doc(Doc::Tag(id)),
        }
    }

    fn show_on_level(&mut self, pick: Action) {
        match self.open_world() {
            Ok(()) => self.dispatch(pick),
            Err(why) => self.error(why),
        }
    }

    /// Download every script and global of the level as one file, which
    /// [`Self::text_came`] takes back.
    pub(super) fn scripts_download(&mut self) {
        match self.scripts_loaded() {
            Ok(l) => {
                let (name, bytes) = (format!("{}{SCRIPTS}", external::file_stem(&l.map)), external::working_text(l).into_bytes());
                self.start.ask(Ask::Download { name, bytes });
            }
            Err(why) => self.error(why),
        }
    }

    /// A file of scripts, or a script listing, was picked or dropped.
    pub(crate) fn text_came(&mut self, name: &str, bytes: &[u8]) {
        let done = if name.to_ascii_lowercase().ends_with(SCRIPTS) { self.scripts_came(bytes) } else { self.listing_came(name, bytes) };
        if let Err(why) = done {
            self.error(format!("{name}: {why}"));
        }
    }

    /// Compile what the file changes of the level's scripts, or adds, as one
    /// step to undo.
    fn scripts_came(&mut self, bytes: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is no text".to_owned())?;
        self.sync_scripts();
        if !self.session.is_open() {
            return Err(OPEN_ONE.to_owned());
        }
        let l = self.scripts_loaded()?;
        if let Some(map) = external::written_of(text).filter(|map| *map != l.map) {
            return Err(format!("it holds the scripts of {map}, and {} is open", l.map));
        }
        let context = external::context(l, self.session.scenario());
        let changes = external::changes(l, text, &context);
        let source = external::edits(text, &context, &changes);
        if source.is_empty() {
            self.info(if changes.removed.is_empty() { "The file is as the level has it" } else { "Nothing in the file differs. What it left out stays in the level" });
            return Ok(());
        }
        self.run_script_compile(&source, true);
        if !changes.removed.is_empty() {
            self.info(format!("What the file left out stays in the level: {}", changes.removed.join(", ")));
        }
        self.open_page("scripts")
    }

    fn listing_came(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let path = Path::new(LISTINGS).join(name);
        let _ = hostfs::remove_dir_all(LISTINGS);
        hostfs::create_dir_all(LISTINGS).and_then(|()| hostfs::write(&path, bytes)).map_err(|e| e.to_string())?;
        self.run_script(super::ScriptAction::SetDoc(Some(path)));
        Ok(())
    }

    /// Show the first script with text that is not in the level.
    pub(super) fn review_script_drafts(&mut self) -> Result<(), String> {
        let Some(key) = self.unsaved_script_drafts().into_iter().next() else { return Ok(()) };
        self.sync_scripts();
        let item = match self.scripts_loaded() {
            Ok(l) if l.map == key.map => l.entries.iter().find(|e| super::scripts::nav::Key::of(&l.map, e) == key).map(|e| e.source.item),
            Ok(l) => return Err(format!("{} is open: open {}, whose script {} has the changes", l.map, key.map, key.name)),
            Err(_) => return Err(format!("Open {}, whose script {} has the changes", key.map, key.name)),
        };
        self.scripts.selected = item.or(self.scripts.selected);
        self.open_page("scripts")
    }
}
