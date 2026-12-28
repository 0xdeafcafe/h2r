//! Known faults belong to the tester, beside the saved reports. Marking one
//! does not alter its observed verdict or any level data.

use std::{collections::BTreeSet, io, path::Path};

use play_check::Game;
use serde::{Deserialize, Serialize};

use super::{App, PlayCheck};
use crate::app::step_order::{self, Steps};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Fault {
    game: Game,
    level: String,
    check: String,
}

struct Mark {
    fault: Fault,
    known: bool,
}

impl Mark {
    fn title(&self) -> &'static str {
        if self.known { "Mark as known" } else { "Clear known fault" }
    }
}

#[derive(Default)]
pub(super) struct Known {
    faults: BTreeSet<Fault>,
    steps: Steps<Mark>,
    read: bool,
    error: Option<String>,
}

impl Known {
    pub(super) fn read(&mut self, out: &Path) {
        if self.read { return; }
        self.read = true;
        match read(out) {
            Ok(faults) => self.faults = faults,
            Err(why) => self.error = Some(why),
        }
    }

    fn set(&mut self, out: &Path, mark: &Mark, to: bool) -> Result<(), String> {
        // Use the current file so edits from another session that are
        // already saved survive this one.
        let mut faults = read(out)?;
        if to {
            faults.insert(mark.fault.clone());
        } else {
            faults.remove(&mark.fault);
        }
        let bytes = serde_json::to_vec_pretty(&faults).map_err(|why| why.to_string())?;
        content::store::write_atomic(&out.join("known.json"), &bytes)
            .map_err(|why| format!("Could not save known faults. {why}"))?;
        self.faults = faults;
        self.error = None;
        Ok(())
    }
}

fn read(out: &Path) -> Result<BTreeSet<Fault>, String> {
    match std::fs::read(out.join("known.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|why| format!("Could not read known faults. {why}")),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(why) => Err(format!("Could not read known faults. {why}")),
    }
}

impl PlayCheck {
    pub(crate) fn known_fault(&self, game: Game, name: &str, check: &str) -> bool {
        self.known.faults.contains(&Fault { game, level: name.to_ascii_lowercase(), check: check.into() })
    }

    pub(crate) fn known_off(&self) -> Option<&str> {
        self.known.error.as_deref()
    }

    pub(crate) fn known_can(&self) -> (bool, bool) {
        (self.known.steps.can(true), self.known.steps.can(false))
    }

    pub(crate) fn known_steps(&self, undo: bool) -> impl Iterator<Item = &'static str> + '_ {
        self.known.steps.steps(undo).map(|step| step.step.title())
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn play_check_mark(&mut self, game: Game, name: &str, check: &str, known: bool) -> Result<(), String> {
        self.poll_play_check_report();
        if known {
            self.play_check.has_fault(game, name, check)?;
        }
        if self.play_check.known_fault(game, name, check) == known {
            return Ok(());
        }
        let mark = Mark { fault: Fault { game, level: name.to_ascii_lowercase(), check: check.into() }, known };
        let clock = self.tags.step_clock();
        let data = &mut self.play_check;
        data.known.set(&data.out, &mark, known)?;
        data.known.steps.push(mark, step_order::next_on(&clock));
        Ok(())
    }

    pub(crate) fn play_check_mark_step(&mut self, undo: bool) -> Result<(), String> {
        let clock = self.tags.step_clock();
        let data = &mut self.play_check;
        let Some(step) = data.known.steps.take(undo) else { return Ok(()) };
        let to = step.step.known != undo;
        if let Err(why) = data.known.set(&data.out, &step.step, to) {
            data.known.steps.put_back(step, undo);
            return Err(why);
        }
        data.known.steps.took(step.step, step.number, undo, &clock);
        Ok(())
    }
}
