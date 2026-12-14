//! The default console reports progress, errors and refusals. Optional
//! conversion notes go to import.log and to the console with --verbose.
//! See docs/games/h3/import.md, "Console and log".
use std::collections::BTreeSet;
use std::path::Path;

use crate::h3_store_import::MapReport;

/// One map's output: what the console prints and what the log keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Digest {
    /// Details to print after the short progress line.
    pub console: Vec<String>,
    /// Everything, the console's lines included.
    pub log: Vec<String>,
}

/// The console's memory across the maps of one import.
#[derive(Default)]
pub struct Console {
    /// What was printed already (an error's identity, [`Console::first`]).
    seen: BTreeSet<String>,
    /// Every log line so far.
    log: Vec<String>,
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

impl Console {
    /// Whether `id` is new to this import; remembers it.
    pub fn first(&mut self, id: String) -> bool {
        self.seen.insert(id)
    }

    /// `line` when it is new to this import (a note every map says).
    pub fn once(&mut self, line: String) -> Option<String> {
        self.first(line.clone()).then_some(line)
    }

    /// The output of one imported map. `verbose` shows every detail line,
    /// repeats included.
    pub fn digest(&mut self, report: &MapReport, verbose: bool) -> Digest {
        let mut log = vec![format!("== {} ==", report.stem), report.line()];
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
            let id = if why.starts_with("texture pack: ") {
                format!("error\t{why}")
            } else if let Some(reason) = missing_sound(why).filter(|_| key.group == map::FourCC(*b"snd!")) {
                format!("empty-sound\t{key}\t{reason}")
            } else {
                format!("error\t{key}\t{why}")
            };
            detail(format!("  {key}: {why}"), self.first(id));
        }
        for why in &report.level.refused {
            detail(format!("  {why}"), self.first(format!("refused\t{why}")));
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
        self.log.extend(log.iter().cloned());
        Digest { console, log }
    }

    /// Writes the log (a failure is said by the caller).
    pub fn write_log(&self, path: &Path, timings: &[String]) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir)?;
        }
        let mut text = String::from("# Halo 3 import: the full detail of the last run, map by map\n");
        for l in self.log.iter().chain(timings) {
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
