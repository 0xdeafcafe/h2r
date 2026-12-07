//! The one help format of every `h2` and `h2-tools` command
//! (docs/apps/cli/help.md).
//!
//! A command describes itself with a [`Help`] value (a `static`, no code):
//! usage lines, a one-sentence summary, its options in aligned columns,
//! two to four examples and the docs page. [`Help::render`] prints every
//! command the same way, wrapped at [`WIDTH`] columns. The top-level
//! command list is an [`Index`]. Parsers call [`Help::exit`] for
//! `-h`/`--help` and [`Help::unknown`] for a flag they do not know (which
//! suggests the closest known one). The test macro
//! [`assert_help_documented!`] fails when a command's source reads a flag
//! its help does not name, or its help names a flag the source never reads.

use std::collections::BTreeSet;
use std::fmt::Write as _;

mod check;

pub use check::check_source;

/// The column the help wraps at.
pub const WIDTH: usize = 80;

/// The widest left column of an aligned table; a longer name sits alone on
/// its line with the description below it.
const MAX_LEFT: usize = 30;

/// A table row: the thing (a flag, a command, an environment variable) and
/// what it does.
pub type Row = (&'static str, &'static str);

/// One command's help.
pub struct Help {
    /// The words that run it: `h2 play`.
    pub name: &'static str,
    /// Usage lines, each the whole line after `USAGE`: `h2 play [DISC] [OPTIONS]`.
    pub usage: &'static [&'static str],
    /// One sentence saying what the command does.
    pub summary: &'static str,
    /// Sub-commands, when the command has them.
    pub commands: &'static [Row],
    /// Flags, as `--flag <VALUE>` and what each does (`(default x)` last).
    /// `-h, --help` is always added.
    pub options: &'static [Row],
    /// More tables (`ENVIRONMENT`, ...): a title and its rows.
    pub sections: &'static [(&'static str, &'static [Row])],
    /// Two to four command lines.
    pub examples: &'static [&'static str],
    /// Docs pages (`docs/apps/app/app.md`).
    pub see: &'static [&'static str],
}

impl Help {
    /// The help text.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "USAGE");
        for u in self.usage {
            wrap_into(&mut out, 2, 2 + 4, u);
        }
        let _ = writeln!(out, "\n{}", wrap(self.summary, 0, 0));
        if !self.commands.is_empty() {
            table(&mut out, "COMMANDS", self.commands, &[]);
        }
        table(&mut out, "OPTIONS", self.options, &[("-h, --help", "show this help")]);
        for (title, rows) in self.sections {
            table(&mut out, title, rows, &[]);
        }
        if !self.examples.is_empty() {
            let _ = writeln!(out, "\nEXAMPLES");
            for e in self.examples {
                wrap_into(&mut out, 2, 2 + 4, e);
            }
        }
        if !self.see.is_empty() {
            let _ = writeln!(out, "\nSEE");
            for s in self.see {
                let _ = writeln!(out, "  {s}");
            }
        }
        out
    }

    /// Prints the help to standard output and exits 0: the answer to
    /// `-h`/`--help`.
    pub fn exit(&self) -> ! {
        print!("{}", self.render());
        std::process::exit(0)
    }

    /// An error that names the problem, the first usage line and `--help`.
    pub fn error(&self, message: impl std::fmt::Display) -> anyhow::Error {
        let usage = self.usage.first().copied().unwrap_or(self.name);
        anyhow::anyhow!("{message}\n\nUSAGE\n  {usage}\n\nRun `{} --help` for the options.", self.name)
    }

    /// The error for a flag the parser does not know, suggesting the
    /// closest flag the help lists.
    pub fn unknown(&self, arg: &str) -> anyhow::Error {
        let shown = arg.split('=').next().unwrap_or(arg);
        if !shown.starts_with('-') {
            return self.error(format!("unexpected argument `{arg}`"));
        }
        let mut msg = format!("unknown option `{shown}`");
        if let Some(near) = closest(shown, &self.flags()) {
            let _ = write!(msg, "\n  did you mean `{near}`?");
        }
        self.error(msg)
    }

    /// Every flag the help lists (`--out`, `-o`), including `-h`/`--help`.
    pub fn flags(&self) -> BTreeSet<String> {
        let mut set: BTreeSet<String> = ["-h", "--help"].map(String::from).into();
        let rows = self
            .options
            .iter()
            .chain(self.sections.iter().flat_map(|(_, rows)| rows.iter()));
        for (left, _) in rows {
            for token in left.split(|c: char| c.is_whitespace() || ",|[]=".contains(c)) {
                let token = token.trim_end_matches(['.', '>', ')']);
                let name = token.strip_prefix("--").map_or(token, |t| t);
                let is_flag = token.len() > 1
                    && token.starts_with('-')
                    && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '-')
                    && !token.contains('<');
                if is_flag {
                    set.insert(token.to_owned());
                }
            }
        }
        set
    }
}

/// The top-level command list: commands grouped by task.
pub struct Index {
    /// `h2`.
    pub name: &'static str,
    /// One line saying what the program is.
    pub about: &'static str,
    /// Usage lines.
    pub usage: &'static [&'static str],
    pub groups: &'static [Group],
    pub examples: &'static [&'static str],
    pub see: &'static [&'static str],
    /// The line that says where the rest of the commands are.
    pub more: &'static str,
}

/// A task and its commands; `hidden` groups show only with `help --all`.
pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
    pub hidden: bool,
}

