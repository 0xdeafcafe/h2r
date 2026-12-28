//! `read`: one thing by its id, short first. A tag answers its fields by
//! pages with where each section starts; one field answers all there is to
//! know before it is changed.

use scenario_edit::encounters::Target;
use serde_json::{Map, Value, json};
use studio_proto::{code, library, method as m};

use super::super::strings::MAX_TEXT;
use super::super::{P, encounters, err, params, scenario};
use super::ids::{self, Id};
use super::{Answer, Desk, RpcError, cut_text, help, more, notes, page, page_of, paged};
use crate::app::tag_api;

/// Letters of a doc one answer holds.
const DOC_PART: usize = 6_000;
/// Letters of a value shown in a list of fields.
const VALUE: usize = 300;

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let text = p.str("id")?;
    let id = ids::parse(desk.app, text)?;
    let path = p.opt_str("path")?.unwrap_or("").trim();
    if !path.is_empty() && !matches!(id, Id::Tag(_)) {
        return Err(err(code::INVALID_PARAMS, "path is a part of a tag: this is not one. Leave it out"));
    }
    match id {
        Id::Tag(tag) => {
            let key = ids::tag(desk.app, tag);
            tag_part(desk, p, &key, path)
        }
        Id::Placed(kind, Some(index)) => {
            let read = desk.ask(m::SCENARIO_GET, json!({"block": params::block_name(kind), "index": index}))?;
            let tag = (!read["tag"].is_null()).then(|| {
                format!("{}:{}", read["tag"]["group"].as_str().unwrap_or_default(), read["tag"]["name"].as_str().unwrap_or_default())
            });
            let was = changed_from(&read["fields"], &read["shipped"]);
            let mut data = json!({"id": ids::placed(kind, index), "label": read["label"], "tag": tag, "fields": read["fields"]});
            if !was.is_empty() {
                data["changed_from"] = Value::Object(was);
            }
            Ok(Answer::new("One placement. Its angles are radians.", data).next("change sets a field: path is its name. tag is the object itself."))
        }
        Id::Placed(kind, None) => {
            let s = scenario::open(desk.app)?;
            let (offset, limit) = page(p, 40)?;
            let total = s.block(kind).len();
            let rows = (offset..total.min(offset.saturating_add(limit))).map(|index| {
                json!({"id": ids::placed(kind, index), "label": cut_text(&tag_api::placement_label(s, kind, index), 80)})
            });
            Ok(more(Answer::new(format!("{total} placed."), page_of(rows.collect(), offset, total))))
        }
        Id::Squad(None) => {
            let listed = desk.ask(m::ENCOUNTERS_LIST, json!({}))?;
            let (offset, limit) = page(p, 40)?;
            let rows = listed["squads"].as_array().into_iter().flatten().map(|s| {
                json!({"id": format!("squad[{}]", s["index"]), "name": s["name"], "character": s["character"], "normal": s["normal"], "legendary": s["legendary"], "starts": s["starts"].as_array().map_or(0, Vec::len)})
            });
            let data = paged(rows.collect(), offset, limit);
            Ok(more(Answer::new(format!("{} squads.", data["total"]), data)))
        }
        Id::Squad(Some(index)) => squad(desk, index),
        Id::Text(id) => string(desk, &id),
        Id::Strings => {
            let (offset, limit) = page(p, 40)?;
            let listed = desk.ask(m::STRINGS_LIST, json!({"language": "en", "offset": offset, "limit": limit}))?;
            let rows = listed["strings"].as_array().into_iter().flatten().map(|row| {
                json!({"id": format!("string:{}", row["id"].as_str().unwrap_or_default()), "name": row["name"], "text": row["texts"]["en"].as_str().map(|t| cut_text(t, 200))})
            });
            let total = listed["total"].as_u64().unwrap_or(0) as usize;
            Ok(more(Answer::new(format!("{total} strings, in English."), page_of(rows.collect(), offset, total))).next("read one for its text in every language."))
        }
        Id::Level => level(desk),
        Id::Package(id) => package(desk, p, id),
        Id::Notes(id) => notes::read(desk, id),
        Id::Map(map) => {
            let known = desk.app.maps().contains(&map);
            if !known {
                return Err(err(code::INVALID_PARAMS, format!("no level {map:?}: find in levels answers those there are")));
            }
            let open = desk.app.loaded_map() == Some(map.as_str());
            let data = json!({"id": format!("map:{map}"), "open": open, "opens_with": {"method": m::DOC_OPEN, "params": {"map": map}}});
            let answer = Answer::new(if open { "This level is open." } else { "A level that is not open." }, data);
            Ok(if open { answer.next("read {\"id\":\"level\"} says what is in it.") } else { answer.next("call with opens_with opens it.") })
        }
        Id::Guide(page) => help::guide(desk, &page),
        Id::Doc(name) => doc(p, &name),
        Id::Method(name) => help::method(desk, &name),
    }
}

