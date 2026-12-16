//! Element titles told apart (docs/apps/studio/editor-tags.md, "The
//! form"): an element's title is its name field, string ID or referenced
//! tag's leaf ([`row::element_title`]); elements whose titles are equal get
//! the first field that differs among them appended
//! (`alert_pistol_move_front · sound[3]`), so the table, the chips and the
//! element drop-down never list two rows alike.
//!
//! A list's titles are read once per change of the document
//! ([`TagDoc::rev`]) and kept, so a long list costs its reads once, not
//! once a frame.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use map::TagId;
use serde_json::Value;
use tags::registry::{Field, Kind, Layout};

use super::row;
use crate::app::{TagDoc, tag_api};

/// Lists whose titles are kept at once; past it the cache starts over.
const KEPT: usize = 64;

type Key = (u32, u32);

thread_local! {
    static CACHE: RefCell<HashMap<Key, (u64, u32, Arc<Vec<Option<String>>>)>> = RefCell::new(HashMap::new());
}

/// The titles of the elements of `list` (its pair at `pair`), equal ones
/// told apart; `None` for an element with no title (its row is the index
/// alone).
pub fn of_list(doc: &TagDoc, tag: TagId, pair: u32, list: &row::List, child: &Layout) -> Arc<Vec<Option<String>>> {
    let key = (tag.0, pair);
    let rev = doc.rev();
    if let Some(hit) = CACHE.with(|c| {
        c.borrow()
            .get(&key)
            .filter(|(r, n, _)| *r == rev && *n == list.count)
            .map(|(.., t)| t.clone())
    }) {
        return hit;
    }
    let titles = Arc::new(read(doc, tag, list, child));
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= KEPT {
            c.clear();
        }
        c.insert(key, (rev, list.count, titles.clone()));
    });
    titles
}

/// Element `i`'s title from [`of_list`].
pub fn title(titles: &[Option<String>], i: u32) -> Option<&str> {
    titles.get(i as usize).and_then(Option::as_deref)
}

/// An element row's words (`1  scope`) from [`of_list`].
pub fn text(titles: &[Option<String>], i: u32) -> String {
    row::element_text(i, title(titles, i))
}

/// The titles, read and told apart.
pub fn read(doc: &TagDoc, tag: TagId, list: &row::List, child: &Layout) -> Vec<Option<String>> {
    let base: Vec<Option<String>> = (0..list.count)
        .map(|i| row::element_title(doc, tag, list.address + i * child.size, child))
        .collect();
    tell_apart(doc, tag, list, child, base)
}

/// Append to each title shared by several elements the first field that
/// differs among them: `title · field[value]`.
fn tell_apart(
    doc: &TagDoc,
    tag: TagId,
    list: &row::List,
    child: &Layout,
    mut titles: Vec<Option<String>>,
) -> Vec<Option<String>> {
    let mut groups: HashMap<&str, Vec<u32>> = HashMap::new();
    for (i, t) in titles.iter().enumerate() {
        if let Some(t) = t {
            groups.entry(t.as_str()).or_default().push(i as u32);
        }
    }
    let mut extra: Vec<(u32, String)> = Vec::new();
    for (_, members) in groups.into_iter().filter(|(_, m)| m.len() > 1) {
        let at = |i: u32| list.address + i * child.size;
        let differing = child.fields.iter().filter(|f| f.named && scalar(&f.kind)).find_map(|f| {
            let values: Vec<Value> = members.iter().map(|&i| cell(doc, tag, at(i), f)).collect();
            values.iter().any(|v| *v != values[0]).then(|| (f.name.clone(), values))
        });
        if let Some((name, values)) = differing {
            for (&i, v) in members.iter().zip(values) {
                extra.push((i, format!("{name}[{}]", value_words(&v))));
            }
        }
    }
    for (i, more) in extra {
        if let Some(Some(t)) = titles.get_mut(i as usize) {
            t.push_str(&format!(" \u{b7} {more}"));
        }
    }
    titles
}

/// A fixed string's storage shape. Inspect the bytes too before editing:
/// a numeric run of the same size must stay intact.
pub fn text_kind(kind: &Kind) -> bool {
    matches!(kind, Kind::Int { bytes: 1, signed: false, count: 32 | 256 })
}

/// Use the same decoded text for the table, filter, sort and API.
pub fn cell(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Value {
    if text_kind(&f.kind)
        && let Some(bytes) = doc.read(tag, at + f.offset, f.kind.width())
        && let Some(text) = row::fixed_text(&f.kind, &bytes)
    {
        return Value::String(text);
    }
    tag_api::value(doc, tag, at, f)
}

/// A field whose value is one cell: a number, a choice, switches, a name
/// or a reference.
pub fn scalar(kind: &Kind) -> bool {
    match kind {
        Kind::Int { count, .. } | Kind::Float { count, .. } => *count == 1 || text_kind(kind),
        Kind::Enum { .. } | Kind::Flags { .. } | Kind::StringId | Kind::TagRef { .. } | Kind::Datum { .. } => true,
        _ => false,
    }
}

/// A value as a cell or a title shows it.
pub fn value_words(v: &Value) -> String {
    match v {
        Value::Null => "none".to_owned(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(value_words).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
