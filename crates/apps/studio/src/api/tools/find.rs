//! `find`: things by plain words. Each place is searched by the method
//! that searches it for the owner; what a word means here comes from
//! [`words`].

use serde_json::{Value, json};
use studio_proto::{code, library, method as m};

use super::super::{MethodDef, P, err, one_line, scope};
use super::ids::{self, Id};
use super::{Answer, Desk, RpcError, cut_text, gate, more, page, page_of, words};
use crate::app::guide::{self, Shelf};
use crate::app::tag_api;

/// What a page of `tag.search` holds at most.
const MOST_TAGS: usize = 50;

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let query = p.opt_str("query")?.unwrap_or("").trim();
    let asked = words::asked(query);
    let (offset, limit) = page(p, 10)?;
    let place = match (p.opt_str("in")?, p.opt_str("id")?) {
        (Some(place), _) => Some(place),
        (None, Some(_)) => Some("fields"),
        (None, None) => None,
    };
    // Levels alone may be listed with no words: that is how one is opened.
    if asked.is_empty() && place != Some("levels") {
        return Err(err(code::INVALID_PARAMS, "query is empty: give a word or two"));
    }
    if let Some(place) = place {
        let mut data = one(desk, p, place, &asked, offset, limit)?;
        let (shown, total) = (data["rows"].as_array().map_or(0, Vec::len), data["total"].as_u64().unwrap_or(0));
        data["in"] = json!(place);
        let answer = more(Answer::new(format!("{shown} of {total} found."), data));
        return Ok(match total {
            0 => answer.next(advice(place)),
            _ => answer.next("read reads one by its id."),
        });
    }
    let open = desk.app.loaded_map().is_some();
    let places: &[(&str, usize)] =
        if open { &[("tags", 4), ("level", 4), ("strings", 3), ("docs", 3), ("methods", 4)] } else { &[("levels", 6), ("docs", 4), ("methods", 5)] };
    let mut data = json!({});
    let mut found = 0;
    for &(place, few) in places {
        // A place that cannot be searched now is left out, not an error.
        let Ok(part) = one(desk, p, place, &asked, 0, few) else { continue };
        let total = part["total"].as_u64().unwrap_or(0);
        if total > 0 {
            found += total;
            data[place] = part;
        }
    }
    let answer = Answer::new(format!("{found} found, the best of each kind first."), data);
    Ok(match found {
        0 => answer.next("Try another word for it, or name the place with in."),
        _ => answer.next("in with one of these names answers more of it; read reads one by its id."),
    })
}

fn advice(place: &str) -> &'static str {
    match place {
        "tags" => "Try one word of its name, or drop type.",
        "level" => "Try the name of the object, or read {\"id\":\"level\"} for what is placed.",
        "fields" => "read the tag for its fields; unnamed true answers those nothing names.",
        "strings" => "Try fewer words of the text, or another language.",
        _ => "Try another word for it.",
    }
}

fn one(desk: &mut Desk, p: &P, place: &str, asked: &[String], offset: usize, limit: usize) -> Result<Value, RpcError> {
    match place {
        "tags" => tags(desk, p, asked, offset, limit),
        "level" => level(desk, asked, offset, limit),
        "fields" => fields(desk, p, asked, offset, limit),
        "strings" => strings(desk, p, asked, offset, limit),
        "docs" => Ok(docs(asked, offset, limit)),
        "methods" => Ok(methods(&desk.api.methods(), asked, offset, limit)),
        "levels" => Ok(levels(desk, asked, offset, limit)),
        other => Err(err(code::INVALID_PARAMS, format!("in {other:?}: find does not look there"))),
    }
}

/// `rows` with a score past 0, best first, as a page.
fn best(mut rows: Vec<(u32, Value)>, offset: usize, limit: usize) -> Value {
    rows.retain(|(score, _)| *score > 0);
    // Equals keep the order they came in.
    rows.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    super::paged(rows.into_iter().map(|(_, row)| row).collect(), offset, limit)
}

/// The words asked, then the same with one of them by another name.
fn phrasings(asked: &[String]) -> Vec<String> {
    let mut all = vec![asked.join(" ")];
    for (i, word) in asked.iter().enumerate() {
        for other in words::meanings(word).into_iter().skip(1) {
            let mut said = asked.to_vec();
            said[i] = other;
            all.push(said.join(" "));
        }
    }
    all
}

