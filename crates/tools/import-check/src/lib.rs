//! What a test of an importer over one map of a disc reports
//! (docs/tools/import-check/import-check.md).
//!
//! A test converts one part of one map and names every fault it meets
//! ([`Faults`]), not the first. They are judged against the crate's
//! checked-in list ([`Known`]): a fault that is not on it fails, and so does
//! one on it that is gone, so the list stays true. `cargo xtask
//! import-check` runs the tests and reads what each left ([`Report`]).

#![forbid(unsafe_code)]

mod known;
mod report;
pub mod size;
pub mod source;
pub mod store;

pub use known::{Entry, Known, fits};
pub use report::Report;

use std::fmt::Display;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

/// The directory each test leaves its [`Report`] in, set by `cargo xtask
/// import-check`. Unset, a test only prints and fails.
pub const REPORT_VAR: &str = "IMPORT_CHECK_REPORT";

/// The faults of one part of one map, in the order met.
#[derive(Debug, Default)]
pub struct Faults {
    faults: Vec<String>,
    notes: Vec<String>,
}

impl Faults {
    /// Names a fault.
    pub fn add(&mut self, fault: impl Into<String>) {
        self.faults.push(one_line(&fault.into()));
    }

    /// The value of `result`, or its error named as `what`'s fault.
    pub fn ok<T, E: Display>(&mut self, what: impl Display, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.add(format!("{what}: {e}"));
                None
            }
        }
    }

    /// The value `work` makes. An error or a panic is `what`'s fault, and
    /// the test goes on to the next thing.
    pub fn attempt<T, E: Display>(&mut self, what: impl Display, work: impl FnOnce() -> Result<T, E>) -> Option<T> {
        match catch_unwind(AssertUnwindSafe(work)) {
            Ok(result) => self.ok(what, result),
            Err(p) => {
                self.add(format!("{what}: panicked: {}", panic_text(&*p)));
                None
            }
        }
    }

    /// A count a format's field holds: past `most` it is a fault that says
    /// both numbers.
    pub fn limit(&mut self, what: impl Display, count: usize, most: usize) {
        if count > most {
            self.add(format!("{what}: {count}, and the most is {most}"));
        }
    }

    /// Something to print beside the result that is no fault: a count.
    pub fn note(&mut self, note: impl Into<String>) {
        self.notes.push(one_line(&note.into()));
    }

    /// Takes what a worker named of its own.
    pub fn join(&mut self, other: Faults) {
        self.faults.extend(other.faults);
        self.notes.extend(other.notes);
    }

    /// Everything named so far.
    pub fn list(&self) -> &[String] {
        &self.faults
    }
}

/// The message of a caught panic.
pub fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".to_owned())
}

fn one_line(s: &str) -> String {
    s.split(['\n', '\r', '\t']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("; ")
}

/// Runs `body` as the test of `part` of `map`, a map of `game` (`halo3`),
/// with `known` the text of the crate's list of known faults. Leaves a
/// [`Report`] where [`REPORT_VAR`] says.
///
/// # Panics
///
/// With every new fault and every known one that is gone, so the test fails.
pub fn run(game: &str, part: &str, map: &str, known: &str, body: impl FnOnce(&mut Faults)) {
    let started = Instant::now();
    let mut faults = Faults::default();
    if let Err(p) = catch_unwind(AssertUnwindSafe(|| body(&mut faults))) {
        faults.add(format!("panicked: {}", panic_text(&*p)));
    }
    let entries = Known::parse(known).unwrap_or_else(|e| {
        faults.add(format!("the list of known faults does not read: {e}"));
        Known::default()
    });
    let judged = entries.judge(part, map, &faults.faults);
    let report = Report {
        game: game.to_owned(),
        part: part.to_owned(),
        map: map.to_owned(),
        seconds: started.elapsed().as_secs_f64(),
        new: judged.new,
        known: judged.known,
        gone: judged.gone,
        notes: faults.notes,
    };
    if let Some(dir) = std::env::var_os(REPORT_VAR) {
        report.write(dir.as_ref()).unwrap_or_else(|e| panic!("{part} of {map}: the report was not written: {e}"));
    }
    println!("{}", report.text());
    assert!(report.passed(), "{}", report.text());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fault_is_kept_and_a_panic_is_one() {
        let mut f = Faults::default();
        assert_eq!(f.ok("bsp 1", Ok::<_, String>(3)), Some(3));
        assert_eq!(f.ok("bsp 2", Err::<u8, _>("no page\n  at all")), None);
        assert_eq!(f.attempt("bsp 3", || -> Result<u8, String> { panic!("index 9") }), None);
        f.limit("cluster 7's parts", 300, 256);
        f.limit("cluster 8's parts", 256, 256);
        assert_eq!(
            f.list(),
            ["bsp 2: no page; at all", "bsp 3: panicked: index 9", "cluster 7's parts: 300, and the most is 256"]
        );
    }

    #[test]
    fn a_test_fails_for_a_new_fault_and_for_a_known_one_that_is_gone() {
        let known = "[[known]]\npart = \"structure\"\nmaps = [\"a\"]\nfault = \"bsp *: no page\"\nreason = \"the disc\"\n";
        let run = |faults: &[&str]| {
            catch_unwind(AssertUnwindSafe(|| run("g", "structure", "a", known, |f| faults.iter().for_each(|w| f.add(*w))))).is_ok()
        };
        assert!(run(&["bsp 2: no page"]));
        assert!(!run(&["bsp 2: no page", "bsp 3: no plane"]));
        assert!(!run(&[]));
    }
}
