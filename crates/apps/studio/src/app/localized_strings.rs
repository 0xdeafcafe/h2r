//! Read the original locale tables for Strings, with the selected package's
//! overrides. The desktop agent API and the browser page use the same listing.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use ::workspace::strings::{self as overrides, Override};
use content::package::Kind;
use map::{FourCC, Map, TagId};
use serde_json::{Map as Object, Value, json};
use tags::localization::{Language, Localization, StringId, Unic};

use super::package_doc;
#[cfg(any(test, not(feature = "native")))]
use super::string_drafts::DraftKey;

/// English text by compiled list. Used by the reference picker to search
/// the same level it will write to and to show the words a list contains.
pub(crate) type PickerText = HashMap<TagId, Vec<String>>;
pub(crate) type PickerTextJob = Arc<OnceLock<Result<PickerText, String>>>;

impl super::App {
    pub(crate) fn picker_text(&self) -> Result<PickerText, String> {
        let map = self.open_shown_map()?;
        let saved = self.link_map().map(|map| (self.data_root(), self.patch_package(None), map.to_owned()));
        read_picker_text(map, saved.as_ref().map(|(root, pkg, map)| (root.as_path(), pkg.as_str(), map.as_str())))
    }

    pub(crate) fn start_picker_text(&self) -> PickerTextJob {
        let job = Arc::new(OnceLock::new());
        #[cfg(feature = "native")]
        {
            let map = self.open_shown_map();
            let saved = self.link_map().map(|map| (self.data_root(), self.patch_package(None), map.to_owned()));
            let result = job.clone();
            std::thread::spawn(move || {
                let text = map.and_then(|map| read_picker_text(map,
                    saved.as_ref().map(|(root, pkg, map)| (root.as_path(), pkg.as_str(), map.as_str()))));
                let _ = result.set(text);
            });
        }
        #[cfg(not(feature = "native"))]
        let _ = job.set(self.picker_text());
        job
    }
}

fn read_picker_text<R: Read + Seek>(mut map: Map<R>, package: Option<(&Path, &str, &str)>) -> Result<PickerText, String> {
    let locale = Localization::read(&mut map).map_err(|why| why.to_string())?;
    let language = Language::English;
    let table = locale.table(language);
    let lists: Vec<_> = map.tags().iter().filter(|t| &t.group.0 == b"unic").map(|t| t.id).collect();
    let overrides: HashMap<_, _> = package.into_iter()
        .flat_map(|(root, package, map)| saved(root, package, map))
        .filter(|o| o.language == language)
        .map(|o| (o.id.0, o.text))
        .collect();
    let mut text = HashMap::new();
    for id in lists {
        let unic = Unic::read(&mut map, id).map_err(|why| why.to_string())?;
        let entries = locale.entries_for(&unic, language).map_err(|why| why.to_string())?;
        let start = usize::try_from(unic.ranges[language as usize].start).unwrap_or_default();
        let lines = entries.iter().enumerate().filter_map(|(i, entry)| {
            overrides.get(&entry.id.0).cloned().or_else(|| table.text_at(start + i))
        }).collect();
        text.insert(id, lines);
    }
    Ok(text)
}

/// The words the package has for the map. A missing or unreadable file
/// leaves the original words in the listing.
pub(crate) fn saved(data: &Path, package: &str, map: &str) -> Vec<Override> {
    package_doc::item_file(data, package, Kind::Strings, &overrides::file_for(map))
        .ok()
        .flatten()
        .and_then(|text| overrides::parse(&text).ok())
        .unwrap_or_default()
}

pub(crate) const MAX_TEXT: usize = 255;

pub(crate) fn valid_text(text: &str) -> bool {
    text.encode_utf16().count() <= MAX_TEXT && !text.contains('\0')
}

/// Check and lay a draft into the owned package text. A rejected draft
/// leaves the existing text intact.
#[cfg(any(test, not(feature = "native")))]
pub(super) fn put_draft(
    list: &mut Vec<Override>,
    key: &DraftKey,
    text: String,
) -> Result<(), String> {
    if !valid_text(&text) {
        return Err(format!(
            "Text takes up to {MAX_TEXT} UTF-16 units with no NUL"
        ));
    }
    let id = overrides::parse_id(&key.id)?;
    let language = key
        .language
        .parse::<Language>()
        .map_err(|why| why.to_string())?;
    match list
        .iter_mut()
        .find(|line| line.id == id && line.language == language)
    {
        Some(line) => line.text = text,
        None => list.push(Override { id, language, text }),
    }
    Ok(())
}

