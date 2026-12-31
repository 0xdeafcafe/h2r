//! How a mission's scripts carried over.

use std::collections::BTreeMap;

use crate::losses::Losses;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Scripts written, ours with the mission's.
    pub scripts: usize,
    /// Scripts that had nothing left to do.
    pub idle: usize,
    /// Objectives that have squads, and the tasks those can be given.
    pub objectives: usize,
    pub tasks: usize,
    /// Calls that are the same in both games.
    pub passed: usize,
    /// Calls said another way, by Halo 3's name.
    pub rewritten: BTreeMap<String, usize>,
    /// Calls that do nothing here, by Halo 3's name.
    pub stubbed: BTreeMap<String, usize>,
    /// Names the level does not have, by what they name.
    pub unplaced: BTreeMap<String, usize>,
    /// Waits that only a stub could have ended, and so pass at once.
    pub waits: usize,
    /// Pauses below nothing, which sleep until they are woken.
    pub forever: usize,
    /// Objects in the folders the scripts make that have no name to be made by.
    pub in_folders: usize,
}

fn count(of: &mut BTreeMap<String, usize>, name: &str) {
    *of.entry(name.to_owned()).or_default() += 1;
}

impl Counts {
    pub fn rewrite(&mut self, name: &str) {
        count(&mut self.rewritten, name);
    }

    pub fn stub(&mut self, name: &str) {
        count(&mut self.stubbed, name);
    }

    pub fn unplaced(&mut self, what: &str) {
        count(&mut self.unplaced, what);
    }

    pub fn total(of: &BTreeMap<String, usize>) -> usize {
        of.values().sum()
    }

    /// The calls, by what became of them.
    pub fn summary(&self) -> String {
        let (rewritten, stubbed) = (Self::total(&self.rewritten), Self::total(&self.stubbed));
        format!(
            "{} scripts, {} more with nothing left to do; {} calls: {} the same, {rewritten} said another way, {stubbed} stubs; {} objectives with {} tasks",
            self.scripts,
            self.idle,
            self.passed + rewritten + stubbed,
            self.passed,
            self.objectives,
            self.tasks,
        )
    }

    pub fn lose(&self, losses: &mut Losses) {
        for (name, &n) in &self.stubbed {
            losses.add_many(format!("scripts: `{name}` does nothing in Halo 2"), n);
        }
        for (what, &n) in &self.unplaced {
            losses.add_many(format!("scripts: {what}"), n);
        }
        losses.add_many("scripts: a wait only a stub could end passes at once", self.waits);
        losses.add_many("scripts: an object with no name in a folder a script makes stays out", self.in_folders);
    }
}
