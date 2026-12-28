//! What the page lists: every string of the open level in one language, as
//! `strings.list` gives them, with the words the package has in the place
//! of the game's.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde_json::Value;
#[cfg(any(test, feature = "native"))]
use serde_json::json;
#[cfg(feature = "native")]
use studio_proto::method;
use tags::localization::Language;

#[cfg(feature = "native")]
use crate::api::Api;
use crate::app::App;
use crate::app::string_drafts::{DraftGroup, DraftKey};

/// The most `strings.list` gives at once.
#[cfg(feature = "native")]
const CHUNK: usize = 5000;
/// The most UTF-16 units a string holds: the game's own buffer, which a
/// save is held to (docs/formats/tags/localization.md).
pub(super) use crate::app::localized_strings::MAX_TEXT as MOST;

/// One string of a table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Line {
    /// Its key, as the drafts and the package have it.
    pub id: String,
    /// The table that holds it: its tag's id and path.
    pub tag: String,
    pub table: String,
    pub name: String,
    /// What the game shows: the package's words when it has some.
    pub text: String,
    /// Saved words for comparison. An absent key cannot be overridden.
    pub languages: [Option<String>; 9],
    /// The game's own words, when the package has others.
    pub own: Option<String>,
    /// The other tables with this string, which change with it.
    pub shared: Vec<String>,
    /// What a search looks in.
    find: String,
}

impl Line {
    fn read(row: &Value, language: &str) -> Self {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let id = word(&row["id"]);
        let name = row["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id).to_owned();
        let text = word(&row["texts"][language]);
        let table = |v: &Value| v["tag_name"].as_str().or(v["tag"].as_str()).unwrap_or_default().to_owned();
        Self {
            find: format!("{name}\n{id}\n{text}").to_lowercase(),
            tag: word(&row["tag"]),
            table: table(row),
            languages: Language::ALL.map(|lang| row["texts"][lang.code()].as_str().map(str::to_owned)),
            own: row["originals"][language].as_str().map(str::to_owned),
            shared: row["shared"].as_array().into_iter().flatten().map(table).collect(),
            id,
            name,
            text,
        }
    }

    pub(super) fn is(&self, (id, tag): (&str, &str)) -> bool {
        self.id == id && self.tag == tag
    }
}

/// What a listing is of. It is read again when this changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Of {
    pub map: Option<String>,
    pub package: String,
    /// Its code, `en`.
    pub language: String,
    /// The string writes there have been ([`crate::app::string_drafts`]).
    pub revision: u64,
    pub source: (u64, u64),
}

impl Of {
    /// What is open now, in `language`.
    pub(super) fn now(app: &App, language: Language) -> Self {
        Self {
            map: map_name(app).map(str::to_owned),
            package: app.patch_package(None),
            language: language.code().to_owned(),
            revision: app.string_drafts.revision(),
            source: app.strings_source_revision(),
        }
    }

    /// Its strings as the drafts are kept.
    pub(super) fn group(&self) -> DraftGroup {
        DraftGroup { map: self.map.clone().unwrap_or_default(), language: self.language.clone(), package: self.package.clone() }
    }

    pub(super) fn key(&self, id: &str) -> DraftKey {
        let DraftGroup { map, language, package } = self.group();
        DraftKey { map, language, id: id.to_owned(), package }
    }
}

#[cfg(feature = "native")]
fn map_name(app: &App) -> Option<&str> {
    app.loaded_map().or_else(|| app.session.map_name())
}

#[cfg(not(feature = "native"))]
fn map_name(app: &App) -> Option<&str> {
    app.loaded_map()
}

#[cfg(all(test, feature = "native"))]
thread_local! {
    /// The rows a test gives in the place of a level's.
    pub(super) static GIVEN: std::cell::RefCell<Option<Value>> = const { std::cell::RefCell::new(None) };
}

#[cfg(feature = "native")]
fn call(app: &mut App, params: Value) -> Result<Value, String> {
    #[cfg(test)]
    if let Some(given) = GIVEN.with_borrow(Clone::clone) {
        return Ok(given);
    }
    Api::new().call(app, method::STRINGS_LIST, params).map_err(|why| why.message)
}

/// Every string of the open level in `of`'s language.
#[cfg(feature = "native")]
pub(super) fn read(app: &mut App, of: &Of) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    let mut offset = 0;
    loop {
        let v = call(app, json!({"limit": CHUNK, "offset": offset}))?;
        if let Some(why) = v["unavailable"].as_str() {
            return Err(why.to_owned());
        }
        let rows = v["strings"].as_array().map(Vec::as_slice).unwrap_or_default();
        offset += rows.len();
        lines.extend(rows.iter().filter(|row| row["texts"][of.language.as_str()].is_string()).map(|row| Line::read(row, &of.language)));
        if rows.is_empty() || offset >= v["total"].as_u64().unwrap_or(0) as usize {
            return Ok(lines);
        }
    }
}

#[cfg(not(feature = "native"))]
pub(super) fn read(app: &mut App, of: &Of) -> Result<Vec<Line>, String> {
    let result = app.strings_list()?;
    if let Some(why) = result["unavailable"].as_str() {
        return Err(why.to_owned());
    }
    Ok(result["strings"].as_array().into_iter().flatten()
        .filter(|row| row["texts"][of.language.as_str()].is_string())
        .map(|row| Line::read(row, &of.language)).collect())
}

