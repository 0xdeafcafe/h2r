//! What `h2 import halo3` prints per map, and what goes to the full log
//! (docs/games/h3/import.md, "Console and log").
//!
//! Every map prints one summary line ([`MapReport::line`]) and only the
//! real losses that are new to this import: a tag path and reason said for
//! one map is not said again for the next ([`Console`]). The rest of a map's
//! detail goes to `<store>/halo3/import.log` ([`Console::write_log`]):
//! each error and left-out bitmap, the sandbox rows, the lightmap and pack
//! lines, the HUD and structure losses, and the lines the console drops as
//! no loss (an array bitmap the lightmap bundle reads, a channel mix-down,
//! a sound reference that is the consequence of a loss already said).
//! `--verbose` prints all of it.
//!
//! [`Timings`] adds up the time of each phase for the lines at the end.
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use crate::h3_store_import::MapReport;

/// One map's output: what the console prints and what the log keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Digest {
    /// The summary line, then the new losses.
    pub console: Vec<String>,
    /// Everything, the console's lines included.
    pub log: Vec<String>,
}

/// The console's memory across the maps of one import.
#[derive(Default)]
pub struct Console {
    /// What was printed already (a loss's identity, [`Console::first`]).
    seen: BTreeSet<String>,
    /// Every log line so far.
    log: Vec<String>,
}

/// Whether `why` is a bitmap that is no loss by design: an array, which
/// Halo 2 has no `bitm` for and the lightmap bundle reads in place.
pub fn is_array_note(why: &str) -> bool {
    why.starts_with("array bitmap") || why.contains("has no texture array")
}

/// Whether `why` for the bitmap `key` is a debug or default bitmap with no
/// pixels in any map of the disc (`rasterizer\invalid`, `fx\particles\debug`,
/// `shaders\default_bitmaps`): nothing draws it, so it is no loss. The log
/// keeps the line; the console prints it only with `--verbose`.
pub fn is_unused_debug_bitmap(key: &str, why: &str) -> bool {
    let key = key.to_ascii_lowercase();
    why.starts_with("no pixels in the map")
        && ["\\rasterizer\\invalid.", "\\fx\\particles\\debug\\", "\\shaders\\default_bitmaps\\"].iter().any(|p| key.contains(p))
}

/// A sound's note as the console shows it: the parts that are losses, or
/// `None` when nothing is (a channel mix-down alone, or the reference a
/// sound that did not convert leaves out, which is the consequence of that
/// sound's own error).
pub fn sound_note(note: &str) -> Option<String> {
    if note.contains("did not convert") && note.contains("its reference is left out") {
        return None;
    }
    let (head, rest) = note.split_once(": ")?;
    let kept: Vec<&str> = rest.split("; ").filter(|s| !(s.contains("mixed") && s.contains("channels to"))).collect();
    if kept.is_empty() { None } else { Some(format!("{head}: {}", kept.join("; "))) }
}

// A zone resource index only identifies a slot within one source map.
// Compare the reason without that number when the disc index found no
// samples. Keep the original text in the log and in each map's receipt.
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
        let mut shown: Vec<String> = Vec::new();
        let mut hidden = 0usize;
        // `line` goes to the log always, and to the console when `new` (or
        // verbose); `new` is false for a repeat or a line that is no loss.
        let mut detail = |log: &mut Vec<String>, shown: &mut Vec<String>, line: String, new: bool| {
            log.push(line.clone());
            if new || verbose {
                shown.push(line);
            } else {
                hidden += 1;
            }
        };
        for (key, why) in &report.errors {
            // A texture pack's loss names the map by its path; the same
            // path in another map's pack is the same loss.
            let id = if why.starts_with("texture pack: ") {
                format!("error\t{why}")
            } else if let Some(reason) = missing_sound(why).filter(|_| key.group == map::FourCC(*b"snd!")) {
                format!("empty-sound\t{key}\t{reason}")
            } else {
                format!("error\t{key}\t{why}")
            };
            let new = self.first(id);
            detail(&mut log, &mut shown, format!("  {key}: {why}"), new);
        }
        for (key, why) in &report.bitmaps_left {
            let new = !is_array_note(why) && !is_unused_debug_bitmap(&key.to_string(), why) && self.first(format!("left\t{key}\t{}", why.split(" (").next().unwrap_or(why)));
            detail(&mut log, &mut shown, format!("  left out {key}: {why}"), new);
        }
        for note in &report.sounds.notes {
            let new = match sound_note(note) {
                Some(n) => self.first(format!("sound\t{n}")),
                None => false,
            };
            detail(&mut log, &mut shown, format!("  {note}"), new);
        }
        for why in &report.level.refused {
            let new = self.first(format!("refused\t{why}"));
            detail(&mut log, &mut shown, format!("  {why}"), new);
        }
        // Detail the log keeps and the console does not.
        let mut quiet = |lines: Vec<String>| {
            for l in lines {
                log.push(l.clone());
                if verbose {
                    shown.push(l);
                }
            }
        };
        quiet(vec![format!("  {}", report.hud.line())]);
        quiet(report.hud.losses.iter().map(|l| format!("  hud {l}")).collect());
        quiet(report.structure_losses.iter().map(|l| format!("  {l}")).collect());
        quiet(report.lightmaps.iter().map(|l| format!("  {l}")).collect());
        quiet(report.level.rows.iter().map(|l| format!("  row {l}")).collect());
        quiet(report.level.unmapped.iter().map(|(k, w)| format!("  {k}: {w}")).collect());
        let mut summary = report.line();
        if hidden > 0 {
            summary.push_str(&format!(" (+{hidden} repeated or non-loss line(s) in the log)"));
        }
        let mut console = vec![summary];
        console.extend(shown);
        self.log.extend(log.iter().cloned());
        Digest { console, log }
    }

    /// Writes the log (a failure is said by the caller).
    pub fn write_log(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = String::from("# Halo 3 import: the full detail of the last run, map by map\n");
        for l in &self.log {
            text.push_str(l);
            text.push('\n');
        }
        std::fs::write(path, text)
    }
}

/// The time each phase of an import took, in the order first added.
#[derive(Default)]
pub struct Timings {
    rows: Vec<(String, Duration)>,
}

impl Timings {
    /// Adds `d` to phase `name`.
    pub fn add(&mut self, name: &str, d: Duration) {
        match self.rows.iter_mut().find(|r| r.0 == name) {
            Some(r) => r.1 += d,
            None => self.rows.push((name.to_owned(), d)),
        }
    }

    /// The lines printed at the end: one per phase, then the total.
    pub fn lines(&self, total: Duration) -> Vec<String> {
        let mut out = vec!["timing:".to_owned()];
        for (name, d) in &self.rows {
            out.push(format!("  {name}: {}", seconds(*d)));
        }
        out.push(format!("  total: {}", seconds(total)));
        out
    }
}

/// `d` as `12.3 s`.
pub fn seconds(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

#[cfg(test)]
#[path = "h3_store_console_tests.rs"]
mod tests;