/// What a language is called in English.
pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::English => "English",
        Language::Japanese => "Japanese",
        Language::German => "German",
        Language::French => "French",
        Language::Spanish => "Spanish",
        Language::Italian => "Italian",
        Language::Korean => "Korean",
        Language::Chinese => "Chinese",
        Language::Portuguese => "Portuguese",
    }
}

/// One `unic` tag to list.
pub(crate) struct Source {
    pub(crate) tag: String,
    pub(crate) name: Option<String>,
    pub(crate) unic: Unic,
}

/// Which of the strings to show.
pub(crate) struct Filter {
    /// One language, or all nine.
    pub(crate) language: Option<Language>,
    /// Lower case; matches a name, an id or any shown text, the map's own
    /// or the package's in its place.
    pub(crate) query: Option<String>,
    /// The package's words, for the search. [`overlay`] shows them.
    pub(crate) saved: Vec<Override>,
    pub(crate) limit: usize,
    pub(crate) offset: usize,
}

/// The requested tags and languages, as they are in the map.
pub(crate) fn list_map<R: Read + Seek>(
    map: &mut Map<R>,
    want: Option<TagId>,
    filter: &Filter,
) -> Value {
    let unic = FourCC(*b"unic");
    let tags: Vec<(TagId, Option<String>)> = map
        .tags()
        .iter()
        .filter(|t| t.group == unic && want.is_none_or(|w| w == t.id))
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let loc = match Localization::read(map) {
        Ok(l) => l,
        // A map without locale tables (a converted or invented one) has
        // no strings: say why, with the same shape.
        Err(e) => {
            let mut v = rows(
                &Localization::from_tables(std::array::from_fn(|_| {
                    tags::localization::LocaleTable::decode(&[], Vec::new()).expect("empty table")
                })),
                &[],
                &[],
                filter,
            );
            v["unavailable"] = json!(format!("the map's localization is not readable: {e}"));
            return v;
        }
    };
    let mut sources = Vec::new();
    let mut problems = Vec::new();
    for (id, name) in tags {
        match loc.unic(map, id) {
            Ok(unic) => sources.push(Source {
                tag: format!("{:#010x}", id.0),
                name,
                unic,
            }),
            Err(e) => problems.push(format!("{:#010x}: {e}", id.0)),
        }
    }
    let mut v = rows(&loc, map.strings(), &sources, filter);
    if !problems.is_empty() {
        v["problems"]
            .as_array_mut()
            .expect("problems")
            .splice(0..0, problems.into_iter().map(Value::from));
    }
    v
}

/// Show each override in place of the text it replaces: the row's `texts`
/// hold what the game will show, `overridden` names the languages that are
/// the package's, and `originals` the map's own text of each.
pub(crate) fn overlay(v: &mut Value, list: &[Override]) {
    let Some(rows) = v["strings"].as_array_mut() else {
        return;
    };
    for row in rows {
        let id = row["id"].as_str().and_then(|s| overrides::parse_id(s).ok());
        let mut overridden = Vec::new();
        let mut originals = Object::new();
        for o in list.iter().filter(|o| Some(o.id) == id) {
            let code = o.language.code();
            // A language this listing does not show, or the key lacks, has
            // no text to replace.
            let Some(own) = row["texts"].get(code).cloned() else {
                continue;
            };
            originals.insert(code.to_owned(), own);
            row["texts"][code] = json!(o.text);
            overridden.push(json!(code));
        }
        row["overridden"] = Value::Array(overridden);
        row["originals"] = Value::Object(originals);
    }
}

fn id_name(id: StringId, names: &[Option<String>]) -> Option<String> {
    id.resolve(names).ok().flatten().map(str::to_owned)
}