/// The lines, by where they are, that hold `find`, of the table at `path`
/// where there is one, in the order of column `by`: its number, and
/// whether from the top down. A draft takes the place of the saved text.
pub(super) fn shown(lines: &[Line], find: &str, path: Option<&str>, by: Option<(usize, bool)>, drafts: &BTreeMap<String, String>) -> Vec<usize> {
    let find = find.trim().to_lowercase();
    let matches = |l: &Line| {
        if path.is_some_and(|p| l.table != p) {
            return false;
        }
        if find.is_empty() {
            return true;
        }
        match drafts.get(&l.id) {
            Some(draft) => format!("{}\n{}\n{draft}", l.name, l.id).to_lowercase().contains(&find),
            None => l.find.contains(&find),
        }
    };
    let mut out: Vec<usize> = (0..lines.len()).filter(|n| matches(&lines[*n])).collect();
    let Some((column, down)) = by else { return out };
    let rank = |l: &Line| if drafts.contains_key(&l.id) { 0 } else { 1 + u8::from(l.own.is_none()) };
    let order = |a: &Line, b: &Line| -> Ordering {
        match column {
            0 => a.name.cmp(&b.name),
            1 => drafts.get(&a.id).unwrap_or(&a.text).cmp(drafts.get(&b.id).unwrap_or(&b.text)),
            _ => rank(a).cmp(&rank(b)),
        }
    };
    out.sort_by(|a, b| {
        let order = order(&lines[*a], &lines[*b]);
        if down { order } else { order.reverse() }
    });
    out
}

/// How long `text` is as the game holds it: an icon is one, a character
/// past U+FFFF is two.
pub(super) fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

pub(super) fn many(n: usize, one: &str) -> String {
    let words = crate::ui::library::grouped(n);
    if n == 1 { format!("1 {one}") } else { format!("{words} {one}s") }
}

/// Why words of `units` can't be saved, if they can't.
pub(super) fn too_long(units: usize) -> Option<String> {
    let over = units.checked_sub(MOST).filter(|over| *over > 0)?;
    Some(format!("{} too long. The game holds {MOST}, and Save leaves this one alone", many(over, "character")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, text: &str, own: Option<&str>) -> Line {
        let own = own.map_or(json!({}), |own| json!({"en": own}));
        Line::read(&json!({"id": id, "tag": "0xe1", "tag_name": "ui\\menu", "name": name, "texts": {"en": text}, "originals": own}), "en")
    }

    #[test]
    fn a_row_reads_what_the_game_shows_and_what_is_its_own() {
        let l = row("0x01", "greeting", "Hey", Some("Hello"));
        assert_eq!((l.text.as_str(), l.own.as_deref(), l.table.as_str()), ("Hey", Some("Hello"), "ui\\menu"));
        assert_eq!(row("0x02", "", "x", None).name, "0x02", "one with no name goes by its key");
        let shared = json!({"id": "1", "tag": "2", "texts": {}, "shared": [{"tag": "3", "tag_name": "a\\b"}, {"tag": "4"}]});
        assert_eq!(Line::read(&shared, "en").shared, ["a\\b", "4"]);
    }

    #[test]
    fn a_search_looks_in_the_name_the_key_and_the_words() {
        let lines = [row("0x01", "greeting", "Hello", None), row("0x02", "farewell", "Goodbye", None)];
        let find = |words: &str| shown(&lines, words, None, None, &BTreeMap::new());
        assert_eq!(find(" GREET "), [0]);
        assert_eq!(find("goodb"), [1]);
        assert_eq!(find("0x0"), [0, 1]);
        assert!(find("nothing like it").is_empty());
        assert_eq!(shown(&lines, "", Some("ui\\other"), None, &BTreeMap::new()), [0; 0], "one table's alone");
    }

    #[test]
    fn a_column_sorts_both_ways_and_the_changed_come_first() {
        let lines = [row("0x01", "b", "1", None), row("0x02", "a", "3", Some("x")), row("0x03", "c", "2", None)];
        let by = |by| shown(&lines, "", None, Some(by), &BTreeMap::new());
        assert_eq!(by((0, true)), [1, 0, 2]);
        assert_eq!(by((0, false)), [2, 0, 1]);
        assert_eq!(by((1, true)), [0, 2, 1]);
        assert_eq!(by((2, true)), [1, 0, 2]);
    }

    #[test]
    fn a_length_counts_what_the_game_holds() {
        assert_eq!(units("Hi"), 2);
        assert_eq!(units(&crate::app::glyph_set::from_tokens("Hold ‹E102› to pick up the battle rifle")), 34);
        assert_eq!(units("\u{e100}!"), 2, "an icon is one");
        assert_eq!(units("\u{1F600}"), 2, "one past U+FFFF is two");
        assert_eq!(too_long(MOST), None);
        assert_eq!(too_long(MOST + 1).as_deref(), Some("1 character too long. The game holds 255, and Save leaves this one alone"));
        assert!(too_long(MOST + 2).unwrap().starts_with("2 characters too long"));
    }

    #[test]
    fn a_draft_is_of_the_map_the_package_and_the_language_that_are_listed() {
        let of = Of { map: Some("lockout".into()), package: "mine".into(), language: "de".into(), revision: 3, source: (0, 0) };
        let key = of.key("0x01");
        assert_eq!((key.map.as_str(), key.package.as_str(), key.language.as_str(), key.id.as_str()), ("lockout", "mine", "de", "0x01"));
        assert!(of.group().filter().matches(&key));
    }
}
