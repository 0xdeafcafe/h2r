//! The pack of ready-made structures in the browser
//! (docs/apps/studio/structure-pack.md, "In the browser"): the page cuts them
//! out of a level of the open disc in a worker of its own
//! (`h2_web::structures`) when the visitor asks for that level, and keeps them
//! in this browser, marked as built from the disc. This side puts what comes
//! where the native pack is, so that the Library and the World read it as they
//! do there. On a computer `h2 structures pack` builds all of it at once.

use std::collections::BTreeMap;

use ::workspace::h2pkg::safe_path;
use hostfs::PathExt as _;
use level_read::pack_levels::{self, Source};
use structure_pack::pack::FOLDER;

use super::App;
use crate::web::shell::{Structures, memory, structures_too_big};
use crate::web::start::Ask;

const MB: u64 = 1 << 20;

/// The cut that runs.
struct Running {
    level: String,
    doing: String,
    at: (usize, usize),
}

/// A level that structures are cut from, as the Library lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Level<'a> {
    pub of: &'a Source,
    /// Its structures are in the pack.
    pub there: bool,
}

/// What of the pack is there, and what is being cut.
#[derive(Default)]
pub(crate) struct StructureCuts {
    /// The disc it is all of (`Start::discs`), once one is open.
    disc: Option<u32>,
    /// Every level the disc has that structures are cut from.
    levels: Vec<Source>,
    /// How many bytes Studio has of each that is cut.
    held: BTreeMap<String, u64>,
    running: Option<Running>,
    /// The level whose cut failed last, and why.
    failed: Option<(String, String)>,
}

impl StructureCuts {
    /// The levels of the disc that structures are cut from.
    pub(crate) fn levels(&self) -> impl Iterator<Item = Level<'_>> {
        self.levels.iter().map(|of| Level { of, there: self.held.contains_key(&of.name) })
    }

    /// The level that is being cut.
    pub(crate) fn cutting(&self) -> Option<&str> {
        self.running.as_ref().map(|r| r.level.as_str())
    }

    /// What the cut does now, and how much of it is done.
    pub(crate) fn progress(&self) -> Option<(String, Option<f32>)> {
        let r = self.running.as_ref()?;
        Some(match r.at {
            (_, 0) => (r.doing.clone(), None),
            (done, of) => (format!("{}, {} of {of}", r.doing, (done + 1).min(of)), Some(done as f32 / of as f32)),
        })
    }

    /// Why the last cut of `level` came to nothing.
    pub(crate) fn problem(&self, level: &str) -> Option<&str> {
        self.failed.as_ref().filter(|(of, _)| of == level).map(|(_, why)| why.as_str())
    }

    fn others(&self, level: &str) -> u64 {
        self.held.iter().filter(|(of, _)| *of != level).map(|(_, n)| n).sum()
    }
}

impl App {
    /// Once a frame: another disc has another pack, and what this browser kept
    /// of the one that is open comes back.
    pub(crate) fn poll_structure_cuts(&mut self) {
        let disc = self.start.disc.is_some().then_some(self.start.discs);
        if self.structure_cuts.disc == disc {
            return;
        }
        self.structure_cuts = StructureCuts { disc, ..StructureCuts::default() };
        if let Err(why) = self.forget_structure_pack() {
            self.error(format!("the structures of the last disc are still listed: {why}"));
        }
        if disc.is_none() {
            return;
        }
        match pack_levels::levels() {
            Ok(all) => self.structure_cuts.levels = all.into_iter().filter(|level| self.disc_has(&level.name)).collect(),
            Err(why) => return self.error(format!("structures: {why:#}")),
        }
        let levels: Vec<String> = self.structure_cuts.levels.iter().map(|level| level.name.clone()).collect();
        if !levels.is_empty() {
            self.start.ask(Ask::KeptStructures(levels));
        }
    }

    fn forget_structure_pack(&mut self) -> std::io::Result<()> {
        let dir = self.data_root().join(FOLDER);
        if dir.fs_exists() {
            hostfs::remove_dir_all(&dir)?;
        }
        self.structure_shelf = Default::default();
        Ok(())
    }

