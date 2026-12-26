//! A list's entries as rows to read: the number, the name and the two
//! facts that tell it from the others (docs/apps/studio/tag-form-actions.md,
//! "Lists of entries"): `12  sniper  Magazine 1  Fires automatically`.
//!
//! - Which fields tell entries apart is worked out once for a list, from a
//!   spread of its entries ([`telling`]), and kept while its shape stays, so
//!   an edit of a value does not swap the columns under the reader.
//! - A page builds only its own rows; a search builds rows until the page
//!   is full and stops ([`page`]). A list of 900 costs what a screen does.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Hint, Kind, Layout};

use super::TagDoc;
use super::tag_api;
use super::tag_structure::List;
use crate::fields::row;

/// Facts a row shows.
const SHOWN: usize = 2;
/// Fields kept for a list, so an entry one says nothing of has another.
const KEPT_FIELDS: usize = 4;
/// Entries looked at to choose them.
const SAMPLE: u32 = 48;
/// Lists whose fields are kept at once; past it the cache starts over.
const KEPT_LISTS: usize = 64;

/// One thing a row says of its entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    /// The field, by its name in the definitions.
    pub field: String,
    pub label: String,
    /// As the row reads it: `Magazine 1`, `Automatic`, `Loud, Quiet`.
    pub text: String,
}

/// An entry of a list as its row reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub index: u32,
    pub name: String,
    pub facts: Vec<Fact>,
}

impl Row {
    pub fn json(&self) -> Value {
        json!({
            "index": self.index,
            "title": self.name,
            "facts": self.facts.iter().map(|f| json!({ "field": f.field, "label": f.label, "text": f.text })).collect::<Vec<_>>(),
        })
    }
}

/// A page of a list's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Whether more rows follow it.
    pub more: bool,
}

/// The rows of `list` from `offset` on, at most `limit`: every entry, or
/// with a `filter` the ones whose number, name or facts hold all its words.
pub fn page(doc: &TagDoc, tag: TagId, list: &List, filter: &str, offset: usize, limit: usize) -> Page {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let fields = telling(doc, tag, list);
    // Every entry is a row without a filter, so a page starts at its own.
    // With one only matches count, from the list's start.
    let (first, skip) = match words.is_empty() {
        true => (offset.min(list.count as usize) as u32, 0),
        false => (0, offset),
    };
    let mut found = (first..list.count)
        .filter_map(|i| {
            let row = entry(doc, tag, list, &fields, i);
            if !words.is_empty() {
                let facts: Vec<&str> = row.facts.iter().map(|f| f.text.as_str()).collect();
                let read = format!("{i} {} {}", row.name, facts.join(" ")).to_lowercase();
                if !words.iter().all(|w| read.contains(w.as_str())) {
                    return None;
                }
            }
            Some(row)
        })
        .skip(skip);
    let mut rows = Vec::new();
    while rows.len() < limit {
        match found.next() {
            Some(row) => rows.push(row),
            None => return Page { rows, more: false },
        }
    }
    Page { more: found.next().is_some(), rows }
}

/// Where a page of `limit` starts so that entry `around` is in its middle.
pub fn offset_around(count: u32, around: u32, limit: usize) -> usize {
    let last = (count as usize).saturating_sub(limit);
    (around as usize).saturating_sub(limit / 2).min(last)
}

fn entry(doc: &TagDoc, tag: TagId, list: &List, fields: &[usize], i: u32) -> Row {
    let at = list.address + i * list.child.size;
    let name = tag_api::element_name(doc, tag, at, &list.child);
    let bytes = doc.read(tag, at, list.child.size).unwrap_or_default();
    let facts = fields
        .iter()
        .filter_map(|&k| list.child.fields.get(k))
        .filter_map(|f| {
            let text = fact(doc, f, bytes.get(span(f))?)?;
            // A name made of this field says it already.
            (!name.eq_ignore_ascii_case(&text)).then(|| Fact { field: f.name.clone(), label: row::label(f), text })
        })
        .take(SHOWN)
        .collect();
    Row { index: i, name, facts }
}

fn span(f: &Field) -> std::ops::Range<usize> {
    f.offset as usize..(f.offset + f.kind.width()) as usize
}

fn number(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |v, &x| (v << 8) | u64::from(x))
}

