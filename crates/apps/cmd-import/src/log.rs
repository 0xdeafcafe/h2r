//! The import log (docs/apps/cli/import.md, "Log"): how one converter line
//! is shown on the screen and in a plain terminal, and the full log file.
//!
//! A raw entry is what a converter's `say` gave. [`rows`] makes it one
//! [`Row`] per line: the leading `word: ` tokens become a dim prefix
//! (`halo3: chill: ...` is `halo3 · chill`), and a `; `-joined list of
//! `key: text` items is one headline plus one row per distinct text with
//! its count (the keys stay in the full log). [`wrap`] breaks a row to a
//! width with a hanging indent under the message. [`Full`] writes every raw
//! entry, untrimmed, one per line.

use std::fs::{self, File};
use std::io::{self, LineWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Most leading `word: ` tokens taken as the prefix (`halo3: chill: `).
const PREFIX_WORDS: usize = 2;
/// Longest token taken as a prefix word.
const PREFIX_MAX: usize = 20;
/// Most distinct texts a `; ` list shows; the rest are one "more" row.
const MAX_GROUPS: usize = 12;
/// The narrowest text column a wrap leaves, however deep the indent.
const MIN_TEXT: usize = 16;

/// One shown line of the log, before wrapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// `halo3 · chill`, drawn dim; empty for none.
    pub prefix: String,
    /// Blank columns between the prefix (and its gap) and the text.
    pub indent: usize,
    pub text: String,
}

impl Row {
    /// The column the text starts at: the prefix, its two-column gap and
    /// the indent. Wrapped lines start there too.
    pub fn lead(&self) -> usize {
        match self.prefix.chars().count() {
            0 => self.indent,
            n => n + 2 + self.indent,
        }
    }

    /// What comes before the text on the row's first line.
    fn first_lead(&self) -> String {
        if self.prefix.is_empty() {
            " ".repeat(self.indent)
        } else {
            format!("{}  {}", self.prefix, " ".repeat(self.indent))
        }
    }
}

/// The rows of one raw entry. Each line of it (`\n`) is its own row, and
/// blank lines are dropped, so two entries never share a row.
pub fn rows(entry: &str) -> Vec<Row> {
    entry
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .flat_map(line_rows)
        .collect()
}

fn line_rows(line: &str) -> Vec<Row> {
    let (words, rest) = split_prefix(line);
    let prefix = words.join(" · ");
    let indent = rest.len() - rest.trim_start_matches(' ').len();
    let text = rest.trim_start();
    let Some(list) = List::of(text) else {
        return vec![Row {
            prefix,
            indent,
            text: text.to_owned(),
        }];
    };
    let head = Row {
        prefix,
        indent,
        text: list.headline(),
    };
    let under = head.lead() + 2;
    let mut v = vec![head];
    v.extend(list.group_texts().into_iter().map(|text| Row {
        prefix: String::new(),
        indent: under,
        text,
    }));
    v
}

/// The leading `word: ` tokens (lower-case words such as `halo3`,
/// `chill`, `map pack`) and what follows them.
fn split_prefix(line: &str) -> (Vec<&str>, &str) {
    let mut words = Vec::new();
    let mut rest = line;
    while words.len() < PREFIX_WORDS {
        let Some(at) = rest.find(": ") else { break };
        let w = &rest[..at];
        if !is_word(w) {
            break;
        }
        words.push(w);
        rest = &rest[at + 2..];
    }
    (words, rest)
}

fn is_word(w: &str) -> bool {
    let first = w.chars().next();
    matches!(first, Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && w.len() <= PREFIX_MAX
        && !w.ends_with(' ')
        && w.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, ' ' | '_' | '-' | '.')
        })
}

/// A `; `-joined list of `key: text` items, maybe under a head
/// (`objects: k1: why; k2: why`).
struct List<'a> {
    head: Option<&'a str>,
    items: Vec<(&'a str, &'a str)>,
}

