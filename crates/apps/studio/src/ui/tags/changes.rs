//! The Changes account of a tag (docs/apps/studio/tag-editing.md, "Save
//! and live"): the one list of what differs, from the edit records
//! (`App::tag_records`), never a walk of the form. The Tag screen's Changes
//! pane lists them (`ui::screens::tag::changes`), and the count on its tab,
//! the one the bar shows and the search's **Changed** are of the same
//! records ([`unsaved`]).

use std::time::Duration;

use map::TagId;
use serde_json::Value;
use timeline::host_clock::Instant;

use crate::app::{App, ToolKind};
use crate::app::tag_changes::{Counts, Record, SaveReceipt};

/// How long a Changes account with the packages' lines is kept before it
/// is read again: a package's patches can change outside the draft (a
/// patch turned off, another session's Save).
const FRESH: Duration = Duration::from_secs(1);

/// What a cached account was read for.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    only: Option<TagId>,
    saved: bool,
    rev: u64,
    for_rev: Option<u64>,
    /// The map browsed, when the account is a browsed map's.
    browsing: Option<String>,
    receipt: Option<SaveReceipt>,
}

struct Entry {
    key: Key,
    at: Instant,
    records: Vec<Record>,
}

/// The accounts the page read this frame, kept until the draft, the map
/// or the last Save changes: the bar, the pane and the search read the
/// same records without reading them again.
#[derive(Default)]
pub struct Cache {
    entries: Vec<Entry>,
}

/// The Changes account of `only` (or every tag), with the packages' Saved
/// lines when `saved`: `App::tag_records`, cached in `cache`.
pub fn records<'c>(app: &mut App, cache: &'c mut Cache, only: Option<TagId>, saved: bool) -> &'c [Record] {
    let key = Key {
        only,
        saved,
        rev: app.shown_tags().rev(),
        for_rev: app.shown_tags().for_rev,
        browsing: app.browsing().map(str::to_owned),
        receipt: app.save_receipt().cloned(),
    };
    let at = cache.entries.iter().position(|e| e.key.only == only && e.key.saved == saved);
    let stale = |e: &Entry| e.key != key || (saved && e.at.elapsed() >= FRESH);
    let i = match at {
        Some(i) if !stale(&cache.entries[i]) => i,
        Some(i) => {
            cache.entries[i] = Entry { records: gathered(app.tag_records(only, saved)), key, at: Instant::now() };
            i
        }
        None => {
            if cache.entries.len() >= 6 {
                cache.entries.remove(0);
            }
            cache.entries.push(Entry { records: gathered(app.tag_records(only, saved)), key, at: Instant::now() });
            cache.entries.len() - 1
        }
    };
    &cache.entries[i].records
}

/// `records` with an entry the draft added as one change: every field of it
/// is new with it.
fn gathered(mut records: Vec<Record>) -> Vec<Record> {
    let new = |r: &Record| r.draft.get("element").is_some_and(|e| e == "added");
    let added: Vec<(TagId, String)> = records.iter().filter(|r| new(r)).map(|r| (r.addr.tag, format!("{}.", r.addr.path.as_str()))).collect();
    if !added.is_empty() {
        let within = |r: &Record| added.iter().any(|(tag, entry)| *tag == r.addr.tag && r.addr.path.as_str().starts_with(entry.as_str()));
        records.retain(|r| r.patch.is_some() || r.state.why().is_some() || !within(r));
    }
    records
}

/// The changes of `id` its draft holds that no package does: what the
/// bar and the Changes pane say, of the document shown.
pub fn unsaved(app: &mut App, cache: &mut Cache, id: TagId) -> usize {
    if app.shown_tags().tag(id).is_none() {
        return 0;
    }
    let shapes = if app.tool_dirty(ToolKind::Scenario) { app.shape_changes(Some(id)).len() } else { 0 };
    Counts::of(records(app, cache, Some(id), false)).not_clean() + shapes
}

/// A value in the row's display form: a list element's `added` or
/// `removed`, where it was before it moved, what was done to a list, a
/// data payload's length, an array's items, `—` for none.
pub fn value_words(v: &Value) -> String {
    match v {
        Value::Null => "\u{2014}".to_owned(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => crate::ui::kit::number::fixed(f as f32, 4),
            _ => n.to_string(),
        },
        Value::Array(items) => items.iter().map(value_words).collect::<Vec<_>>().join(", "),
        Value::Object(o) => match (o.get("element").or_else(|| o.get("list")), o.get("index"), o.get("length")) {
            (Some(Value::String(e)), ..) => e.clone(),
            (_, Some(n), _) => format!("was {n}"),
            (.., Some(n)) => format!("{n} bytes"),
            _ => v.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_read_in_the_rows_own_words() {
        assert_eq!(value_words(&Value::Null), "\u{2014}");
        assert_eq!(value_words(&json!(0.21)), "0.2100");
        assert_eq!(value_words(&json!(4)), "4");
        assert_eq!(value_words(&json!(["loud", "quiet"])), "loud, quiet");
        assert_eq!(value_words(&json!({"element": "added"})), "added");
        assert_eq!(value_words(&json!({"index": 2})), "was 2");
        assert_eq!(value_words(&json!({"list": "2 added"})), "2 added");
        assert_eq!(value_words(&json!({"length": 80, "sha256": "ab"})), "80 bytes");
    }

    /// Every field of a new entry is new with it: one change, not forty.
    #[test]
    fn an_added_entry_is_one_change() {
        let dir = std::env::temp_dir().join(format!("h2-changes-added-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        let weap = crate::app::tag_tests::weap_id();
        app.dispatch(crate::app::Action::SetAllowGrowth(true));
        let (at, _, f) = crate::app::tag_api::resolve(&app.tags, weap, "parts").unwrap();
        let tags::registry::Kind::Block(layout) = f.kind.clone() else { panic!("parts is a list") };
        let op = crate::app::BlockOp::Insert(0);
        app.dispatch(crate::app::Action::Tag(crate::app::TagAction::Block { tag: weap, pair: at + f.offset, layout, op }));
        let paths = |records: &[Record]| records.iter().map(|r| r.addr.path.as_str().to_owned()).collect::<Vec<_>>();
        let every = paths(&app.tag_records(Some(weap), false));
        assert!(every.iter().any(|p| p.starts_with("parts[0].")), "{every:?}");
        let mut cache = Cache::default();
        let shown = paths(records(&mut app, &mut cache, Some(weap), false));
        assert!(shown.contains(&"parts[0]".to_owned()) && !shown.iter().any(|p| p.starts_with("parts[0].")), "{shown:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bar and the Changes pane read one count, the account's.
    #[test]
    fn the_bar_and_the_pane_count_the_same_changes() {
        let dir = std::env::temp_dir().join(format!("h2-changes-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        let weap = crate::app::tag_tests::weap_id();
        let mut cache = Cache::default();
        assert_eq!(unsaved(&mut app, &mut cache, weap), 0);
        let a = crate::app::tag_api::set_field(&app.tags, weap, "parts[1].value", &json!(12)).unwrap();
        app.dispatch(crate::app::Action::Tag(a));
        let bar = unsaved(&mut app, &mut cache, weap);
        assert_eq!(bar, 1, "one field changed");
        let pane = Counts::of(records(&mut app, &mut cache, Some(weap), true));
        assert_eq!(pane.not_clean(), bar);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