/// What a field's bytes say of an entry; none when they say nothing (no
/// tag, no name, no switch on, no entry named).
fn fact(doc: &TagDoc, f: &Field, b: &[u8]) -> Option<String> {
    let label = || row::label(f);
    match &f.kind {
        Kind::Enum { values, .. } => {
            let v = number(b) as u32;
            let named = values.get(v as usize).is_some_and(|n| row::is_name(n));
            if values.get(v as usize).is_some_and(|n| n == "none") {
                return None;
            }
            Some(if named { row::choice_text(values, v) } else { format!("{} {v}", label()) })
        }
        Kind::Flags { bits, bytes } => {
            let v = number(b);
            let on: Vec<String> = (0..u32::from(*bytes) * 8)
                .filter(|&i| (v >> i) & 1 == 1)
                .map(|i| row::bit_text(bits, i))
                .collect();
            match on.len() {
                0 => None,
                1 | 2 => Some(on.join(", ")),
                n => Some(format!("{}, {} more", on[..2].join(", "), n - 2)),
            }
        }
        Kind::StringId => doc.string(number(b) as u32).filter(|s| !s.is_empty()).map(str::to_owned),
        Kind::Text { .. } => Some(tags::registry::text(b)).filter(|s| !s.trim().is_empty()),
        Kind::TagRef { .. } | Kind::Datum { .. } => {
            let id = TagId(number(b.get(b.len().checked_sub(4)?..)?) as u32);
            tag_api::path_leaf(&doc.tag(id)?.name).map(str::to_owned)
        }
        Kind::Int { bytes, signed, count: 1 } => {
            let v = number(b);
            let top = 1u64 << (8 * u32::from(*bytes) - 1);
            let v = if *signed && v & top != 0 { v as i64 - (top as i64) * 2 } else { v as i64 };
            // All ones is no entry, wherever a field names one by number.
            let none = (*signed || *bytes > 1) && b.iter().all(|&x| x == 0xff);
            (!none).then(|| format!("{} {v}", label()))
        }
        Kind::Float { count: 1, hint } => {
            let v = f32::from_le_bytes(b.try_into().ok()?);
            if !v.is_finite() {
                return None;
            }
            let (v, unit) = if *hint == Hint::Angle { (v.to_degrees(), "\u{b0}") } else { (v, "") };
            let shown = (f64::from(v) * 1e3).round() / 1e3;
            Some(format!("{} {}{unit}", label(), if shown == 0.0 { 0.0 } else { shown }))
        }
        _ => None,
    }
}

/// How much a field of this type tells a reader; 0 for one no row shows.
/// A choice or a switch reads as a word, a number needs its label.
fn weight(f: &Field) -> f32 {
    if !f.named || f.reserved || f.name == "name" || f.name == "display_name" {
        return 0.0;
    }
    match f.kind {
        Kind::Enum { .. } => 3.0,
        Kind::Flags { .. } => 2.5,
        Kind::StringId | Kind::TagRef { .. } | Kind::Datum { .. } | Kind::Text { .. } => 2.0,
        Kind::Int { count: 1, .. } | Kind::Float { count: 1, .. } => 1.0,
        _ => 0.0,
    }
}

/// The document, the list's tag and pair, and the shape they were read at.
type Key = (usize, u32, u32);

thread_local! {
    static TELLING: RefCell<HashMap<Key, (u64, Arc<Vec<usize>>)>> = RefCell::new(HashMap::new());
}

/// The fields of `list`'s entries that tell them apart, the most telling
/// first, by their place in the layout: ones that say something of many
/// entries and not the same of all. Kept until the document's shape
/// changes ([`TagDoc::shape_rev`]).
fn telling(doc: &TagDoc, tag: TagId, list: &List) -> Arc<Vec<usize>> {
    let key = (std::ptr::from_ref(doc) as usize, tag.0, list.pair);
    let shape = doc.shape_rev();
    if let Some(kept) = TELLING.with(|c| c.borrow().get(&key).filter(|(s, _)| *s == shape).map(|(_, f)| f.clone())) {
        return kept;
    }
    let fields = Arc::new(choose(doc, tag, list));
    TELLING.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= KEPT_LISTS {
            c.clear();
        }
        c.insert(key, (shape, fields.clone()));
    });
    fields
}

fn choose(doc: &TagDoc, tag: TagId, list: &List) -> Vec<usize> {
    let size = list.child.size;
    let n = list.count.min(SAMPLE);
    // Evenly spread, so a list sorted by kind is not judged by its first.
    let sample: Vec<Vec<u8>> = (0..n)
        .map(|k| (u64::from(k) * u64::from(list.count) / u64::from(n)) as u32)
        .filter_map(|i| doc.read(tag, list.address + i * size, size))
        .collect();
    let mut scored: Vec<(f32, usize)> = list
        .child
        .fields
        .iter()
        .enumerate()
        .filter_map(|(k, f)| Some((score(doc, f, &sample)?, k)))
        .collect();
    // The definitions' order between equals.
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(KEPT_FIELDS).map(|(_, k)| k).collect()
}