/// What `fields` has that `shipped` did not, as the level had it.
fn changed_from(fields: &Value, shipped: &Value) -> Map<String, Value> {
    let Some(shipped) = shipped.as_object() else { return Map::new() };
    shipped.iter().filter(|(name, was)| fields[name.as_str()] != **was).map(|(name, was)| (name.clone(), was.clone())).collect()
}

/// A row of a list of fields: what it is called, what it says.
fn short(row: &Value) -> Value {
    let mut out = json!({"path": row["path"], "label": row["label"]});
    if row["count"].is_number() {
        out["count"] = row["count"].clone();
    } else {
        out["value"] = match &row["value"] {
            Value::String(text) => json!(cut_text(text, VALUE)),
            value if value.to_string().len() > VALUE => json!(cut_text(&value.to_string(), VALUE)),
            value => value.clone(),
        };
    }
    if row["unit"].as_str().is_some_and(|unit| !unit.is_empty()) {
        out["unit"] = row["unit"].clone();
    }
    if row["edited"] == true {
        out["edited"] = json!(true);
    }
    if row["editable"] == false {
        out["read_only"] = json!(true);
    }
    out
}

/// Where each section of `rows` starts.
fn sections(rows: &[Value]) -> Vec<Value> {
    let mut all: Vec<(String, usize, usize)> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let name = row["section"].as_str().unwrap_or("");
        match all.last_mut() {
            Some((last, _, count)) if last == name => *count += 1,
            _ => all.push((name.to_owned(), at, 1)),
        }
    }
    let named = all.into_iter().filter(|(name, ..)| !name.is_empty());
    named.map(|(name, offset, count)| json!({"section": name, "offset": offset, "count": count})).collect()
}

/// The element of `path` a field is in: `parts[1].speed` is in `parts[1]`.
pub(super) fn element_of(path: &str) -> &str {
    path.rfind(']').map_or("", |at| &path[..=at])
}

/// Every row of `path`'s element, as the page shows them.
pub(super) fn rows_of(desk: &mut Desk, key: &str, element: &str, unnamed: bool) -> Result<Vec<Value>, RpcError> {
    let mut params = json!({"tag": key, "unnamed": unnamed});
    if !element.is_empty() {
        params["path"] = json!(element);
    }
    let read = desk.ask(m::TAG_DATA, params)?;
    Ok(read["fields"].as_array().cloned().unwrap_or_default())
}

/// The row of the field at `path`.
pub(super) fn field(desk: &mut Desk, key: &str, path: &str) -> Result<Value, RpcError> {
    let rows = rows_of(desk, key, element_of(path), true)?;
    let named = |row: &&Value| row["path"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(path));
    rows.iter().find(named).cloned().ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("{key} has no field {path:?} there. find with id {key:?} and a word answers its fields' paths"))
    })
}