    /// Why no level is cut now, if none is.
    pub(crate) fn structure_cut_off(&self) -> Option<&'static str> {
        if self.start.disc.is_none() {
            return Some("Open your Halo 2 disc first: structures are cut out of its levels");
        }
        self.structure_cuts.running.is_some().then_some("Another level is being cut: it comes first")
    }

    /// Has the page cut the structures out of `level`, and keep them.
    pub(crate) fn cut_structures(&mut self, level: &str) -> Result<(), String> {
        if let Some(why) = self.structure_cut_off() {
            return Err(why.into());
        }
        if !self.structure_cuts.levels.iter().any(|of| of.name == level) {
            return Err(format!("no structure is cut out of {level} on this disc"));
        }
        self.start.ask(Ask::Structures(level.to_owned()));
        self.structure_cuts.failed = None;
        self.structure_cuts.running = Some(Running { level: level.to_owned(), doing: "Opening the disc".into(), at: (0, 0) });
        Ok(())
    }

    /// Ends the cut that runs.
    pub(crate) fn stop_structure_cut(&mut self) {
        if let Some(r) = self.structure_cuts.running.take() {
            self.start.ask(Ask::StopStructures);
            self.info(format!("Stopped cutting {}. Nothing of it is kept", r.level));
        }
    }

    /// The step the cut is at.
    pub(crate) fn structures_cutting(&mut self, level: &str, doing: String, done: usize, of: usize) {
        if let Some(r) = self.structure_cuts.running.as_mut().filter(|r| r.level == level) {
            (r.doing, r.at) = (doing, (done, of));
        }
    }

    /// The structures of `level`, or why there are none.
    pub(crate) fn structures_cut(&mut self, level: &str, got: Result<Structures, String>) {
        let was_asked = self.structure_cuts.running.take_if(|r| r.level == level).is_some();
        // What another disc had, or a cut that was stopped.
        if !was_asked && !matches!(&got, Ok(got) if got.kept) {
            return;
        }
        match got.and_then(|got| self.take_structures(level, got)) {
            Ok(Some(said)) if was_asked => self.info(said),
            Ok(_) => {}
            Err(why) => {
                self.error(format!("the structures of {level}: {why}"));
                self.structure_cuts.failed = Some((level.to_owned(), why));
            }
        }
    }

    /// Puts them in the pack, and answers what there is to say of it.
    fn take_structures(&mut self, level: &str, got: Structures) -> Result<Option<String>, String> {
        let Some(of) = self.structure_cuts.levels.iter().find(|of| of.name == level).cloned() else { return Ok(None) };
        let bytes: u64 = got.files.iter().map(|(_, b)| b.len() as u64).sum();
        if let Some(why) = structures_too_big(level, bytes, self.structure_cuts.others(level), memory()) {
            return Err(why);
        }
        if let Some((path, _)) = got.files.iter().find(|(path, _)| !safe_path(path)) {
            return Err(format!("{path} is not a file of the pack"));
        }
        let dir = self.data_root().join(FOLDER);
        for (path, bytes) in got.files {
            let at = dir.join(path);
            let folder = at.parent().unwrap_or(&dir);
            hostfs::create_dir_all(folder).and_then(|()| hostfs::write(&at, bytes)).map_err(|e| format!("they were not written: {e}"))?;
        }
        pack_levels::gather(&dir).map_err(|e| format!("{e:#}"))?;
        self.structure_cuts.held.insert(level.to_owned(), bytes);
        let loose = self.structure_shelf.loose;
        self.structure_shelf = super::structure_shelf::StructureShelf { loose, ..Default::default() };
        self.structures_more();
        let n = if of.structures == 1 { "1 structure".to_owned() } else { format!("{} structures", of.structures) };
        let (title, mb) = (of.title, bytes.div_ceil(MB));
        Ok(Some(match got.unkept {
            _ if got.kept => format!("{n} of {title}, which this browser had"),
            None => format!("Cut {n} out of {title}: {mb} MB, kept in this browser and marked as built from your disc"),
            Some(why) => format!("Cut {n} out of {title}: {mb} MB. They are cut again on your next visit, as this browser did not keep them: {why}"),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuts() -> StructureCuts {
        let level = |name: &str| Source { name: name.into(), title: name.to_uppercase(), structures: 3 };
        StructureCuts {
            levels: vec![level("lockout"), level("zanzibar")],
            held: [("lockout".to_owned(), 10), ("zanzibar".to_owned(), 20)].into(),
            ..StructureCuts::default()
        }
    }

    #[test]
    fn a_level_cut_again_makes_room_for_itself() {
        assert_eq!((cuts().others("lockout"), cuts().others("ascension")), (20, 30));
    }

    #[test]
    fn a_level_says_whether_it_is_in_the_pack() {
        let mut cuts = cuts();
        cuts.held.remove("zanzibar");
        let there: Vec<bool> = cuts.levels().map(|l| l.there).collect();
        assert_eq!(there, [true, false]);
    }

    #[test]
    fn a_cut_says_which_part_it_is_at() {
        let mut cuts = cuts();
        assert_eq!(cuts.progress(), None);
        cuts.running = Some(Running { level: "lockout".into(), doing: "Cutting".into(), at: (0, 0) });
        assert_eq!(cuts.progress(), Some(("Cutting".into(), None)));
        cuts.running.as_mut().unwrap().at = (1, 4);
        assert_eq!(cuts.progress(), Some(("Cutting, 2 of 4".into(), Some(0.25))));
    }
}