fn score(doc: &TagDoc, f: &Field, sample: &[Vec<u8>]) -> Option<f32> {
    let weight = weight(f);
    if weight == 0.0 || sample.is_empty() {
        return None;
    }
    let numeric = matches!(f.kind, Kind::Int { .. } | Kind::Float { .. });
    let mut values: HashSet<&[u8]> = HashSet::new();
    let mut said = 0u32;
    for entry in sample {
        let b = entry.get(span(f))?;
        values.insert(b);
        // A zero is a number no one set, more often than not.
        if fact(doc, f, b).is_some() && !(numeric && b.iter().all(|&x| x == 0)) {
            said += 1;
        }
    }
    if said == 0 || (sample.len() > 1 && values.len() == 1) {
        return None;
    }
    let filled = said as f32 / sample.len() as f32;
    let varied = values.len().min(8) as f32 / sample.len().min(8) as f32;
    Some(weight * filled * (0.5 + 0.5 * varied))
}

/// The rows of the list at `path` for the API: [`page`], each with the
/// entry's `tag.set` path under `named`.
pub fn rows_json(page: &Page, named: &str) -> Vec<Value> {
    page.rows
        .iter()
        .map(|r| {
            let mut v = r.json();
            v["path"] = json!(format!("{named}[{}]", r.index));
            v
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, kind: Kind) -> Field {
        let mut d = tags::defs::Defs::default();
        d.parse_into("rows", "group test 0x4\n  0x0 u32 any\n").unwrap();
        let r = tags::registry::Registry::build(&tags::schema::Schema::default(), &d);
        let mut f = r.group(map::FourCC(*b"test")).unwrap().fields[0].clone();
        f.name = name.to_owned();
        f.kind = kind;
        f
    }

    #[test]
    fn a_fact_reads_as_words_and_says_nothing_for_none() {
        let doc = TagDoc::default();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mode = field("mode", Kind::Enum { bytes: 2, values: names(&["none", "semi_automatic"]) });
        assert_eq!(fact(&doc, &mode, &[1, 0]).as_deref(), Some("Semi automatic"));
        assert_eq!(fact(&doc, &mode, &[0, 0]), None);
        assert_eq!(fact(&doc, &mode, &[7, 0]).as_deref(), Some("Mode 7"));
        let flags = field("flags", Kind::Flags { bytes: 1, bits: names(&["loud", "quiet", "fast"]) });
        assert_eq!(fact(&doc, &flags, &[0]), None);
        assert_eq!(fact(&doc, &flags, &[0b11]).as_deref(), Some("Loud, Quiet"));
        assert_eq!(fact(&doc, &flags, &[0b111]).as_deref(), Some("Loud, Quiet, 1 more"));
        let index = field("magazine", Kind::Int { bytes: 2, signed: true, count: 1 });
        assert_eq!(fact(&doc, &index, &[1, 0]).as_deref(), Some("Magazine 1"));
        assert_eq!(fact(&doc, &index, &[0xff, 0xff]), None, "no entry");
        assert_eq!(fact(&doc, &index, &[0xfe, 0xff]).as_deref(), Some("Magazine -2"));
        let angle = field("spread", Kind::Float { count: 1, hint: Hint::Angle });
        assert_eq!(fact(&doc, &angle, &std::f32::consts::PI.to_le_bytes()).as_deref(), Some("Spread 180\u{b0}"));
        let speed = field("speed", Kind::Float { count: 1, hint: Hint::Plain });
        assert_eq!(fact(&doc, &speed, &2.5f32.to_le_bytes()).as_deref(), Some("Speed 2.5"));
        assert_eq!(fact(&doc, &speed, &f32::NAN.to_le_bytes()), None);
    }

    #[test]
    fn a_field_that_never_varies_tells_nothing() {
        let doc = TagDoc::default();
        let f = field("value", Kind::Int { bytes: 4, signed: false, count: 1 });
        let same = vec![vec![7, 0, 0, 0], vec![7, 0, 0, 0]];
        let differs = vec![vec![7, 0, 0, 0], vec![9, 0, 0, 0]];
        assert_eq!(score(&doc, &f, &same), None);
        assert!(score(&doc, &f, &differs).is_some());
        assert!(score(&doc, &f, &same[..1]).is_some(), "one entry has nothing to differ from");
    }

    #[test]
    fn a_page_around_an_entry_stays_in_the_list() {
        assert_eq!(offset_around(900, 450, 20), 440);
        assert_eq!(offset_around(900, 3, 20), 0);
        assert_eq!(offset_around(900, 899, 20), 880);
        assert_eq!(offset_around(5, 4, 20), 0);
    }
}