fn tag_part(desk: &mut Desk, p: &P, key: &str, path: &str) -> Result<Answer, RpcError> {
    let (offset, limit) = page(p, 40)?;
    if path.is_empty() || path.ends_with(']') {
        let all = rows_of(desk, key, path, p.bool("unnamed")?)?;
        let mut data = paged(all.iter().map(short).collect(), offset, limit);
        data["id"] = json!(key);
        if !path.is_empty() {
            data["path"] = json!(path);
        }
        let parts = sections(&all);
        if offset == 0 && parts.len() > 1 {
            data["sections"] = json!(parts);
        }
        let answer = more(Answer::new(format!("{} fields. One with a count is a list.", all.len()), data));
        return Ok(answer.next("path reads one of them, with its choices and its range."));
    }
    let row = field(desk, key, path)?;
    if !row["count"].is_number() {
        let mut data = json!({"id": key, "path": row["path"], "label": row["label"], "value": row["value"], "type": row["type"]});
        for (from, to) in [("unit", "unit"), ("description", "about"), ("range", "range"), ("choices", "choices"), ("bits", "switches"), ("groups", "takes_tags")] {
            let part = &row[from];
            let nothing = part.is_null() || part.as_str() == Some("") || part.as_array().is_some_and(Vec::is_empty);
            if !nothing {
                data[to] = part.clone();
            }
        }
        if row["edited"] == true {
            data["was"] = row["file_value"].clone();
        }
        if row["editable"] == false {
            data["read_only"] = row["read_only"].clone();
        }
        if let Some(when) = row["effect"]["text"].as_str() {
            data["shows_in_the_game"] = json!(when);
        }
        return Ok(Answer::new("One field.", data).next("change with this id and path sets it."));
    }
    let listed = desk.ask(m::TAG_ELEMENTS, json!({"tag": key, "path": path, "offset": offset, "limit": limit}))?;
    let total = listed["count"].as_u64().unwrap_or(0) as usize;
    let rows = listed["elements"].as_array().into_iter().flatten().map(|e| {
        let facts: Vec<&str> = e["facts"].as_array().into_iter().flatten().filter_map(|f| f["text"].as_str()).collect();
        json!({"path": e["path"], "title": e["title"], "facts": facts})
    });
    let mut data = page_of(rows.collect(), offset, total);
    data["id"] = json!(key);
    data["path"] = row["path"].clone();
    data["room_for"] = listed["capacity"].clone();
    Ok(more(Answer::new(format!("A list of {total}."), data)).next("path with [index] reads one of them; change adds, removes, duplicates and moves them."))
}

fn squad(desk: &mut Desk, index: usize) -> Result<Answer, RpcError> {
    let listed = desk.ask(m::ENCOUNTERS_LIST, json!({}))?;
    let state = desk.app.session.encounters().ok_or_else(|| err(code::NO_DOCUMENT, "no level is open"))?;
    let fields = encounters::fields_json(state, Target::Squad(index));
    let fields = fields.as_array().into_iter().flatten().map(|f| {
        let mut row = json!({"path": f["name"], "label": f["label"], "value": f["value"]});
        if f["read_only"] == true {
            row["read_only"] = json!(true);
        }
        row
    });
    let row = listed["squads"].as_array().into_iter().flatten().find(|s| s["index"] == index);
    let data = json!({
        "id": format!("squad[{index}]"),
        "name": row.map(|r| &r["name"]),
        "character": row.map(|r| &r["character"]),
        "fields": fields.collect::<Vec<_>>(),
        "starts": row.map(|r| &r["starts"]),
    });
    Ok(Answer::new("One squad. Who it is and where each of it starts.", data).next("change sets a field: path is its name. check with what encounters says what keeps it from spawning."))
}

/// A string's id with its texts, drafts first: what the page shows.
fn string(desk: &mut Desk, id: &str) -> Result<Answer, RpcError> {
    let listed = desk.ask(m::STRINGS_LIST, json!({"query": id}))?;
    let row = listed["strings"].as_array().into_iter().flatten().find(|row| row["id"].as_str().is_some_and(|had| had.eq_ignore_ascii_case(id)));
    let row = row.ok_or_else(|| err(code::INVALID_PARAMS, format!("no string {id:?} in the open level: find in strings answers their ids")))?;
    let drafts = desk.ask(m::STRINGS_DRAFT_LIST, json!({"id": row["id"]}))?;
    let mut texts = row["texts"].as_object().cloned().unwrap_or_default();
    let map = desk.app.loaded_map();
    let mut unsaved = Vec::new();
    for draft in drafts["drafts"].as_array().into_iter().flatten().filter(|d| d["map"].as_str() == map) {
        if let Some(language) = draft["language"].as_str() {
            texts.insert(language.to_owned(), draft["text"].clone());
            unsaved.push(language.to_owned());
        }
    }
    let letters: Map<String, Value> = texts.iter().map(|(l, text)| (l.clone(), json!(text.as_str().map_or(0, |t| t.encode_utf16().count())))).collect();
    let data = json!({
        "id": format!("string:{}", row["id"].as_str().unwrap_or_default()),
        "name": row["name"],
        "of": row["tag_name"],
        "texts": texts,
        "letters": letters,
        "most_letters": MAX_TEXT,
        "unsaved": unsaved,
    });
    Ok(Answer::new("One string.", data).next("change sets one language: path is de, en and so on."))
}

