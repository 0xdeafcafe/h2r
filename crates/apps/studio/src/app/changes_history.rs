//! A package's journal as Saved entries in History shows it
//! (docs/apps/studio/design/history.md, "Saved entries"): each
//! change with when it was made and the levels it reaches, and what it did, row
//! by row, with the text of a file line against line.

use std::collections::BTreeSet;
use std::path::Path;

use ::workspace::journal::{self, Change, Row};
use ::workspace::patches::Patch;
use content::package::{Item, MapScope, Maps};

use super::changes_rows::kind_word;
use super::field_addr::FieldPath;
use super::dates;
use super::patch_store::{block_words, tag_words, value_words};
use crate::App;

/// What stands where there is no value.
pub const MISSING: &str = "\u{2014}";

/// Longer texts are shown as one replacing the other.
const LINES: usize = 1_000_000;

/// Files that are read line by line.
const TEXTS: [&str; 8] = ["rules", "yaml", "yml", "toml", "json", "txt", "hsc", "h2script"];

/// A change of the journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub change: Change,
    /// The levels it reaches, in words.
    pub levels: String,
    /// When it was made; 0 when it does not say.
    pub ms: u64,
}

/// A row of what a change did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffRow {
    /// The tag, or the file.
    pub thing: String,
    /// The field, or what was done to it.
    pub what: String,
    pub game: String,
    pub before: String,
    pub after: String,
    /// A text's lines, `+` and `-` before those that came and went, or why
    /// they can't be shown.
    pub text: Option<Result<Vec<String>, String>>,
}

/// Who made a change.
pub fn author(by: &str) -> &str {
    match by {
        journal::OWNER => "You",
        "agent" => "Agent",
        "chat" => "Assistant",
        "director" => "Director",
        _ => by,
    }
}

/// A journal's time, `2026-12-16T14:02:00Z`, in milliseconds.
pub fn ms_of(at: &str) -> Option<u64> {
    let part = |a: usize, b: usize| at.get(a..b)?.parse::<u32>().ok();
    if at.len() != 20 || !at.ends_with('Z') {
        return None;
    }
    let days = dates::civil_days(i64::from(part(0, 4)?), part(5, 7)?, part(8, 10)?);
    let secs = part(11, 13)? * 3600 + part(14, 16)? * 60 + part(17, 19)?;
    u64::try_from(days).ok().map(|d| (d * 86_400 + u64::from(secs)) * 1000)
}

/// When a change was made, on this machine's clock.
pub fn when(at: &str) -> String {
    ms_of(at).map_or_else(|| at.to_owned(), dates::date_line)
}

/// The time of day a change was made at.
pub fn time_of_day(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let (.., h, m) = dates::local_time(ms);
    format!("{h:02}:{m:02}")
}

/// The levels `maps` names, in words; `name` is what a level is called.
pub fn levels(maps: &Maps, name: impl Fn(&str) -> String) -> String {
    match maps {
        Maps::Scope(MapScope::All) => "every level".into(),
        Maps::Scope(MapScope::Mainmenu) => "the main menu".into(),
        Maps::Scope(s) => format!("{} levels", s.word()),
        Maps::Names(names) => match names.as_slice() {
            [] => "no level".into(),
            [one] => name(one),
            few if few.len() <= 3 => few.iter().map(|n| name(n)).collect::<Vec<_>>().join(", "),
            many => format!("{} levels", many.len()),
        },
    }
}

fn file_item<'a>(f: &'a journal::FileRow, items: &'a [Item]) -> Option<&'a Item> {
    f.item.as_ref().or_else(|| items.iter().find(|i| i.source.as_deref() == Some(f.file.as_str()) || i.inputs.contains(&f.file)))
}

/// The levels a change reaches, in words.
fn reach(change: &Change, items: &[Item], name: impl Fn(&str) -> String) -> String {
    if change.rows.iter().all(|r| matches!(r, Row::Header(_))) {
        return "the package itself".into();
    }
    let mut scopes = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut unknown = false;
    for row in &change.rows {
        let maps: Vec<&Maps> = match row {
            Row::Field(f) => vec![&f.maps],
            Row::Patch(p) => p.before.iter().chain(&p.after).map(|p| &p.maps).collect(),
            Row::File(f) => file_item(f, items).map(|i| vec![&i.maps]).unwrap_or_default(),
            Row::Item(i) => i.before.iter().chain(&i.after).map(|i| &i.maps).collect(),
            // The package's name, its credits or its order: no level.
            Row::Header(_) => continue,
        };
        unknown |= maps.is_empty();
        for m in maps {
            match m {
                Maps::Scope(MapScope::All) => return levels(m, &name),
                Maps::Scope(_) => {
                    scopes.insert(levels(m, &name));
                }
                Maps::Names(n) => names.extend(n.iter().cloned()),
            }
        }
    }
    if !names.is_empty() {
        scopes.insert(levels(&Maps::Names(names.into_iter().collect()), &name));
    }
    if unknown || scopes.is_empty() {
        scopes.insert("levels it does not say".into());
    }
    scopes.into_iter().collect::<Vec<_>>().join(", ")
}

