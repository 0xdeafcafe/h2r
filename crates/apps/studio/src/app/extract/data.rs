//! Strings and placements as data files.
//!
//! - A `unic` as `<stem>.strings.json` (each key's name, id and text in
//!   every language) or `<stem>.strings.csv` (a row per key, a column per
//!   language), read through the map's locale tables
//!   (`tags::localization`), as `strings.list` reads them.
//! - A `scnr` as `<stem>.placements.json`: every placement block's entries
//!   with their fields, as `scenario.get` answers them
//!   (`api::scenario::get_json`). The map's own scenario only.
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tags::localization::{Language, Localization};

use super::{Item, Options, Out, StringsFormat, with_suffix};
use crate::app::App;

pub(super) fn plan_strings(base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    Ok((vec![strings_path(base, o)], Vec::new()))
}

fn strings_path(base: &Path, o: &Options) -> PathBuf {
    let ext = match o.strings {
        StringsFormat::Json => ".strings.json",
        StringsFormat::Csv => ".strings.csv",
    };
    with_suffix(base, ext)
}

pub(super) fn plan_scenario(base: &Path) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    Ok((vec![with_suffix(base, ".placements.json")], Vec::new()))
}

/// One string key: its id, name and text by language code.
struct Row {
    id: u32,
    name: Option<String>,
    texts: Vec<(Language, String)>,
}

/// A `unic`'s keys in first-appearance order across the languages.
fn string_rows(app: &App, item: &Item) -> Result<Vec<Row>, String> {
    let mut map = app.open_shown_map()?;
    let loc = Localization::read(&mut map).map_err(|e| format!("the map's localization is not readable: {e}"))?;
    let unic = loc.unic(&mut map, item.tag).map_err(|e| e.to_string())?;
    let names = map.strings();
    let mut keys = Vec::new();
    for lang in Language::ALL {
        if let Ok(entries) = loc.entries_for(&unic, lang) {
            for e in entries {
                if !keys.contains(&e.id) {
                    keys.push(e.id);
                }
            }
        }
    }
    Ok(keys
        .into_iter()
        .map(|id| Row {
            id: id.0,
            name: id.resolve(names).ok().flatten().map(str::to_owned),
            texts: Language::ALL
                .iter()
                .filter_map(|&l| Some((l, loc.text_in(&unic, id, l).ok()??)))
                .collect(),
        })
        .collect())
}

pub(super) fn write_strings(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<Vec<Out>, String> {
    let rows = string_rows(app, item)?;
    let bytes = match o.strings {
        StringsFormat::Json => strings_json(&item.id, &rows),
        StringsFormat::Csv => strings_csv(&rows),
    };
    let mut out = vec![Out::File(strings_path(base, o), bytes)];
    if rows.is_empty() {
        out.push(Out::Note("the tag has no strings".into()));
    }
    Ok(out)
}

fn strings_json(tag: &str, rows: &[Row]) -> Vec<u8> {
    let strings: Vec<Value> = rows
        .iter()
        .map(|r| {
            let texts: serde_json::Map<String, Value> =
                r.texts.iter().map(|(l, t)| (l.code().to_owned(), json!(t))).collect();
            json!({ "id": format!("{:#010x}", r.id), "name": r.name, "texts": texts })
        })
        .collect();
    let v = json!({
        "tag": tag,
        "languages": Language::ALL.iter().map(|l| l.code()).collect::<Vec<_>>(),
        "strings": strings,
    });
    serde_json::to_vec_pretty(&v).unwrap_or_default()
}

/// A CSV field, quoted when it holds a comma, quote or line break.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_owned() }
}

pub(crate) fn strings_csv_text(rows: &[(String, String, Vec<String>)]) -> String {
    let mut out = String::from("id,name");
    for l in Language::ALL {
        out.push(',');
        out.push_str(l.code());
    }
    out.push('\n');
    for (id, name, texts) in rows {
        out.push_str(&csv_field(id));
        out.push(',');
        out.push_str(&csv_field(name));
        for t in texts {
            out.push(',');
            out.push_str(&csv_field(t));
        }
        out.push('\n');
    }
    out
}

fn strings_csv(rows: &[Row]) -> Vec<u8> {
    let table: Vec<(String, String, Vec<String>)> = rows
        .iter()
        .map(|r| {
            let texts = Language::ALL
                .iter()
                .map(|l| r.texts.iter().find(|(x, _)| x == l).map(|(_, t)| t.clone()).unwrap_or_default())
                .collect();
            (format!("{:#010x}", r.id), r.name.clone().unwrap_or_default(), texts)
        })
        .collect();
    strings_csv_text(&table).into_bytes()
}

pub(super) fn write_scenario(app: &mut App, item: &Item, base: &Path) -> Result<Vec<Out>, String> {
    let mut map = app.open_shown_map()?;
    let s = scenario_edit::Scenario::read(&mut map).map_err(|e| e.to_string())?;
    if s.tag != item.tag {
        return Err(format!("{} is not this map's scenario: only the map's own scenario's placements are read", item.name));
    }
    let mut blocks = serde_json::Map::new();
    let mut total = 0;
    for def in scenario_edit::layout::BLOCKS {
        let n = s.block(def.kind).len();
        let entries: Vec<Value> = (0..n).map(|i| crate::api::scenario::get_json(&s, def.kind, i)).collect();
        total += n;
        blocks.insert(def.kind.name().to_owned(), Value::Array(entries));
    }
    let v = json!({ "tag": item.id, "placements": total, "blocks": blocks });
    let bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
    Ok(vec![Out::File(with_suffix(base, ".placements.json"), bytes)])
}