fn level(desk: &mut Desk) -> Result<Answer, RpcError> {
    let map = desk.app.loaded_map().map(str::to_owned);
    let s = scenario::open(desk.app)?;
    let placed: Vec<Value> = scenario_edit::layout::BLOCKS
        .iter()
        .map(|b| (params::block_name(b.kind), s.block(b.kind).len()))
        .filter(|(_, count)| *count > 0)
        .map(|(id, count)| json!({"id": id, "count": count}))
        .collect();
    let squads = s.encounters().now.squads.len();
    let says = format!("The open level, with {} kinds of things placed.", placed.len());
    let data = json!({"map": map, "placed": placed, "squads": squads, "unsaved": desk.app.unsaved_count()});
    Ok(Answer::new(says, data).next("read one of those ids for the list; help finds what sky, fog, light and water are changed with."))
}

fn package(desk: &mut Desk, p: &P, id: Option<String>) -> Result<Answer, RpcError> {
    let id = id.unwrap_or_else(|| desk.app.patch_package(None));
    let read = desk.ask(m::PACKAGE_READ, json!({"id": id}))?;
    let (offset, limit) = page(p, 40)?;
    let rows = read["items"].as_array().into_iter().flatten().map(|item| {
        let mut row = json!({"index": item["index"], "asset": item["asset"], "kind": item["kind"], "does": item["builds"]});
        if let Some(edits) = item["edits"].as_array() {
            row["edits"] = json!(edits.len());
        }
        row
    });
    let mut data = paged(rows.collect(), offset, limit);
    data["id"] = json!(format!("package:{id}"));
    data["name"] = read["package"]["name"].clone();
    data["on"] = read["on"].clone();
    data["editable"] = read["editable"].clone();
    data["problems"] = json!(read["problems"].as_array().map_or(0, Vec::len));
    Ok(more(Answer::new(format!("A package with {} things in it.", data["total"]), data)).next("history with do saved lists what was changed; check with what package says what is wrong."))
}

/// A page of the docs this program holds, by parts.
fn doc(p: &P, name: &str) -> Result<Answer, RpcError> {
    let page = library::page(name).ok_or_else(|| err(code::INVALID_PARAMS, format!("no page {name:?}: find in docs answers them")))?;
    let (text, next) = page.part(p.opt_usize("offset")?.unwrap_or(0), DOC_PART);
    let mut data = json!({"id": format!("doc:{name}"), "title": page.title(), "text": text});
    if let Some(next) = next {
        data["next_offset"] = json!(next);
    }
    Ok(more(Answer::new("A page of Studio's docs.", data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_in_the_element_before_it() {
        assert_eq!(element_of("parts[1].speed"), "parts[1]");
        assert_eq!(element_of("parts[1].bones[2].name"), "parts[1].bones[2]");
        assert_eq!(element_of("speed"), "");
    }

    #[test]
    fn a_row_says_little_and_a_section_where_it_starts() {
        let rows = [
            json!({"path": "mass", "label": "Mass", "value": 2.0, "unit": "kg", "section": "Physics", "edited": true, "editable": true}),
            json!({"path": "parts", "label": "Parts", "value": null, "count": 3, "unit": "", "section": "Physics", "editable": false}),
            json!({"path": "name", "label": "Name", "value": "x".repeat(900), "section": "Other"}),
        ];
        assert_eq!(short(&rows[0]), json!({"path": "mass", "label": "Mass", "value": 2.0, "unit": "kg", "edited": true}));
        assert_eq!(short(&rows[1]), json!({"path": "parts", "label": "Parts", "count": 3, "read_only": true}));
        assert!(short(&rows[2])["value"].as_str().unwrap().len() < 320);
        assert_eq!(sections(&rows)[1], json!({"section": "Other", "offset": 2, "count": 1}));
    }

    #[test]
    fn what_a_placement_was_is_only_what_differs() {
        let was = changed_from(&json!({"a": 1, "b": 2}), &json!({"a": 1, "b": 3}));
        assert_eq!(Value::Object(was), json!({"b": 3}));
        assert!(changed_from(&json!({"a": 1}), &Value::Null).is_empty());
    }
}