fn value(value: Option<&serde_yaml_ng::Value>) -> String {
    value.map_or_else(|| MISSING.into(), value_words)
}

fn op_words(op: journal::Op) -> &'static str {
    match op {
        journal::Op::Add => "added",
        journal::Op::Replace => "changed",
        journal::Op::Remove => "taken out",
    }
}

/// A whole patch: what it does, whether it is on, and where.
fn patch_words(patch: Option<&Patch>, name: &impl Fn(&str) -> String) -> String {
    let Some(p) = patch else { return MISSING.into() };
    let mut words = vec![if p.on { "on" } else { "off" }.to_owned(), levels(&p.maps, name)];
    words.extend(p.label.clone());
    words.join(", ")
}

fn item_words(item: Option<&Item>, name: &impl Fn(&str) -> String) -> String {
    let Some(i) = item else { return MISSING.into() };
    let mut words = vec![kind_word(i), levels(&i.maps, name)];
    words.extend(i.tag.clone());
    words.join(", ")
}

fn dump<T: serde::Serialize>(of: Option<&T>) -> Result<String, String> {
    of.map_or_else(|| Ok(String::new()), |of| serde_yaml_ng::to_string(of).map_err(|e| e.to_string()))
}

fn both<T: serde::Serialize>(before: Option<&T>, after: Option<&T>) -> Result<Vec<String>, String> {
    Ok(line_diff(&dump(before)?, &dump(after)?))
}

fn diff_row(row: &Row, dir: Option<&Path>, items: &[Item], name: &impl Fn(&str) -> String) -> DiffRow {
    let game = MISSING.to_owned();
    match row {
        Row::Field(f) => DiffRow {
            thing: tag_words(&f.key).1,
            what: FieldPath::new(f.field.as_str()).words(),
            game: value(f.disc.as_ref()),
            before: value(f.before.as_ref()),
            after: value(f.after.as_ref()),
            text: None,
        },
        Row::Patch(p) => {
            let turned = p.before.as_ref().zip(p.after.as_ref()).filter(|(a, b)| a.on != b.on).map(|(_, b)| b.on);
            let block = p.after.as_ref().or(p.before.as_ref()).and_then(|p| p.block.first()).map(block_words);
            let what = match (turned, block) {
                (Some(on), _) => if on { "turned on" } else { "turned off" }.to_owned(),
                (None, Some((list, what))) => format!("{list}: {what}"),
                (None, None) => op_words(p.op).to_owned(),
            };
            DiffRow {
                thing: tag_words(&p.key).1,
                what,
                game,
                before: patch_words(p.before.as_ref(), name),
                after: patch_words(p.after.as_ref(), name),
                text: Some(both(p.before.as_ref(), p.after.as_ref())),
            }
        }
        Row::Header(h) => DiffRow {
            thing: "The package".into(),
            what: FieldPath::new(h.field.as_str()).words(),
            game,
            before: value(h.before.as_ref()),
            after: value(h.after.as_ref()),
            text: None,
        },
        Row::Item(i) => DiffRow {
            thing: i.label().to_owned(),
            what: op_words(i.op).into(),
            game,
            before: item_words(i.before.as_ref(), name),
            after: item_words(i.after.as_ref(), name),
            // Line by line where a part of it changed.
            text: (i.before.is_some() && i.after.is_some()).then(|| both(i.before.as_ref(), i.after.as_ref())),
        },
        Row::File(f) => {
            let ext = Path::new(&f.file).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            let kind = match file_item(f, items) {
                Some(item) => kind_word(item),
                None if ext.is_empty() => "file".into(),
                None => ext.clone(),
            };
            let size = |bytes: Option<u64>| bytes.map_or_else(|| MISSING.into(), dates::size_line);
            DiffRow {
                thing: f.file.clone(),
                what: format!("{kind} {}", op_words(f.op)),
                game,
                before: size(f.size_before),
                after: size(f.size_after),
                text: TEXTS.contains(&ext.as_str()).then(|| file_diff(dir, f)),
            }
        }
    }
}

