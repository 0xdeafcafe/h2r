//! A manifest written over the `package.toml` a person has: what changed is
//! put in, and every other line stays as it was written, with its comments,
//! its order and its spacing (docs/apps/studio/studio-redesign.md,
//! "Packages").
//!
//! A comment above an `[[item]]`, a field or a file name goes where that
//! goes, and away with it. A comment with an empty line after it is about
//! what follows as a whole, so it stays when the item under it goes.

use serde::Serialize;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item as Entry, RawString, Table, Value};

use super::manifest::{Item, Manifest, ManifestError};

type Result<T> = std::result::Result<T, ManifestError>;

/// How a file name is set in a list that has none yet to go by.
const INDENT: &str = "\n    ";
/// Where items go in a file that has none: after any table it has.
const LAST: isize = 1 << 20;

fn unread(e: impl std::fmt::Display) -> ManifestError {
    ManifestError::Toml(e.to_string())
}

impl Manifest {
    /// The manifest as TOML, written over `old`, the text of the file it goes
    /// in: only what differs from it is changed.
    pub fn to_toml_over(&self, old: &str) -> Result<String> {
        let was: Self = toml::from_str(old).map_err(unread)?;
        if was == *self {
            return Ok(old.to_owned());
        }
        let mut doc: DocumentMut = old.parse().map_err(unread)?;
        put_table(&mut doc, "package", &table_of(&was.package)?, &table_of(&self.package)?)?;
        put_table(&mut doc, "credit", &table_of(&was.credit)?, &table_of(&self.credit)?)?;
        put_items(&mut doc, &was.items, &self.items)?;

        let text = doc.to_string();
        let read: Self = toml::from_str(&text).map_err(unread)?;
        if read != *self {
            return Err(unread("the change does not fit the way this file is written"));
        }
        Ok(text)
    }
}

/// `value` as the table it is written as.
fn table_of(value: &impl Serialize) -> Result<Table> {
    let text = toml::to_string(value).map_err(unread)?;
    let doc: DocumentMut = text.parse().map_err(unread)?;
    Ok(doc.into_table())
}

fn text_of(raw: Option<&RawString>) -> String {
    raw.and_then(RawString::as_str).unwrap_or_default().to_owned()
}

/// The table `key` of the file, which said `before`, made to say `after`.
fn put_table(doc: &mut DocumentMut, key: &str, before: &Table, after: &Table) -> Result<()> {
    if before.to_string() == after.to_string() {
        return Ok(());
    }
    if !doc.contains_key(key) {
        let mut table = after.clone();
        table.decor_mut().set_prefix("\n");
        // Tables of one place are written in the order they came.
        table.set_position(doc.get("package").and_then(Entry::as_table).and_then(Table::position));
        doc.insert(key, Entry::Table(table));
        return Ok(());
    }
    let Some(entry) = doc.get_mut(key) else { return Ok(()) };
    if !entry.is_table() {
        let table = std::mem::take(entry).into_table();
        *entry = Entry::Table(table.map_err(|_| unread(format!("{key} is not a table")))?);
    }
    if let Some(table) = entry.as_table_mut() {
        put_fields(table, before, after);
    }
    Ok(())
}

/// The fields of `table` that `before` and `after` differ in.
fn put_fields(table: &mut Table, before: &Table, after: &Table) {
    for (key, _) in before.iter() {
        if !after.contains_key(key) {
            table.remove(key);
        }
    }
    for (key, now) in after.iter() {
        let Some(now) = now.as_value() else { continue };
        let was = before.get(key).and_then(Entry::as_value);
        if was.is_some_and(|was| was.to_string() == now.to_string()) {
            continue;
        }
        if !table.contains_key(key) {
            table.insert(key, Entry::Value(now.clone()));
            continue;
        }
        let Some(there) = table.get_mut(key).and_then(Entry::as_value_mut) else { continue };
        match (there, now) {
            (Value::Array(there), Value::Array(now)) => put_list(there, now),
            (there, now) => {
                let decor = there.decor().clone();
                *there = now.clone();
                *there.decor_mut() = decor;
            }
        }
    }
}