fn tags(desk: &mut Desk, p: &P, asked: &[String], offset: usize, limit: usize) -> Result<Value, RpcError> {
    let mut found = Value::Null;
    for query in phrasings(asked) {
        let mut params = json!({"query": query, "limit": (offset + limit).min(MOST_TAGS)});
        if let Some(kind) = p.opt_str("type")? {
            params["type"] = json!(kind);
        }
        found = desk.ask(m::TAG_SEARCH, params)?;
        if found["total"].as_u64().unwrap_or(0) > 0 {
            break;
        }
    }
    let rows = found["hits"].as_array().into_iter().flatten().skip(offset).map(|hit| {
        let key = hit["tag"].as_str().unwrap_or_default();
        let mut row = json!({"id": key.strip_prefix("tag:").unwrap_or(key), "in_this_level": hit["here"]});
        if hit["here"] != true {
            // Which levels would have to be open to read it.
            row["levels"] = json!(hit["maps"].as_array().map(|maps| maps.iter().take(4).cloned().collect::<Vec<_>>()));
        }
        row
    });
    Ok(page_of(rows.collect(), offset, found["total"].as_u64().unwrap_or(0) as usize))
}

/// Placements by their label and their block, then squads by their name.
fn level(desk: &mut Desk, asked: &[String], offset: usize, limit: usize) -> Result<Value, RpcError> {
    let s = super::super::scenario::open(desk.app)?;
    let mut rows = Vec::new();
    for block in scenario_edit::layout::BLOCKS.iter() {
        let kind = super::super::params::block_name(block.kind).replace('_', " ");
        for index in 0..s.block(block.kind).len() {
            let label = tag_api::placement_label(s, block.kind, index);
            let score = words::score(asked, &label, &kind);
            if score > 0 {
                rows.push((score, json!({"id": ids::placed(block.kind, index), "label": cut_text(&label, 80)})));
            }
        }
    }
    for (index, squad) in s.encounters().now.squads.iter().enumerate() {
        let name = squad.name();
        rows.push((words::score(asked, &name, "squad enemy"), json!({"id": format!("squad[{index}]"), "label": cut_text(&name, 80)})));
    }
    Ok(best(rows, offset, limit))
}

/// The fields of one tag that a word names or may mean.
fn fields(desk: &mut Desk, p: &P, asked: &[String], offset: usize, limit: usize) -> Result<Value, RpcError> {
    let id = p.opt_str("id")?.ok_or_else(|| err(code::INVALID_PARAMS, "id is required with in \"fields\": the tag to look in"))?;
    let Id::Tag(tag) = ids::parse(desk.app, id)? else {
        return Err(err(code::INVALID_PARAMS, "id: only a tag has fields to search. read answers what else there is"));
    };
    let key = ids::tag(desk.app, tag);
    // "How heavy is the warthog" inside the Warthog asks how heavy.
    let name = key.to_lowercase();
    let left: Vec<String> = asked.iter().filter(|w| !name.contains(w.as_str())).cloned().collect();
    let asked = if left.is_empty() { asked } else { &left };
    let mut rows: Vec<(u32, Value)> = Vec::new();
    for word in asked {
        for query in words::meanings(word) {
            let found = desk.ask(m::TAG_FIND, json!({"tag": key, "query": query, "ranked": true, "unnamed": false, "limit": 40}))?;
            for hit in found["hits"].as_array().into_iter().flatten() {
                if rows.iter().any(|(_, row)| row["path"] == hit["path"]) {
                    continue;
                }
                let said = |key: &str| hit[key].as_str().unwrap_or_default();
                let score = words::score(asked, said("label"), &format!("{} {}", hit["breadcrumbs"], said("path")));
                let row = json!({"id": key, "path": hit["path"], "label": hit["label"], "value": hit["value"], "type": hit["type"]});
                // One the search found in its description still counts.
                rows.push((score.max(1), row));
            }
        }
    }
    Ok(best(rows, offset, limit))
}

