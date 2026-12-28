//! Copying in the shared maps a folder of Custom Edition levels lacks
//! (docs/apps/studio/design/games.md, "A file that is missing"). The
//! looking, the checking and the copying are `h1_store::shared_maps`', on a
//! worker; the levels that lacked them are tried again once a look at the
//! folder has the files in it, since a conversion is refused for a folder
//! that is not as it was looked at.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use h1_store::shared_maps;
use h1_store::sources::ce_dir;

use super::App;
use super::games::{Row, Said, What};
use super::new_map::wake;

/// Files that are looked for, and what waits for them.
pub struct Copying {
    /// The source the levels are of.
    id: String,
    /// The levels that lack them, by the store's name.
    levels: Vec<String>,
    /// `bitmaps.map and sounds.map`.
    files: String,
    rx: Receiver<Result<(), String>>,
    /// When they were all in.
    done: Option<Instant>,
}

/// What the levels of `row` lack, each file once.
fn lacked(row: &Row) -> Vec<&'static str> {
    let mut files: Vec<&'static str> = row.failed().flat_map(|l| l.lacks.iter().copied()).collect();
    files.sort_unstable();
    files.dedup();
    files
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The files that are looked for and copied in now.
    pub fn games_copying(&self) -> Option<&str> {
        self.games.copying.as_ref().map(|c| c.files.as_str())
    }

    /// Find what the levels of the source `id` lack at `from`, a file or a
    /// folder, copy it in beside them and try them again.
    pub fn games_copy_in(&mut self, id: &str, from: &Path) -> Result<(), String> {
        if self.games.copying.is_some() {
            return Err("Another file is being looked for".to_owned());
        }
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or("It is not in the list any more")?;
        let files = lacked(row).join(" and ");
        if files.is_empty() {
            return Err("No level of it lacks a file that can be copied in".to_owned());
        }
        if !from.exists() {
            return Err(format!("There is nothing at {}", from.display()));
        }
        if from.is_file() && from.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso") || e.eq_ignore_ascii_case("xiso")) {
            return Err(format!("ick can't look for {files} in a disc image. Open the image on the computer, then choose the disc it shows"));
        }
        let lack = || row.failed().filter(|l| !l.lacks.is_empty());
        let maps: Vec<String> = lack().map(|l| l.file.clone()).collect();
        let (dir, from) = (ce_dir(&row.path), from.to_owned());
        let (tx, rx) = mpsc::channel();
        let work = move || {
            let _ = tx.send(shared_maps::bring(&dir, &maps, &from).map(|_| ()));
            wake();
        };
        std::thread::Builder::new().name("studio-shared-maps".into()).spawn(work).map_err(|e| e.to_string())?;
        self.games.said = None;
        self.games.copying = Some(Copying { id: id.to_owned(), levels: lack().map(|l| l.stem.clone()).collect(), files, rx, done: None });
        Ok(())
    }

    /// Take the file or the folder at `path` that somebody dropped on the
    /// page or picked there: a file a level failed for want of goes in
    /// beside that level, and all else is one more for the list.
    pub fn games_take(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let rows = self.games_rows();
        let wants = |row: &&Row| lacked(row).iter().any(|file| *file == name);
        // The one that is picked has it first.
        let id = self.games_picked(&rows).filter(wants).or_else(|| rows.iter().find(wants)).map(|r| r.id.clone());
        let Some(id) = id.filter(|_| path.is_file()) else { return self.games_add(path) };
        match self.games_copy_in(&id, path) {
            Ok(()) => self.games_pick(&id),
            Err(why) => self.games.said = Some(Said::NotCopied(why)),
        }
    }

    /// Take what came of the copying, and try the levels again.
    pub(super) fn poll_games_shared(&mut self) {
        let Some(c) = &mut self.games.copying else { return };
        if c.done.is_none() {
            let came = match c.rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("ick stopped looking for it".to_owned()),
                Ok(came) => came,
            };
            if let Err(why) = came {
                self.games.copying = None;
                self.games.said = Some(Said::NotCopied(why));
                return;
            }
            c.done = Some(Instant::now());
            self.content_rescan();
        }
        let Some(c) = &self.games.copying else { return };
        // A look that began before the files were there has the old folder.
        if !self.content().is_some_and(|look| c.done.is_some_and(|done| look.began >= done)) {
            return;
        }
        let Some(c) = self.games.copying.take() else { return };
        if let Err(why) = self.games_convert(&c.id, What::levels(c.levels)) {
            self.games.said = Some(Said::Refused(why));
        }
    }

    /// Wait for the copying to end (tests).
    #[cfg(test)]
    fn wait_games_shared(&mut self) {
        let Some(c) = &mut self.games.copying else { return };
        let came = c.rx.recv().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(came).unwrap();
        c.rx = rx;
        self.poll_games_shared();
    }
}

#[cfg(test)]
#[path = "games_shared_tests.rs"]
mod tests;