impl Index {
    /// The list; `all` adds the hidden groups.
    pub fn render(&self, all: bool) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{}\n\nUSAGE", wrap(self.about, 0, 0));
        for u in self.usage {
            wrap_into(&mut out, 2, 2 + 4, u);
        }
        let shown: Vec<&Group> = self.groups.iter().filter(|g| all || !g.hidden).collect();
        // One column for the whole list, so the groups line up.
        let left = shown
            .iter()
            .flat_map(|g| g.rows.iter())
            .map(|(l, _)| l.chars().count())
            .filter(|n| *n <= MAX_LEFT)
            .max()
            .unwrap_or(0);
        for g in shown {
            let _ = writeln!(out, "\n{}", g.title.to_uppercase());
            rows_into(&mut out, g.rows, left);
        }
        if !all && !self.more.is_empty() {
            for para in self.more.split('\n') {
                let _ = writeln!(out, "\n{}", wrap(para, 0, 0));
            }
        }
        if !self.examples.is_empty() {
            let _ = writeln!(out, "\nEXAMPLES");
            for e in self.examples {
                wrap_into(&mut out, 2, 6, e);
            }
        }
        if !self.see.is_empty() {
            let _ = writeln!(out, "\nSEE");
            for s in self.see {
                let _ = writeln!(out, "  {s}");
            }
        }
        out
    }

    /// Every command name the index lists, hidden ones too (the first word
    /// of each row).
    pub fn commands(&self) -> BTreeSet<String> {
        self.groups
            .iter()
            .flat_map(|g| g.rows.iter())
            .filter_map(|(l, _)| l.split_whitespace().next())
            .map(str::to_owned)
            .collect()
    }
}

/// The closest of `known` to `arg`, if any is near enough to be a typo.
pub fn closest(arg: &str, known: &BTreeSet<String>) -> Option<String> {
    let best = known
        .iter()
        .filter(|k| k.starts_with("--") == arg.starts_with("--"))
        .map(|k| (distance(arg, k), k))
        .min()?;
    // Two edits for a word long enough to survive them (a swapped pair is two).
    let limit = if arg.len() <= 3 { 1 } else { (arg.len() / 3).clamp(2, 3) };
    (best.0 <= limit).then(|| best.1.clone())
}

/// Edit distance between two short words.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

fn table(out: &mut String, title: &str, rows: &[Row], extra: &[Row]) {
    let _ = writeln!(out, "\n{title}");
    let left = rows
        .iter()
        .chain(extra)
        .map(|(l, _)| l.chars().count())
        .filter(|n| *n <= MAX_LEFT)
        .max()
        .unwrap_or(0);
    rows_into(out, rows, left);
    rows_into(out, extra, left);
}

fn rows_into(out: &mut String, rows: &[Row], left: usize) {
    let indent = 2;
    let col = indent + left + 2;
    for (l, d) in rows {
        let n = l.chars().count();
        if n > left {
            let _ = writeln!(out, "{:indent$}{l}", "");
            let _ = writeln!(out, "{:col$}{}", "", wrap(d, col, col));
        } else {
            let _ = writeln!(out, "{:indent$}{l:<w$}  {}", "", wrap(d, col, col), w = left);
        }
    }
}

/// `text` wrapped at [`WIDTH`]; its first line starts at column `used`,
/// the others at `hang`.
fn wrap(text: &str, used: usize, hang: usize) -> String {
    let mut out = String::new();
    let mut col = used;
    for (i, word) in text.split_whitespace().enumerate() {
        let n = word.chars().count();
        if i > 0 {
            if col + 1 + n > WIDTH {
                let _ = write!(out, "\n{:hang$}", "");
                col = hang;
            } else {
                out.push(' ');
                col += 1;
            }
        }
        out.push_str(word);
        col += n;
    }
    out
}

/// A usage or example line at `indent`, its continuation lines at `hang`.
fn wrap_into(out: &mut String, indent: usize, hang: usize, text: &str) {
    let mut line = indent;
    let _ = write!(out, "{:indent$}", "");
    let mut first = true;
    for word in text.split_whitespace() {
        let n = word.chars().count();
        if !first && line + 1 + n > WIDTH {
            let _ = write!(out, " \\\n{:hang$}", "");
            line = hang;
        } else if !first {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += n;
        first = false;
    }
    out.push('\n');
}

/// Fails the test when `$help` (one `Help`, or `[A, B]` for a file with
/// several) and the source file the macro is in
/// disagree about flags: a flag the code reads that the help omits, or a
/// flag the help lists that the code never reads. `$ignore` names flags
/// to skip (flags read by another file, or only documented).
#[macro_export]
macro_rules! assert_help_documented {
    ([$($help:expr),+ $(,)?], $ignore:expr $(,)?) => {
        $crate::check_source(&[$(&$help),+], file!(), env!("CARGO_MANIFEST_DIR"), $ignore)
    };
    ($help:expr, $ignore:expr $(,)?) => {
        $crate::check_source(&[&$help], file!(), env!("CARGO_MANIFEST_DIR"), $ignore)
    };
}

/// Compares `actual` with the checked-in snapshot at `path` (relative to
/// `manifest_dir`); `H2_UPDATE_SNAPSHOTS=1` rewrites it.
pub fn assert_snapshot(manifest_dir: &str, path: &str, actual: &str) {
    let full = std::path::Path::new(manifest_dir).join(path);
    if std::env::var_os("H2_UPDATE_SNAPSHOTS").is_some() {
        if let Some(dir) = full.parent() {
            std::fs::create_dir_all(dir).expect("snapshot dir");
        }
        std::fs::write(&full, actual).expect("write snapshot");
        return;
    }
    let want = std::fs::read_to_string(&full)
        .unwrap_or_else(|_| panic!("no snapshot {path}; run with H2_UPDATE_SNAPSHOTS=1"));
    assert_eq!(want, actual, "help changed; H2_UPDATE_SNAPSHOTS=1 rewrites {path}");
}

#[cfg(test)]
mod tests;