fn strings(desk: &mut Desk, p: &P, asked: &[String], offset: usize, limit: usize) -> Result<Value, RpcError> {
    let language = p.opt_str("language")?.unwrap_or("en");
    let whole = p.opt_str("query")?.unwrap_or("").trim();
    let mut found = Value::Null;
    // The words as they were said, for a text is looked for as it reads;
    // then those that count, then each alone.
    for query in std::iter::once(whole.to_owned()).chain([asked.join(" ")]).chain(asked.iter().cloned()) {
        found = desk.ask(m::STRINGS_LIST, json!({"query": query, "language": language, "limit": limit, "offset": offset}))?;
        if found["total"].as_u64().unwrap_or(0) > 0 {
            break;
        }
    }
    let rows = found["strings"].as_array().into_iter().flatten().map(|row| {
        let text = row["texts"][language].as_str().unwrap_or_default();
        json!({"id": format!("string:{}", row["id"].as_str().unwrap_or_default()), "name": row["name"], "text": cut_text(text, 200), "of": row["tag_name"]})
    });
    Ok(page_of(rows.collect(), offset, found["total"].as_u64().unwrap_or(0) as usize))
}

/// The line of `text` that answers best, with its score.
fn best_line(asked: &[String], text: &str) -> (u32, String) {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let scored = lines.map(|line| (words::score(asked, "", line), line));
    let best = scored.fold((0, ""), |best, now| if now.0 > best.0 { now } else { best });
    (best.0, cut_text(best.1, 200))
}

/// The guide's pages and the docs this program holds.
pub(super) fn docs(asked: &[String], offset: usize, limit: usize) -> Value {
    let mut rows = Vec::new();
    let mut add = |id: String, title: &str, about: &str, text: &str| {
        let (in_text, line) = best_line(asked, text);
        let score = words::score(asked, title, about) + in_text;
        if score > 0 {
            rows.push((score, json!({"id": id, "title": title, "line": line})));
        }
    };
    for shelf in [Shelf::Alone, Shelf::Make, Shelf::Editors, Shelf::Keeping] {
        for id in guide::pages(shelf) {
            if let Some(text) = guide::whole(id) {
                add(format!("guide:{id}"), guide::title(id), "", &text);
            }
        }
    }
    for page in library::pages().iter().filter(|page| !page.id.starts_with("guide/")) {
        add(format!("doc:{}", page.id), page.title(), page.about(), page.text);
    }
    best(rows, offset, limit)
}

pub(super) fn methods(all: &[MethodDef], asked: &[String], offset: usize, limit: usize) -> Value {
    let rows = all.iter().filter(|d| d.planned.is_none() && !d.name.starts_with("tools.")).map(|d| {
        let mut row = json!({"id": format!("method:{}", d.name), "does": one_line(d.summary)});
        if scope::OWNER_ONLY.contains(&d.name) || gate::GATED.iter().any(|(name, ..)| *name == d.name) {
            row["owners"] = json!(true);
        }
        (words::score(asked, d.name, d.summary), row)
    });
    best(rows.collect(), offset, limit)
}

/// The disc's levels; all of them for no words.
fn levels(desk: &mut Desk, asked: &[String], offset: usize, limit: usize) -> Value {
    let rows = desk.app.halo2_map_entries().into_iter().map(|entry| {
        let score = if asked.is_empty() { 1 } else { words::score(asked, &format!("{} {}", entry.label, entry.stem), entry.group.key()) };
        (score, json!({"id": format!("map:{}", entry.stem), "name": entry.label, "group": entry.group.key()}))
    });
    best(rows.collect(), offset, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_nothing_has_is_asked_by_its_other_names() {
        let said = phrasings(&["fast".into(), "warthog".into()]);
        assert_eq!(said[0], "fast warthog");
        assert!(said.contains(&"speed warthog".to_owned()));
        assert!(!said[1..].contains(&"fast warthog".to_owned()));
    }

    #[test]
    fn the_guide_is_found_by_what_a_page_says() {
        let found = docs(&words::asked("bring in a sound"), 0, 5);
        let rows = found["rows"].as_array().unwrap();
        assert!(rows.iter().any(|row| row["id"] == "guide:sound"), "{found}");
        assert!(rows.iter().all(|row| !row["line"].as_str().unwrap().is_empty() || row["title"].is_string()));
        assert_eq!(docs(&["qqzzx".to_owned()], 0, 5)["total"], 0);
    }
}