/// The listing: one row per string key of each tag, in the order the key
/// first appears across the shown languages, with its text in each.
pub(crate) fn rows(
    loc: &Localization,
    names: &[Option<String>],
    sources: &[Source],
    f: &Filter,
) -> Value {
    let languages: Vec<Language> = match f.language {
        Some(l) => vec![l],
        None => Language::ALL.to_vec(),
    };
    let mut tag_rows = Vec::new();
    let mut problems = Vec::new();
    // Each tag's keys, in first-appearance order, and the languages it shows.
    let mut held: Vec<(Vec<StringId>, Vec<Language>)> = Vec::new();
    for s in sources {
        let mut counts = Object::new();
        let mut keys: Vec<StringId> = Vec::new();
        let mut shown: Vec<Language> = Vec::new();
        for &lang in &languages {
            match loc.entries_for(&s.unic, lang) {
                Ok(entries) => {
                    counts.insert(lang.code().into(), json!(entries.len()));
                    shown.push(lang);
                    for e in entries {
                        if !keys.contains(&e.id) {
                            keys.push(e.id);
                        }
                    }
                }
                Err(e) => problems.push(format!("{} {}: {e}", s.tag, lang.code())),
            }
        }
        tag_rows.push(json!({ "tag": s.tag, "name": s.name, "counts": counts }));
        held.push((keys, shown));
    }
    // The tags each key is in: a write changes it in every one.
    let mut tags_of: HashMap<u32, Vec<usize>> = HashMap::new();
    for (n, (keys, _)) in held.iter().enumerate() {
        for id in keys {
            tags_of.entry(id.0).or_default().push(n);
        }
    }
    let mut matched = Vec::new();
    for (this, (s, (keys, shown))) in sources.iter().zip(&held).enumerate() {
        for &id in keys {
            let mut texts = Object::new();
            for &lang in shown {
                if let Ok(Some(text)) = loc.text_in(&s.unic, id, lang) {
                    texts.insert(lang.code().into(), json!(text));
                }
            }
            let name = id_name(id, names);
            let hex = format!("{:#010x}", id.0);
            if let Some(q) = &f.query {
                let hit = name
                    .as_deref()
                    .is_some_and(|n| n.to_lowercase().contains(q))
                    || hex.contains(q.as_str())
                    || texts
                        .values()
                        .any(|t| t.as_str().is_some_and(|t| t.to_lowercase().contains(q)))
                    || f.saved.iter().any(|o| {
                        o.id == id
                            && texts.contains_key(o.language.code())
                            && o.text.to_lowercase().contains(q)
                    });
                if !hit {
                    continue;
                }
            }
            let shared: Vec<Value> = tags_of
                .get(&id.0)
                .into_iter()
                .flatten()
                .filter(|&&o| o != this)
                .map(|&o| json!({ "tag": sources[o].tag, "tag_name": sources[o].name }))
                .collect();
            matched.push(json!({
                "tag": s.tag, "tag_name": s.name, "id": hex, "name": name, "texts": texts,
                "shared": shared,
            }));
        }
    }
    let total = matched.len();
    let page: Vec<Value> = matched.into_iter().skip(f.offset).take(f.limit).collect();
    json!({
        "languages": Language::ALL.iter().map(|l| l.code()).collect::<Vec<_>>(),
        "tags": tag_rows,
        "total": total,
        "offset": f.offset,
        "limit": f.limit,
        "truncated": f.offset + page.len() < total,
        "strings": page,
        "problems": problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(language: Language) -> DraftKey {
        DraftKey {
            map: "tiny".into(),
            language: language.code().into(),
            id: "0x08000001".into(),
            package: "mine".into(),
        }
    }

    #[test]
    fn translations_for_one_id_round_trip_in_every_language() {
        let translations = [
            "Welcome",
            "ようこそ",
            "Willkommen",
            "Bienvenue",
            "Bienvenido",
            "Benvenuto",
            "환영합니다",
            "歡迎",
            "Bem-vindo",
        ];
        let mut list = Vec::new();
        for (language, text) in Language::ALL.into_iter().zip(translations) {
            put_draft(&mut list, &key(language), text.to_owned()).unwrap();
        }
        put_draft(&mut list, &key(Language::English), "Start \u{e100}".into()).unwrap();
        let file = overrides::write(&list).unwrap();
        let read = overrides::parse(&file).unwrap();

        assert_eq!(list.len(), Language::ALL.len());
        assert_eq!(read, list);
        for (line, original) in read.iter().skip(1).zip(translations.iter().skip(1)) {
            assert_eq!(line.text.as_str(), *original);
        }
        assert_eq!(read[0].text, "Start \u{e100}");
    }

    #[test]
    fn rejecting_a_draft_leaves_the_package_translation_intact() {
        let mut list = Vec::new();
        let en = key(Language::English);
        let limit = format!("{}x", "😀".repeat(127));
        put_draft(&mut list, &en, limit.clone()).unwrap();
        let before = list.clone();

        assert!(put_draft(&mut list, &en, format!("{limit}x")).is_err());
        assert!(put_draft(&mut list, &en, "With\0NUL".into()).is_err());
        let bad = DraftKey {
            id: "not-an-id".into(),
            ..en
        };
        assert!(put_draft(&mut list, &bad, "Invalid ID".into()).is_err());
        assert_eq!(list, before);
    }
}