/// One entry of a list set over several lines.
struct Row {
    value: Value,
    /// The lines above it and its indent.
    lead: String,
    /// The comment after it on its line.
    note: String,
}

/// What stands between two entries: the comment on the line of the first, and
/// what is the second's.
fn split(between: &str) -> (String, String) {
    match between.find('\n') {
        Some(end) if between[..end].contains('#') => (between[..end].to_owned(), between[end..].to_owned()),
        _ => (String::new(), between.to_owned()),
    }
}

/// `note` and what follows it, which has to start on a line of its own.
fn joined(note: &str, rest: &str) -> String {
    let line = if note.is_empty() || rest.starts_with('\n') { "" } else { "\n" };
    format!("{note}{line}{rest}")
}

/// The names of `now` in the list `there`. Those it has keep their lines, and
/// a new one gets a line like theirs.
fn put_list(there: &mut Array, now: &Array) {
    let trailing = text_of(Some(there.trailing()));
    let in_lines = trailing.contains('\n') || there.iter().any(|v| text_of(v.decor().prefix()).contains('\n'));
    if !in_lines {
        let decor = there.decor().clone();
        *there = now.clone();
        *there.decor_mut() = decor;
        return;
    }

    let comma = there.trailing_comma();
    let mut open = String::new();
    let mut rows: Vec<Row> = Vec::new();
    for value in there.iter() {
        let (note, lead) = split(&text_of(value.decor().prefix()));
        match rows.last_mut() {
            Some(row) => row.note = note,
            None => open = note,
        }
        rows.push(Row { value: value.clone(), lead, note: String::new() });
    }
    let mut end = trailing;
    if !comma && let Some(last) = rows.last_mut() {
        // With no comma, what is before the bracket is the last entry's.
        end = text_of(last.value.decor().suffix()) + &end;
        last.value.decor_mut().set_suffix("");
    }
    let (note, close) = split(&end);
    match rows.last_mut() {
        Some(row) => row.note = note,
        None => open = note,
    }
    let indent = rows.iter().find_map(|r| r.lead.rfind('\n').map(|at| r.lead[at..].to_owned()));
    let indent = indent.unwrap_or_else(|| INDENT.to_owned());

    let mut rows: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
    there.clear();
    let mut note = open;
    for name in now.iter() {
        let kept = rows.iter_mut().find(|r| r.as_ref().is_some_and(|r| r.value.as_str() == name.as_str()));
        let row = kept.and_then(Option::take).unwrap_or_else(|| {
            let mut value = name.clone();
            value.decor_mut().set_suffix("");
            Row { value, lead: indent.clone(), note: String::new() }
        });
        let mut value = row.value;
        value.decor_mut().set_prefix(joined(&note, &row.lead));
        note = row.note;
        there.push_formatted(value);
    }
    there.set_trailing_comma(comma);
    there.set_trailing(joined(&note, &close));
}

/// Which of `was` each of `now` is: the same item, else one of the same kind
/// with its file or its tag, else the one in its place when none came or went.
fn paired(was: &[Item], now: &[Item]) -> Vec<Option<usize>> {
    let mut free = vec![true; was.len()];
    let mut of: Vec<Option<usize>> = vec![None; now.len()];
    let shares = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
    let alike = |a: &Item, b: &Item| a.kind == b.kind && (shares(&a.source, &b.source) || shares(&a.tag, &b.tag));
    for exact in [true, false] {
        for (item, at) in now.iter().zip(&mut of) {
            if at.is_some() {
                continue;
            }
            let found = (0..was.len()).find(|&i| free[i] && if exact { was[i] == *item } else { alike(&was[i], item) });
            if let Some(i) = found {
                free[i] = false;
                *at = Some(i);
            }
        }
    }
    if was.len() == now.len() {
        for (i, at) in of.iter_mut().enumerate() {
            if at.is_none() && free[i] {
                free[i] = false;
                *at = Some(i);
            }
        }
    }
    of
}

/// The part of what stands above an item that is not about that item alone:
/// comments with an empty line after them.
fn about_more(above: &str) -> &str {
    let part = above.rfind("\n\n").map_or("", |at| &above[..=at]);
    if part.contains('#') { part } else { "" }
}