fn file_diff(dir: Option<&Path>, file: &journal::FileRow) -> Result<Vec<String>, String> {
    let dir = dir.ok_or("The package's folder is not here")?;
    let read = |sha: Option<&str>| -> Result<String, String> {
        let Some(sha) = sha else { return Ok(String::new()) };
        String::from_utf8(journal::blob(dir, sha)?).map_err(|_| format!("{} is not UTF-8 text", file.file))
    };
    Ok(line_diff(&read(file.before.as_deref())?, &read(file.after.as_deref())?))
}

/// The lines of `before` turned into those of `after`. The ends they share
/// are kept and the lines between are matched. Of a large rewrite, one is
/// shown as replacing the other.
pub(super) fn line_diff(before: &str, after: &str) -> Vec<String> {
    let before: Vec<_> = before.split_inclusive('\n').collect();
    let after: Vec<_> = after.split_inclusive('\n').collect();
    let common = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
    let tail = before[common..].iter().rev().zip(after[common..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&before[common..before.len() - tail], &after[common..after.len() - tail]);
    let word = |prefix: char, line: &str| format!("{prefix} {}", line.trim_end_matches(['\r', '\n']));
    let mut out: Vec<String> = before[..common].iter().map(|line| word(' ', line)).collect();
    let stride = b.len() + 1;
    let (mut i, mut j) = (0, 0);
    if !a.is_empty() && !b.is_empty() && (a.len() + 1).saturating_mul(stride) <= LINES {
        // How many lines are shared from here on.
        let mut shared = vec![0u32; (a.len() + 1) * stride];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                let at = i * stride + j;
                shared[at] = if a[i] == b[j] { shared[at + stride + 1] + 1 } else { shared[at + stride].max(shared[at + 1]) };
            }
        }
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                out.push(word(' ', a[i]));
                (i, j) = (i + 1, j + 1);
            } else if shared[(i + 1) * stride + j] >= shared[i * stride + j + 1] {
                out.push(word('-', a[i]));
                i += 1;
            } else {
                out.push(word('+', b[j]));
                j += 1;
            }
        }
    }
    out.extend(a[i..].iter().map(|line| word('-', line)));
    out.extend(b[j..].iter().map(|line| word('+', line)));
    out.extend(before[before.len() - tail..].iter().map(|line| word(' ', line)));
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The journal of package `pkg`, the newest change first.
    pub(super) fn history_of(&self, pkg: &str) -> Result<Vec<Entry>, String> {
        let (changes, items) = super::changes_read::past_of(&self.data_root(), pkg)?;
        Ok(self.entries_of(changes, &items))
    }

    /// `changes` of a package that has `items`, the newest first.
    pub(super) fn entries_of(&self, changes: Vec<Change>, items: &[content::package::Item]) -> Vec<Entry> {
        let entry = |change: Change| Entry {
            levels: reach(&change, items, |map| self.name_of_map(map)),
            ms: ms_of(&change.at).unwrap_or(0),
            change,
        };
        changes.into_iter().rev().map(entry).collect()
    }

    /// What `change` of package `pkg` did.
    pub(super) fn diff_of(&self, pkg: &str, change: &Change) -> Vec<DiffRow> {
        let dir = super::package_journal::dir_of(&self.data_root(), pkg).ok().flatten();
        let items = dir.as_deref().and_then(|dir| super::changes::read_dir(dir).1).map_or_else(Vec::new, |m| m.items);
        change.rows.iter().map(|row| diff_row(row, dir.as_deref(), &items, &|map| self.name_of_map(map))).collect()
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use journal::FieldRow;

    fn plain(map: &str) -> String {
        map.to_owned()
    }

    fn field(before: f64, after: f64) -> Row {
        Row::Field(FieldRow {
            patch: "p-0001".into(),
            key: "weap:objects\\battle_rifle".into(),
            field: "rounds_per_second".into(),
            maps: Maps::Names(vec!["lockout".into()]),
            disc: Some(serde_yaml_ng::to_value(2.4).unwrap()),
            before: Some(serde_yaml_ng::to_value(before).unwrap()),
            after: Some(serde_yaml_ng::to_value(after).unwrap()),
        })
    }

    fn change(rows: Vec<Row>) -> Change {
        Change {
            id: "c-0001".into(),
            name: "a".into(),
            at: String::new(),
            by: "owner".into(),
            reverts: None,
            moved_from: None,
            moved_to: None,
            rows,
        }
    }

    #[test]
    fn a_time_of_the_journal_is_read_back() {
        for secs in [0, 86_399, 1_797_429_720, 4_102_444_800] {
            assert_eq!(ms_of(&journal::utc(secs)), Some(secs * 1000));
        }
        for bad in ["", "yesterday", "2026-12-16 14:02:00Z?"] {
            assert_eq!(ms_of(bad), None, "{bad}");
        }
        assert_eq!(when("then"), "then", "what is no time is said as it is");
    }

    #[test]
    fn levels_are_said_by_name_while_they_are_few() {
        let names = |n: &[&str]| Maps::Names(n.iter().map(|n| (*n).to_owned()).collect());
        assert_eq!(levels(&Maps::default(), plain), "every level");
        assert_eq!(levels(&Maps::Scope(MapScope::Campaign), plain), "campaign levels");
        assert_eq!(levels(&names(&["lockout"]), str::to_uppercase), "LOCKOUT");
        assert_eq!(levels(&names(&["a", "b"]), plain), "a, b");
        assert_eq!(levels(&names(&["a", "b", "c", "d"]), plain), "4 levels");
    }

    #[test]
    fn a_row_has_the_field_and_its_three_values() {
        let row = diff_row(&field(2.8, 3.0), None, &[], &plain);
        assert_eq!([row.what.as_str(), &row.game, &row.before, &row.after], ["Rounds per second", "2.4", "2.8", "3.0"]);
        assert_eq!(row.text, None);
        assert_eq!(reach(&change(vec![field(1.0, 2.0)]), &[], plain), "lockout");
    }

    #[test]
    fn a_text_is_shown_line_by_line_and_other_files_by_their_size() {
        let temp = crate::app::graph::tests::Temp::new("history-diff");
        let dir = temp.path("package");
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, before: Option<&[u8]>, after: Option<&[u8]>| {
            let row = journal::file_row(&dir, name, None, before, after).unwrap().unwrap();
            diff_row(&row, Some(&dir), &[], &plain)
        };
        let text = file("rules.yaml", Some(b"mode: slayer\nscore: 25\n"), Some(b"mode: slayer\nscore: 50\n"));
        assert_eq!((text.thing.as_str(), text.what.as_str()), ("rules.yaml", "yaml changed"));
        assert_eq!(text.text.unwrap().unwrap(), ["  mode: slayer", "- score: 25", "+ score: 50"]);
        assert_eq!(line_diff("old\nkeep\nold\n", "new\nkeep\nnew\n"), ["- old", "+ new", "  keep", "- old", "+ new"]);
        assert_eq!(line_diff("", "one\n"), ["+ one"]);

        let sound = file("shot.wav", None, Some(b"1234"));
        assert_eq!((sound.what.as_str(), sound.before.as_str()), ("wav added", MISSING));
        assert_eq!(sound.text, None);
    }

    #[test]
    fn a_word_of_the_package_and_an_item_show_before_and_after() {
        let header = Row::Header(journal::HeaderRow { field: "credit.release".into(), before: None, after: Some("2".into()) });
        let row = diff_row(&header, None, &[], &plain);
        assert_eq!([row.thing.as_str(), &row.before, &row.after], ["The package", MISSING, "2"]);
        let item = |maps: Maps| Item {
            kind: content::package::Kind::Sound,
            source: Some("shot.wav".into()),
            inputs: Vec::new(),
            tag: None,
            maps,
            replaces: None,
            was: None,
            like: None,
            preset: None,
        };
        let after = item(Maps::Names(vec!["lockout".into()]));
        let row = Row::Item(journal::ItemRow { op: journal::Op::Replace, at: 0, before: Some(item(Maps::default())), after: Some(after) });
        let shown = diff_row(&row, None, &[], &plain);
        assert_eq!([shown.what.as_str(), &shown.before, &shown.after], ["changed", "sound, every level", "sound, lockout"]);
        assert!(shown.text.unwrap().unwrap().iter().any(|l| l.starts_with("+ ")));
        assert_eq!(reach(&change(vec![header]), &[], plain), "the package itself");
        assert_eq!(reach(&change(vec![row]), &[], plain), "every level");
    }
}
