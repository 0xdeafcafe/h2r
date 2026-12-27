//! The default console reports progress, errors and refusals. Optional
//! conversion notes go to import.log and to the console with --verbose.
//! See docs/games/h3/import.md, "Console and log".
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::h3_store_import::MapReport;

/// One map's output: what the console prints and what the log keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Digest {
    /// Details to print after the short progress line.
    pub console: Vec<String>,
    /// Everything, the console's lines included.
    pub log: Vec<String>,
}

/// The console's memory across the maps of one run. Clones share it, so the
/// imports of a run (one per map) say each distinct error once.
#[derive(Clone, Default)]
pub struct Console(Arc<Mutex<Memory>>);

#[derive(Default)]
struct Memory {
    /// What was printed already (an error's identity, [`Console::first`]).
    seen: BTreeSet<String>,
    /// Every log line so far.
    log: Vec<String>,
    /// How long each map's tags took ([`Console::took`]).
    took: BTreeMap<String, Duration>,
}

// A zone resource index only identifies a slot within one source map.
// Compare the reason without that number when the disc index found no
// samples. Keep the original text in each map's log.
fn missing_sound(why: &str) -> Option<&str> {
    if let Some((reason, slot)) = why
        .strip_suffix(", no populated entry in the disc index")
        .and_then(|s| s.rsplit_once(": empty resource "))
        && slot.parse::<u32>().is_ok()
    {
        return Some(reason);
    }
    None
}

fn error_id(key: &tags::repo::TagKey, why: &str) -> String {
    if why.starts_with("texture pack: ") {
        format!("error\t{why}")
    } else if let Some(reason) = missing_sound(why).filter(|_| key.group == map::FourCC(*b"snd!")) {
        format!("empty-sound\t{key}\t{reason}")
    } else {
        format!("error\t{key}\t{why}")
    }
}

fn refused_id(why: &str) -> String {
    format!("refused\t{why}")
}

impl Console {
    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `id` is new to this run; remembers it.
    pub fn first(&mut self, id: String) -> bool {
        self.memory().seen.insert(id)
    }

    /// The map `stem` took `time`, for its part of the log.
    pub fn took(&self, stem: &str, time: Duration) {
        self.memory().took.insert(stem.to_owned(), time);
    }

    /// `line` when it is new to this run (a note every map says).
    pub fn once(&mut self, line: String) -> Option<String> {
        self.first(line.clone()).then_some(line)
    }

    /// A menu-data note of the map `stem`, indented, when it is new to this
    /// run. Notes that differ only by the map's name (a DLC map's mapinfo
    /// is not on the disc) count as one.
    pub fn note(&mut self, note: &str, stem: &str) -> Option<String> {
        let id = note.replace(&format!("{stem}.mapinfo"), "<map>.mapinfo");
        self.first(id).then(|| format!("  {note}"))
    }

    /// How many of the map's errors and refusals an earlier map of this run
    /// listed already (the console says them only once).
    pub fn listed(&self, report: &MapReport) -> usize {
        let memory = self.memory();
        let errors = report.errors.iter().chain(&report.level.unmapped).filter(|(key, why)| memory.seen.contains(&error_id(key, why)));
        errors.count() + report.level.refused.iter().filter(|why| memory.seen.contains(&refused_id(why))).count()
    }

    /// The output of one imported map. `verbose` shows every detail line,
    /// repeats included.
    pub fn digest(&mut self, report: &MapReport, verbose: bool) -> Digest {
        let mut log = vec![format!("== {} ==", report.stem)];
        log.extend(self.memory().took.get(&report.stem).map(|time| h1_import::console::took(*time)));
        log.push(report.line());
        let mut console = Vec::new();
        let mut detail = |line: String, show: bool| {
            if show || verbose {
                console.push(line.clone());
            }
            log.push(line);
        };
        // These are the same two sources as MapReport::rejection_count.
        // Optional notes never need to be classified by their wording.
        for (key, why) in report.errors.iter().chain(&report.level.unmapped) {
            detail(format!("  {key}: {why}"), self.first(error_id(key, why)));
        }
        for why in &report.level.refused {
            detail(format!("  {why}"), self.first(refused_id(why)));
        }
        for (key, why) in &report.bitmaps_left {
            detail(format!("  left out {key}: {why}"), false);
        }
        for note in &report.sounds.notes {
            detail(format!("  {note}"), false);
        }
        detail(format!("  {}", report.hud.line()), false);
        detail(format!("  {}", report.strings.line()), false);
        for loss in &report.hud.losses {
            detail(format!("  hud {loss}"), false);
        }
        for line in report.structure_losses.iter().chain(&report.structure_notes).chain(&report.lightmaps) {
            detail(format!("  {line}"), false);
        }
        for row in &report.level.rows {
            detail(format!("  row {row}"), false);
        }
        self.memory().log.extend(log.iter().cloned());
        Digest { console, log }
    }

    /// Writes the log (a failure is said by the caller).
    pub fn write_log(&self, path: &Path, timings: &[String]) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir)?;
        }
        let mut text = String::from("# Halo 3 import: the full detail of the last run, map by map\n");
        for l in self.memory().log.iter().chain(timings) {
            text.push_str(l);
            text.push('\n');
        }
        hostfs::write(path, text)
    }
}

pub use h1_import::console::{Timings, seconds};

#[cfg(test)]
#[path = "h3_store_console_tests.rs"]
mod tests;