fn put_items(doc: &mut DocumentMut, was: &[Item], now: &[Item]) -> Result<()> {
    if was == now {
        return Ok(());
    }
    let mut tables: Vec<Option<Table>> = match doc.remove("item") {
        Some(entry) if !was.is_empty() => {
            let list = entry.into_array_of_tables().map_err(|_| unread("item is not a list of tables"))?;
            list.into_iter().map(Some).collect()
        }
        _ => Vec::new(),
    };
    if tables.len() != was.len() {
        return Err(unread("the items are written in a way that can't be changed one by one"));
    }
    let first = tables.iter().flatten().filter_map(Table::position).min();
    let of = paired(was, now);

    let mut carried = String::new();
    for (i, table) in tables.iter_mut().enumerate() {
        let Some(table) = table else { continue };
        let above = text_of(table.decor().prefix());
        if !of.contains(&Some(i)) {
            carried += about_more(&above);
        } else if !carried.is_empty() {
            table.decor_mut().set_prefix(std::mem::take(&mut carried) + &above);
        }
    }
    if !carried.is_empty() {
        let end = carried + &text_of(Some(doc.trailing()));
        doc.set_trailing(end);
    }

    // The items take the places from the first one's on; a table written
    // after them stays after them.
    let count = isize::try_from(now.len()).map_err(unread)?;
    if let Some(first) = first {
        for key in ["package", "credit"] {
            if let Some(table) = doc.get_mut(key).and_then(Entry::as_table_mut)
                && let Some(at) = table.position().filter(|at| *at > first)
            {
                table.set_position(Some(at + count));
            }
        }
    }
    let mut list = ArrayOfTables::new();
    for ((item, from), at) in now.iter().zip(of).zip(first.unwrap_or(LAST)..) {
        let mut table = match from.and_then(|i| Some((&was[i], tables[i].take()?))) {
            Some((before, mut table)) => {
                if before != item {
                    put_fields(&mut table, &table_of(before)?, &table_of(item)?);
                }
                table
            }
            None => {
                let mut table = table_of(item)?;
                table.decor_mut().set_prefix("\n");
                table
            }
        };
        table.set_position(Some(at));
        list.push(table);
    }
    if !list.is_empty() {
        doc.insert("item", Entry::ArrayOfTables(list));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Kind;

    /// A file as a person writes one.
    const OLD: &str = r#"# The game's own menus.
[package]
format = 1
id = "ui"
name = "UI Screens" # what Studio lists

# Menus

# The lobby, moved down.
[[item]]
kind = "screen-edits"
source = "retail-edits/lobby.yaml"

# Ours

[[item]]
kind = "screens"
source = "design.yaml"
maps = ["mainmenu", "shared"]
inputs = [
    # The kit.
    "icons.yaml",
    "links.yaml", # who opens whom
    "screens/a.yaml",

    # Not in order on purpose.
    "screens/c.yaml",
    "parts.yaml",
]

# The words.
[[item]]
kind = "data"
source = 'words.yaml'
# The end.
"#;

    fn old() -> Manifest {
        Manifest::from_toml(OLD).unwrap()
    }

    fn over(change: impl FnOnce(&mut Manifest)) -> String {
        let mut m = old();
        change(&mut m);
        let text = m.to_toml_over(OLD).unwrap();
        assert_eq!(Manifest::from_toml(&text).unwrap(), m, "{text}");
        text
    }

    fn data(source: &str) -> Item {
        let mut item = old().items[2].clone();
        item.source = Some(source.to_owned());
        item
    }

    #[test]
    fn nothing_changed_writes_the_same_bytes() {
        assert_eq!(over(|_| {}), OLD);
    }

    #[test]
    fn a_screen_listed_adds_its_line_and_nothing_else() {
        let text = over(|m| m.items[1].inputs.insert(3, "screens/b.yaml".to_owned()));
        let line = "    \"screens/a.yaml\",\n";
        assert_eq!(text, OLD.replace(line, &format!("{line}    \"screens/b.yaml\",\n")));
        assert!(!text.contains("[credit]"));
    }

    #[test]
    fn a_name_goes_with_its_own_comments_only() {
        let text = over(|m| {
            m.items[1].inputs.remove(1);
        });
        assert_eq!(text, OLD.replace("    \"links.yaml\", # who opens whom\n", ""));
        let text = over(|m| m.items[1].inputs.insert(2, "x.yaml".to_owned()));
        assert!(text.contains("\"links.yaml\", # who opens whom\n    \"x.yaml\",\n    \"screens/a.yaml\""), "{text}");
    }

    #[test]
    fn a_list_without_a_last_comma_keeps_its_form() {
        let old = "[package]\nformat = 1\nid = \"ui\"\nname = \"UI\"\n\n[[item]]\nkind = \"screens\"\nsource = \"design.yaml\"\ninputs = [\n  \"a.yaml\", # one\n  \"b.yaml\" # two\n]\n";
        let mut m = Manifest::from_toml(old).unwrap();
        m.items[0].inputs.push("c.yaml".to_owned());
        assert_eq!(m.to_toml_over(old).unwrap(), old.replace("\"b.yaml\" # two\n", "\"b.yaml\", # two\n  \"c.yaml\"\n"));
        m.items[0].inputs = vec!["b.yaml".to_owned()];
        assert_eq!(m.to_toml_over(old).unwrap(), old.replace("  \"a.yaml\", # one\n", ""));
    }

    #[test]
    fn an_item_added_goes_after_the_rest() {
        let text = over(|m| m.items.push(data("more.yaml")));
        let (before, after) = text.split_at(OLD.len() - "# The end.\n".len());
        assert_eq!(before, &OLD[..before.len()]);
        assert!(after.starts_with("\n[[item]]\nkind = \"data\"\nsource = \"more.yaml\"\n"), "{after}");
        assert!(after.ends_with("# The end.\n"), "{after}");
    }

    #[test]
    fn an_item_taken_out_leaves_the_headings() {
        let text = over(|m| {
            m.items.remove(0);
        });
        assert!(text.contains("# Menus\n") && text.contains("# Ours\n"), "{text}");
        assert!(!text.contains("The lobby, moved down"), "{text}");
        assert!(text.contains("# The kit.\n") && text.contains("# The words.\n"), "{text}");
    }

    #[test]
    fn items_in_another_order_take_their_comments_along() {
        let text = over(|m| m.items.swap(0, 2));
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s}: {text}"));
        assert!(at("# The words.") < at("source = 'words.yaml'"));
        assert!(at("source = 'words.yaml'") < at("\"design.yaml\""));
        assert!(at("\"design.yaml\"") < at("# The lobby, moved down."));
    }

    #[test]
    fn a_field_changed_keeps_the_line_it_is_on() {
        let text = over(|m| m.package.name = "Menus".to_owned());
        assert_eq!(text, OLD.replace("\"UI Screens\"", "\"Menus\""));
        let text = over(|m| m.items[2].tag = Some("ui\\words".to_owned()));
        assert!(text.contains("source = 'words.yaml'\ntag = "), "{text}");
        assert!(!text.contains("maps = \"all\""), "a field left out stays out: {text}");
    }

    #[test]
    fn a_credit_comes_only_when_there_is_one() {
        let text = over(|m| m.credit.authors = vec!["Example".to_owned()]);
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s}: {text}"));
        assert!(at("[package]") < at("[credit]") && at("[credit]") < at("[[item]]"));
        let written = Manifest::from_toml(&text).unwrap();
        assert_eq!(written.items.iter().filter(|i| i.kind == Kind::Data).count(), 1);
    }

    #[test]
    fn a_first_item_goes_in_a_file_with_none() {
        let old = "# Mine.\n[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n";
        let mut m = Manifest::from_toml(old).unwrap();
        m.items.push(data("words.yaml"));
        let text = m.to_toml_over(old).unwrap();
        assert!(text.starts_with(old), "{text}");
        assert_eq!(Manifest::from_toml(&text).unwrap(), m);
        m.items.clear();
        assert_eq!(m.to_toml_over(&text).unwrap().trim_end(), old.trim_end());
    }
}
