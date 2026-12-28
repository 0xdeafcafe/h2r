//! What `h2 import halo1` prints, and what goes to its full log
//! (docs/games/h1/asset-store.md, "Import CLI").
//!
//! The shape is the Halo 3 import's (`cmd-h1`'s `h3_store_console`): one short
//! line per map while it runs ([`map_line`]), then after the last map the
//! notes the maps said ([`Notes`]: a line said by several maps is printed
//! once, with `(N maps)`) and the phase timings. Every line of every map,
//! repeats included, is in `<store>/halo1/import.log` ([`Log`]).
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;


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

/// Most note lines the console prints; the log has them all.
pub const MAX_NOTES: usize = 40;

/// The notes of an import: each distinct line with the maps that said it,
/// in the order first said.
#[derive(Debug, Default)]
pub struct Notes {
    order: Vec<String>,
    maps: BTreeMap<String, BTreeSet<String>>,
}

impl Notes {
    /// Records that map `stem` said `line` (indentation is not part of the
    /// line's identity).
    pub fn add(&mut self, stem: &str, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        match self.maps.get_mut(line) {
            Some(m) => {
                m.insert(stem.to_owned());
            }
            None => {
                self.order.push(line.to_owned());
                self.maps.insert(line.to_owned(), BTreeSet::from([stem.to_owned()]));
            }
        }
    }

    /// Whether nothing was said.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Every line said by more than one map, once, with its count
    /// (`unresolved: ... (8 maps)`), then the lines one map said, in the
    /// order first said. At most `max` lines; the last then says how many
    /// more the log holds.
    pub fn lines(&self, max: usize) -> Vec<String> {
        let all: Vec<String> = self
            .order
            .iter()
            .map(|l| match self.maps[l].len() {
                1 => format!("  {l}"),
                n => format!("  {l} ({n} maps)"),
            })
            .collect();
        if all.len() <= max {
            return all;
        }
        let mut v = all[..max.saturating_sub(1)].to_vec();
        v.push(format!("  ... and {} more line(s) in import.log", all.len() - v.len()));
        v
    }
}

/// The line one map prints while it runs: its name, wall time, keys new and
/// reused, and its errors. `result` is the level's.
pub fn map_line(stem: &str, time: Duration, new: usize, reused: usize, errors: usize, result: &str) -> String {
    format!("{stem}: {}, new {new}, reused {reused}, {errors} error(s); {result}", seconds(time))
}

/// How an import ended, for the line that closes it ([`Ending::words`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ending {
    /// Levels converted.
    pub converted: usize,
    /// Levels left alone: the store holds each as it would be made.
    pub unchanged: usize,
    /// Levels that could not be converted.
    pub failed: usize,
    /// Levels a stopped import did not come to.
    pub left: usize,
}

impl Ending {
    /// The import of `game` in one plain line: "Halo 1: 3 levels converted,
    /// 26 unchanged".
    pub fn words(&self, game: &str) -> String {
        let levels = |n: usize| if n == 1 { "1 level".to_owned() } else { format!("{n} levels") };
        let mut parts = Vec::new();
        match (self.converted, self.failed, self.left) {
            (0, 0, 0) => {
                return match self.unchanged {
                    0 => format!("{game}: no levels to convert"),
                    1 => format!("{game}: nothing new, the level was already converted"),
                    n => format!("{game}: nothing new, all {n} levels were already converted"),
                };
            }
            (0, ..) => {}
            (n, ..) => parts.push(format!("{} converted", levels(n))),
        }
        if self.unchanged > 0 {
            parts.push(if parts.is_empty() { format!("{} unchanged", levels(self.unchanged)) } else { format!("{} unchanged", self.unchanged) });
        }
        if self.failed > 0 {
            parts.push(format!("{} could not be converted", levels(self.failed)));
        }
        if self.left > 0 {
            parts.push(format!("stopped with {} to go", self.left));
        }
        format!("{game}: {}", parts.join(", "))
    }
}

/// `names` as a person lists them: "the Brute and the Drone".
pub fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// The line of a level's part of the log that says how long it took, which
/// Studio shows beside the level's heading.
pub fn took(time: Duration) -> String {
    format!("  took {}", seconds(time))
}

/// The line of a log that says when the lines after it came: whole seconds
/// since the Unix epoch. Studio shows them as a clock would.
fn at(time: Duration) -> String {
    format!("  at {}", time.as_secs())
}

/// The lines of an import log in order, each second said once before the
/// lines that came in it ([`at`]).
#[derive(Clone, Debug, Default)]
pub struct Lines {
    lines: Vec<String>,
    /// The second said last.
    second: Option<u64>,
}

impl Lines {
    /// Adds `lines`, which came now.
    pub fn extend(&mut self, lines: impl IntoIterator<Item = String>) {
        self.extend_at(timeline::host_clock::since_unix_epoch(), lines);
    }

    fn extend_at(&mut self, time: Duration, lines: impl IntoIterator<Item = String>) {
        if self.second.replace(time.as_secs()) != Some(time.as_secs()) {
            self.lines.push(at(time));
        }
        self.lines.extend(lines);
    }

    /// The text of the log under `title`.
    pub fn text(&self, title: &str) -> String {
        let mut text = format!("{title}\n");
        for l in &self.lines {
            text.push_str(l);
            text.push('\n');
        }
        text
    }
}

/// Every line of the run, in order: the console's and the detail it left out.
#[derive(Debug, Default)]
pub struct Log(Lines);

impl Log {
    /// Adds `line`.
    pub fn push(&mut self, line: impl Into<String>) {
        self.0.extend([line.into()]);
    }

    /// Adds a map's heading, then its lines come under it.
    pub fn section(&mut self, stem: &str) {
        self.0.extend([format!("== {stem} ==")]);
    }

    /// Writes the log (a failure is said by the caller).
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir)?;
        }
        hostfs::write(path, self.0.text("# Halo 1 import: the full detail of the last run, map by map"))
    }
}

#[cfg(test)]
#[path = "console_tests.rs"]
mod tests;