impl<'a> List<'a> {
    /// A list when the text has two or more `; ` items and every one is
    /// `key: text`; a summary such as `bitmaps new 3; sounds ...` is not.
    fn of(text: &'a str) -> Option<List<'a>> {
        let parts: Vec<&str> = text.split("; ").collect();
        if parts.len() < 2 || !parts.iter().all(|p| p.contains(": ")) {
            return None;
        }
        let seps = |p: &str| p.matches(": ").count();
        let fewest = parts[1..].iter().map(|p| seps(*p)).min().unwrap_or(1);
        // The first item carries the head when it has one `key: ` more
        // than the others.
        let (head, first) = if seps(parts[0]) > fewest {
            let at = parts[0].find(": ").unwrap_or(0);
            (Some(&parts[0][..at]), &parts[0][at + 2..])
        } else {
            (None, parts[0])
        };
        let items = std::iter::once(first)
            .chain(parts[1..].iter().copied())
            .map(|p| p.split_once(": ").unwrap_or(("", p)))
            .collect();
        Some(List { head, items })
    }

    fn headline(&self) -> String {
        let n = self.items.len();
        match self.head {
            Some(h) => format!("{h}: {n} items (keys in the full log)"),
            None => format!("{n} items (keys in the full log)"),
        }
    }

    /// One text per distinct item text, most frequent first: `text ×n`, or
    /// `key: text` for a text only one item has.
    fn group_texts(&self) -> Vec<String> {
        let mut groups: Vec<(&str, &str, usize)> = Vec::new();
        for &(key, text) in &self.items {
            match groups.iter_mut().find(|g| g.1 == text) {
                Some(g) => g.2 += 1,
                None => groups.push((key, text, 1)),
            }
        }
        groups.sort_by_key(|g| std::cmp::Reverse(g.2));
        let show = |&(key, text, n): &(&str, &str, usize)| {
            if n == 1 {
                format!("{key}: {text}")
            } else {
                format!("{text} ×{n}")
            }
        };
        if groups.len() <= MAX_GROUPS {
            return groups.iter().map(show).collect();
        }
        let mut v: Vec<String> = groups[..MAX_GROUPS - 1].iter().map(show).collect();
        let rest = &groups[MAX_GROUPS - 1..];
        let items: usize = rest.iter().map(|g| g.2).sum();
        v.push(format!(
            "… {} more kinds, {items} items (full log)",
            rest.len()
        ));
        v
    }
}

/// `row` broken to `width` columns: (lead, text) per line. The first lead
/// is the prefix and indent; every later one is blank to the same column,
/// so wrapped text hangs under the message.
pub fn wrap(row: &Row, width: usize) -> Vec<(String, String)> {
    let lead = row.lead();
    let avail = width.saturating_sub(lead).max(MIN_TEXT);
    wrap_text(&row.text, avail)
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let l = if i == 0 {
                row.first_lead()
            } else {
                " ".repeat(lead)
            };
            (l, t)
        })
        .collect()
}

/// `text` in lines of at most `avail` characters, broken at spaces; a word
/// longer than a line is cut.
fn wrap_text(text: &str, avail: usize) -> Vec<String> {
    let avail = avail.max(1);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut n = 0usize;
    for word in text.split(' ') {
        let mut chars: Vec<char> = word.chars().collect();
        if n > 0 && n + 1 + chars.len() <= avail {
            cur.push(' ');
            cur.extend(&chars);
            n += 1 + chars.len();
            continue;
        }
        if n > 0 {
            out.push(std::mem::take(&mut cur));
        }
        while chars.len() > avail {
            out.push(chars.drain(..avail).collect());
        }
        n = chars.len();
        cur = chars.into_iter().collect();
    }
    if n > 0 || out.is_empty() {
        out.push(cur);
    }
    out
}

/// One raw entry as plain-terminal lines: [`rows`], wrapped to `width`
/// when it is known.
pub fn plain(entry: &str, width: Option<usize>) -> Vec<String> {
    rows(entry)
        .iter()
        .flat_map(|r| match width {
            Some(w) => wrap(r, w),
            None => vec![(r.first_lead(), r.text.clone())],
        })
        .map(|(l, t)| format!("{l}{t}"))
        .collect()
}

/// The full log: every raw entry, untrimmed, one per line.
pub struct Full<W: Write> {
    out: W,
}

impl<W: Write> Full<W> {
    pub fn new(out: W) -> Full<W> {
        Full { out }
    }

    /// Writes `entry`, each of its lines ending in a newline, so two
    /// writes never share a line. A failed write is dropped: the screen
    /// still shows the line.
    pub fn line(&mut self, entry: &str) {
        for l in entry.lines() {
            let _ = writeln!(self.out, "{}", l.trim_end_matches('\r'));
        }
        if entry.is_empty() {
            let _ = writeln!(self.out);
        }
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

impl Full<LineWriter<File>> {
    /// A new `import-<unix seconds>.log` in `dir` (made if missing), and
    /// its path.
    pub fn open(dir: &Path) -> io::Result<(PathBuf, Full<LineWriter<File>>)> {
        fs::create_dir_all(dir)?;
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = dir.join(format!("import-{secs}.log"));
        let f = File::create(&path)?;
        Ok((path, Full::new(LineWriter::new(f))))
    }
}
